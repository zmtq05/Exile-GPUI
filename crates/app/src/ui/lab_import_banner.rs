use std::ops::Range;

use exile_core::{geometry::PhysicalRect, settings::OverlayKind};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, Context, FontWeight, HighlightStyle, Render, StyledText, Window, WindowId, div,
    prelude::*,
};

use super::{
    keep_all::{keep_all, push_keep_all},
    theme::{self, Theme},
    widgets::{self, Icon, Pressable as _},
};
use crate::{
    copy::action,
    overlay::{
        OverlayWindow, WindowTheme, check_initial_overlay_placement, open_hidden_overlay,
        place_overlay_and_measure,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompassStep {
    Copy,
    CopyOpenedTab,
    OpenFailed,
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LabImportGuide {
    AwaitImage,
    AwaitCompass(CompassStep),
    Saved { with_compass: bool },
}

impl LabImportGuide {
    fn headline(self) -> &'static str {
        match self {
            Self::AwaitImage => "미궁 배치 그림을 복사하세요",
            Self::AwaitCompass(CompassStep::Copy) => "Lab Compass File 링크를 복사하세요",
            Self::AwaitCompass(CompassStep::CopyOpenedTab) => "열린 탭의 내용을 모두 복사하세요",
            Self::AwaitCompass(CompassStep::OpenFailed) => "복사한 링크를 주소창에 붙여넣으세요",
            Self::AwaitCompass(CompassStep::Invalid) => "추적 자료를 다시 복사하세요",
            Self::Saved { .. } => "저장했습니다. 게임으로 돌아가세요",
        }
    }

    fn hint(self) -> widgets::OverlayLine {
        match self {
            Self::AwaitImage => {
                widgets::overlay_line!("그림을 우클릭한 뒤 **이미지 복사**를 선택하세요")
            }
            Self::AwaitCompass(CompassStep::Copy) => {
                widgets::overlay_line!(
                    "우클릭한 뒤 **링크 (주소) 복사**를 선택하세요. 그림만 쓰려면 게임으로 돌아가세요"
                )
            }
            Self::AwaitCompass(CompassStep::CopyOpenedTab) => {
                widgets::overlay_line!("탭을 클릭한 뒤 **Ctrl+A, Ctrl+C**를 차례로 누르세요")
            }
            Self::AwaitCompass(CompassStep::OpenFailed) => {
                widgets::overlay_line!(
                    "링크를 열지 못했습니다. 페이지가 열리면 내용을 모두 복사하세요"
                )
            }
            Self::AwaitCompass(CompassStep::Invalid) => {
                widgets::overlay_line!(
                    "올바른 자료가 아닙니다. 파일 내용을 처음부터 끝까지 선택하세요"
                )
            }
            Self::Saved { with_compass: true } => {
                widgets::overlay_line!("배치 그림과 추적 자료를 모두 가져왔습니다")
            }
            Self::Saved {
                with_compass: false,
            } => widgets::overlay_line!("배치 그림만 가져왔습니다. 위치는 추적하지 않습니다"),
        }
    }

    fn steps(self) -> [StepState; 2] {
        use StepState::*;
        match self {
            Self::AwaitImage => [Active, Waiting],
            Self::AwaitCompass(CompassStep::Copy | CompassStep::CopyOpenedTab) => [Done, Active],
            Self::AwaitCompass(CompassStep::OpenFailed | CompassStep::Invalid) => [Done, Failed],
            Self::Saved { with_compass: true } => [Done, Done],
            Self::Saved {
                with_compass: false,
            } => [Done, Waiting],
        }
    }
}

fn split_emphasis(marked: &str) -> (String, Vec<Range<usize>>) {
    let mut text = String::new();
    let mut emphasized = Vec::new();
    for (index, part) in marked.split("**").enumerate() {
        let start = text.len();
        push_keep_all(&mut text, part);
        if index % 2 == 1 {
            emphasized.push(start..text.len());
        }
    }
    (text, emphasized)
}

#[derive(Clone, Copy)]
enum StepState {
    Waiting,
    Active,
    Done,
    Failed,
}

const WIDTH: f32 = 440.;
const HEIGHT: f32 = 102.;

fn banner_rect(monitor: PhysicalRect, font_size: u8) -> PhysicalRect {
    let width = theme::whole_px(WIDTH, font_size).min(monitor.width);
    let height = theme::whole_px(HEIGHT, font_size).min(monitor.height);
    PhysicalRect {
        x: monitor.x + ((monitor.width - width) / 2) as i32,
        y: monitor.y + theme::whole_px(16., font_size).min(monitor.height - height) as i32,
        width,
        height,
    }
}

struct Banner {
    rect: PhysicalRect,
    stage: LabImportGuide,
    dismiss: Box<dyn Fn(WindowId)>,
}

impl Render for Banner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut theme = cx.global::<Theme>().for_overlay(OverlayKind::Lab).opaque();
        while theme.font_size > 1
            && (theme::whole_px(WIDTH, theme.font_size) > self.rect.width
                || theme::whole_px(HEIGHT, theme.font_size) > self.rect.height)
        {
            theme.font_size -= 1;
        }
        let dpi = window.scale_factor();
        let colors = theme.colors;
        let step = |state: StepState, number: &'static str, label: &'static str| {
            let (ink, fill, text) = match state {
                StepState::Waiting => (colors.muted_text, colors.fill_strong, colors.muted_text),
                StepState::Active => (colors.on_accent, colors.accent, colors.text),
                StepState::Done => (colors.positive_text, colors.fill_strong, colors.muted_text),
                StepState::Failed => (colors.danger_text, colors.danger_bg, colors.danger_text),
            };
            let icon = |icon| widgets::icon(icon, theme.px(12., dpi)).into_any_element();
            let mark = match state {
                StepState::Waiting | StepState::Active => number.into_any_element(),
                StepState::Done => icon(Icon::Check),
                StepState::Failed => icon(Icon::Alert),
            };
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .whitespace_nowrap()
                .gap(theme.px(5., dpi))
                .text_size(theme.px(theme::TEXT_SUB, dpi))
                .text_color(text)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(theme.px(18., dpi))
                        .rounded(theme.radius(theme::Radius::Control, dpi))
                        .bg(fill)
                        .text_color(ink)
                        .child(mark),
                )
                .child(label)
        };
        let [image, compass] = self.stage.steps();
        let label = if matches!(self.stage, LabImportGuide::Saved { .. }) {
            action::CLOSE
        } else {
            action::CANCEL
        };
        let emphasis = HighlightStyle {
            color: Some(colors.text.into()),
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        let (hint, emphasized) = split_emphasis(self.stage.hint().text());
        let hint = StyledText::new(hint)
            .with_highlights(emphasized.into_iter().map(|range| (range, emphasis)));
        widgets::panel(&theme, dpi)
            .debug_selector(|| "lab-import-banner".into())
            .size_full()
            .px(theme.px(12., dpi))
            .justify_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.px(8., dpi))
                    .flex_shrink_0()
                    .child(
                        step(image, "1", "배치 그림").debug_selector(|| "lab-import-image".into()),
                    )
                    .child(
                        div()
                            .w(theme.px(16., dpi))
                            .h(theme::border_width(dpi))
                            .bg(colors.line_strong),
                    )
                    .child(
                        step(compass, "2", "추적 자료")
                            .debug_selector(|| "lab-import-compass".into()),
                    )
                    .child(div().flex_1())
                    .child(
                        widgets::button(label, widgets::ButtonKind::Quiet, &theme, dpi)
                            .debug_selector(|| "lab-import-banner-action".into())
                            .pressable(
                                "lab-import-banner-action",
                                true,
                                cx.listener(|view, _, window, _| {
                                    (view.dismiss)(window.window_handle().window_id());
                                }),
                            )
                            .role(gpui::Role::Button)
                            .aria_label(label),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "lab-import-headline".into())
                    .flex_shrink_0()
                    .text_size(theme.px(theme::TEXT_HEAD, dpi))
                    .line_height(theme.px(22., dpi))
                    .font_weight(FontWeight::BOLD)
                    .child(keep_all(self.stage.headline())),
            )
            .child(
                div()
                    .debug_selector(|| "lab-import-instruction".into())
                    .flex_shrink_0()
                    .text_size(theme.px(theme::TEXT_SUB, dpi))
                    .line_height(theme.px(17., dpi))
                    .text_color(colors.muted_text)
                    .child(hint),
            )
    }
}

