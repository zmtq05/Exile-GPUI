use exile_core::{
    notepad::{self, MAX_NOTE_LINES, NotepadStore},
    settings::{Feature, SettingKey},
};
use gpui::{prelude::*, *};

use super::{
    SettingsSection, SettingsWindow, TextInput, context_menu::MenuTarget,
    note_editor::NoteEditorEvent,
};
use crate::copy::{feature, menu};
use crate::ui::{
    notepad::QolModel,
    text_input::Overflow,
    theme::{self, Theme},
    widgets::{self, ButtonKind, Pressable as _},
};

/// 메모에서 색을 바꿀 대상. 글자색은 고른 글자, 배경색은 메모 전체다.
#[derive(Clone, Copy)]
pub(super) enum NoteColor {
    Text,
    Background,
}

pub(super) struct NoteColorPopup {
    target: NoteColor,
    return_focus: FocusHandle,
    position: Point<Pixels>,
    invalid: bool,
}

/// 메모와 알람이 함께 쓰는 파일에 쓸 값을 바꾼다. 바꾸지 못하면 까닭을 돌려준다.
pub(super) fn save_notes(
    model: &Entity<QolModel>,
    notes: NotepadStore,
    cx: &mut App,
) -> Result<(), String> {
    model.update(cx, |model, cx| match model.save(notes) {
        Ok(changed) => {
            if changed {
                cx.notify();
            }
            Ok(())
        }
        Err(error) => Err(error.to_string()),
    })
}

pub(super) fn page_button<V: 'static>(
    id: impl Into<SharedString>,
    label: &'static str,
    kind: ButtonKind,
    scale: f32,
    cx: &Context<V>,
    action: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let selector = id.clone();
    let button = widgets::settings_control(label, kind, cx.global::<Theme>(), scale)
        .debug_selector(move || selector.to_string())
        .pressable(
            id,
            kind.interactive(),
            cx.listener(move |this, _, _, cx| action(this, cx)),
        );
    widgets::tab_stop(button, kind.interactive(), cx)
}

pub(super) fn enter_button<V: 'static>(
    id: &'static str,
    label: &'static str,
    kind: ButtonKind,
    scale: f32,
    cx: &Context<V>,
    action: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    let theme = cx.global::<Theme>();
    page_button(id, label, kind, scale, cx, action)
        .gap(theme.px(theme::SETTINGS_GAP, scale))
        .child(widgets::key_combo("Enter", theme, scale))
}

pub(super) fn paste_blocks_submit<const N: usize>(
    inputs: [&Entity<TextInput>; N],
    cx: &App,
) -> bool {
    inputs.into_iter().any(|input| {
        let input = input.read(cx);
        input.is_pasting() || input.paste_failed()
    })
}

// GPUI는 누를 때 포커스를 옮기고 뗄 때 클릭을 처리하므로, 붙여넣기가 취소되기 전에 누름을 막는다.
pub(super) fn guard_paste<V: 'static, const N: usize>(
    cx: &Context<V>,
    inputs: fn(&V) -> [&Entity<TextInput>; N],
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
        if event.button == MouseButton::Left
            && inputs(this)
                .into_iter()
                .any(|input| input.read(cx).is_pasting())
        {
            window.prevent_default();
            cx.stop_propagation();
        }
    })
}

pub(super) fn note_input(
    id: &'static str,
    input: &Entity<TextInput>,
    placeholder: Option<&'static str>,
    scale: f32,
    cx: &App,
) -> Div {
    widgets::input_field(input, placeholder, true, scale, cx).debug_selector(move || id.into())
}

