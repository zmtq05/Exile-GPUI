use std::{borrow::Cow, cell::Cell, rc::Rc, time::Duration};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, PhysicalSize},
    guide::Icon,
    timer::{TimerStatus, format_time},
};
use gpui::{
    Context, Entity, EventEmitter, MouseButton, Pixels, Subscription, Task, Window, div, prelude::*,
};

use crate::session::VendorBadgeUpdate;

use super::{
    SessionModel,
    icon_set::IconSet,
    theme::{self, Theme},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuidePanelEvent {
    ContentSize(PhysicalSize),
    /// 손잡이를 왼쪽 버튼으로 눌렀다. 화면 물리 좌표다.
    DragStart(PhysicalPoint),
    /// 손잡이를 오른쪽 버튼으로 눌렀다. 저장한 위치를 지운다.
    ResetPosition,
    /// 타이머 버튼을 왼쪽 버튼으로 눌렀다. 캠페인 타이머를 시작하거나 멈춘다.
    ToggleTimer,
    /// 초기화를 확인받은 뒤 타이머 버튼을 한 번 더 눌렀다. 캠페인 타이머와 가이드 진도를
    /// 처음으로 되돌린다.
    ResetTimer,
}

/// 가이드 창에서 클릭을 받는 부분들의 창 안 물리 픽셀 영역. 가이드 창은 평소 클릭이
/// 게임으로 통과하므로 조정자가 커서가 이 영역 중 하나에 올라올 때만 창이 클릭을 받게 바꾼다.
#[derive(Debug, Default)]
pub struct HitAreas {
    /// 이동 손잡이.
    pub grip: Cell<Option<PhysicalRect>>,
    /// 타이머 버튼. 타이머가 꺼져 있으면 None.
    pub timer: Cell<Option<PhysicalRect>>,
}

impl HitAreas {
    pub fn iter(&self) -> impl Iterator<Item = PhysicalRect> {
        [self.grip.get(), self.timer.get()].into_iter().flatten()
    }
}

pub type GuideHitAreas = Rc<HitAreas>;

/// GPUI 영역을 물리 픽셀로 바꾼다. 안쪽으로 반올림해 GPUI가 누름을 받는 영역을 넘지 않게 한다.
fn inner_physical(bounds: gpui::Bounds<Pixels>, scale: f32) -> PhysicalRect {
    let left = (f32::from(bounds.left()) * scale).ceil();
    let top = (f32::from(bounds.top()) * scale).ceil();
    let right = (f32::from(bounds.right()) * scale).floor();
    let bottom = (f32::from(bounds.bottom()) * scale).floor();
    PhysicalRect {
        x: left as i32,
        y: top as i32,
        width: (right - left).max(0.) as u32,
        height: (bottom - top).max(0.) as u32,
    }
}

const MAX_WIDTH: f32 = 640.;
/// 타이머 버튼을 우클릭해 붉게 바뀐 뒤 이 시간 안에 한 번 더 눌러야 초기화한다.
pub const RESET_CONFIRM: Duration = Duration::from_secs(3);

/// 초기화 확인을 띄운 입력. 같은 버튼으로, 같은 슬롯의 같은 타이머 상태에서 다시
/// 눌러야만 초기화한다.
struct ResetArm {
    button: MouseButton,
    slot: u8,
    completed: bool,
    _expire: Task<()>,
}

pub struct GuidePanel {
    session: Entity<SessionModel>,
    content_size: PhysicalSize,
    vendor_wake: Option<(u32, Task<()>)>,
    areas: GuideHitAreas,
    /// 초기화를 기다리는 동안 있다. 시간이 지나면 스스로 지운다.
    reset_armed: Option<ResetArm>,
    _session_subscription: Subscription,
    _theme_subscription: Subscription,
}

impl EventEmitter<GuidePanelEvent> for GuidePanel {}

impl GuidePanel {
    pub fn new(session: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _session_subscription: cx.observe(&session, |panel: &mut Self, session, cx| {
                // 슬롯을 바꾸거나 타이머가 끝나면 확인을 거둔다. 돌아와도 되살아나지 않는다.
                let model = session.read(cx);
                let slot = model.session.active_slot();
                let completed = model
                    .session
                    .campaign_timer_display()
                    .is_some_and(|timer| timer.status == TimerStatus::Completed);
                if panel.armed_for(slot, completed).is_none() {
                    panel.reset_armed = None;
                }
                cx.notify();
            }),
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
            session,
            content_size: PhysicalSize::default(),
            vendor_wake: None,
            areas: GuideHitAreas::default(),
            reset_armed: None,
        }
    }

    pub fn hit_areas(&self) -> GuideHitAreas {
        Rc::clone(&self.areas)
    }

    /// 타이머 버튼을 눌렀다. 초기화는 타이머와 가이드 진도를 함께 지우므로 우클릭(끝난
    /// 타이머는 아무 클릭)으로 먼저 버튼을 붉게 바꾸고, 정해진 시간 안에 한 번 더 눌러야 한다.
    /// 지금 슬롯·타이머 상태에서 초기화 확인이 떠 있는지.
    fn armed_for(&self, slot: u8, completed: bool) -> Option<MouseButton> {
        self.reset_armed
            .as_ref()
            .filter(|arm| arm.slot == slot && arm.completed == completed)
            .map(|arm| arm.button)
    }

    fn press_timer(&mut self, button: MouseButton, completed: bool, cx: &mut Context<Self>) {
        let slot = self.session.read(cx).session.active_slot();
        let confirmed = self.armed_for(slot, completed) == Some(button);
        // 다른 버튼이나 다른 슬롯·상태의 누름은 확인을 거두고 평소대로 처리한다.
        if self.reset_armed.take().is_some() {
            cx.notify();
        }
        if confirmed {
            cx.emit(GuidePanelEvent::ResetTimer);
            return;
        }
        if button == MouseButton::Left && !completed {
            cx.emit(GuidePanelEvent::ToggleTimer);
            return;
        }
        let timer = cx.background_executor().timer(RESET_CONFIRM);
        self.reset_armed = Some(ResetArm {
            button,
            slot,
            completed,
            _expire: cx.spawn(async move |panel, cx| {
                timer.await;
                let _ = panel.update(cx, |panel, cx| {
                    panel.reset_armed = None;
                    cx.notify();
                });
            }),
        });
        cx.notify();
    }
}