#[cfg(debug_assertions)]
pub fn gallery(font_size: u8) -> Vec<(&'static str, (u32, u32), impl Render + use<>)> {
    let rect = banner_rect(
        PhysicalRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        font_size,
    );
    [
        ("lab-import-image", LabImportGuide::AwaitImage),
        (
            "lab-import-compass",
            LabImportGuide::AwaitCompass(CompassStep::Copy),
        ),
        (
            "lab-import-opened",
            LabImportGuide::AwaitCompass(CompassStep::CopyOpenedTab),
        ),
        (
            "lab-import-open-failed",
            LabImportGuide::AwaitCompass(CompassStep::OpenFailed),
        ),
        (
            "lab-import-invalid",
            LabImportGuide::AwaitCompass(CompassStep::Invalid),
        ),
        (
            "lab-import-saved",
            LabImportGuide::Saved { with_compass: true },
        ),
        (
            "lab-import-image-only",
            LabImportGuide::Saved {
                with_compass: false,
            },
        ),
    ]
    .map(|(name, stage)| {
        (
            name,
            (rect.width, rect.height),
            Banner {
                rect,
                stage,
                dismiss: Box::new(|_| {}),
            },
        )
    })
    .into()
}

pub(crate) struct LabImportBannerWindow {
    window: OverlayWindow<Banner>,
    rect: PhysicalRect,
    stage: LabImportGuide,
}

