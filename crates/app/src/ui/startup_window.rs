//! 데이터 팩을 받거나 복구해야 할 때, 또는 읽지 못했을 때만 본 UI보다 먼저 뜨는 창.

use exile_core::{game::Game, geometry::PhysicalSize};
use gpui::{
    Context, Div, ElementId, IntoElement, Render, ScrollHandle, Stateful, Window, div, prelude::*,
    relative,
};

use super::{
    theme::*,
    widgets::{
        ButtonKind, CloseAction, OverlayBody, OverlayFooter, OverlayScroll, OverlayScrollbar,
        OverlayTitleBar, TRACK_WIDTH, button, is_action_click, overlay_panel, sentence,
    },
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
    /// 상태를 바꿀 때마다 늘어난다. 그리기 전에 이전 프레임에서 눌린 버튼을 가려낸다.
    screen: u64,
    inputs: async_channel::Sender<StartupInput>,
    scroll: ScrollHandle,
}

impl StartupWindow {
    /// 글자 크기에 비례한 창 안쪽 크기(물리 픽셀).
    pub fn physical_size(font_size: u8) -> PhysicalSize {
        let side = |base: u32| (base * u32::from(font_size)).div_ceil(FONT_SIZE as u32);
        PhysicalSize {
            width: side(480),
            height: side(200),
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
            screen: 0,
            inputs,
            scroll: ScrollHandle::new(),
        }
    }

    pub(crate) fn set_state(&mut self, state: StartupState, cx: &mut Context<Self>) {
        self.state = state;
        self.screen += 1;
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
        // GPUI는 ID가 같은 버튼의 누른 상태를 다음 프레임으로 넘긴다. 닫기만 화면이 바뀌어도 이어지게 한다.
        let element_id = match input {
            StartupInput::Close => ElementId::from(id),
            StartupInput::Retry | StartupInput::OpenFolder | StartupInput::OpenReleases => {
                ElementId::from((id, self.screen))
            }
        };
        button(label, kind, cx.global::<Theme>(), scale)
            .id(element_id)
            .debug_selector(move || id.into())
            .when(kind.interactive(), |el| {
                let drawn = self.screen;
                el.on_click(cx.listener(move |view, event, _, _| {
                    let current = view.screen == drawn || input == StartupInput::Close;
                    if is_action_click(event) && current {
                        let _ = view.inputs.try_send(input);
                    }
                }))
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
                    .child(sentence(text).debug_selector(|| "startup-body-text".into()))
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
                    sentence(message).debug_selector(|| "startup-body-text".into()),
                    buttons,
                )
            }
        };
        let inputs = self.inputs.clone();
        let close = OverlayTitleBar::new(
            title,
            CloseAction::new("startup-close", move |_, _, _| {
                let _ = inputs.try_send(StartupInput::Close);
            }),
        );
        let padding = theme.px(14., scale);
        let body = body
            .id("startup-body")
            .p(padding)
            .pr(padding.max(px(TRACK_WIDTH, scale)));
        let footer = OverlayFooter::row(theme, scale, |footer| {
            footer
                .justify_end()
                .gap(theme.px(GAP, scale))
                .children(buttons)
        });
        // 안내문은 오버레이 불투명도와 관계없이 읽혀야 한다.
        div().size_full().bg(BACKGROUND).child(
            overlay_panel(
                close,
                OverlayBody::Scroll(OverlayScroll::new(
                    body,
                    &self.scroll,
                    "startup",
                    OverlayScrollbar::Overlay,
                )),
                Some(footer),
                theme,
                scale,
            )
            .size_full(),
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
