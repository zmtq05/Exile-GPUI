use crate::ui::settings_window::{ButtonPress, InputPress};
use exile_core::{
    notepad::{self, DEFAULT_PRESETS, MAX_NOTE_LINES, MAX_NOTE_TABS, NotepadStore},
    settings::SettingKey,
};
use gpui::{prelude::*, *};

use super::{SettingsWindow, TextInput, context_menu::MenuTarget};
use crate::copy::{action, feature, menu};
use crate::ui::{
    text_input::{Overflow, TextInputEvent},
    theme::{self, Theme},
    widgets,
};

const QUICK_NOTE_NEEDS_APPLY: &str =
    "메모장을 켠 설정을 먼저 적용해야 빠른 메모가 게임 위에 보입니다.";
const QUICK_NOTE_NEEDS_RESTART: &str =
    "메모장을 켠 설정은 저장됐지만 앱을 재시작해야 빠른 메모가 게임 위에 보입니다.";
const QUICK_NOTE_REASONS: [&str; 2] = [QUICK_NOTE_NEEDS_APPLY, QUICK_NOTE_NEEDS_RESTART];

impl SettingsWindow {
    pub(super) fn rebuild_note_inputs(&mut self, cx: &mut Context<Self>) {
        self.preset_input = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe(&self.preset_input, |this, _, event, cx| match event {
            TextInputEvent::Submit => this.add_alarm_preset(cx),
        })
        .detach();
        self.quick_note_input = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe(&self.quick_note_input, |this, _, event, cx| match event {
            TextInputEvent::Submit => this.show_quick_note(cx),
        })
        .detach();
        self.timer_name_input = cx.new(|cx| TextInput::new("", cx));
        self.timer_time_input = cx.new(|cx| TextInput::new("", cx));
        for input in [&self.timer_name_input, &self.timer_time_input] {
            cx.subscribe(input, |this, _, event, cx| match event {
                TextInputEvent::Submit => this.add_named_timer(cx),
            })
            .detach();
        }
        // 읽은 시간 미리보기가 입력 글자를 따른다.
        for input in [&self.preset_input, &self.timer_time_input] {
            cx.observe(input, |_, _, cx| cx.notify()).detach();
        }
        self.refresh_note_inputs(cx);
    }

    fn refresh_note_inputs(&mut self, cx: &mut Context<Self>) {
        self.refresh_note_color_inputs(cx);
        self.refresh_note_text_inputs(cx);
    }

    /// 색 입력칸을 저장된 색으로 다시 만든다. 탭 전환이나 색 적용·초기화 때만 부른다.
    fn refresh_note_color_inputs(&mut self, cx: &mut Context<Self>) {
        self.note_color_inputs.clear();
        let notes = &self.qol.read(cx).notes;
        let Some(tab) = notes.tabs.get(notes.active_tab) else {
            return;
        };
        let colors = [tab.text_color.clone(), tab.background.clone()];
        for color in colors {
            let input = cx.new(|cx| TextInput::new(color.unwrap_or_default(), cx));
            cx.subscribe(&input, |this, _, event, cx| match event {
                TextInputEvent::Submit => this.apply_note_colors(cx),
            })
            .detach();
            self.note_color_inputs.push(input);
        }
    }

