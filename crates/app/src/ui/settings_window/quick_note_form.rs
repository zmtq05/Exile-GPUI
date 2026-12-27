use exile_core::notepad::MAX_NOTE_LINE_CHARS;
use gpui::{prelude::*, *};

use super::{
    editing::with_help,
    qol::{note_input, page_button},
};
use crate::{
    copy::{menu, notice},
    ui::{
        notepad::QolModel,
        text_input::{TextInput, TextInputEvent},
        theme::{SETTINGS_GAP, Theme},
        widgets::{self, ButtonKind},
    },
};

/// 설정 `메모`의 빠른 메모 입력.
pub(super) struct QuickNoteForm {
    model: Entity<QolModel>,
    input: Entity<TextInput>,
    enabled: bool,
    _subscriptions: [Subscription; 3],
}

impl QuickNoteForm {
    pub(super) fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("", cx));
        let subscriptions = [
            cx.observe(&model, |_, _, cx| cx.notify()),
            cx.observe(&input, |_, _, cx| cx.notify()),
            cx.subscribe(&input, |this, _, event, cx| match event {
                TextInputEvent::Submit => this.show(cx),
            }),
        ];
        Self {
            model,
            input,
            enabled: true,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(super) fn input(&self) -> &Entity<TextInput> {
        &self.input
    }

    fn too_long(&self, cx: &App) -> bool {
        let text = self.input.read(cx).text().trim();
        text.chars().nth(MAX_NOTE_LINE_CHARS).is_some()
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        if !self.enabled
            || self.too_long(cx)
            || self.input.read(cx).paste_failed()
            || self.input.read(cx).is_pasting()
        {
            return;
        }
        let text = self.input.read(cx).text().to_owned();
        self.set(&text, cx);
        self.input.update(cx, |input, cx| input.set_text("", cx));
    }

    fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.model.update(cx, |model, cx| {
            if model.set_quick_note(text) {
                cx.notify();
            }
        });
        cx.notify();
    }
}

impl Render for QuickNoteForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let cx: &Context<Self> = cx;
        let theme = cx.global::<Theme>();
        let model = self.model.read(cx);
        let shown = model.quick_note.clone();
        div()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(SETTINGS_GAP, scale))
                    .child(note_input(
                        "qol-quick-note-input",
                        &self.input,
                        Some("화면 위쪽 가운데에 고정할 한 줄"),
                        scale,
                        cx,
                    ))
                    .child(with_help(
                        page_button(
                            "qol-show-quick-note",
                            menu::PIN,
                            ButtonKind::Normal,
                            scale,
                            cx,
                            Self::show,
                        )
                        .gap(theme.px(SETTINGS_GAP, scale))
                        .child(widgets::key_combo("Enter", theme, scale))
                        .capture_any_mouse_down(cx.listener(
                            |this, event: &MouseDownEvent, window, cx| {
                                if event.button == MouseButton::Left
                                    && this.input.read(cx).is_pasting()
                                {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                }
                            },
                        )),
                        "앱을 재시작하면 고정한 메모가 사라집니다.",
                    ))
                    .child(page_button(
                        "qol-clear-quick-note",
                        menu::UNPIN_NOTE,
                        ButtonKind::Normal.enabled(model.quick_note.is_some()),
                        scale,
                        cx,
                        |this, cx| this.set("", cx),
                    )),
            )
            .when(self.too_long(cx), |form| {
                form.child(
                    div()
                        .debug_selector(|| "qol-quick-note-too-long".into())
                        .text_color(theme.colors.warning_text)
                        .child(notice::quick_note_limit()),
                )
            })
            .child(
                div()
                    .text_color(theme.colors.muted_text)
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
            )
    }
}
