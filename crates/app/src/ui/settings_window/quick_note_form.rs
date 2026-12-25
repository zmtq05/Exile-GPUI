use gpui::{prelude::*, *};

use super::{
    editing::with_help,
    qol::{note_input, page_button},
};
use crate::{
    copy::menu,
    ui::{
        notepad::QolModel,
        text_input::{TextInput, TextInputEvent},
        theme::{self, Theme},
        widgets::ButtonKind,
    },
};

/// 설정 `메모`의 빠른 메모 입력.
pub(super) struct QuickNoteForm {
    model: Entity<QolModel>,
    input: Entity<TextInput>,
    enabled: bool,
    _subscriptions: [Subscription; 2],
}

impl QuickNoteForm {
    pub(super) fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("", cx));
        let subscriptions = [
            cx.observe(&model, |_, _, cx| cx.notify()),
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

    /// 원본 빠른 메모처럼 입력한 한 줄을 게임 위에 띄우고 입력칸을 비운다. 빈 글은 내린다.
    fn show(&mut self, cx: &mut Context<Self>) {
        if !self.enabled {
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
                    .gap(theme.px(6., scale))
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
                        ),
                        "Enter를 눌러도 고정합니다. 재시작하면 사라집니다.",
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
            .child(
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
            )
    }
}
