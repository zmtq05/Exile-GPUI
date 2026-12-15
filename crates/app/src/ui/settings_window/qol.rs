use exile_core::{
    notepad::{self, DEFAULT_PRESETS, MAX_NOTE_LINES, MAX_NOTE_TABS, NotepadStore},
    settings::SettingKey,
};
use gpui::{prelude::*, *};

use super::{SettingsWindow, TextInput};
use crate::ui::{
    map_info::is_left_click,
    text_input::TextInputEvent,
    theme::{self, ButtonKind, Theme},
};

impl SettingsWindow {
    pub(super) fn rebuild_note_inputs(&mut self, cx: &mut Context<Self>) {
        // The constructor and with_qol initialize the inputs before the window is used.
        self.preset_input = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe(&self.preset_input, |this, _, event, cx| match event {
            TextInputEvent::Submit => this.add_alarm_preset(cx),
        })
        .detach();
        self.refresh_note_inputs(cx);
    }

    fn refresh_note_inputs(&mut self, cx: &mut Context<Self>) {
        self.note_inputs.clear();
        let Some(tab) = self
            .qol
            .read(cx)
            .notes
            .tabs
            .get(self.qol.read(cx).notes.active_tab)
        else {
            return;
        };
        let fields = std::iter::once(&tab.title)
            .chain(&tab.lines)
            .cloned()
            .collect::<Vec<_>>();
        for (index, text) in fields.into_iter().enumerate() {
            let input = cx.new(|cx| TextInput::new(text, cx));
            cx.observe(&input, move |this, input, cx| {
                if this.note_inputs.get(index) != Some(&input)
                    || !this.edits.pending.pending().qol.notepad_enabled
                {
                    return;
                }
                let field = input.read(cx);
                if field.is_composing() {
                    return;
                }
                let text = notepad::single_line(field.text());
                if text != field.text() {
                    input.update(cx, |input, cx| input.set_text(text.clone(), cx));
                }
                this.edit_qol(cx, |notes| {
                    if index == 0 {
                        notes.rename_tab(&text);
                    } else {
                        notes.edit_line(index - 1, &text);
                    }
                });
            })
            .detach();
            self.note_inputs.push(input);
        }
    }

    fn add_alarm_preset(&mut self, cx: &mut Context<Self>) {
        if !self.edits.pending.pending().qol.alarm_enabled || self.any_composing(cx) {
            return;
        }
        let mins = self.preset_input.read(cx).text().trim().parse::<u16>();
        let Ok(mins @ 1..=720) = mins else {
            self.preset_error = Some("1~720 사이의 분을 입력하세요.");
            cx.notify();
            return;
        };
        self.preset_error = None;
        if self.edit_qol(cx, |notes| {
            notes.add_preset(mins);
        }) {
            self.preset_input
                .update(cx, |input, cx| input.set_text("", cx));
        }
    }

