use cap_automation::{AutomationExportCompression, ExportFormat};
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, Hsla, IntoElement, ParentElement,
    SharedString, Styled, Window, div, px,
};

use crate::recording_presets::{self, CropPercent, Folder, RecordingPreset, Resolution, Target};
use crate::settings_pages::{hotkey_for_keystroke, hotkey_inline_text, shortcut_needs_modifier};
use crate::settings_window::SettingsWindow;
use crate::{hotkeys, ui};

#[derive(Clone, Copy)]
enum Field {
    Name,
    Left,
    Right,
    Top,
    Bottom,
    TrimStart,
    TrimEnd,
}

const TARGETS: [(Target, &str); 3] = [
    (Target::Window, "Window"),
    (Target::Display, "Display"),
    (Target::Area, "Area"),
];

const FOLDERS: [(Folder, &str); 3] = [
    (Folder::Desktop, "Desktop"),
    (Folder::Recording, "Recording folder"),
    (Folder::Custom, "Custom"),
];

struct Draft {
    preset: RecordingPreset,
    fields: [Entity<ui::TextInputState>; 7],
}

impl Draft {
    fn new(preset: RecordingPreset, window: &mut Window, cx: &mut Context<SettingsWindow>) -> Self {
        let fields = [
            preset.name.clone(),
            preset.crop.left.to_string(),
            preset.crop.right.to_string(),
            preset.crop.top.to_string(),
            preset.crop.bottom.to_string(),
            preset.trim_start.to_string(),
            preset.trim_end.to_string(),
        ]
        .map(|value| {
            cx.new(|cx| {
                let mut field = ui::TextInputState::single_line(window, cx);
                field.set_text(value, cx);
                field
            })
        });
        Self { preset, fields }
    }

    fn values(&self, cx: &Context<SettingsWindow>) -> Result<RecordingPreset, String> {
        let text = |field: Field| self.fields[field as usize].read(cx).text().trim();
        let number = |field: Field, label: &str| {
            text(field)
                .parse::<f64>()
                .map_err(|_| format!("Enter a number for {label}."))
        };
        let mut preset = self.preset.clone();
        preset.name = text(Field::Name).to_owned();
        preset.crop = CropPercent {
            left: number(Field::Left, "left crop")?,
            right: number(Field::Right, "right crop")?,
            top: number(Field::Top, "top crop")?,
            bottom: number(Field::Bottom, "bottom crop")?,
        };
        preset.trim_start = number(Field::TrimStart, "start trim")?;
        preset.trim_end = number(Field::TrimEnd, "end trim")?;
        preset.validate()?;
        Ok(preset)
    }
}

pub(crate) struct PresetPage {
    presets: Vec<RecordingPreset>,
    draft: Option<Draft>,
    pub listening: Option<gpui::Modifiers>,
    status: Option<Result<String, String>>,
}

impl PresetPage {
    pub fn new() -> Self {
        Self {
            presets: recording_presets::load(),
            draft: None,
            listening: None,
            status: None,
        }
    }
}

impl SettingsWindow {
    fn edit_recording_preset(
        &mut self,
        preset: RecordingPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.recording_presets.draft = Some(Draft::new(preset, window, cx));
        self.recording_presets.status = None;
        cx.notify();
    }

