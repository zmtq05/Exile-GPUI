//! 데이터 팩을 받거나 복구해야 할 때, 또는 읽지 못했을 때만 본 UI보다 먼저 뜨는 창.

use exile_core::{game::Game, geometry::PhysicalSize};
use gpui::{
    Context, Div, IntoElement, Render, SharedString, Stateful, Window, div, prelude::*, relative,
};

use super::{
    theme::*,
    widgets::{ButtonKind, button, is_action_click},
};
use crate::copy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupInput {
    /// 작업 중이면 취소, 실패 화면이면 종료다.
    Close,
    Retry,
    OpenFolder,
    OpenReleases,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StartupState {
    Working {
        text: String,
        /// 0~1. 양을 모르는 단계는 `None`이다.
        progress: Option<f32>,
        can_cancel: bool,
    },
    Failed {
        message: String,
        needs_newer_app: bool,
    },
}

pub struct StartupWindow {
    game: Game,
    state: StartupState,
    inputs: async_channel::Sender<StartupInput>,
}

impl StartupWindow {
    /// 글자 크기에 비례한 창 안쪽 크기(물리 픽셀).
    pub fn physical_size(font_size: u8) -> PhysicalSize {
        let side = |base: u32| (base * u32::from(font_size)).div_ceil(FONT_SIZE as u32);
        PhysicalSize {
            width: side(480),
            height: side(230),
        }
    }

    pub fn new(
        game: Game,
        state: StartupState,
        inputs: async_channel::Sender<StartupInput>,
    ) -> Self {
        Self {
            game,
            state,
            inputs,
        }
    }

    pub(crate) fn set_state(&mut self, state: StartupState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    fn input_button(
        &self,
        id: &'static str,
        label: &'static str,
        kind: ButtonKind,
        input: StartupInput,
        scale: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        button(label, kind, cx.global::<Theme>(), scale)
            .id(id)
            .debug_selector(move || id.into())
            .when(kind.interactive(), |el| {
                let inputs = self.inputs.clone();
                el.on_click(move |event, _, _| {
                    if is_action_click(event) {
                        let _ = inputs.try_send(input);
                    }
                })
            })
    }
}

impl Render for StartupWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let game = self.game.label();
        let (title, body, buttons) = match &self.state {
            StartupState::Working {
                text,
                progress,
                can_cancel,
            } => (
                format!("{game} 데이터 팩을 준비하고 있습니다"),
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.px(GAP, scale))
                    .child(SharedString::from(text.clone()))
                    .child(progress_bar(progress.unwrap_or(0.), theme, scale)),
                vec![self.input_button(
                    "startup-cancel",
                    copy::action::CANCEL,
                    ButtonKind::Normal.enabled(*can_cancel),
                    StartupInput::Close,
                    scale,
                    cx,
                )],
            ),
            StartupState::Failed {
                message,
                needs_newer_app,
            } => {
                let button =
                    |id, label, kind, input| self.input_button(id, label, kind, input, scale, cx);
                let (retry, newer) = if *needs_newer_app {
                    (ButtonKind::Normal, Some(ButtonKind::Primary))
                } else {
                    (ButtonKind::Primary, None)
                };
                let mut buttons = vec![
                    button(
                        "startup-quit",
                        copy::action::QUIT,
                        ButtonKind::Quiet,
                        StartupInput::Close,
                    ),
                    button(
                        "startup-folder",
                        copy::action::OPEN_SETTINGS_FOLDER,
                        ButtonKind::Normal,
                        StartupInput::OpenFolder,
                    ),
                    button("startup-retry", "다시 시도", retry, StartupInput::Retry),
                ];
                buttons.extend(newer.map(|kind| {
                    button(
                        "startup-releases",
                        "새 버전 받기",
                        kind,
                        StartupInput::OpenReleases,
                    )
                }));
                (
                    format!("{game} 데이터 팩을 준비하지 못했습니다"),
                    div().child(SharedString::from(message.clone())),
                    buttons,
                )
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(theme.px(12., scale))
            .p(theme.px(18., scale))
            .bg(BACKGROUND)
            .font(theme.font())
            .text_size(theme.px(FONT_SIZE, scale))
            .text_color(BODY_TEXT)
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(theme.px(TEXT_LG, scale))
                    .text_color(BONE)
                    .child(title),
            )
            .child(
                body.id("startup-body")
                    .debug_selector(|| "startup-body".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll(),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .justify_end()
                    .gap(theme.px(GAP, scale))
                    .children(buttons),
            )
    }
}

fn progress_bar(fraction: f32, theme: &Theme, scale: f32) -> Div {
    div()
        .w_full()
        .h(theme.px(4., scale))
        .rounded(theme.px(RADIUS, scale))
        .bg(FILL_STRONG)
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0., 1.)))
                .rounded(theme.px(RADIUS, scale))
                .bg(ACCENT),
        )
}
