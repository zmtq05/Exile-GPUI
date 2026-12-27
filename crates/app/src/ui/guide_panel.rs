use std::{cell::Cell, rc::Rc, time::Duration};

use exile_core::{
    geometry::PhysicalSize,
    guide::Icon,
    settings::OverlayKind,
    timer::{TimerStatus, format_time},
};
use gpui::{
    App, Context, Entity, EventEmitter, MouseButton, Pixels, Subscription, Task, Window, div,
    prelude::*, px, relative,
};

use crate::session::VendorBadgeUpdate;

use super::{
    SessionModel,
    drag_handle::{HandleEvent, HitAreas, drag_handle, inner_physical},
    icon_set::IconSet,
    theme::{self, Theme},
    widgets::{self, ButtonKind, HoldConfirm, HoldOwner},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuidePanelEvent {
    ContentSize(PhysicalSize),
    Handle(HandleEvent),
    /// 클릭이 늦게 도착해도 다른 슬롯의 타이머를 바꾸지 않도록 화면 번호를 보낸다.
    ToggleTimer {
        view: u64,
    },
    /// 타이머 버튼을 오른쪽 버튼으로 길게 눌렀다. 캠페인 타이머와 가이드 진도를 처음으로
    /// 되돌린다. `view`는 누를 때 보던 화면의 번호다.
    ResetTimer {
        view: u64,
    },
}

const MAX_WIDTH: f32 = 640.;
const LEVEL_UNIT: &str = "레벨";

struct FooterWidths {
    act: Pixels,
    clock: Pixels,
    xp: Pixels,
}

fn footer_widths(measure: impl Fn(&'static str) -> Pixels) -> FooterWidths {
    // 숫자 고정폭(tnum)을 지원하지 않는 글꼴에서는 8이 가장 넓다는 보장이 없다.
    let digits = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"].map(&measure);
    let widest = digits.into_iter().fold(Pixels::ZERO, Pixels::max);
    let tens = digits[..6].iter().copied().fold(Pixels::ZERO, Pixels::max);
    let minute_or_second = measure(":") + tens + widest;
    FooterWidths {
        act: measure("10막").max(widest + measure("막")).ceil(),
        clock: (widest * 2. + minute_or_second * 2.).ceil(),
        xp: (measure("+").max(measure("-")) + widest * 2.).ceil() + measure(LEVEL_UNIT).ceil(),
    }
}

pub struct GuidePanel {
    session: Entity<SessionModel>,
    content_size: PhysicalSize,
    vendor_wake: Option<(u32, Task<()>)>,
    areas: Rc<HitAreas>,
    /// 누르는 동안의 초기화. 대상은 누를 때의 (화면 번호, 완주 여부)다.
    reset_hold: HoldConfirm<(u64, bool)>,
    game_in_front: Box<dyn Fn(&App) -> bool>,
    _session_subscription: Subscription,
    _theme_subscription: Subscription,
}

impl EventEmitter<GuidePanelEvent> for GuidePanel {}

/// 초기화가 되돌리는 대상. 누르는 동안 달라지면 취소한다.
fn reset_target(model: &SessionModel) -> (u64, bool) {
    let completed = model
        .session
        .campaign_timer_display()
        .is_some_and(|timer| timer.status == TimerStatus::Completed);
    (model.session.view_generation(), completed)
}

struct ResetHint;

impl Render for ResetHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Guide);
        // 툴팁은 루트 뷰 바깥 레이어에서 그려지므로 글꼴을 직접 지정한다.
        widgets::panel(theme, scale)
            .font(theme.font())
            .debug_selector(|| "guide-timer-hint".into())
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .text_color(theme.colors.muted_text)
            .whitespace_nowrap()
            .child(widgets::hint_pair(
                &[widgets::HintInput::Hold(widgets::MousePart::Right)],
                crate::copy::action::RESET,
                theme,
                scale,
            ))
    }
}

impl GuidePanel {
    const RESET_HOLD: HoldOwner<Self, (u64, bool)> = HoldOwner {
        hold: |panel| &mut panel.reset_hold,
        generation: |panel, _| panel.areas.timer_exits.get(),
        button: MouseButton::Right,
        valid: |panel, _, cx| (panel.game_in_front)(cx),
        confirmed: |_, (view, _), _, cx| cx.emit(GuidePanelEvent::ResetTimer { view }),
    };