    fn cancel_recording_preset(&mut self, cx: &mut Context<Self>) {
        self.shortcuts_cancel(cx);
        self.recording_presets.draft = None;
        self.recording_presets.status = None;
        self.page_scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    fn save_recording_preset(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.recording_presets.draft else {
            return;
        };
        let result = draft.values(cx).and_then(|preset| {
            let mut presets = recording_presets::load();
            if let Some(hotkey) = &preset.hotkey {
                if hotkeys::binding_used_by_regular_shortcut(hotkey) {
                    return Err("That shortcut is already used by a Cap action.".into());
                }
                let hotkey =
                    hotkeys::binding_hotkey(hotkey).ok_or("Choose a supported shortcut.")?;
                if presets.iter().any(|existing| {
                    existing.id != preset.id
                        && existing.hotkey.as_ref().and_then(hotkeys::binding_hotkey)
                            == Some(hotkey)
                }) {
                    return Err("That shortcut is already used by another recording preset.".into());
                }
            }
            if let Some(existing) = presets.iter_mut().find(|existing| existing.id == preset.id) {
                *existing = preset;
            } else {
                presets.push(preset);
            }
            self.commit_recording_presets(presets, "Preset saved", cx)
        });
        self.recording_presets.status = Some(result);
        cx.notify();
    }

    fn delete_recording_preset(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.recording_presets.draft else {
            return;
        };
        let mut presets = recording_presets::load();
        presets.retain(|preset| preset.id != draft.preset.id);
        self.recording_presets.status =
            Some(self.commit_recording_presets(presets, "Preset removed", cx));
        cx.notify();
    }

    fn commit_recording_presets(
        &mut self,
        presets: Vec<RecordingPreset>,
        message: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        if !recording_presets::save(&presets) {
            return Err("Cap couldn't save the recording presets.".into());
        }
        self.cancel_recording_preset(cx);
        self.recording_presets.presets = presets;
        cx.defer(|cx| {
            hotkeys::reload(cx);
            cx.refresh_windows();
        });
        Ok(message.into())
    }

    fn pick_recording_preset_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &self.recording_presets.draft else {
            return;
        };
        let id = draft.preset.id.clone();
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, _, cx| {
                if let Some(draft) = this.recording_presets.draft.as_mut()
                    && draft.preset.id == id
                {
                    draft.preset.custom_directory = dir;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn capture_recording_preset_key(
        &mut self,
        keystroke: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(modifiers) = self.recording_presets.listening else {
            return false;
        };
        if keystroke.key == "escape" {
            self.shortcuts_cancel(cx);
            self.recording_presets.status = None;
            return true;
        }
        let Some(hotkey) = hotkey_for_keystroke(keystroke, modifiers.shift) else {
            self.recording_presets.status =
                Some(Err("This key can't be used as a shortcut.".into()));
            cx.notify();
            return true;
        };
        if shortcut_needs_modifier(&hotkey) && hotkey.code != "End" {
            self.recording_presets.status = Some(Err(
                "Use End, a function key, or add Ctrl, Alt or the platform modifier.".into(),
            ));
            cx.notify();
            return true;
        }
        if let Some(draft) = self.recording_presets.draft.as_mut() {
            draft.preset.hotkey = Some(hotkey);
        }
        self.recording_presets.status = None;
        self.shortcuts_cancel(cx);
        true
    }

    pub(crate) fn render_recording_presets(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(draft) = &self.recording_presets.draft {
            return self.render_recording_preset_edit(draft, cx);
        }
        let rows: Vec<_> = self
            .recording_presets
            .presets
            .iter()
            .map(|preset| {
                let shortcut = preset.hotkey.as_ref().map_or_else(
                    || "No shortcut assigned".into(),
                    |binding| {
                        let label = hotkey_inline_text(binding);
                        let registered = hotkeys::binding_hotkey(binding).and_then(|key| {
                            hotkeys::accelerator(
                                hotkeys::HotkeyAction::RecordingPreset(key.id()),
                                cx,
                            )
                        });
                        if registered.is_some() {
                            label
                        } else {
                            format!("{label} unavailable")
                        }
                    },
                );
                let edit = preset.clone();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(9.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .truncate()
                                    .child(preset.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(self.theme.settings_muted())
                                    .child(shortcut),
                            ),
                    )
                    .child(self.button(
                        SharedString::from(format!("edit-recording-preset-{}", preset.id)),
                        (ui::ButtonVariant::Gray, None),
                        "Edit",
                        false,
                        cx,
                        move |this, window, cx| {
                            this.edit_recording_preset(edit.clone(), window, cx)
                        },
                    ))
                    .into_any_element()
            })
            .collect();
        let add = self.button(
            "add-recording-preset",
            (ui::ButtonVariant::Gray, None),
            "New preset",
            false,
            cx,
            |this, window, cx| {
                this.edit_recording_preset(RecordingPreset::new("New preset"), window, cx);
            },
        );
        let body = if rows.is_empty() {
            self.note_box().child("No recording presets yet.")
        } else {
            self.rows(rows)
        };
        let mut sections = vec![
            self.section(
                "Recording presets",
                Some("Open a picker with a shortcut and export automatically when you stop."),
                Some(add.into_any_element()),
                vec![body.into_any_element()],
            )
            .into_any_element(),
        ];
        sections.extend(self.recording_preset_status());
        sections
    }

    fn begin_recording_preset_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recording_presets.status = if hotkeys::pause(cx) {
            self.recording_presets.listening = Some(window.modifiers());
            self.focus_root(window, cx);
            None
        } else {
            Some(Err(
                "Stop the active recording before changing the shortcut.".into(),
            ))
        };
        cx.notify();
    }

    fn render_recording_preset_edit(
        &self,
        draft: &Draft,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let preset = &draft.preset;
        let listening = self.recording_presets.listening.is_some();
        let shortcut_label = if listening {
            "Press keys…".into()
        } else {
            preset
                .hotkey
                .as_ref()
                .map_or_else(|| "Set shortcut".into(), hotkey_inline_text)
        };
        let set_shortcut = self.button(
            "recording-preset-set-shortcut",
            (ui::ButtonVariant::Gray, None),
            shortcut_label,
            listening,
            cx,
            |this, window, cx| this.begin_recording_preset_shortcut(window, cx),
        );
        let clear_shortcut = self.button(
            "recording-preset-clear-shortcut",
            (ui::ButtonVariant::Gray, None),
            if listening { "Cancel" } else { "Clear" },
            !listening && preset.hotkey.is_none(),
            cx,
            |this, _, cx| {
                if this.recording_presets.listening.is_some() {
                    this.shortcuts_cancel(cx);
                } else if let Some(draft) = this.recording_presets.draft.as_mut() {
                    draft.preset.hotkey = None;
                }
                this.recording_presets.status = None;
                cx.notify();
            },
        );
        let shortcut = div()
            .flex()
            .gap(px(6.))
            .child(set_shortcut)
            .child(clear_shortcut);
        let mut identity = vec![
            self.setting_row(
                "Name",
                None,
                div()
                    .w(px(224.))
                    .child(self.preset_input(draft, Field::Name))
                    .into_any_element(),
            ),
            self.setting_row(
                "Shortcut",
                Some("Press End on its own or choose a key combination."),
                shortcut.into_any_element(),
            ),
        ];
        if listening {
            identity.extend(self.recording_preset_status());
        }
        let capture = vec![
            self.setting_row(
                "Picker",
                None,
                self.preset_choice(
                    "preset-target",
                    preset.target,
                    TARGETS,
                    cx,
                    |preset, value| preset.target = value,
                ),
            ),
            self.preset_toggle(
                "preset-system-audio",
                "System audio",
                None,
                preset.system_audio,
                cx,
                |preset| preset.system_audio = !preset.system_audio,
            ),
            self.preset_toggle(
                "preset-microphone",
                "Microphone",
                Some("Uses the microphone selected in the recorder."),
                preset.microphone,
                cx,
                |preset| preset.microphone = !preset.microphone,
            ),
            self.preset_toggle(
                "preset-camera",
                "Camera",
                Some("Uses the camera or picture selected in the recorder."),
                preset.camera,
                cx,
                |preset| preset.camera = !preset.camera,
            ),
        ];
        let framing = vec![
            self.preset_field_group(
                draft,
                "Crop from edges (%)",
                &[
                    (Field::Left, "Left"),
                    (Field::Right, "Right"),
                    (Field::Top, "Top"),
                    (Field::Bottom, "Bottom"),
                ],
            ),
            self.preset_field_group(
                draft,
                "Trim (seconds)",
                &[(Field::TrimStart, "Start"), (Field::TrimEnd, "End")],
            ),
            self.preset_toggle(
                "preset-hide-cursor",
                "Hide cursor",
                None,
                preset.hide_cursor,
                cx,
                |preset| preset.hide_cursor = !preset.hide_cursor,
            ),
            self.preset_toggle(
                "preset-no-background",
                "No background",
                None,
                preset.no_background,
                cx,
                |preset| preset.no_background = !preset.no_background,
            ),
        ];
        let mut export = vec![self.setting_row(
            "Save to",
            None,
            self.preset_choice(
                "preset-folder",
                preset.folder,
                FOLDERS,
                cx,
                |preset, value| preset.folder = value,
            ),
        )];
        if preset.folder == Folder::Custom {
            let folder = if preset.custom_directory.as_os_str().is_empty() {
                "Choose a folder".into()
            } else {
                preset.custom_directory.display().to_string()
            };
            let browse = self.button(
                "preset-browse",
                (ui::ButtonVariant::Gray, None),
                "Browse…",
                false,
                cx,
                |this, window, cx| this.pick_recording_preset_folder(window, cx),
            );
            export.push(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .p(px(12.))
                    .child(div().min_w_0().text_size(px(12.)).truncate().child(folder))
                    .child(browse)
                    .into_any_element(),
            );
        }
        export.extend([
            self.setting_row(
                "Format",
                None,
                self.preset_choice(
                    "preset-format",
                    preset.format,
                    [(ExportFormat::Mp4, "MP4"), (ExportFormat::Mov, "MOV")],
                    cx,
                    |preset, value| preset.format = value,
                ),
            ),
            self.setting_row(
                "Frame rate",
                None,
                self.preset_choice(
                    "preset-fps",
                    preset.fps,
                    [(24, "24 fps"), (30, "30 fps"), (60, "60 fps")],
                    cx,
                    |preset, value| preset.fps = value,
                ),
            ),
            self.setting_row(
                "Resolution",
                None,
                self.preset_choice(
                    "preset-resolution",
                    preset.resolution,
                    [
                        (Resolution::Source, "Source"),
                        (Resolution::Hd, "720p"),
                        (Resolution::FullHd, "1080p"),
                        (Resolution::UltraHd, "4K"),
                    ],
                    cx,
                    |preset, value| preset.resolution = value,
                ),
            ),
        ]);
        if preset.format == ExportFormat::Mp4 {
            export.push(self.setting_row(
                "Quality",
                None,
                self.preset_choice(
                    "preset-quality",
                    preset.compression,
                    [
                        (AutomationExportCompression::Potato, "Small"),
                        (AutomationExportCompression::Web, "Standard"),
                        (AutomationExportCompression::Social, "High"),
                        (AutomationExportCompression::Maximum, "Maximum"),
                    ],
                    cx,
                    |preset, value| preset.compression = value,
                ),
            ));
        }

        let mut actions = div()
            .flex()
            .gap(px(8.))
            .child(self.button(
                "save-recording-preset",
                (ui::ButtonVariant::Primary, None),
                "Save preset",
                listening,
                cx,
                |this, _, cx| this.save_recording_preset(cx),
            ))
            .child(self.button(
                "cancel-recording-preset",
                (ui::ButtonVariant::Gray, None),
                "Cancel",
                false,
                cx,
                |this, _, cx| this.cancel_recording_preset(cx),
            ));
        if self
            .recording_presets
            .presets
            .iter()
            .any(|existing| existing.id == preset.id)
        {
            actions = actions.child(self.button(
                "delete-recording-preset",
                (ui::ButtonVariant::Destructive, None),
                "Delete",
                listening,
                cx,
                |this, _, cx| this.delete_recording_preset(cx),
            ));
        }
        let mut sections = vec![
            self.section(
                "Recording preset",
                None,
                None,
                vec![self.rows(identity).into_any_element()],
            )
            .into_any_element(),
            self.section(
                "Capture",
                None,
                None,
                vec![self.rows(capture).into_any_element()],
            )
            .into_any_element(),
            self.section(
                "Framing and trims",
                None,
                None,
                vec![self.rows(framing).into_any_element()],
            )
            .into_any_element(),
            self.section(
                "Export",
                None,
                None,
                vec![self.rows(export).into_any_element()],
            )
            .into_any_element(),
        ];
        if !listening {
            sections.extend(self.recording_preset_status());
        }
        sections.push(actions.into_any_element());
        sections
    }

    fn preset_field_group(
        &self,
        draft: &Draft,
        label: &'static str,
        fields: &[(Field, &'static str)],
    ) -> AnyElement {
        let inputs = fields.iter().map(|&(field, label)| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(self.theme.settings_muted())
                        .child(label),
                )
                .child(self.preset_input(draft, field))
        });
        div()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(13.)).child(label))
            .child(div().flex().gap(px(8.)).children(inputs))
            .into_any_element()
    }

