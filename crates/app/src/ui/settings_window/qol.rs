use crate::ui::settings_window::ButtonPress;
use exile_core::{
    notepad::{self, MAX_NOTE_LINES, MAX_NOTE_TABS, NotepadStore},
    settings::{Feature, SettingKey},
};
use gpui::{prelude::*, *};

use super::{SettingsWindow, TextInput, context_menu::MenuTarget};
use crate::copy::{action, feature, menu};
use crate::ui::{
    text_input::{Overflow, TextInputEvent},
    theme::{self, Theme},
    widgets::{self, Disable},
};

impl SettingsWindow {
    pub(super) fn rebuild_note_inputs(&mut self, cx: &mut Context<Self>) {
        self.note_text_color_input = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe(
            &self.note_text_color_input,
            |this, _, event, cx| match event {
                TextInputEvent::Submit => this.apply_note_text_color(cx),
            },
        )
        .detach();
        self.note_bg_color_input = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe(
            &self.note_bg_color_input,
            |this, _, event, cx| match event {
                TextInputEvent::Submit => this.apply_note_background(cx),
            },
        )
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
                TextInputEvent::Submit => this.add_timer(cx),
            })
            .detach();
        }
        // 읽은 시간 미리보기가 입력 글자를 따른다.
        cx.observe(&self.timer_time_input, |_, _, cx| cx.notify())
            .detach();
        self.refresh_note_inputs(cx);
    }

    fn refresh_note_inputs(&mut self, cx: &mut Context<Self>) {
        self.refresh_note_color_inputs(cx);
        self.refresh_note_text_inputs(cx);
    }

    /// 배경색 입력칸을 저장된 색으로 맞춘다. 탭 전환이나 배경색 적용·초기화 때만 부른다.
    fn refresh_note_color_inputs(&mut self, cx: &mut Context<Self>) {
        let background = self
            .qol
            .read(cx)
            .notes
            .tabs
            .get(self.qol.read(cx).notes.active_tab)
            .and_then(|tab| tab.background.clone())
            .unwrap_or_default();
        self.note_bg_color_input
            .update(cx, |input, cx| input.set_text(background, cx));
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
                if this.note_inputs.get(index) != Some(&input) || !this.feature_on(Feature::Notepad)
                {
                    return;
                }
                let field = input.read(cx);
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

    /// 글자색 16진수 입력칸에서 Enter를 누르면 고른 글자(또는 이어서 쓸 글자)에 적용한다.
    fn apply_note_text_color(&mut self, cx: &mut Context<Self>) {
        if !self.feature_on(Feature::Notepad) {
            return;
        }
        let text = self.note_text_color_input.read(cx).text().trim().to_owned();
        if text.is_empty() {
            self.qol_error = None;
            self.recolor_note(None, None, cx);
            return;
        }
        let Some(rgb) = notepad::parse_hex(&text) else {
            self.qol_error =
                Some("색은 RRGGBB처럼 16진수 여섯 자리로 입력하세요. 비우면 기본색입니다.".into());
            cx.notify();
            return;
        };
        self.qol_error = None;
        self.note_text_color_input
            .update(cx, |input, cx| input.set_text(notepad::hex_label(rgb), cx));
        self.recolor_note(Some(rgb), None, cx);
    }

    /// 배경색 16진수 입력칸에서 Enter를 누르면 탭 배경색을 저장한다. 비우면 기본색이다.
    fn apply_note_background(&mut self, cx: &mut Context<Self>) {
        if !self.feature_on(Feature::Notepad) {
            return;
        }
        let text = self.note_bg_color_input.read(cx).text().trim().to_owned();
        if text.is_empty() {
            self.set_note_background(None, cx);
            return;
        }
        let Some(rgb) = notepad::parse_hex(&text) else {
            self.qol_error =
                Some("색은 RRGGBB처럼 16진수 여섯 자리로 입력하세요. 비우면 기본색입니다.".into());
            cx.notify();
            return;
        };
        self.set_note_background(Some(rgb), cx);
    }

    fn set_note_background(&mut self, background: Option<u32>, cx: &mut Context<Self>) {
        if self.edit_qol(cx, |notes| notes.set_tab_background(background)) {
            self.refresh_note_color_inputs(cx);
        }
    }

    /// 본문에서 고른 글자(또는 이어서 쓸 글자)의 색을 바꾼다.
    fn recolor_note(
        &mut self,
        rgb: Option<u32>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(body) = self.note_inputs.get(1).cloned() else {
            return;
        };
        body.update(cx, |body, cx| {
            body.recolor(rgb, cx);
            if let Some(window) = window {
                window.focus(&body.focus_handle(cx), cx);
            }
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
            .rounded(theme.px(theme::RADIUS, scale))
            .border(theme::border_width(scale))
            .border_color(theme::BORDER)
            .bg(gpui::rgb(rgb))
            .when(enabled, |swatch| {
                swatch
                    .cursor_pointer()
                    .hover(|style| style.border_color(theme::BONE))
                    .on_click(cx.listener(move |this, click, window, cx| {
                        if widgets::is_left_click(click) {
                            action(this, window, cx);
                        }
                    }))
            })
    }

    /// 원본 빠른 메모처럼 입력한 한 줄을 게임 위에 띄우고 입력칸을 비운다. 빈 글은 내린다.
    fn show_quick_note(&mut self, cx: &mut Context<Self>) {
        if !self.feature_on(Feature::Notepad) {
            return;
        }
        let text = self.quick_note_input.read(cx).text().to_owned();
        self.set_quick_note(&text, cx);
        self.quick_note_input
            .update(cx, |input, cx| input.set_text("", cx));
    }

    fn set_quick_note(&mut self, text: &str, cx: &mut Context<Self>) {
        self.qol.update(cx, |model, cx| {
            if model.set_quick_note(text) {
                cx.notify();
            }
        });
        cx.notify();
    }

    fn add_timer(&mut self, cx: &mut Context<Self>) {
        if !self.feature_on(Feature::Alarm) {
            return;
        }
        let typed = notepad::single_line(self.timer_name_input.read(cx).text());
        // 잘라 저장하면 앞부분이 같은 다른 이름을 덮으므로 긴 이름은 받지 않는다.
        if typed.trim().chars().count() > notepad::MAX_TIMER_NAME_CHARS {
            self.qol_error = Some(format!(
                "타이머 이름은 {}자까지 쓸 수 있습니다.",
                notepad::MAX_TIMER_NAME_CHARS
            ));
            cx.notify();
            return;
        }
        let name = notepad::timer_name(&typed);
        let Some(secs) = notepad::parse_alarm_time(self.timer_time_input.read(cx).text()) else {
            self.qol_error = Some(
                "시간은 5(분), 1시간 30분, 45초, 5:00, 1:30:00처럼 12시간까지 입력하세요.".into(),
            );
            cx.notify();
            return;
        };
        let notes = &self.qol.read(cx).notes;
        if name.is_empty()
            && notes
                .timers
                .iter()
                .any(|timer| timer.name.is_empty() && timer.total_secs == secs)
        {
            self.qol_error = Some("같은 시간의 타이머가 이미 있습니다.".into());
            cx.notify();
            return;
        }
        let updates_existing = !name.is_empty() && notes.timers.iter().any(|t| t.name == name);
        if notes.timers.len() >= notepad::MAX_SAVED_TIMERS && !updates_existing {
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
        } else {
            widgets::read_only_field(input.read(cx).text().to_owned(), theme, scale)
        };
        field.debug_selector(move || id.clone())
    }

    pub(super) fn qol_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let notepad = self.feature_on(Feature::Notepad);
        let alarm = self.feature_on(Feature::Alarm);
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
                    .disabled(!notepad)
            }))
            .child(
                div()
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
                    .disabled(!notepad),
            )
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
        let mut editor = div().flex().flex_col().gap(theme.px(6., scale));
        if let Some(tab) = notes.tabs.get(notes.active_tab) {
            let text_color_default = widgets::settings_control(
                "기본",
                widgets::ButtonKind::Normal.enabled(notepad),
                theme,
                scale,
            )
            .id("qol-text-color-default")
            .debug_selector(|| "qol-text-color-default".to_owned())
            .when(notepad, |button| {
                button.on_click(cx.listener(|this, click, window, cx| {
                    if widgets::is_left_click(click) {
                        this.recolor_note(None, Some(window), cx);
                    }
                }))
            });
            editor = editor
                .child(row().when_some(self.note_inputs.first(), |row, input| {
                    row.child(self.qol_input("qol-title".into(), input, notepad, scale, cx))
                }))
                .child(
                    row()
                        .flex_wrap()
                        .child("글자색")
                        .child(text_color_default)
                        .children(theme::NOTE_TEXT_COLORS.into_iter().map(|rgb| {
                            Self::color_swatch(
                                format!("qol-text-color-{}", notepad::hex_label(rgb)),
                                rgb,
                                notepad,
                                scale,
                                cx,
                                move |this, window, cx| {
                                    this.recolor_note(Some(rgb), Some(window), cx)
                                },
                            )
                        }))
                        .child(div().w(theme.px(90., scale)).child(self.qol_input(
                            "qol-text-color-hex".into(),
                            &self.note_text_color_input,
                            notepad,
                            scale,
                            cx,
                        ))),
                )
                .child(
                    row()
                        .flex_wrap()
                        .child("배경색")
                        .child(self.settings_button(
                            "qol-bg-color-default",
                            "기본",
                            notepad && tab.background.is_some(),
                            scale,
                            cx,
                            |this, cx| this.set_note_background(None, cx),
                        ))
                        .children(theme::NOTE_BACKGROUNDS.into_iter().map(|rgb| {
                            Self::color_swatch(
                                format!("qol-bg-color-{}", notepad::hex_label(rgb)),
                                rgb,
                                notepad,
                                scale,
                                cx,
                                move |this, _, cx| this.set_note_background(Some(rgb), cx),
                            )
                        }))
                        .child(div().w(theme.px(90., scale)).child(self.qol_input(
                            "qol-bg-color-hex".into(),
                            &self.note_bg_color_input,
                            notepad,
                            scale,
                            cx,
                        )))
                        .child(
                            div()
                                .size(theme.px(18., scale))
                                .flex_shrink_0()
                                .rounded(theme.px(theme::RADIUS, scale))
                                .border(theme::border_width(scale))
                                .border_color(theme::BORDER)
                                .when_some(tab.background.clone(), |swatch, hex| {
                                    swatch.debug_selector(move || {
                                        format!("qol-bg-color-saved:{hex}")
                                    })
                                })
                                .bg(tab
                                    .background
                                    .as_deref()
                                    .and_then(notepad::parse_hex)
                                    .map_or_else(|| theme.background(), rgb)),
                        ),
                )
                .when_some(self.note_inputs.get(1), |editor, input| {
                    let field = if notepad {
                        self.qol_input("qol-body".into(), input, true, scale, cx)
                    } else {
                        widgets::read_only_lines(
                            tab.lines.iter().map(|line| line.text().to_owned()),
                            theme,
                            scale,
                        )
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
                                widgets::settings_notice(
                                    crate::session::NoticeLevel::Error,
                                    overflow_message(overflow),
                                    theme,
                                    scale,
                                )
                                .debug_selector(|| "qol-body-overflow".to_owned()),
                            )
                        })
                })
                .child(
                    widgets::sentence(
                        "글자를 고르고 색을 누르면 그 색으로 바뀝니다. 고르지 않고 누르면 커서 자리부터 그 색으로 씁니다. `#`만 쓴 줄은 페이지를 나눕니다. 게임 위 메모에 마우스를 올리고 휠로 넘깁니다.",
                    )
                    .text_color(theme::MUTED_TEXT)
                    .debug_selector(|| "qol-page-hint".to_owned()),
                );
        }
        let group = || {
            div()
                .flex()
                .flex_col()
                .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
        };
        let quick_note = group()
            .child(self.key_row(SettingKey::QuickNote, scale, cx))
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
                        notepad && model.quick_note.is_some(),
                        scale,
                        cx,
                        |this, cx| this.set_quick_note("", cx),
                    )),
            )
            .child(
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
            );
        let alarms = group()
            .child(self.key_row(SettingKey::ToggleAlarm, scale, cx))
            .child(
                row()
                    .flex_wrap()
                    .children(notes.timers.iter().enumerate().map(|(index, timer)| {
                        let duration = notepad::duration_label(timer.total_secs);
                        let (id, label) = if timer.name.is_empty() {
                            (
                                format!("qol-delete-timer-secs-{}", timer.total_secs),
                                format!("{duration} {}", theme::glyph::CLOSE),
                            )
                        } else {
                            (
                                format!("qol-delete-timer-{}", timer.name),
                                format!("{} {duration} {}", timer.name, theme::glyph::CLOSE),
                            )
                        };
                        self.settings_button(id, label, alarm, scale, cx, move |this, cx| {
                            let mut removed_name = None;
                            if this.edit_qol(cx, |notes| {
                                if let Some(removed) = notes.delete_timer(index)
                                    && !removed.name.is_empty()
                                {
                                    removed_name = Some(removed.name);
                                }
                            }) && let Some(name) = removed_name
                            {
                                this.qol
                                    .update(cx, |model, _| model.clock.cancel_timer(&name));
                            }
                        })
                    })),
            )
            .child(
                row()
                    .child(format!(
                        "이름 (선택, {}자까지)",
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
                        Self::add_timer,
                    ))
                    .child(self.settings_button(
                        "qol-reset-timers",
                        action::RESTORE_DEFAULTS,
                        alarm,
                        scale,
                        cx,
                        |this, cx| {
                            this.edit_qol(cx, NotepadStore::restore_default_timers);
                        },
                    )),
            );
        group()
            .child(self.module_switch(SettingKey::NotepadEnabled, scale, cx))
            .child(self.key_row(SettingKey::ToggleNotepad, scale, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.px(6., scale))
                    .child(tabs)
                    .child(editor.disabled(!notepad)),
            )
            .child(quick_note.disabled(!notepad))
            .child(self.module_switch(SettingKey::AlarmEnabled, scale, cx))
            .child(alarms.disabled(!alarm))
            .when_some(
                self.qol_error
                    .as_deref()
                    .or(model.load_warning.as_deref())
                    .map(str::to_owned),
                |section, error| {
                    section.child(
                        widgets::settings_notice(
                            crate::session::NoticeLevel::Error,
                            error,
                            theme,
                            scale,
                        )
                        .debug_selector(|| "qol-error".into()),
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