    pub fn new(session: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _session_subscription: cx.observe(&session, |panel: &mut Self, session, cx| {
                let current = reset_target(session.read(cx));
                if panel
                    .reset_hold
                    .target()
                    .is_some_and(|held| held != current)
                {
                    panel.reset_hold.clear();
                }
                cx.notify();
            }),
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
            session,
            content_size: PhysicalSize::default(),
            vendor_wake: None,
            areas: Rc::default(),
            reset_hold: HoldConfirm::default(),
            game_in_front: Box::new(|_| false),
        }
    }

    pub fn with_game_in_front(mut self, check: impl Fn(&App) -> bool + 'static) -> Self {
        self.game_in_front = Box::new(check);
        self
    }

    pub fn hit_areas(&self) -> Rc<HitAreas> {
        Rc::clone(&self.areas)
    }
}

fn timer_button(
    status: TimerStatus,
    icon_opacity: f32,
    fill: Option<f32>,
    exits: u64,
    theme: &Theme,
    scale: f32,
) -> gpui::Stateful<gpui::Div> {
    let mut look = ButtonKind::Normal.look(widgets::Surface::Overlay.fills(theme));
    // 완주한 타이머는 왼쪽 버튼에 반응하지 않으므로 누를 수 있어 보이지 않게 한다.
    if status == TimerStatus::Completed {
        look.hover = None;
    }
    let side = theme.px(14., scale);
    let glyph = match status {
        TimerStatus::Running => widgets::icon(widgets::Icon::Pause, side),
        TimerStatus::Stopped => {
            widgets::icon(widgets::Icon::Play, side).debug_selector(|| "guide-play".into())
        }
        TimerStatus::Completed => div().size(theme.px(7., scale)).bg(look.rest.text),
    };
    let button = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(theme.px(20., scale))
        .rounded(theme.radius(theme::Radius::Key, scale))
        .relative()
        .overflow_hidden()
        .children(fill.map(|fill| {
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(fill))
                .rounded(theme.radius(theme::Radius::Key, scale))
                .bg(theme.colors.danger_bg)
                .debug_selector(|| "guide-timer-fill".into())
        }))
        .child(glyph.relative().opacity(icon_opacity));
    // id가 없으면 GPUI가 호버가 바뀌어도 다시 그리지 않는다.
    // 커서가 떠난 것을 GPUI가 못 볼 수 있어, 벗어날 때마다 ID를 바꿔 툴팁을 닫는다.
    look.apply(button).id(("guide-timer", exits))
}