/// 점 여섯 개(2열×3행)로 그린 이동 손잡이. 글꼴에 기대지 않는다.
/// 점 묶음 높이를 바닥줄 글자의 대문자 높이(글꼴 크기의 약 0.64)에 맞추고,
/// 누르기 쉽게 둔 좌우 여백은 음수 바깥 여백으로 상쇄해 글자 사이 간격과 같게 보이게 한다.
fn grip(theme: &Theme, scale: f32) -> gpui::Div {
    let dot = theme.px(2., scale);
    let row_gap = theme.px(1.5, scale);
    let pad_x = theme.px(5., scale);
    let column = || {
        div()
            .flex()
            .flex_col()
            .gap(row_gap)
            .children((0..3).map(|_| div().size(dot).bg(theme::DIM_TEXT)))
    };
    div()
        .flex()
        .gap(dot)
        .px(pad_x)
        .ml(-pad_x)
        // 글자 대문자 높이의 가운데는 줄 상자 가운데보다 조금 아래라 점 묶음을 1px 내린다.
        .pt(theme.px(4., scale))
        .pb(theme.px(2., scale))
        .child(column())
        .child(column())
}

/// 타이머 버튼. 멈춰 있으면 재생 삼각형, 도는 중이면 일시정지 막대 두 개, 끝났으면
/// 정지 사각형을 그린다. 초기화를 기다리는 동안은 붉게 그린다. 글꼴에 기대지 않는다. 크기와 여백은 이동 손잡이와 같게 맞춰
/// 기호 높이가 바닥줄 글자의 대문자 높이와 같다.
fn timer_button(status: TimerStatus, armed: bool, theme: &Theme, scale: f32) -> gpui::Div {
    // 초기화를 기다리는 동안 붉게 그려 한 번 더 누르면 지워진다는 것을 알린다.
    let color = if armed {
        theme::DANGER
    } else {
        theme::DIM_TEXT
    };
    let height = theme.px(9., scale);
    let pad_x = theme.px(5., scale);
    let glyph = match status {
        TimerStatus::Running => {
            let bar = || div().w(theme.px(2.5, scale)).h(height).bg(color);
            div()
                .flex()
                .gap(theme.px(2., scale))
                .child(bar())
                .child(bar())
                .into_any_element()
        }
        TimerStatus::Completed => div()
            .flex()
            .items_center()
            .h(height)
            .child(div().size(theme.px(7., scale)).bg(color))
            .into_any_element(),
        TimerStatus::Stopped => gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let mut path = gpui::PathBuilder::fill();
                path.move_to(bounds.origin);
                path.line_to(bounds.bottom_left());
                path.line_to(gpui::point(
                    bounds.right(),
                    bounds.top() + bounds.size.height / 2.,
                ));
                path.close();
                match path.build() {
                    Ok(path) => window.paint_path(path, color),
                    Err(error) => log::warn!("타이머 버튼을 그리지 못했습니다: {error}"),
                }
            },
        )
        .w(theme.px(7., scale))
        .h(height)
        .into_any_element(),
    };
    div()
        .flex()
        .px(pad_x)
        .mx(-pad_x)
        // 손잡이와 같이 대문자 높이의 가운데에 맞춘다.
        .pt(theme.px(4., scale))
        .pb(theme.px(2., scale))
        // 두 모양의 폭을 같게 두어 누를 때 옆 글자가 움직이지 않게 한다.
        .child(div().flex().w(theme.px(7., scale)).child(glyph))
}

