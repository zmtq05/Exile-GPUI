use crate::ui::settings_window::ButtonPress;
use crate::ui::widgets::Pressable as _;
use exile_core::{
    notepad::{self, ActiveAlarm, MAX_NOTE_LINES, MAX_NOTE_TABS, NotepadStore, SavedTimer},
    settings::{Feature, SettingKey},
};
use gpui::{prelude::*, *};

use super::{
    SettingsSection, SettingsWindow, TextInput, TimerError, TimerField, context_menu::MenuTarget,
    editing::with_help, page_hold::PageHold, undo::Deleted,
};
use crate::copy::{action, feature, menu};
use crate::ui::{
    notepad::unix_now,
    text_input::{Overflow, TextInputEvent},
    theme::{self, Theme},
    widgets,
};

/// 메모에서 색을 바꿀 대상. 글자색은 고른 글자, 배경색은 메모 전체다.
#[derive(Clone, Copy)]
pub(super) enum NoteColor {
    Text,
    Background,
}

pub(super) struct NoteColorPopup {
    target: NoteColor,
    position: Point<Pixels>,
    invalid: bool,
}

impl SettingsWindow {
    pub(super) fn rebuild_note_inputs(&mut self, cx: &mut Context<Self>) {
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

    /// 제목 입력칸과 본문 편집기를 다시 만든다. 커서와 되돌리기 기록도 비운다.
    fn refresh_note_inputs(&mut self, cx: &mut Context<Self>) {
        self.note_inputs.clear();
        let notes = &self.qol.read(cx).notes;
        let Some(tab) = notes.tabs.get(notes.active_tab) else {
            return;
        };
        let (title, body) = (tab.title.clone(), tab.body());
        let background = tab.background.as_deref().and_then(notepad::parse_hex);
        let title =
            cx.new(|cx| TextInput::new(title, cx).with_max_chars(notepad::MAX_NOTE_LINE_CHARS));
        let body = cx.new(|cx| {
            TextInput::multiline(body, MAX_NOTE_LINES, cx)
                .with_max_chars(notepad::MAX_NOTE_LINE_CHARS)
        });
        body.update(cx, |body, cx| body.set_background(background, cx));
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

    fn set_note_color(
        &mut self,
        target: NoteColor,
        rgb: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(body) = self.note_inputs.get(1).cloned() else {
            return;
        };
        match target {
            NoteColor::Text => body.update(cx, |body, cx| {
                body.recolor(rgb, cx);
                window.focus(&body.focus_handle(cx), cx);
            }),
            NoteColor::Background => {
                if self.edit_qol(cx, |notes| notes.set_tab_background(rgb)) {
                    body.update(cx, |body, cx| body.set_background(rgb, cx));
                }
            }
        }
        cx.notify();
    }

    fn open_note_color_popup(
        &mut self,
        target: NoteColor,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.note_color_input
            .update(cx, |input, cx| input.set_text("", cx));
        self.note_color_popup = Some(NoteColorPopup {
            target,
            position,
            invalid: false,
        });
        window.focus(&self.note_color_input.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn submit_note_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = &mut self.note_color_popup else {
            return;
        };
        let Some(rgb) = notepad::parse_hex(self.note_color_input.read(cx).text().trim()) else {
            popup.invalid = true;
            cx.notify();
            return;
        };
        let target = popup.target;
        self.note_color_popup = None;
        window.focus(&self.focus_handle, cx);
        self.set_note_color(target, Some(rgb), window, cx);
    }

    pub(super) fn note_color_edited(&mut self, cx: &mut Context<Self>) {
        if let Some(popup) = &mut self.note_color_popup {
            popup.invalid = false;
            cx.notify();
        }
    }

    pub(super) fn render_note_color_popup(
        &self,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let popup = self.note_color_popup.as_ref()?;
        let theme = cx.global::<Theme>();
        let empty = self.note_color_input.read(cx).text().is_empty();
        let field = widgets::input_with_placeholder(
            self.note_color_input.clone(),
            empty.then_some("RRGGBB"),
            theme,
            scale,
        )
        .rounded(theme::radius(scale))
        .border(theme::border_width(scale))
        .border_color(if popup.invalid {
            theme::DANGER.into()
        } else {
            gpui::transparent_black()
        })
        .debug_selector({
            let state = if popup.invalid { "-invalid" } else { "" };
            move || format!("qol-color-hex{state}")
        });
        let panel = widgets::popup_panel(theme, scale)
            .w(theme.px(120., scale))
            .child(field);
        Some(widgets::popup(
            widgets::PopupAt::Pointer(popup.position),
            panel,
            theme,
            scale,
        ))
    }

    /// `기본`, 바로 고르는 색, `다른 색`을 한 줄에 두고 지금 색에 테두리를 두른다.
    /// `current`가 없으면 고른 글자의 색이 섞여 있다.
    fn note_color_row(
        &self,
        target: NoteColor,
        current: Option<Option<u32>>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let (label, help, slug, palette) = match target {
            NoteColor::Text => (
                "글자색",
                Some(
                    "글자를 고르고 색을 누르면 그 색으로 바뀝니다. 고르지 않고 누르면 커서 자리부터 그 색으로 씁니다.",
                ),
                "text",
                theme::NOTE_TEXT_COLORS,
            ),
            NoteColor::Background => ("배경색", None, "bg", theme::NOTE_BACKGROUNDS),
        };
        let mark = |cell: Stateful<Div>, name: &str, marked: bool| {
            let selector = format!("qol-{slug}-color-{name}-current");
            div()
                .p(theme::px(1., scale))
                .border(theme::px(2., scale))
                .rounded(theme::radius(scale))
                .border_color(if marked {
                    theme::ACCENT.into()
                } else {
                    gpui::transparent_black()
                })
                .when(marked, |mark| mark.debug_selector(move || selector))
                .child(cell)
        };
        let cell = || {
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(theme.px(20., scale))
                .rounded(theme::radius(scale))
                .bg(theme::SETTINGS_CONTROL)
                .text_size(theme.px(theme::TEXT_MD, scale))
        };
        let word = |label: &'static str| {
            cell()
                .px(theme.px(6., scale))
                .text_color(theme::MUTED_TEXT)
                .hover(|style| style.bg(theme::SETTINGS_CONTROL_HOVER))
                .child(label)
        };
        let default_id = format!("qol-{slug}-color-default");
        let other_id = format!("qol-{slug}-color-other");
        let default = word("기본")
            .debug_selector({
                let id = default_id.clone();
                move || id
            })
            .pressable(
                SharedString::from(default_id),
                true,
                cx.listener(move |this, _, window, cx| {
                    this.set_note_color(target, None, window, cx);
                }),
            );
        let other = word("다른 색")
            .debug_selector({
                let id = other_id.clone();
                move || id
            })
            .pressable(
                SharedString::from(other_id),
                true,
                cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.open_note_color_popup(target, event.position(), window, cx);
                }),
            );
        let custom = current
            .flatten()
            .is_some_and(|color| !palette.contains(&color));
        div()
            .flex()
            .items_center()
            .gap(theme.px(2., scale))
            .min_h(theme.px(30., scale))
            .child(
                div()
                    .w(theme.px(56., scale))
                    .flex_shrink_0()
                    .text_color(theme::MUTED_TEXT)
                    .child(self.setting_label(label, help, theme, scale)),
            )
            .child(mark(default, "default", current == Some(None)))
            .children(palette.map(|rgb| {
                let name = notepad::hex_label(rgb);
                let id = format!("qol-{slug}-color-{name}");
                let swatch = cell()
                    .w(theme.px(20., scale))
                    .map(|cell| match target {
                        NoteColor::Text => cell.text_color(gpui::rgb(rgb)).child("가"),
                        NoteColor::Background => cell.bg(gpui::rgb(rgb)),
                    })
                    .debug_selector({
                        let id = id.clone();
                        move || id
                    })
                    .pressable(
                        SharedString::from(id),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.set_note_color(target, Some(rgb), window, cx);
                        }),
                    );
                mark(swatch, &name, current == Some(Some(rgb)))
            }))
            .child(mark(other, "other", custom))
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

    fn refuse_timer(&mut self, field: Option<TimerField>, text: String, cx: &mut Context<Self>) {
        self.timer_error = Some(TimerError { field, text });
        cx.notify();
    }

    fn add_timer(&mut self, cx: &mut Context<Self>) {
        if !self.feature_on(Feature::Alarm) {
            return;
        }
        let typed = notepad::single_line(self.timer_name_input.read(cx).text());
        // 잘라 저장하면 앞부분이 같은 다른 이름을 덮으므로 긴 이름은 받지 않는다.
        if typed.trim().chars().count() > notepad::MAX_TIMER_NAME_CHARS {
            let text = format!(
                "타이머 이름은 {}자까지 쓸 수 있습니다.",
                notepad::MAX_TIMER_NAME_CHARS
            );
            return self.refuse_timer(Some(TimerField::Name), text, cx);
        }
        let name = notepad::timer_name(&typed);
        let Some(secs) = notepad::parse_alarm_time(self.timer_time_input.read(cx).text()) else {
            let text = "시간은 5(분), 1시간 30분, 45초, 5:00, 1:30:00처럼 12시간까지 입력하세요.";
            return self.refuse_timer(Some(TimerField::Time), text.into(), cx);
        };
        let notes = &self.qol.read(cx).notes;
        if name.is_empty()
            && notes
                .timers
                .iter()
                .any(|timer| timer.name.is_empty() && timer.total_secs == secs)
        {
            let text = "같은 시간의 타이머가 이미 있습니다.";
            return self.refuse_timer(Some(TimerField::Time), text.into(), cx);
        }
        let updates_existing = !name.is_empty() && notes.timers.iter().any(|t| t.name == name);
        if notes.timers.len() >= notepad::MAX_SAVED_TIMERS && !updates_existing {
            let text = format!(
                "타이머는 {}개까지 저장합니다. 하나를 지운 뒤 추가하세요.",
                notepad::MAX_SAVED_TIMERS
            );
            return self.refuse_timer(None, text, cx);
        }
        self.timer_error = None;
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

    pub(super) fn retry_note_save(&mut self, cx: &mut Context<Self>) {
        self.save_note_drafts(cx);
        self.qol.update(cx, |model, _| model.retry_failed_save());
    }

    /// 파일에 남기지 못한 메모나 알람이 있다.
    pub(super) fn has_unsaved_notes(&self, cx: &App) -> bool {
        !self.note_drafts.is_empty() || self.qol.read(cx).save_failed()
    }

    pub(super) fn qol_body_overflow(&self, cx: &App) -> Option<Overflow> {
        self.note_inputs
            .get(1)
            .and_then(|input| input.read(cx).overflow())
    }

    pub(super) fn qol_overflow_message(overflow: Overflow) -> String {
        overflow_message(overflow)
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

    /// 탭을 고르고 제목 칸에서 바로 고치게 한다.
    pub(super) fn rename_note_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.qol.read(cx).notes.active_tab != index {
            if !self.edit_qol(cx, |notes| notes.select_tab(index)) {
                return;
            }
            self.refresh_note_inputs(cx);
        }
        if let Some(title) = self.note_inputs.first() {
            title.update(cx, |title, cx| title.select_all(cx));
            window.focus(&title.read(cx).focus_handle(cx), cx);
        }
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
        id: &'static str,
        input: &Entity<TextInput>,
        placeholder: Option<&'static str>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let empty = input.read(cx).text().is_empty();
        widgets::input_with_placeholder(
            input.clone(),
            placeholder.filter(|_| empty),
            cx.global::<Theme>(),
            scale,
        )
        .debug_selector(move || id.into())
    }

    pub(super) fn memo_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let model = self.qol.read(cx);
        let row = || div().flex().items_center().gap(theme.px(6., scale));
        let sticky = widgets::settings_section(
            feature::STICKY_NOTE,
            [
                self.feature_key_row(SettingKey::ToggleNotepad, scale, cx),
                self.note_tabs(scale, cx),
                self.note_editor(scale, cx),
            ],
            theme,
            scale,
        );
        let shown = model.quick_note.clone();
        let quick = widgets::settings_section(
            feature::QUICK_NOTE,
            [
                self.feature_key_row(SettingKey::QuickNote, scale, cx),
                row()
                    .child(Self::qol_input(
                        "qol-quick-note-input",
                        &self.quick_note_input,
                        Some("화면 위쪽 가운데에 고정할 한 줄"),
                        scale,
                        cx,
                    ))
                    .child(with_help(
                        self.settings_button(
                            "qol-show-quick-note",
                            menu::PIN,
                            true,
                            scale,
                            cx,
                            Self::show_quick_note,
                        ),
                        "Enter를 눌러도 고정합니다. 재시작하면 사라집니다.",
                    ))
                    .child(self.settings_button(
                        "qol-clear-quick-note",
                        menu::UNPIN_NOTE,
                        model.quick_note.is_some(),
                        scale,
                        cx,
                        |this, cx| this.set_quick_note("", cx),
                    )),
                div()
                    .text_color(theme::MUTED_TEXT)
                    .debug_selector({
                        let shown = shown.clone();
                        move || match shown {
                            Some(note) => format!("qol-quick-note-shown:{note}"),
                            None => "qol-quick-note-none".into(),
                        }
                    })
                    .children(shown.map(|note| {
                        div()
                            .pt(theme.px(6., scale))
                            .child(format!("게임 위 가운데에 고정한 메모: {note}"))
                    })),
            ],
            theme,
            scale,
        );
        self.feature_page(SettingsSection::Memo, [sticky, quick], scale, cx)
    }

    fn note_tabs(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let notes = &self.qol.read(cx).notes;
        let height = theme.px(theme::SETTINGS_CONTROL_HEIGHT, scale);
        let can_add = notes.tabs.len() < MAX_NOTE_TABS;
        div()
            .flex()
            .flex_wrap()
            .gap_x(theme.px(4., scale))
            .border_b(theme::border_width(scale))
            .border_color(theme::LINE)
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
                            true,
                            theme,
                            scale,
                        )
                        .h(height)
                        .debug_selector({
                            let id = id.clone();
                            move || id.to_string()
                        })
                        .when(index == notes.active_tab, |tab| {
                            tab.child(Self::menu_button(
                                "qol-tab-menu",
                                MenuTarget::NoteTab(index),
                                theme,
                                scale,
                                cx,
                            ))
                        })
                        .on_mouse_down(
                            MouseButton::Right,
                            Self::menu_on_right_click(MenuTarget::NoteTab(index), cx),
                        ),
                        id,
                        true,
                        ButtonPress::Action,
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
            .child(Self::bind_button(
                widgets::add_tab(can_add, theme, scale)
                    .h(height)
                    .debug_selector(|| "qol-add-tab".into()),
                "qol-add-tab",
                can_add,
                ButtonPress::Action,
                cx,
                |this, cx| {
                    if this.edit_qol(cx, NotepadStore::add_tab) {
                        this.refresh_note_inputs(cx);
                    }
                },
            ))
    }

    fn note_editor(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let notes = &self.qol.read(cx).notes;
        let editor = div()
            .flex()
            .flex_col()
            .gap(theme.px(6., scale))
            .pt(theme.px(6., scale));
        let (Some(tab), [title, body]) = (
            notes.tabs.get(notes.active_tab),
            self.note_inputs.as_slice(),
        ) else {
            return editor;
        };
        let background = tab.background.as_deref().and_then(notepad::parse_hex);
        editor
            .child(
                div()
                    .flex()
                    .child(Self::qol_input("qol-title", title, None, scale, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(self.note_color_row(
                        NoteColor::Text,
                        body.read(cx).current_color(),
                        scale,
                        cx,
                    ))
                    .child(
                        self.note_color_row(NoteColor::Background, Some(background), scale, cx)
                            .when_some(tab.background.clone(), |row, hex| {
                                row.debug_selector(move || format!("qol-bg-color-saved:{hex}"))
                            }),
                    ),
            )
            .child(
                div()
                    .id("qol-body-help")
                    .flex()
                    // 쓰는 동안에는 툴팁이 글을 가리지 않는다.
                    .when(self.rendered_text_input.as_ref() != Some(body), |field| {
                        with_help(
                            field,
                            "#만 쓴 줄은 페이지를 나눕니다. 게임 위 메모에 마우스를 올리고 휠로 넘깁니다.",
                        )
                    })
                    .debug_selector(|| {
                        let body = tab.body();
                        let colors = body.colors().iter().map(|(range, rgb)| {
                            let color = notepad::hex_label(*rgb);
                            format!("|{color}:{}", &body.text()[range.clone()])
                        });
                        let colors = colors.collect::<String>();
                        format!("qol-body-value:{}{colors}", body.text())
                    })
                    .child(Self::qol_input("qol-body", body, None, scale, cx)),
            )
    }

    fn delete_timer(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut removed = None;
        if self.edit_qol(cx, |notes| removed = notes.delete_timer(index))
            && let Some(timer) = removed
        {
            let alarm = (!timer.name.is_empty())
                .then(|| {
                    self.qol
                        .update(cx, |model, _| model.clock.cancel_timer(&timer.name))
                })
                .flatten();
            let name = if timer.name.is_empty() {
                notepad::duration_label(timer.total_secs)
            } else {
                timer.name.clone()
            };
            self.row_deleted(index, name, Deleted::Timer { timer, alarm }, cx);
        }
    }

    /// 지울 때 멈춘 알람도 끝나는 시각 그대로 다시 돌린다. 이미 끝났거나 알람이 가득 찼으면 줄만
    /// 되돌린다.
    pub(super) fn restore_timer(
        &mut self,
        index: usize,
        timer: SavedTimer,
        alarm: Option<ActiveAlarm>,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = std::time::Instant::now();
        let mut clock = self.qol.read(cx).clock.clone();
        let resumed = alarm.is_some_and(|alarm| clock.resume(alarm, now));
        let restored = self.edit_qol(cx, |notes| {
            notes.insert_timer(index, timer);
            if resumed {
                notes.alarms = clock.saved(now, unix_now());
            }
        });
        if restored && resumed {
            self.qol.update(cx, |model, cx| {
                model.clock = clock;
                cx.notify();
            });
        }
        restored
    }

    pub(super) fn restore_default_timers(&mut self, cx: &mut Context<Self>) {
        if self.edit_qol(cx, NotepadStore::restore_default_timers) {
            self.deleted_row = None;
        }
    }

    pub(super) fn alarm_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let timers = &self.qol.read(cx).notes.timers;
        let mut rows: Vec<Div> = timers
            .iter()
            .enumerate()
            .map(|(index, timer)| self.timer_row(index, timer, scale, cx))
            .collect();
        if let Some((index, undo)) =
            self.undo_row(|row| matches!(row, Deleted::Timer { .. }), scale, cx)
        {
            let undo = widgets::settings_card_row(theme, scale).child(undo);
            rows.insert(index.min(rows.len()), undo);
        }
        let read = notepad::parse_alarm_time(self.timer_time_input.read(cx).text());
        let refused = self.timer_error.as_ref().and_then(|error| error.field);
        let add = div()
            .flex()
            .items_center()
            .gap(theme.px(6., scale))
            .pt(theme.px(6., scale))
            .child(widgets::invalid_frame(
                Self::qol_input(
                    "qol-timer-name-input",
                    &self.timer_name_input,
                    Some("이름 (선택)"),
                    scale,
                    cx,
                ),
                refused == Some(TimerField::Name),
                scale,
            ))
            .children(read_time("timer-time", read))
            .child(widgets::invalid_frame(
                Self::qol_input(
                    "qol-timer-time-input",
                    &self.timer_time_input,
                    Some("5분, 1:30"),
                    scale,
                    cx,
                )
                .flex_none()
                .w(theme.px(150., scale)),
                refused == Some(TimerField::Time),
                scale,
            ))
            .child(self.settings_button(
                "qol-add-timer",
                action::ADD,
                true,
                scale,
                cx,
                Self::add_timer,
            ));
        rows.push(add);
        let restore = div().flex().justify_end().child(self.page_hold_button(
            PageHold::Timers,
            action::RESTORE_DEFAULTS,
            "qol-reset-timers",
            true,
            scale,
            cx,
        ));
        self.feature_page(
            SettingsSection::Alarm,
            [
                self.feature_key_row(SettingKey::ToggleAlarm, scale, cx),
                widgets::settings_section("타이머 목록", rows, theme, scale),
                restore,
            ],
            scale,
            cx,
        )
    }

    fn timer_row(&self, index: usize, timer: &SavedTimer, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let (id, name) = if timer.name.is_empty() {
            (
                format!("qol-delete-timer-secs-{}", timer.total_secs),
                div().text_color(theme::DIM_TEXT).child("이름 없음"),
            )
        } else {
            (
                format!("qol-delete-timer-{}", timer.name),
                div().truncate().child(timer.name.clone()),
            )
        };
        let trash = widgets::trash_button(true, theme, scale)
            .debug_selector({
                let id = id.clone();
                move || id
            })
            .pressable(
                SharedString::from(id),
                true,
                cx.listener(move |this, _, _, cx| this.delete_timer(index, cx)),
            );
        widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .items_center()
                .gap(theme.px(6., scale))
                .child(name.flex_1().min_w_0())
                .child(
                    div()
                        .w(theme.px(110., scale))
                        .flex_shrink_0()
                        .child(notepad::duration_label(timer.total_secs)),
                )
                .child(trash),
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
            .child(label),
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