impl Render for GuidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        self.reset_hold.expire(self.areas.timer_exits.get());
        if self.reset_hold.is_animating(cx.background_executor().now()) {
            window.request_animation_frame();
        }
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
        let next_pob = model.session.next_pob_milestone();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Guide);
        let icons = cx.global::<IconSet>();
        let pad_x = theme.px(14., scale);
        let gap = theme.px(8., scale);
        let upper_width = Rc::new(Cell::new(Pixels::ZERO));
        let footer_width = Rc::new(Cell::new(Pixels::ZERO));
        let mut body = div()
            .flex()
            .flex_col()
            .items_start()
            .w(theme.px(MAX_WIDTH, scale))
            .flex_shrink_0()
            .px(pad_x)
            .pt(theme.px(12., scale))
            .pb(gap)
            .gap(gap);
        if let Some(warning) = model.session.guide_warning() {
            body = body.child(widgets::warning_banner(warning.as_ref(), theme, scale).max_w_full());
        }
        if model.session.guide_missing() {
            body = body.child(
                widgets::sentence(
                    "가이드 파일을 찾지 못했습니다. 설정 > 고급 설정 > 사용자 가이드 폴더를 확인하세요",
                )
                .text_color(theme.colors.muted_text),
            );
        }
        let marker_width = theme.px(15., scale);
        let marker_gap = theme.px(7., scale);
        let line_height = theme.px(theme::LINE_HEIGHT, scale);
        let stroke = theme::border_width(scale);
        let line_count = step.lines.len();
        let mut lines = div().max_w_full().flex().flex_col().items_start().gap(gap);
        // 어느 줄까지 했는지는 모르므로 표시는 모두 같다. 한 줄뿐이면 선택 단계의 `+`만 그린다.
        let marked = line_count > 1 || step.lines.iter().any(|line| line.optional);
        let sub_indent = if marked {
            marker_width + marker_gap
        } else {
            px(0.)
        };
        // 표시 중심은 첫 줄 가운데다. 점에는 2px 여백을 두고, +는 아이콘 안쪽 여백을 쓴다.
        let link_inset = |optional| theme.px(if optional { 3. } else { 4. }, scale);
        let mut rows = step.lines.into_iter().enumerate().peekable();
        while let Some((index, line)) = rows.next() {
            let marker = marked.then(|| {
                let symbol = if line.optional {
                    widgets::icon(widgets::Icon::Plus, theme.px(13., scale))
                        .debug_selector(move || format!("guide-plus-{index}"))
                        .text_color(theme.colors.muted_text)
                } else {
                    div()
                        .debug_selector(move || format!("guide-dot-{index}"))
                        .size(theme.px(7., scale))
                        .rounded_full()
                        .bg(theme.colors.muted_text)
                };
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(line_height)
                    .child(symbol)
            });
            let rich_line =
                |spans, sub| widgets::rich_line(spans, line.skipped, sub, icons, theme, scale);
            lines = lines.child(
                div()
                    .debug_selector(move || format!("guide-line-{index}"))
                    .relative()
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .when_some(rows.peek(), |row, (_, next)| {
                        row.child(
                            div()
                                .debug_selector(move || format!("guide-link-{index}"))
                                .absolute()
                                .left((marker_width - stroke) / 2.)
                                .top(line_height - link_inset(line.optional))
                                .bottom(-gap - link_inset(next.optional))
                                .w(stroke)
                                .bg(theme.colors.muted_text),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(marker_gap)
                            .children(marker.map(|marker| {
                                marker
                                    .debug_selector(move || format!("guide-marker-{index}"))
                                    .w(marker_width)
                                    .flex_shrink_0()
                            }))
                            .child(rich_line(line.text, false)),
                    )
                    .children(
                        line.sub
                            .into_iter()
                            .map(|spans| rich_line(spans, true).ml(sub_indent)),
                    ),
            );
        }
        body = body.child(lines);
        // 창의 줄 배치 캐시를 사용한다. 더 긴 기록은 자르지 않고 필요한 만큼 늘어난다.
        let font = theme.font();
        let widths = footer_widths(|sample| {
            let mut run = window.text_style().to_run(sample.len());
            run.font = font.clone();
            window
                .text_system()
                .layout_line(sample, theme.px(theme::TEXT_SUB, scale), &[run], None)
                .width
        });
        let small = |color| {
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .line_height(theme.px(15., scale))
                .text_color(color)
        };
        let icon_opacity = if self.areas.pointer_over.get() {
            1.
        } else {
            0.4
        };
        let handle_tx = cx.weak_entity();
        let mut footer = div().flex().items_center().gap(gap).child(
            drag_handle(
                &self.areas,
                theme.colors.text,
                theme,
                scale,
                move |event, cx| {
                    let _ = handle_tx.update(cx, |_, cx| {
                        cx.emit(GuidePanelEvent::Handle(event));
                    });
                },
            )
            .mx(theme.px(-2., scale))
            .my_0()
            .opacity(icon_opacity)
            .debug_selector(|| "guide-drag-handle".into()),
        );
        let timer = model.session.campaign_timer_display();
        if let Some(timer) = &timer {
            let completed = match timer.status {
                TimerStatus::Running | TimerStatus::Stopped => false,
                TimerStatus::Completed => true,
            };
            let view = model.session.view_generation();
            let target = (view, completed);
            let fill = self.reset_hold.fill(target, cx.background_executor().now());
            let button = timer_button(
                timer.status,
                icon_opacity,
                fill,
                self.areas.timer_exits.get(),
                theme,
                scale,
            )
            .debug_selector(|| "guide-timer-button".into())
            .tooltip(|_, cx| cx.new(|_| ResetHint).into())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |panel, _, _, cx| {
                    if panel.reset_hold.clear() {
                        cx.notify();
                    }
                    if !completed {
                        cx.emit(GuidePanelEvent::ToggleTimer { view });
                    }
                }),
            );
            let press = (target, self.areas.timer_exits.get());
            footer = footer.child(widgets::hold_press(
                button,
                Some(press),
                Self::RESET_HOLD,
                cx,
            ));
            let clock = |seconds| {
                div()
                    .min_w(widths.clock)
                    .text_center()
                    .child(format_time(seconds).to_string())
            };
            footer = footer.child(
                small(theme.colors.text)
                    .debug_selector(|| "guide-campaign-timer".into())
                    .flex()
                    .gap(theme.px(3., scale))
                    .child(div().min_w(widths.act).child(timer.act))
                    .child(clock(timer.current))
                    .child("|")
                    .child(clock(timer.total)),
            );
            if let Some(target) = model.session.campaign_target() {
                let behind = timer.total > target;
                footer = footer.child(
                    small(if behind {
                        theme.colors.text
                    } else {
                        theme.colors.muted_text
                    })
                    .debug_selector(move || format!("guide-campaign-target:{target}:{behind}"))
                    .child(format!("최고 {}", format_time(target))),
                );
            }
        } else {
            footer = footer.child(
                small(theme.colors.muted_text)
                    .min_w(widths.act)
                    .child(format!("{}막", step.act)),
            );
        }
        if model.session.guide_xp_penalty_enabled() {
            use exile_core::xp::XpStatus;
            let shown = match model.session.xp_status() {
                None | Some(XpStatus::Safe { .. }) => None,
                Some(XpStatus::Penalty { safezone_diff, .. }) => {
                    Some((theme.colors.warning_text, "guide-xp-badge", safezone_diff))
                }
                Some(XpStatus::UnderleveledNextHigher { safezone_diff, .. }) => Some((
                    theme.colors.xp_next_higher_text,
                    "guide-xp-badge-next-higher",
                    safezone_diff,
                )),
            };
            let slot = div().flex_shrink_0().min_w(widths.xp);
            footer = footer.child(slot.when_some(
                shown.filter(|&(_, _, diff)| diff != 0),
                |slot, (color, selector, diff)| {
                    // 한글과 한 번에 그리면 DirectWrite에서 숫자 고정폭이 풀리는 글꼴이 있다.
                    let amount = format!("{diff:+}");
                    let label = div()
                        .flex()
                        .debug_selector(|| format!("guide-xp-text:{amount}{LEVEL_UNIT}"))
                        .child(
                            div()
                                .debug_selector(|| "guide-xp-amount".into())
                                .child(amount),
                        )
                        .child(
                            div()
                                .debug_selector(|| "guide-xp-unit".into())
                                .child(LEVEL_UNIT),
                        );
                    slot.child(small(color).debug_selector(|| selector.into()).child(label))
                },
            ));
        }
        if let Some(level) = next_pob {
            footer = footer.child(
                small(theme.colors.text)
                    .debug_selector(|| "guide-next-pob".into())
                    .child(format!("PoB Lv.{level}")),
            );
        }
        if let Some(badge) = badge {
            let height = theme.px(14., scale);
            footer = footer.child(
                small(theme.colors.info_text)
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
        footer = footer.on_children_prepainted(move |bounds, window, _| {
            let scale = window.scale_factor();
            let timer = bounds.get(1).filter(|_| timer_button_shown);
            areas.timer.set(timer.map(|&b| inner_physical(b, scale)));
        });
        let measured_upper = upper_width.clone();
        body = body.on_children_prepainted(move |bounds, _, _| {
            let Some(left) = bounds.iter().map(|b| b.left()).reduce(Pixels::min) else {
                return;
            };
            let right = bounds.iter().map(|b| b.right()).fold(left, Pixels::max);
            measured_upper.set(right - left);
        });
        let measured_footer = footer_width.clone();
        let footer_row = div()
            .flex()
            .flex_col()
            .items_start()
            .w(theme.px(MAX_WIDTH, scale))
            .flex_shrink_0()
            .px(pad_x)
            .pb(gap)
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(footer) = bounds.first() {
                    measured_footer.set(footer.size.width);
                }
            })
            .child(footer);
        let view = cx.weak_entity();
        let viewport = widgets::measured_viewport(
            div()
                .flex()
                .flex_col()
                .w_full()
                .flex_shrink_0()
                .child(body)
                .child(footer_row),
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                if f32::from(window.viewport_size().width) * scale <= 1. {
                    return;
                }
                let content_width = upper_width.get().max(footer_width.get()) + pad_x * 2.;
                let border = 2. * theme::BORDER_WIDTH;
                let size = PhysicalSize {
                    width: (f32::from(content_width) * scale + border).ceil() as u32,
                    height: (f32::from(bounds.size.height) * scale + border).ceil() as u32,
                };
                let _ = view.update(cx, |panel, cx| {
                    if size != panel.content_size {
                        panel.content_size = size;
                        cx.emit(GuidePanelEvent::ContentSize(size));
                    }
                });
            },
        );
        widgets::panel_frame(theme, scale)
            .size_full()
            .child(viewport)
            .child(widgets::hold_tracker(Self::RESET_HOLD, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_shift_guide_footer_reserves_proportional_digits_and_both_signs() {
        for (widest, sign) in [('3', '-'), ('9', '+')] {
            let measure = |text: &str| {
                px(text
                    .chars()
                    .map(|c| {
                        if c == widest {
                            9.
                        } else if c == sign {
                            7.
                        } else {
                            4.
                        }
                    })
                    .sum())
            };
            let widths = footer_widths(measure);
            for label in ["3:33:33", "33:33:33", "99:59:59"] {
                assert!(widths.clock >= measure(label), "{label}");
            }
            for label in ["3막", "9막", "10막"] {
                assert!(widths.act >= measure(label), "{label}");
            }
            for label in ["-33레벨", "+99레벨"] {
                assert!(widths.xp >= measure(label), "{label}");
            }
        }
    }
}