impl Render for GuidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let now = exile_platform::hook::tick_ms();
        let badge = self.session.read(cx).session.vendor_badge(now);
        match badge.map(|badge| badge.update) {
            Some(VendorBadgeUpdate::WakeAt(deadline)) => {
                if self
                    .vendor_wake
                    .as_ref()
                    .is_none_or(|(pending, _)| *pending != deadline)
                {
                    let delay = Duration::from_millis(u64::from(deadline.wrapping_sub(now)));
                    let timer = cx.background_executor().timer(delay);
                    let task = cx.spawn(async move |panel, cx| {
                        timer.await;
                        let _ = panel.update(cx, |panel, cx| {
                            panel.vendor_wake = None;
                            cx.notify();
                        });
                    });
                    self.vendor_wake = Some((deadline, task));
                }
            }
            update => {
                self.vendor_wake = None;
                if update == Some(VendorBadgeUpdate::Animate) {
                    window.request_animation_frame();
                }
            }
        }
        let model = self.session.read(cx);
        let step = model.session.displayed();
        let xp = model.session.xp_status();
        let next_pob = model.session.next_pob_milestone();
        let theme = cx.global::<Theme>();
        let icons = cx.global::<IconSet>();
        let pad_x = theme.px(10., scale);
        let content_width = Rc::new(Cell::new(Pixels::ZERO));
        let mut body = div()
            .flex()
            .flex_col()
            .items_start()
            .w(theme.px(MAX_WIDTH, scale))
            .flex_shrink_0()
            .px(pad_x)
            .py(theme.px(8., scale))
            .gap(theme.px(6., scale));
        if let Some(warning) = model.session.guide_warning() {
            let banner = div()
                .max_w_full()
                .px(theme.px(8., scale))
                .py(theme.px(2., scale))
                .rounded(theme.px(theme::RADIUS, scale))
                .bg(theme::WARNING_BG)
                .border(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::WARNING_BORDER)
                .text_color(theme::WARNING_TEXT);
            body = body.child(match warning {
                Cow::Borrowed(text) => banner.child(text),
                Cow::Owned(text) => banner.child(text),
            });
        }
        if model.session.guide_missing() {
            body = body.child(div().text_color(theme::MUTED_TEXT).child(
                "가이드 파일을 찾지 못했습니다. 설정 > 고급의 사용자 가이드 폴더를 확인하세요",
            ));
        }
        let gap = theme.px(6., scale);
        let marker_width = theme.px(12., scale);
        let mut lines = div().max_w_full().flex().flex_col().items_start().gap(gap);
        let mut first = true;
        for (index, line) in step.lines.into_iter().enumerate() {
            let current = !line.skipped && first;
            first &= line.skipped;
            let marker = if line.optional {
                div()
                    .text_color(if current {
                        theme::ACCENT
                    } else {
                        theme::DIM_TEXT
                    })
                    .child("+")
            } else {
                theme::diamond(current, theme, scale)
            };
            let rich_line = |spans, sub| theme::rich_line(spans, false, sub, icons, theme, scale);
            lines = lines.child(
                div()
                    .debug_selector(move || format!("guide-line-{index}"))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .when(line.skipped, |card| card.opacity(0.55))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(gap)
                            .child(
                                marker
                                    .w(marker_width)
                                    .flex_shrink_0()
                                    .when(current, |marker| {
                                        marker.debug_selector(|| "guide-line-current".into())
                                    }),
                            )
                            .child(rich_line(line.text, false)),
                    )
                    .children(
                        line.sub
                            .into_iter()
                            .map(|spans| rich_line(spans, true).ml(marker_width + gap)),
                    ),
            );
        }
        body = body.child(lines);
        let small = |color| {
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(theme.px(theme::TEXT_MD, scale))
                .line_height(theme.px(15., scale))
                .text_color(color)
        };
        let mut footer = div().flex().items_center().gap(gap);
        let timer = model.session.campaign_timer_display();
        if let Some(timer) = &timer {
            let color = match timer.status {
                TimerStatus::Running | TimerStatus::Completed => theme::BONE,
                TimerStatus::Stopped => theme::MUTED_TEXT,
            };
            // 끝난 타이머는 다시 시작할 수 없으니 왼쪽 클릭도 초기화 확인을 띄운다.
            let completed = match timer.status {
                TimerStatus::Running | TimerStatus::Stopped => false,
                TimerStatus::Completed => true,
            };
            let reset_armed = self
                .armed_for(model.session.active_slot(), completed)
                .is_some();
            let mut button = timer_button(timer.status, reset_armed, theme, scale)
                .debug_selector(move || format!("guide-timer-button:{reset_armed}"));
            for mouse in [MouseButton::Left, MouseButton::Right] {
                let tx = cx.weak_entity();
                button = button.on_mouse_down(mouse, move |_, _, cx| {
                    let _ = tx.update(cx, |panel, cx| panel.press_timer(mouse, completed, cx));
                });
            }
            footer = footer.child(button);
            footer = footer.child(
                small(color)
                    .debug_selector(|| "guide-campaign-timer".into())
                    .child(format!(
                        "{} {} | {}",
                        timer.act,
                        format_time(timer.current),
                        format_time(timer.total),
                    )),
            );
            if let Some(target) = model.session.campaign_target() {
                let behind = timer.total > target;
                footer = footer.child(
                    small(if behind {
                        theme::TEXT
                    } else {
                        theme::MUTED_TEXT
                    })
                    .debug_selector(move || format!("guide-campaign-target:{target}:{behind}"))
                    .child(format!("최고 {}", format_time(target))),
                );
            }
        } else {
            footer = footer.child(small(theme::MUTED_TEXT).child(format!("{}막", step.act)));
        }
        if let Some(status) = xp {
            use exile_core::xp::XpStatus;
            let shown = match status {
                XpStatus::Safe { .. } => None,
                XpStatus::Penalty { safezone_diff, .. } => {
                    Some((theme::WARNING_TEXT, "guide-xp-badge", safezone_diff))
                }
                XpStatus::UnderleveledNextHigher { safezone_diff, .. } => Some((
                    theme::XP_NEXT_HIGHER_TEXT,
                    "guide-xp-badge-next-higher",
                    safezone_diff,
                )),
            };
            if let Some((color, selector, diff)) = shown.filter(|&(_, _, diff)| diff != 0) {
                footer = footer.child(
                    small(color)
                        .debug_selector(|| selector.into())
                        .child(format!("{diff:+}")),
                );
            }
        }
        if let Some(level) = next_pob {
            footer = footer.child(
                small(theme::BODY_TEXT)
                    .debug_selector(|| "guide-next-pob".into())
                    .child(format!("PoB Lv.{level}")),
            );
        }
        if let Some(badge) = badge {
            let height = theme.px(14., scale);
            footer = footer.child(
                small(theme::INFO_TEXT)
                    .debug_selector(|| "guide-vendor-badge".into())
                    .flex()
                    .items_center()
                    .gap(theme.px(2., scale))
                    .opacity(badge.opacity)
                    .child(icons.inline(Icon::Buy, height).map_or_else(
                        || div().child("¤").into_any_element(),
                        |icon| icon.into_any_element(),
                    ))
                    .child(badge.level.to_string()),
            );
        }
        let areas = Rc::clone(&self.areas);
        let timer_button_shown = timer.is_some();
        let grip_tx = cx.weak_entity();
        let reset_tx = cx.weak_entity();
        footer = footer
            .child(
                grip(theme, scale)
                    .debug_selector(|| "guide-drag-handle".into())
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        if let Some(point) = exile_platform::mouse_pos::cursor_physical() {
                            let _ = grip_tx.update(cx, |_, cx| {
                                cx.emit(GuidePanelEvent::DragStart(point));
                            });
                        }
                    })
                    .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                        let _ = reset_tx.update(cx, |_, cx| {
                            cx.emit(GuidePanelEvent::ResetPosition);
                        });
                    }),
            )
            .on_children_prepainted(move |bounds, window, _| {
                let scale = window.scale_factor();
                // 타이머 버튼은 바닥줄 첫 칸, 손잡이는 마지막 칸이다.
                let timer = bounds.first().filter(|_| timer_button_shown);
                areas.timer.set(timer.map(|&b| inner_physical(b, scale)));
                areas
                    .grip
                    .set(bounds.last().map(|&b| inner_physical(b, scale)));
            });
        body = body
            .child(
                div()
                    .w_full()
                    .h(theme::px(theme::BORDER_WIDTH, scale))
                    .bg(theme::LINE),
            )
            .child(footer);
        let measured = content_width.clone();
        body = body.on_children_prepainted(move |bounds, _, _| {
            let Some(left) = bounds.iter().map(|b| b.left()).reduce(Pixels::min) else {
                return;
            };
            let separator = bounds.len() - 2;
            let right = bounds
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != separator)
                .map(|(_, b)| b.right())
                .fold(left, Pixels::max);
            measured.set(right - left + pad_x * 2.);
        });
        let view = cx.weak_entity();
        let viewport = div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(div().flex().flex_col().w_full().flex_shrink_0().child(body))
            .on_children_prepainted(move |bounds, window, cx| {
                let scale = window.scale_factor();
                if f32::from(window.viewport_size().width) * scale <= 1. {
                    return;
                }
                let border = 2. * theme::BORDER_WIDTH;
                let size = PhysicalSize {
                    width: (f32::from(content_width.get()) * scale + border).ceil() as u32,
                    height: (f32::from(bounds[0].size.height) * scale + border).ceil() as u32,
                };
                let _ = view.update(cx, |panel, cx| {
                    if size != panel.content_size {
                        panel.content_size = size;
                        cx.emit(GuidePanelEvent::ContentSize(size));
                    }
                });
            });
        theme::panel_frame(theme, scale).size_full().child(viewport)
    }
}
