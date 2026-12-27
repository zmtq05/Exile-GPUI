//! 데이터 팩을 받거나 복구해야 할 때, 또는 읽지 못했을 때만 본 UI보다 먼저 뜨는 창.

use crate::ui::widgets::Pressable as _;
use exile_core::{game::Game, geometry::PhysicalSize};
use gpui::{
    Context, Div, IntoElement, Render, ScrollHandle, Stateful, Window, div, prelude::*, relative,
};

use super::{
    theme::*,
    widgets::{
        ButtonKind, CloseAction, OverlayBody, OverlayFooter, OverlayScroll, OverlayScrollbar,
        OverlayTitleBar, TRACK_WIDTH, button, overlay_panel, sentence,
    },
};
use crate::{copy, download::UpdateText, session::NoticeLevel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupInput {
    /// 머리줄의 `×`다. 작업 중이면 취소, 실패 화면이면 종료다.
    Close,
    Retry,
    OpenFolder,
    OpenReleases,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StartupState {
    Working {
        text: UpdateText,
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
        // GPUI는 ID가 같은 버튼의 누른 상태를 다음 프레임으로 넘긴다. 화면마다 ID를 바꿔 끊는다.
        button(label, kind, cx.global::<Theme>(), scale)
            .debug_selector(move || id.into())
            .pressable((id, self.screen), true, {
                let drawn = self.screen;
                cx.listener(move |view, _, _, _| {
                    if view.screen == drawn {
                        let _ = view.inputs.try_send(input);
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
        let inputs = self.inputs.clone();
        let mut close = CloseAction::new("startup-close", move |_, _, _| {
            let _ = inputs.try_send(StartupInput::Close);
        });
        let (title, level, body, buttons) = match &self.state {
            StartupState::Working {
                text,
                progress,
                can_cancel,
            } => {
                close = close.disabled(!can_cancel);
                let line = match text {
                    UpdateText::Message(text) => sentence(text).id("startup-message"),
                    UpdateText::Download { received, total } => {
                        super::widgets::download_line("startup", received, total, theme, scale)
                            .id("startup-download")
                            .role(gpui::Role::Label)
                            .aria_label(text.to_string())
                    }
                };
                (
                    format!("{game} 데이터 팩을 준비하고 있습니다"),
                    None,
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme.px(GAP, scale))
                        .child(line.debug_selector(|| "startup-body-text".into()))
                        .children(progress.map(|fraction| progress_bar(fraction, theme, scale))),
                    Vec::new(),
                )
            }
            StartupState::Failed {
                message,
                needs_newer_app,
            } => {
                let button =
                    |id, label, kind, input| self.input_button(id, label, kind, input, scale, cx);
                let (level, retry, newer) = if *needs_newer_app {
                    (
                        NoticeLevel::Warning,
                        ButtonKind::Normal,
                        Some(ButtonKind::Primary),
                    )
                } else {
                    (NoticeLevel::Error, ButtonKind::Primary, None)
                };
                let mut buttons = vec![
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
                        copy::action::RELEASES,
                        kind,
                        StartupInput::OpenReleases,
                    )
                }));
                (
                    format!("{game} 데이터 팩을 준비하지 못했습니다"),
                    Some(level),
                    sentence(message).debug_selector(|| "startup-body-text".into()),
                    buttons,
                )
            }
        };
        let mut title = OverlayTitleBar::new(title, close);
        if let Some(level) = level {
            title = title.level(level);
        }
        let padding = theme.px(14., scale);
        let body = body
            .id("startup-body")
            .p(padding)
            .pr(padding.max(px(TRACK_WIDTH, scale)));
        let footer = (!buttons.is_empty()).then(|| {
            OverlayFooter::row(theme, scale, |footer| {
                footer
                    .justify_end()
                    .gap(theme.px(GAP, scale))
                    .children(buttons)
            })
        });
        overlay_panel(
            title,
            OverlayBody::Scroll(OverlayScroll::new(
                body,
                &self.scroll,
                "startup",
                OverlayScrollbar::Overlay,
            )),
            footer,
            theme,
            scale,
        )
        .size_full()
        // 둥근 패널 안쪽만 오버레이 불투명도와 관계없이 불투명하게 칠한다.
        .bg(theme.colors.background)
    }
}

fn progress_bar(fraction: f32, theme: &Theme, scale: f32) -> Div {
    let height = theme.px(4., scale);
    div()
        .debug_selector(|| "startup-progress".into())
        .w_full()
        .flex_shrink_0()
        .h(height)
        .rounded(theme.radius(Radius::Pill(height), scale))
        .bg(theme.colors.fill_strong)
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0., 1.)))
                .rounded(theme.radius(Radius::Pill(height), scale))
                .bg(theme.colors.positive),
        )
}

#[cfg(test)]
#[gpui::test]
fn layout_shift_download_keeps_the_total_and_progress_track_still(app: &mut gpui::TestAppContext) {
    install_test_theme(app, FONT_FAMILY, 14);
    let total = 29 << 19;
    let state = |received| StartupState::Working {
        text: crate::download::progress_text(received, total),
        progress: Some(crate::download::fraction(received, total)),
        can_cancel: true,
    };
    let (tx, _rx) = async_channel::unbounded();
    let (view, cx) = app.add_window_view(|_, _| StartupWindow::new(Game::Poe1, state(0), tx));
    for scale in [1., 1.5, 2.] {
        cx.simulate_scale_factor_change(scale);
        cx.simulate_resize(gpui::size(gpui::px(480. / scale), gpui::px(200. / scale)));
        cx.run_until_parked();
        let anchors = |cx: &mut gpui::VisualTestContext| {
            [
                "startup-download-label",
                "startup-download-total",
                "startup-progress",
                "startup-close",
            ]
            .map(|id| cx.debug_bounds(id).expect(id))
        };
        let before = anchors(cx);
        for received in [6 << 20, 13 << 19, 10 << 20, total, 0] {
            view.update(cx, |view, cx| view.set_state(state(received), cx));
            cx.run_until_parked();
            assert_eq!(anchors(cx), before, "{received} at {scale}x");
        }
    }
}