impl LabImportBannerWindow {
    fn rect(cx: &mut AsyncApp, monitor: PhysicalRect) -> PhysicalRect {
        banner_rect(
            monitor,
            cx.update(|cx| cx.global::<Theme>().font_sizes().of(OverlayKind::Lab)),
        )
    }

    pub(crate) async fn open(
        cx: &mut AsyncApp,
        monitor: PhysicalRect,
        dpi: f32,
        stage: LabImportGuide,
        away: impl FnOnce() -> bool,
        dismiss: impl Fn(WindowId) + 'static,
    ) -> anyhow::Result<Option<Self>> {
        let rect = Self::rect(cx, monitor);
        let window = open_hidden_overlay(
            cx,
            WindowTheme::Overlay(OverlayKind::Lab),
            rect,
            dpi,
            move |_, _| Banner {
                rect,
                stage,
                dismiss: Box::new(dismiss),
            },
        )
        .await?
        .adopt(cx, WindowMode::Interactive, None)?;
        let hwnd = window.hwnd();
        let measured = place_overlay_and_measure(hwnd, rect);
        let shown = check_initial_overlay_placement(rect, measured, away()).and_then(|allowed| {
            if allowed {
                window::try_show(hwnd)?;
            }
            Ok(allowed)
        });
        match shown {
            Ok(true) => Ok(Some(Self {
                window,
                rect,
                stage,
            })),
            result => {
                window.close(cx);
                result.map(|_| None)
            }
        }
    }

    pub(crate) fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub(crate) fn sync(
        &mut self,
        cx: &mut AsyncApp,
        monitor: PhysicalRect,
        stage: LabImportGuide,
    ) -> bool {
        let rect = Self::rect(cx, monitor);
        if self.rect == rect && self.stage == stage {
            return true;
        }
        if self.rect != rect && place_overlay_and_measure(self.window.hwnd(), rect) != Some(rect) {
            return false;
        }
        self.rect = rect;
        self.stage = stage;
        self.window
            .handle()
            .update(cx, |view, _, cx| {
                view.rect = rect;
                view.stage = stage;
                cx.notify();
            })
            .is_ok()
    }