    fn edit_qol(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut NotepadStore)) -> bool {
        let mut notes = self.qol.read(cx).notes.clone();
        change(&mut notes);
        let result = self.qol.update(cx, |model, cx| {
            let result = model.save(notes);
            if matches!(result, Ok(true)) {
                cx.notify();
            }
            result
        });
        self.qol_error = result.as_ref().err().map(ToString::to_string);
        if self.qol_error.is_some() {
            // The notice sits at the top of the page; bring it into view.
            self.content_scroll
                .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
        }
        cx.notify();
        result.is_ok()
    }

    fn qol_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let kind = ButtonKind::Normal.enabled(enabled);
        self.qol_button_kind(id, label, kind, scale, cx, action)
    }

    /// `kind` already carries the disabled look (`ButtonKind::enabled`); only an interactive kind
    /// takes clicks.
    fn qol_button_kind(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        kind: ButtonKind,
        scale: f32,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let id = id.into();
        theme::button(label, kind, cx.global::<Theme>(), scale)
            .id(id.clone())
            .debug_selector(move || id.to_string())
            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
            .when(kind.interactive(), |button| {
                button.on_click(cx.listener(move |this, click, _, cx| {
                    if is_left_click(click) && !this.any_composing(cx) {
                        action(this, cx);
                    }
                }))
            })
    }

    fn qol_input(
        &self,
        id: String,
        input: &Entity<TextInput>,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let target = input.read(cx).focus_handle(cx);
        div()
            .flex_1()
            .min_w_0()
            .debug_selector(move || id.clone())
            .when_else(
                enabled,
                |field| {
                    field
                        .capture_any_mouse_down(cx.listener(
                            move |this, event: &MouseDownEvent, window, cx| {
                                if event.button == MouseButton::Left
                                    && this.defer_input_focus(&target, window, cx)
                                {
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .child(input.clone())
                },
                |field| {
                    field.child(
                        theme::settings_field(cx.global::<Theme>(), scale)
                            .text_color(theme::MUTED_TEXT)
                            .truncate()
                            .child(input.read(cx).text().to_owned()),
                    )
                },
            )
    }

    pub(super) fn qol_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let notepad = settings.qol.notepad_enabled;
        let alarm = settings.qol.alarm_enabled;
        let model = self.qol.read(cx);
        let notes = &model.notes;
        let row = || div().flex().items_center().gap(theme.px(6., scale));
        let tabs = row()
            .flex_wrap()
            .children(notes.tabs.iter().enumerate().map(|(index, tab)| {
                let title = if tab.title.trim().is_empty() {
                    "제목 없음"
                } else {
                    &tab.title
                };
                let label = if index == notes.active_tab {
                    format!("● {title}")
                } else {
                    title.to_owned()
                };
                div()
                    .debug_selector(|| format!("qol-tab-title:{}", tab.title))
                    .child(self.qol_button(
                        format!("qol-tab-{index}"),
                        label,
                        notepad,
                        scale,
                        cx,
                        move |this, cx| {
                            if this.edit_qol(cx, |notes| notes.select_tab(index)) {
                                this.refresh_note_inputs(cx);
                            }
                        },
                    ))
            }))
            .child(self.qol_button(
                "qol-add-tab",
                "+ 탭 추가",
                notepad && notes.tabs.len() < MAX_NOTE_TABS,
                scale,
                cx,
                |this, cx| {
                    if this.edit_qol(cx, NotepadStore::add_tab) {
                        this.refresh_note_inputs(cx);
                    }
                },
            ));
        let mut editor = div().flex().flex_col().gap(theme.px(6., scale)).child(tabs);
        if let Some(tab) = notes.tabs.get(notes.active_tab) {
            let active = notes.active_tab;
            editor = editor
                .child(
                    row()
                        .when_some(self.note_inputs.first(), |row, input| {
                            row.child(self.qol_input("qol-title".into(), input, notepad, scale, cx))
                        })
                        .when(tab.pinned, |row| {
                            row.debug_selector(|| "qol-pinned".to_owned())
                        })
                        .child(self.qol_button(
                            "qol-pin",
                            if tab.pinned {
                                "화면에 고정 ✓"
                            } else {
                                "화면에 고정"
                            },
                            notepad,
                            scale,
                            cx,
                            |this, cx| {
                                this.edit_qol(cx, NotepadStore::toggle_pin);
                            },
                        ))
                        .child(self.qol_button_kind(
                            "qol-delete-tab",
                            "탭 삭제",
                            ButtonKind::Danger.enabled(notepad),
                            scale,
                            cx,
                            move |this, cx| {
                                if this.edit_qol(cx, |notes| notes.delete_tab(active)) {
                                    this.refresh_note_inputs(cx);
                                }
                            },
                        )),
                )
                .children(
                    self.note_inputs
                        .iter()
                        .skip(1)
                        .enumerate()
                        .map(|(index, input)| {
                            row()
                                .debug_selector(|| format!("qol-line-value:{}", tab.lines[index]))
                                .child(self.qol_input(
                                    format!("qol-line-{index}"),
                                    input,
                                    notepad,
                                    scale,
                                    cx,
                                ))
                                .child(self.qol_button_kind(
                                    format!("qol-delete-line-{index}"),
                                    "삭제",
                                    ButtonKind::Danger.enabled(notepad),
                                    scale,
                                    cx,
                                    move |this, cx| {
                                        if this.edit_qol(cx, |notes| notes.delete_line(index)) {
                                            this.refresh_note_inputs(cx);
                                        }
                                    },
                                ))
                        }),
                )
                .child(row().child(self.qol_button(
                    "qol-add-line",
                    "+ 줄 추가",
                    notepad && tab.lines.len() < MAX_NOTE_LINES,
                    scale,
                    cx,
                    |this, cx| {
                        if this.edit_qol(cx, NotepadStore::add_line) {
                            this.refresh_note_inputs(cx);
                        }
                    },
                )));
        }
        let presets = row()
            .flex_wrap()
            .children(notes.alarm_presets_mins.iter().map(|&mins| {
                self.qol_button(
                    format!("qol-delete-preset-{mins}"),
                    format!("{} ×", notepad::alarm_length_label(mins)),
                    alarm,
                    scale,
                    cx,
                    move |this, cx| {
                        this.edit_qol(cx, |notes| notes.delete_preset(mins));
                    },
                )
            }));
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .when_some(
                self.qol_error.as_ref().or(model.load_warning.as_ref()),
                |section, error| {
                    section.child(
                        theme::settings_notice(false, theme, scale)
                            .debug_selector(|| "qol-error".into())
                            .child(error.clone()),
                    )
                },
            )
            .child(theme::settings_card_rows(
                [
                    self.toggle_row(
                        SettingKey::NotepadEnabled,
                        SettingKey::NotepadEnabled.label(),
                        notepad,
                        scale,
                        cx,
                    ),
                    self.key_row(
                        SettingKey::ToggleNotepad,
                        settings.hotkeys.toggle_notepad,
                        scale,
                        cx,
                    ),
                ],
                theme,
                scale,
            ))
            .child(theme::settings_group(
                "메모 내용",
                theme::settings_card(theme, scale)
                    .py(theme.px(12., scale))
                    .child(editor),
                theme,
                scale,
            ))
            .child(theme::settings_card_rows(
                [
                    self.toggle_row(
                        SettingKey::AlarmEnabled,
                        SettingKey::AlarmEnabled.label(),
                        alarm,
                        scale,
                        cx,
                    ),
                    self.key_row(
                        SettingKey::ToggleAlarm,
                        settings.hotkeys.toggle_alarm,
                        scale,
                        cx,
                    ),
                ],
                theme,
                scale,
            ))
            .child(theme::settings_group(
                "알람 프리셋",
                theme::settings_card(theme, scale)
                    .py(theme.px(12., scale))
                    .gap(theme.px(10., scale))
                    .child(presets)
                    .child(
                        row()
                            // A refusal replaces the label in place, so the reason shows on the
                            // input's own row even when the page is scrolled to the bottom.
                            .child(match self.preset_error {
                                Some(error) => theme::settings_secondary(theme, scale)
                                    .flex_shrink_0()
                                    .text_color(theme::SETTINGS_ERROR)
                                    .debug_selector(|| "qol-preset-error".into())
                                    .child(error),
                                None => theme::settings_secondary(theme, scale)
                                    .flex_shrink_0()
                                    .child("새 프리셋 (1~720분)"),
                            })
                            .child(self.qol_input(
                                "qol-preset-input".into(),
                                &self.preset_input,
                                alarm,
                                scale,
                                cx,
                            ))
                            .child(self.qol_button(
                                "qol-add-preset",
                                "추가",
                                alarm,
                                scale,
                                cx,
                                Self::add_alarm_preset,
                            ))
                            .child(self.qol_button(
                                "qol-reset-presets",
                                "기본값으로 복원",
                                alarm,
                                scale,
                                cx,
                                |this, cx| {
                                    this.edit_qol(cx, |notes| {
                                        notes.alarm_presets_mins = DEFAULT_PRESETS.into()
                                    });
                                },
                            )),
                    ),
                theme,
                scale,
            ))
    }
}