    fn preset_input(&self, draft: &Draft, field: Field) -> AnyElement {
        ui::TextInput::settings(
            &self.theme,
            ("recording-preset-field", field as usize),
            &draft.fields[field as usize],
        )
        .into_any_element()
    }

    fn preset_choice<T: Copy + PartialEq + 'static, const N: usize>(
        &self,
        id: &'static str,
        selected: T,
        options: [(T, &'static str); N],
        cx: &mut Context<Self>,
        update: fn(&mut RecordingPreset, T),
    ) -> AnyElement {
        let choices = options
            .iter()
            .map(|(value, label)| ui::SegmentOption::new(*label, *value == selected))
            .collect();
        ui::SegmentedControl::settings(&self.theme, id, choices)
            .on_select(cx.listener(move |this, index: &usize, _, cx| {
                if let Some(draft) = this.recording_presets.draft.as_mut()
                    && let Some((value, _)) = options.get(*index)
                {
                    update(&mut draft.preset, *value);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    fn preset_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        description: Option<&'static str>,
        checked: bool,
        cx: &mut Context<Self>,
        change: fn(&mut RecordingPreset),
    ) -> AnyElement {
        let toggle = self.toggle(id, label, checked, cx, move |this, cx| {
            if let Some(draft) = this.recording_presets.draft.as_mut() {
                change(&mut draft.preset);
                cx.notify();
            }
        });
        self.setting_row(label, description, toggle.into_any_element())
    }

    fn recording_preset_status(&self) -> Option<AnyElement> {
        self.recording_presets.status.as_ref().map(|result| {
            let (message, color) = match result {
                Ok(message) => (message, self.theme.settings_muted()),
                Err(message) => (message, Hsla::from(self.theme.red_9)),
            };
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(message.clone())
                .into_any_element()
        })
    }
}