    pub(crate) fn close(self, cx: &mut AsyncApp) {
        window::hide(self.window.hwnd());
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, px, size};
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn centered_on_the_active_monitor_and_clamped_at_small_sizes() {
        let monitor = PhysicalRect {
            x: -1920,
            y: -180,
            width: 1920,
            height: 1080,
        };
        for font in [14, 20, 48] {
            let rect = banner_rect(monitor, font);
            assert_eq!(rect.y, monitor.y + theme::whole_px(16., font) as i32);
            let left = (rect.x - monitor.x) as u32;
            assert!(left.abs_diff(monitor.width - left - rect.width) <= 1);
        }
        let small = PhysicalRect {
            width: 310,
            height: 80,
            ..monitor
        };
        assert_eq!(banner_rect(small, 48), small);
    }

    #[test]
    fn emphasis_marks_are_removed_and_cover_only_the_marked_words() {
        let (text, emphasized) = split_emphasis("a **b c** d");
        assert_eq!(text, "a b c d");
        assert_eq!(emphasized.len(), 1);
        assert_eq!(&text[emphasized[0].clone()], "b c");
        assert!(split_emphasis("plain").1.is_empty());
    }

    #[gpui::test]
    fn steps_fit_and_actions_report_their_window(app: &mut TestAppContext) {
        use LabImportGuide::*;
        for (font, width, height) in [
            (14, 1920, 1080),
            (20, 1920, 1080),
            (48, 1920, 1080),
            (48, 320, 120),
        ] {
            theme::install_test_theme(app, theme::FONT_FAMILY, font);
            let rect = banner_rect(
                PhysicalRect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
                font,
            );
            for stage in [
                AwaitImage,
                AwaitCompass(CompassStep::Copy),
                AwaitCompass(CompassStep::CopyOpenedTab),
                AwaitCompass(CompassStep::OpenFailed),
                AwaitCompass(CompassStep::Invalid),
                Saved { with_compass: true },
                Saved {
                    with_compass: false,
                },
            ] {
                let clicked = Rc::new(Cell::new(None));
                let received = clicked.clone();
                let (_, mut cx) = app.add_window_view(|_, _| Banner {
                    rect,
                    stage,
                    dismiss: Box::new(move |id| received.set(Some(id))),
                });
                cx.simulate_resize(size(px(rect.width as f32), px(rect.height as f32)));
                cx.run_until_parked_with_frame();
                let panel = cx.debug_bounds("lab-import-banner").unwrap();
                let image = cx.debug_bounds("lab-import-image").unwrap();
                let compass = cx.debug_bounds("lab-import-compass").unwrap();
                let action = cx.debug_bounds("lab-import-banner-action").unwrap();
                let instruction = cx.debug_bounds("lab-import-instruction").unwrap();
                let headline = cx.debug_bounds("lab-import-headline").unwrap();
                for bounds in [image, compass, action, headline, instruction] {
                    assert!(
                        bounds.size.width > px(0.)
                            && bounds.size.height > px(0.)
                            && bounds.left() >= panel.left()
                            && bounds.top() >= panel.top()
                            && bounds.right() <= panel.right()
                            && bounds.bottom() <= panel.bottom(),
                        "{stage:?} font={font} {bounds:?} {panel:?}"
                    );
                }
                assert!(image.right() <= compass.left() && compass.right() <= action.left());
                assert!(action.bottom().max(compass.bottom()) <= headline.top());
                assert!(headline.bottom() <= instruction.top());
                let id = cx.update(|window, _| window.window_handle().window_id());
                cx.simulate_click(action.center(), Modifiers::default());
                assert_eq!(clicked.get(), Some(id));
            }
        }
    }
}