impl SettingsWindow {
    pub(super) fn watch_note_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subscriptions = [
            cx.observe(&self.notes, |_, _, cx| cx.notify()),
            cx.observe(&self.quick_note, |_, _, cx| cx.notify()),
            cx.observe(&self.timers, |_, _, cx| cx.notify()),
            cx.subscribe_in(&self.notes, window, |this, _, &event, window, cx| {
                this.note_editor_event(event, window, cx);
            }),
        ];
        self._subscriptions.extend(subscriptions);
        self.sync_pages_enabled(cx);
    }

    /// 켜고 끈 기능을 화면에 알린다. 꺼진 화면은 늦게 도착한 입력을 받지 않는다.
    pub(super) fn sync_pages_enabled(&mut self, cx: &mut Context<Self>) {
        let (notepad, alarm) = (
            self.feature_on(Feature::Notepad),
            self.feature_on(Feature::Alarm),
        );
        self.notes.update(cx, |notes, _| notes.set_enabled(notepad));
        self.quick_note
            .update(cx, |quick, _| quick.set_enabled(notepad));
        self.timers
            .update(cx, |timers, _| timers.set_enabled(alarm));
        let tracker = self.feature_on(Feature::MapTracker);
        self.map_notes
            .update(cx, |notes, _| notes.set_enabled(tracker));
    }

    pub(super) fn note_editor_event(
        &mut self,
        event: NoteEditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NoteEditorEvent::TabMenu { tab, position } => {
                self.open_menu(MenuTarget::NoteTab(tab), position, window, cx);
            }
            NoteEditorEvent::PickColor { target, position } => {
                self.open_note_color_popup(target, position, window, cx);
            }
        }
    }

    pub(super) fn retry_note_save(&mut self, cx: &mut Context<Self>) {
        self.notes.update(cx, |notes, cx| notes.save_drafts(cx));
        self.qol.update(cx, |model, _| model.retry_failed_save());
    }

    pub(crate) fn has_retained_input(&self, cx: &App) -> bool {
        let [add, _] = self.map_notes.read(cx).inputs();
        let filled = |input: &Entity<TextInput>| !input.read(cx).text().is_empty();
        self.text_inputs(cx)
            .any(|input| input.read(cx).is_pasting())
            || filled(add)
            || filled(self.quick_note.read(cx).input())
            || self.timers.read(cx).inputs().into_iter().any(filled)
            || (self.note_color_popup.is_some() && filled(&self.note_color_input))
            || self.stash.read(cx).has_invalid_range(cx)
    }

    pub(super) fn has_note_input(&self, cx: &App) -> bool {
        // 끈 기능의 칸은 고칠 수 없으므로 막는 이유로 세지 않는다.
        let pending = |input: &Entity<TextInput>| {
            let input = input.read(cx);
            !input.text().is_empty() || input.is_pasting()
        };
        (self.feature_on(Feature::Alarm) && self.timers.read(cx).inputs().into_iter().any(pending))
            || (self.feature_on(Feature::Notepad) && pending(self.quick_note.read(cx).input()))
    }

    /// 파일 쓰기를 기다리거나 저장하지 못한 메모나 알람이 있다.
    pub(super) fn has_unsaved_notes(&self, cx: &App) -> bool {
        self.notes.read(cx).has_drafts() || self.qol.read(cx).has_unsaved()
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
            return_focus: window
                .focused(cx)
                .unwrap_or_else(|| self.focus_handle.clone()),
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
        let return_focus = popup.return_focus.clone();
        self.note_color_popup = None;
        // 본문으로 돌아온 Enter 자동 반복이 선택한 글을 줄바꿈으로 덮지 않게 한다.
        self.consume_recorded_repeats = true;
        self.notes
            .update(cx, |notes, cx| notes.set_color(target, Some(rgb), cx));
        window.focus(&return_focus, cx);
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
        .rounded(theme.radius(theme::Radius::Card, scale))
        .border(theme::border_width(scale))
        .border_color(if popup.invalid {
            theme.colors.danger.into()
        } else {
            gpui::transparent_black()
        })
        .debug_selector({
            let state = if popup.invalid { "-invalid" } else { "" };
            move || format!("qol-color-hex{state}")
        });
        let panel = widgets::popup_panel(theme, scale)
            .w(theme.px(120., scale))
            .child(field)
            .when(popup.invalid, |panel| {
                let help = crate::copy::notice::HEX_COLOR_FORMAT;
                panel.child(
                    widgets::sentence(help)
                        .id("qol-color-hex-error")
                        .role(gpui::Role::Alert)
                        .aria_label(help)
                        .mt(theme.px(4., scale))
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .line_height(theme.px(16., scale))
                        .text_color(theme.colors.danger_text)
                        .debug_selector(|| "qol-color-hex-error".into()),
                )
            });
        Some(widgets::popup(
            widgets::PopupAt::Pointer(popup.position),
            panel,
            theme,
            scale,
        ))
    }

    pub(super) fn memo_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let editor = || div().pb(theme.px(10., scale));
        let sticky = widgets::settings_key_section(
            feature::STICKY_NOTE,
            [
                self.feature_key_row(SettingKey::ToggleNotepad, scale, cx),
                editor().child(self.notes.clone()).into(),
            ],
            theme,
            scale,
        )
        .debug_selector(|| "qol-sticky-section".into());
        let quick = widgets::settings_key_section(
            feature::QUICK_NOTE,
            [
                self.feature_key_row(SettingKey::QuickNote, scale, cx),
                editor().child(self.quick_note.clone()).into(),
            ],
            theme,
            scale,
        )
        .debug_selector(|| "qol-quick-section".into());
        self.feature_page(SettingsSection::Memo, [sticky, quick], scale, cx)
    }

    pub(super) fn alarm_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        self.feature_page(
            SettingsSection::Alarm,
            [
                div().child(widgets::settings_card_body(
                    [self.feature_key_row(SettingKey::ToggleAlarm, scale, cx)],
                    cx.global::<Theme>(),
                    scale,
                )),
                div().child(self.timers.clone()),
            ],
            scale,
            cx,
        )
    }
}

pub(super) fn overflow_message(overflow: Overflow) -> String {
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
