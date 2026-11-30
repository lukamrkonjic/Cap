use std::path::{Path, PathBuf};

use cap_automation::{AutomationExportCompression, ExportDestination, ExportFormat, ExportProfile};
use cap_project::{
    BackgroundConfiguration, BackgroundSource, Crop, ProjectConfiguration, RecordingMeta,
    TimelineSegment, XY,
};
use cap_rendering::ProjectRecordingsMeta;
use serde::{Deserialize, Serialize};

use crate::{main_window::TargetType, store};

const SECTION: &str = "recording_presets";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Target {
    Display,
    Window,
    Area,
}

impl From<Target> for TargetType {
    fn from(target: Target) -> Self {
        match target {
            Target::Display => Self::Display,
            Target::Window => Self::Window,
            Target::Area => Self::Area,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CropPercent {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

impl CropPercent {
    fn validate(self) -> Result<(), String> {
        if [self.left, self.right, self.top, self.bottom]
            .iter()
            .any(|value| !(0.0..100.0).contains(value))
            || self.left + self.right >= 100.0
            || self.top + self.bottom >= 100.0
        {
            return Err(
                "Crop percentages must leave some of the original width and height.".into(),
            );
        }
        Ok(())
    }

    fn pixels(self, size: XY<u32>) -> Result<Option<Crop>, String> {
        if self == Self::default() {
            return Ok(None);
        }
        let edge =
            |length: u32, percent: f64| (f64::from(length) * percent / 100.0_f64).round() as u32;
        let x = edge(size.x, self.left);
        let y = edge(size.y, self.top);
        let width = size.x.saturating_sub(x + edge(size.x, self.right));
        let height = size.y.saturating_sub(y + edge(size.y, self.bottom));
        if width < 4 || height < 2 {
            return Err("The crop leaves too few pixels for a video.".into());
        }
        Ok(Some(Crop {
            position: XY { x, y },
            size: XY {
                x: width,
                y: height,
            },
        }))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Folder {
    Desktop,
    Recording,
    Custom,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Resolution {
    Source,
    Hd,
    FullHd,
    UltraHd,
}

impl Resolution {
    fn bounds(self, source: XY<u32>) -> XY<u32> {
        match self {
            Self::Source => source,
            Self::Hd => XY { x: 1280, y: 720 },
            Self::FullHd => XY { x: 1920, y: 1080 },
            Self::UltraHd => XY { x: 3840, y: 2160 },
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingPreset {
    pub id: String,
    pub name: String,
    pub hotkey: Option<store::Hotkey>,
    pub target: Target,
    pub system_audio: bool,
    pub microphone: bool,
    pub camera: bool,
    pub crop: CropPercent,
    pub trim_start: f64,
    pub trim_end: f64,
    pub hide_cursor: bool,
    pub no_background: bool,
    pub folder: Folder,
    pub custom_directory: PathBuf,
    pub format: ExportFormat,
    pub fps: u32,
    pub resolution: Resolution,
    pub compression: AutomationExportCompression,
}

impl RecordingPreset {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: store::new_uuid_v4(),
            name: name.into(),
            hotkey: None,
            target: Target::Window,
            system_audio: true,
            microphone: false,
            camera: false,
            crop: CropPercent::default(),
            trim_start: 0.0,
            trim_end: 0.0,
            hide_cursor: false,
            no_background: true,
            folder: Folder::Desktop,
            custom_directory: PathBuf::new(),
            format: ExportFormat::Mp4,
            fps: 30,
            resolution: Resolution::Source,
            compression: AutomationExportCompression::Web,
        }
    }

    fn example() -> Self {
        Self {
            id: "window-to-desktop".into(),
            crop: CropPercent {
                left: 10.0,
                right: 10.0,
                top: 10.0,
                bottom: 10.0,
            },
            trim_start: 2.0,
            trim_end: 2.0,
            hide_cursor: true,
            ..Self::new("Window to Desktop")
        }
    }

    pub(crate) fn captures_window_only(&self) -> bool {
        cfg!(windows) && self.target == Target::Window
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Enter a preset name.".into());
        }
        if [self.trim_start, self.trim_end]
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err("Trim times must be zero or more seconds.".into());
        }
        if self.folder == Folder::Custom && !self.custom_directory.is_absolute() {
            return Err("Choose an absolute output folder.".into());
        }
        if !matches!(self.format, ExportFormat::Mp4 | ExportFormat::Mov) {
            return Err("Choose MP4 or MOV for the preset video.".into());
        }
        if ![24, 30, 60].contains(&self.fps) {
            return Err("Choose 24, 30 or 60 frames per second.".into());
        }
        self.crop.validate()
    }

    pub fn destination(&self) -> Result<ExportDestination, String> {
        let dir = match self.folder {
            Folder::Recording => return Ok(ExportDestination::ProjectFolder),
            Folder::Desktop => {
                dirs::desktop_dir().ok_or("Cap couldn't find your Desktop folder.")?
            }
            Folder::Custom => self.custom_directory.clone(),
        };
        Ok(ExportDestination::CustomPath {
            dir: dir.to_string_lossy().into_owned(),
        })
    }

    pub fn prepare_export(
        &self,
        project_path: &Path,
    ) -> Result<(ProjectConfiguration, ExportProfile), String> {
        self.validate()?;
        let mut config =
            ProjectConfiguration::load(project_path).map_err(|error| error.to_string())?;
        let meta =
            RecordingMeta::load_for_project(project_path).map_err(|error| error.to_string())?;
        let studio = meta
            .studio_meta()
            .ok_or("The recording has no video to export.")?;
        let recordings = ProjectRecordingsMeta::new(&meta.project_path, studio)?;
        let source = recordings
            .segments
            .first()
            .map(|segment| XY {
                x: segment.display.width,
                y: segment.display.height,
            })
            .ok_or("The recording has no video to export.")?;

        cap_export::synthesize_default_timeline(&mut config, &recordings);
        cap_project::clamp_timeline_to_sources(
            &mut config,
            &cap_project::late_audio_trim_limits(
                studio,
                &recordings
                    .segments
                    .iter()
                    .map(|segment| segment.display.duration)
                    .collect::<Vec<_>>(),
            ),
        );
        let timeline = config
            .timeline
            .as_mut()
            .ok_or("The recording has no playable video.")?;
        if self.trim_start > 0.0 || self.trim_end > 0.0 {
            trim_segments(
                &mut timeline.segments,
                self.trim_start,
                self.trim_end,
                1.0 / f64::from(self.fps),
            )?;
        }

        if self.no_background {
            config.aspect_ratio = None;
            config.background = BackgroundConfiguration {
                source: BackgroundSource::Color {
                    value: [0, 0, 0],
                    alpha: 0,
                },
                shadow: 0.0,
                advanced_shadow: None,
                ..Default::default()
            };
        }
        config.background.crop = self.crop.pixels(source)?;
        config.cursor.hide = self.hide_cursor;
        let cropped_size = config
            .background
            .crop
            .as_ref()
            .map(|crop| crop.size)
            .unwrap_or(source);
        let profile = ExportProfile {
            format: self.format,
            fps: self.fps,
            resolution_base: self.resolution.bounds(cropped_size),
            compression: Some(self.compression),
            preset_name: None,
        };
        Ok((config, profile))
    }
}

pub fn load() -> Vec<RecordingPreset> {
    let mut section = store::store_section(SECTION);
    match section.remove("presets") {
        Some(serde_json::Value::Array(entries)) => entries
            .into_iter()
            .filter_map(|entry| match serde_json::from_value(entry) {
                Ok(preset) => Some(preset),
                Err(error) => {
                    tracing::warn!(%error, "ignoring unreadable recording preset");
                    None
                }
            })
            .collect(),
        _ => vec![RecordingPreset::example()],
    }
}

pub fn save(presets: &[RecordingPreset]) -> bool {
    serde_json::to_value(presets)
        .is_ok_and(|value| store::set_store_setting(SECTION, "presets", value))
}

fn trim_segments(
    segments: &mut Vec<TimelineSegment>,
    start: f64,
    end: f64,
    frame_duration: f64,
) -> Result<(), String> {
    let duration: f64 = segments.iter().map(TimelineSegment::duration).sum();
    let end = duration - end;
    if !end.is_finite() || end - start < frame_duration {
        return Err("The recording is too short for the selected trims.".into());
    }
    let mut offset = 0.0;
    segments.retain_mut(|segment| {
        let next = offset + segment.duration();
        let from = start.max(offset);
        let to = end.min(next);
        let keep = from < to;
        if keep {
            segment.end = segment.start + (to - offset) * segment.timescale;
            segment.start += (from - offset) * segment.timescale;
        }
        offset = next;
        keep
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_example_crops_ten_percent_on_each_edge_and_leaves_end_unassigned() {
        let preset = RecordingPreset::example();
        let crop = preset
            .crop
            .pixels(XY { x: 1920, y: 1080 })
            .unwrap()
            .unwrap();
        assert_eq!((crop.position.x, crop.position.y), (192, 108));
        assert_eq!((crop.size.x, crop.size.y), (1536, 864));
        assert_eq!(preset.hotkey, None);
    }

    #[test]
    fn only_window_presets_request_window_isolation_on_windows() {
        let mut preset = RecordingPreset::example();
        assert_eq!(preset.captures_window_only(), cfg!(windows));
        for target in [Target::Display, Target::Area] {
            preset.target = target;
            assert!(!preset.captures_window_only());
        }
    }

    #[test]
    fn trims_span_multiple_clips_without_discarding_source_offsets_or_speed() {
        let segment = |recording_clip, start, end, timescale| TimelineSegment {
            recording_clip,
            start,
            end,
            timescale,
            name: None,
            speed_audio_mode: None,
            hide_cursor: None,
            voice_eq: None,
            volume: None,
        };
        let mut segments = vec![
            segment(0, 0.0, 1.0, 1.0),
            segment(1, 3.0, 11.0, 2.0),
            segment(2, 7.0, 12.0, 1.0),
        ];
        trim_segments(&mut segments, 2.0, 2.0, 1.0 / 30.0).unwrap();
        assert_eq!(segments.len(), 2);
        assert_eq!(
            (
                segments[0].recording_clip,
                segments[0].start,
                segments[0].end
            ),
            (1, 5.0, 11.0)
        );
        assert_eq!(
            (
                segments[1].recording_clip,
                segments[1].start,
                segments[1].end
            ),
            (2, 7.0, 10.0)
        );
        assert!(trim_segments(&mut segments, 3.0, 3.0, 1.0 / 30.0).is_err());
        assert_eq!(segments.len(), 2);
    }
}