    /// 제목 입력칸과 본문 편집기를 다시 만든다. 커서와 되돌리기 기록도 비운다.
    fn refresh_note_text_inputs(&mut self, cx: &mut Context<Self>) {
        self.note_inputs.clear();
        let notes = &self.qol.read(cx).notes;
        let Some(tab) = notes.tabs.get(notes.active_tab) else {
            return;
        };
        let (title, body) = (tab.title.clone(), tab.body());
        let title =
            cx.new(|cx| TextInput::new(title, cx).with_max_chars(notepad::MAX_NOTE_LINE_CHARS));
        let body = cx.new(|cx| {
            TextInput::multiline(body, MAX_NOTE_LINES, cx)
                .with_max_chars(notepad::MAX_NOTE_LINE_CHARS)
        });
        for (index, input) in [title, body].into_iter().enumerate() {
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
                let text = field.colored_text().clone();
                let notes = &this.qol.read(cx).notes;
                let saved = notes.tabs.get(notes.active_tab).map(|tab| {
                    if index == 0 {
                        tab.title.as_str().into()
                    } else {
                        tab.body()
                    }
                });
                if this.note_drafts.get(&index).or(saved.as_ref()) == Some(&text) {
                    return;
                }
                if saved.as_ref() == Some(&text) {
                    this.note_drafts.remove(&index);
                } else {
                    this.note_drafts.insert(index, text);
                }
                this.save_note_drafts(cx);
            })
            .detach();
            self.note_inputs.push(input);
        }
    }

    fn add_alarm_preset(&mut self, cx: &mut Context<Self>) {
        if !self.edits.pending.pending().qol.alarm_enabled || self.any_composing(cx) {
            return;
        }
        let Some(mins) = notepad::parse_preset_mins(self.preset_input.read(cx).text()) else {
            self.qol_error =
                Some("프리셋은 5(분), 5분, 1시간 30분처럼 분 단위로 12시간까지 입력하세요.".into());
            cx.notify();
            return;
        };
        if self.edit_qol(cx, |notes| {
            notes.add_preset(mins);
        }) {
            self.preset_input
                .update(cx, |input, cx| input.set_text("", cx));
        }
    }

    /// 비운 칸은 기본색이다. 원본의 색 고르기 창 대신 `RRGGBB`를 입력한다.
    fn apply_note_colors(&mut self, cx: &mut Context<Self>) {
        if !self.edits.pending.pending().qol.notepad_enabled || self.any_composing(cx) {
            return;
        }
        let mut colors = [None, None];
        for (color, input) in colors.iter_mut().zip(&self.note_color_inputs) {
            let text = input.read(cx).text().trim();
            if text.is_empty() {
                continue;
            }
            let Some(rgb) = notepad::parse_hex(text) else {
                self.qol_error = Some(
                    "색은 RRGGBB처럼 16진수 여섯 자리로 입력하세요. 비우면 기본색입니다.".into(),
                );
                cx.notify();
                return;
            };
            *color = Some(rgb);
        }
        let [text, background] = colors;
        if self.edit_qol(cx, |notes| notes.set_tab_colors(text, background)) {
            self.refresh_note_color_inputs(cx);
        }
    }

    /// 글자색(0)이나 배경색(1) 하나만 바로 저장한다. 다른 칸에 입력하던 색은 남긴다.
    fn set_note_color(&mut self, index: usize, rgb: u32, cx: &mut Context<Self>) {
        let saved = self.edit_qol(cx, |notes| {
            let Some(tab) = notes.tabs.get(notes.active_tab) else {
                return;
            };
            let mut colors = [&tab.text_color, &tab.background]
                .map(|color| color.as_deref().and_then(notepad::parse_hex));
            colors[index] = Some(rgb);
            let [text, background] = colors;
            notes.set_tab_colors(text, background);
        });
        if saved && let Some(input) = self.note_color_inputs.get(index) {
            input.update(cx, |input, cx| input.set_text(notepad::hex_label(rgb), cx));
        }
    }

    /// 본문에서 고른 글자의 색을 바꾸고, 이어서 쓸 수 있게 본문에 포커스를 둔다.
    fn recolor_note(&mut self, rgb: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(body) = self.note_inputs.get(1).cloned() else {
            return;
        };
        body.update(cx, |body, cx| {
            body.recolor(rgb, cx);
            window.focus(&body.focus_handle(cx), cx);
        });
    }

    /// 누르면 바로 적용되는 색 한 칸.
    fn color_swatch(
        id: String,
        rgb: u32,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let theme = cx.global::<Theme>();
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id)
            .size(theme.px(18., scale))
            .flex_shrink_0()
            .rounded(theme.px(3., scale))
            .border_1()
            .border_color(theme::BORDER)
            .bg(gpui::rgb(rgb))
            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
            .when_else(
                enabled,
                |swatch| {
                    swatch
                        .cursor_pointer()
                        .hover(|style| style.border_color(theme::BONE))
                        .on_click(cx.listener(move |this, click, window, cx| {
                            if widgets::is_left_click(click) && !this.any_composing(cx) {
                                action(this, window, cx);
                            }
                        }))
                },
                |swatch| swatch.opacity(0.5),
            )
    }

    fn recolor_clear_button(&self, enabled: bool, scale: f32, cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.global::<Theme>();
        widgets::settings_control(
            "색 지우기",
            widgets::ButtonKind::Normal.enabled(enabled),
            theme,
            scale,
        )
        .id("qol-recolor-clear")
        .debug_selector(|| "qol-recolor-clear".to_owned())
        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
        .when(enabled, |button| {
            button.on_click(cx.listener(|this, click, window, cx| {
                if widgets::is_left_click(click) && !this.any_composing(cx) {
                    this.recolor_note(None, window, cx);
                }
            }))
        })
    }

    /// 원본 빠른 메모처럼 입력한 한 줄을 게임 위에 띄우고 입력칸을 비운다. 빈 글은 내린다.
    fn show_quick_note(&mut self, cx: &mut Context<Self>) {
        if self.any_composing(cx) {
            return;
        }
        // 게임 위 표시는 실행 중 설정을 따른다. 꺼져 있으면 입력한 글을 남기고 이유를 알린다.
        if !self.settings.read(cx).running().qol.notepad_enabled {
            if let Some(reason) = self.quick_note_block(cx) {
                self.qol_error = Some(reason.into());
                cx.notify();
            }
            return;
        }
        if self
            .qol_error
            .as_deref()
            .is_some_and(|error| QUICK_NOTE_REASONS.contains(&error))
        {
            self.qol_error = None;
        }
        let text = self.quick_note_input.read(cx).text().to_owned();
        self.set_quick_note(&text, cx);
        self.quick_note_input
            .update(cx, |input, cx| input.set_text("", cx));
    }

    /// 빠른 메모가 게임 위에 보이지 않는 이유. 안내는 표시할 때마다 지금 설정으로 다시 고른다.
    fn quick_note_block(&self, cx: &App) -> Option<&'static str> {
        if self.settings.read(cx).running().qol.notepad_enabled {
            None
        } else if self.edits.pending.base().qol.notepad_enabled {
            Some(QUICK_NOTE_NEEDS_RESTART)
        } else if self.edits.pending.pending().qol.notepad_enabled {
            Some(QUICK_NOTE_NEEDS_APPLY)
        } else {
            None
        }
    }

    fn set_quick_note(&mut self, text: &str, cx: &mut Context<Self>) {
        self.qol.update(cx, |model, cx| {
            if model.set_quick_note(text) {
                cx.notify();
            }
        });
        cx.notify();
    }

    fn add_named_timer(&mut self, cx: &mut Context<Self>) {
        if !self.edits.pending.pending().qol.alarm_enabled || self.any_composing(cx) {
            return;
        }
        let typed = notepad::single_line(self.timer_name_input.read(cx).text());
        let name = notepad::timer_name(&typed);
        if name.is_empty() {
            self.qol_error = Some("타이머 이름을 입력하세요.".into());
            cx.notify();
            return;
        }
        // 잘라 저장하면 앞부분이 같은 다른 이름을 덮으므로 긴 이름은 받지 않는다.
        if typed.trim().chars().count() > notepad::MAX_TIMER_NAME_CHARS {
            self.qol_error = Some(format!(
                "타이머 이름은 {}자까지 쓸 수 있습니다.",
                notepad::MAX_TIMER_NAME_CHARS
            ));
            cx.notify();
            return;
        }
        let Some(secs) = notepad::parse_alarm_time(self.timer_time_input.read(cx).text()) else {
            self.qol_error = Some(
                "시간은 5(분), 1시간 30분, 45초, 5:00, 1:30:00처럼 12시간까지 입력하세요.".into(),
            );
            cx.notify();
            return;
        };
        let notes = &self.qol.read(cx).notes;
        if notes.timers.len() >= notepad::MAX_SAVED_TIMERS
            && !notes.timers.iter().any(|timer| timer.name == name)
        {
            self.qol_error = Some(format!(
                "타이머는 {}개까지 저장합니다. 하나를 지운 뒤 추가하세요.",
                notepad::MAX_SAVED_TIMERS
            ));
            cx.notify();
            return;
        }
        if self.edit_qol(cx, |notes| {
            notes.save_timer(&name, secs);
        }) {
            for input in [&self.timer_name_input, &self.timer_time_input] {
                input.update(cx, |input, cx| input.set_text("", cx));
            }
        }
    }

    fn save_note_drafts(&mut self, cx: &mut Context<Self>) {
        self.edit_qol(cx, |_| {});
    }

    fn edit_qol(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut NotepadStore)) -> bool {
        let mut notes = self.qol.read(cx).notes.clone();
        for (&index, text) in &self.note_drafts {
            if index == 0 {
                notes.rename_tab(text.text());
            } else {
                notes.set_body(text.clone());
            }
        }
        change(&mut notes);
        if self.save_qol(notes, cx) {
            self.note_drafts.clear();
            self.qol_error = None;
            true
        } else {
            false
        }
    }

    fn save_qol(&mut self, notes: NotepadStore, cx: &mut Context<Self>) -> bool {
        let previous_error = self.qol_error.take();
        let result = self.qol.update(cx, |model, cx| {
            let result = model.save(notes);
            if matches!(result, Ok(true)) {
                cx.notify();
            }
            result
        });
        self.qol_error = result.as_ref().err().map(ToString::to_string);
        if result.is_ok() && !self.note_drafts.is_empty() {
            // A tab menu operation can save independently of a pending text edit.
            self.qol_error = previous_error;
        }
        cx.notify();
        result.is_ok()
    }

    pub(super) fn pin_note_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut notes = self.qol.read(cx).notes.clone();
        notes.toggle_pin(index);
        self.save_qol(notes, cx);
    }

    pub(super) fn delete_note_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut notes = self.qol.read(cx).notes.clone();
        let deleting_active = notes.active_tab == index;
        notes.delete_tab(index);
        let deleted = self.save_qol(notes, cx);
        if deleted {
            self.qol.update(cx, |model, _| model.forget_tab_page(index));
        }
        if deleted && deleting_active {
            self.note_drafts.clear();
            self.qol_error = None;
            self.refresh_note_inputs(cx);
        }
    }

    fn qol_input(
        &self,
        id: String,
        input: &Entity<TextInput>,
        enabled: bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let field = if enabled {
            widgets::input_with_placeholder(input.clone(), None, theme, scale)
                .capture_any_mouse_down(Self::input_press(input, InputPress::Left, cx))
        } else {
            widgets::read_only_field(input.read(cx).text().to_owned(), theme, scale)
        };
        field.debug_selector(move || id.clone())
    }

    pub(super) fn qol_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings = self.edits.pending.pending();
        let notepad = settings.qol.notepad_enabled;
        let alarm = settings.qol.alarm_enabled;
        let quick_note_block = self.quick_note_block(cx);
        let model = self.qol.read(cx);
        let notes = &model.notes;
        let row = || div().flex().items_center().gap(theme.px(6., scale));
        let tabs = row()
            .flex_wrap()
            .children(notes.tabs.iter().enumerate().map(|(index, tab)| {
                let title = note_tab_title(&tab.title);
                let id = SharedString::from(format!("qol-tab-{index}"));
                div()
                    .debug_selector(|| format!("qol-tab-title:{}", tab.title))
                    .when(tab.pinned, |wrapper| {
                        wrapper
                            .child(div().debug_selector(move || format!("qol-tab-{index}-pinned")))
                    })
                    .child(Self::bind_button(
                        widgets::ledger_tab(
                            if tab.pinned {
                                format!("{} {title}", theme::glyph::PINNED)
                            } else {
                                title.to_owned()
                            },
                            index == notes.active_tab,
                            notepad,
                            theme,
                            scale,
                        )
                        .when(!notepad, |tab| tab.opacity(0.5))
                        .id(id.clone())
                        .debug_selector(move || id.to_string())
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                this.open_menu(
                                    MenuTarget::NoteTab(index),
                                    event.position,
                                    window,
                                    cx,
                                );
                            }),
                        ),
                        notepad,
                        ButtonPress::Left,
                        cx,
                        move |this, cx| {
                            if this.qol.read(cx).notes.active_tab != index
                                && this.edit_qol(cx, |notes| notes.select_tab(index))
                            {
                                this.refresh_note_inputs(cx);
                            }
                        },
                    ))
            }))
            .child(self.settings_button(
                "qol-add-tab",
                format!("{} 탭 추가", theme::glyph::PLUS),
                notepad && notes.tabs.len() < MAX_NOTE_TABS,
                scale,
                cx,
                |this, cx| {
                    if this.edit_qol(cx, NotepadStore::add_tab) {
                        this.refresh_note_inputs(cx);
                    }
                },
            ))
            .when(!self.note_drafts.is_empty(), |tabs| {
                tabs.child(self.settings_button(
                    "qol-retry-note",
                    "메모 다시 저장",
                    true,
                    scale,
                    cx,
                    Self::save_note_drafts,
                ))
            });
        let mut editor = div().flex().flex_col().gap(theme.px(6., scale)).child(tabs);
        if let Some(tab) = notes.tabs.get(notes.active_tab) {
            editor = editor
                .child(row().when_some(self.note_inputs.first(), |row, input| {
                    row.child(self.qol_input("qol-title".into(), input, notepad, scale, cx))
                }))
                .child(
                    row()
                        .flex_wrap()
                        .children(
                            self.note_color_inputs
                                .iter()
                                .zip(["글자색", "배경색"])
                                .zip([&tab.text_color, &tab.background])
                                .enumerate()
                                .map(|(index, ((input, label), saved))| {
                                    row()
                                        .child(label)
                                        .children(
                                            [theme::NOTE_TEXT_COLORS, theme::NOTE_BACKGROUNDS]
                                                [index]
                                                .into_iter()
                                                .map(|rgb| {
                                                    Self::color_swatch(
                                                        format!(
                                                            "qol-note-color-{index}-{}",
                                                            notepad::hex_label(rgb)
                                                        ),
                                                        rgb,
                                                        notepad,
                                                        scale,
                                                        cx,
                                                        move |this, _, cx| {
                                                            this.set_note_color(index, rgb, cx)
                                                        },
                                                    )
                                                }),
                                        )
                                        .child(div().w(theme.px(90., scale)).child(self.qol_input(
                                            format!("qol-note-color-{index}"),
                                            input,
                                            notepad,
                                            scale,
                                            cx,
                                        )))
                                        .child(
                                            div()
                                                .size(theme.px(18., scale))
                                                .flex_shrink_0()
                                                .rounded(theme.px(3., scale))
                                                .border_1()
                                                .border_color(theme::BORDER)
                                                .when_some(saved.clone(), |swatch, hex| {
                                                    swatch.debug_selector(move || {
                                                        format!(
                                                            "qol-note-color-saved-{index}:{hex}"
                                                        )
                                                    })
                                                })
                                                .bg(saved
                                                    .as_deref()
                                                    .and_then(notepad::parse_hex)
                                                    .map_or_else(
                                                        || {
                                                            if index == 0 {
                                                                theme::TEXT
                                                            } else {
                                                                theme.background()
                                                            }
                                                        },
                                                        rgb,
                                                    )),
                                        )
                                }),
                        )
                        .child(self.settings_button(
                            "qol-apply-note-colors",
                            "색 적용",
                            notepad,
                            scale,
                            cx,
                            Self::apply_note_colors,
                        ))
                        .child(self.settings_button(
                            "qol-reset-note-colors",
                            "기본색",
                            notepad && (tab.text_color.is_some() || tab.background.is_some()),
                            scale,
                            cx,
                            |this, cx| {
                                if this.edit_qol(cx, |notes| notes.set_tab_colors(None, None)) {
                                    this.refresh_note_color_inputs(cx);
                                }
                            },
                        )),
                )
                .child(
                    row()
                        .flex_wrap()
                        .child("고른 글자")
                        .children(theme::NOTE_TEXT_COLORS.into_iter().map(|rgb| {
                            Self::color_swatch(
                                format!("qol-recolor-{}", notepad::hex_label(rgb)),
                                rgb,
                                notepad,
                                scale,
                                cx,
                                move |this, window, cx| this.recolor_note(Some(rgb), window, cx),
                            )
                        }))
                        .child(self.recolor_clear_button(notepad, scale, cx)),
                )
                .when_some(self.note_inputs.get(1), |editor, input| {
                    let field = if notepad {
                        self.qol_input("qol-body".into(), input, true, scale, cx)
                    } else {
                        widgets::read_only_lines(tab.lines.iter().map(|line| line.text().to_owned()), theme, scale)
                            .debug_selector(|| "qol-body".to_owned())
                    };
                    editor
                        .child(
                            row()
                                .debug_selector(|| {
                                    let body = tab.body();
                                    let colors = body.colors().iter().map(|(range, rgb)| {
                                        let color = notepad::hex_label(*rgb);
                                        format!("|{color}:{}", &body.text()[range.clone()])
                                    });
                                    let colors = colors.collect::<String>();
                                    format!("qol-body-value:{}{colors}", body.text())
                                })
                                .child(field),
                        )
                        .when_some(input.read(cx).overflow(), |editor, overflow| {
                            editor.child(
                                widgets::settings_notice(false, theme, scale)
                                    .debug_selector(|| "qol-body-overflow".to_owned())
                                    .child(overflow_message(overflow)),
                            )
                        })
                })
                .child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .debug_selector(|| "qol-page-hint".to_owned())
                        .child(
                            "글자를 고르고 색을 누르면 그 색으로 바뀝니다. 고르지 않고 누르면 커서 자리부터 그 색으로 씁니다. `#`만 쓴 줄은 페이지를 나눕니다. 게임 위 메모에 마우스를 올리고 휠로 넘깁니다.",
                        ),
                );
        }
        let presets = row()
            .flex_wrap()
            .children(notes.alarm_presets_mins.iter().map(|&mins| {
                self.settings_button(
                    format!("qol-delete-preset-{mins}"),
                    format!(
                        "{} {}",
                        notepad::duration_label(u64::from(mins) * 60),
                        theme::glyph::CLOSE
                    ),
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
            .child(self.module_switch(SettingKey::NotepadEnabled, scale, cx))
            .child(self.key_row(SettingKey::ToggleNotepad, scale, cx))
            .child(editor)
            .child(
                row()
                    .child(feature::QUICK_NOTE)
                    .child(self.qol_input(
                        "qol-quick-note-input".into(),
                        &self.quick_note_input,
                        notepad,
                        scale,
                        cx,
                    ))
                    .child(self.settings_button(
                        "qol-show-quick-note",
                        "띄우기",
                        notepad,
                        scale,
                        cx,
                        Self::show_quick_note,
                    ))
                    .child(self.settings_button(
                        "qol-clear-quick-note",
                        "내리기",
                        model.quick_note.is_some(),
                        scale,
                        cx,
                        |this, cx| this.set_quick_note("", cx),
                    )),
            )
            .when(notepad, |section| {
                section.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .debug_selector(|| match &model.quick_note {
                            Some(note) => format!("qol-quick-note-shown:{note}"),
                            None => "qol-quick-note-hint".into(),
                        })
                        .child(match &model.quick_note {
                            Some(note) => format!("게임 위 가운데에 띄운 메모: {note}"),
                            None => "한 줄을 적고 Enter를 누르면 게임 화면 위쪽 가운데에 띄웁니다. 앱을 다시 켜면 사라집니다.".to_owned(),
                        }),
                )
            })
            .child(self.module_switch(SettingKey::AlarmEnabled, scale, cx))
            .child(self.key_row(SettingKey::ToggleAlarm, scale, cx))
            .child(presets)
            .child(
                row()
                    .child("프리셋 (5분, 1시간 30분)")
                    .child(self.qol_input(
                        "qol-preset-input".into(),
                        &self.preset_input,
                        alarm,
                        scale,
                        cx,
                    ))
                    .children(read_time(
                        "preset",
                        notepad::parse_preset_mins(self.preset_input.read(cx).text())
                            .map(|mins| u64::from(mins) * 60),
                    ))
                    .child(self.settings_button(
                        "qol-add-preset",
                        action::ADD,
                        alarm,
                        scale,
                        cx,
                        Self::add_alarm_preset,
                    ))
                    .child(self.settings_button(
                        "qol-reset-presets",
                        action::RESTORE_DEFAULTS,
                        alarm,
                        scale,
                        cx,
                        |this, cx| {
                            this.edit_qol(cx, |notes| {
                                notes.alarm_presets_mins = DEFAULT_PRESETS.into()
                            });
                        },
                    )),
            )
            .child(row().flex_wrap().children(notes.timers.iter().map(|timer| {
                let name = timer.name.clone();
                self.settings_button(
                    format!("qol-delete-timer-{name}"),
                    format!(
                        "{name} {} {}",
                        notepad::duration_label(timer.total_secs),
                        theme::glyph::CLOSE
                    ),
                    alarm,
                    scale,
                    cx,
                    move |this, cx| {
                        if this.edit_qol(cx, |notes| notes.delete_timer(&name)) {
                            this.qol.update(cx, |model, _| model.clock.cancel_timer(&name));
                        }
                    },
                )
            })))
            .child(
                row()
                    .child(format!(
                        "이름 붙인 타이머 ({}자까지)",
                        notepad::MAX_TIMER_NAME_CHARS
                    ))
                    .child(self.qol_input(
                        "qol-timer-name-input".into(),
                        &self.timer_name_input,
                        alarm,
                        scale,
                        cx,
                    ))
                    .child("시간 (5분, 1:30)")
                    .child(self.qol_input(
                        "qol-timer-time-input".into(),
                        &self.timer_time_input,
                        alarm,
                        scale,
                        cx,
                    ))
                    .children(read_time(
                        "timer-time",
                        notepad::parse_alarm_time(self.timer_time_input.read(cx).text()),
                    ))
                    .child(self.settings_button(
                        "qol-add-timer",
                        action::ADD,
                        alarm,
                        scale,
                        cx,
                        Self::add_named_timer,
                    )),
            )
            .when_some(
                match self.qol_error.as_deref() {
                    Some(error) if QUICK_NOTE_REASONS.contains(&error) => quick_note_block,
                    other => other,
                }
                .or(model.load_warning.as_deref())
                .map(str::to_owned),
                |section, error| {
                    section.child(
                        widgets::settings_notice(false, theme, scale)
                            .debug_selector(|| "qol-error".into())
                            .child(error),
                    )
                },
            )
    }
}

/// 입력칸 옆에 보이는, 앱이 읽은 시간.
fn read_time(id: &'static str, secs: Option<u64>) -> Option<Div> {
    let label = format!("= {}", notepad::duration_label(secs?));
    Some(
        div()
            .flex_shrink_0()
            .text_color(theme::MUTED_TEXT)
            .debug_selector(|| format!("qol-{id}-read:{label}"))
            .child(label.clone()),
    )
}

fn overflow_message(overflow: Overflow) -> String {
    let lines = (overflow.lines > 0).then(|| {
        format!(
            "메모 하나에 {MAX_NOTE_LINES}줄까지 쓸 수 있어 {}줄은 넣지 못했습니다.",
            overflow.lines
        )
    });
    let chars = overflow.chars.then(|| {
        format!(
            "한 줄에 {}자까지 쓸 수 있어 넘친 부분은 반영하지 못했습니다.",
            notepad::MAX_NOTE_LINE_CHARS
        )
    });
    lines.into_iter().chain(chars).collect::<Vec<_>>().join(" ")
}

pub(super) fn note_tab_title(title: &str) -> &str {
    if title.trim().is_empty() {
        menu::UNTITLED_NOTE
    } else {
        title
    }
}
