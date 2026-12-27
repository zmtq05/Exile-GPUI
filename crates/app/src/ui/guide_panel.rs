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
    let color = look.rest.text;
    let height = theme.px(9., scale);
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
    let button = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(theme.px(18., scale))
        .h(theme.px(15., scale))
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
        .child(
            div()
                .relative()
                .flex()
                .w(theme.px(7., scale))
                .opacity(icon_opacity)
                .child(glyph),
        );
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
        let xp = model.session.xp_status();
        let next_pob = model.session.next_pob_milestone();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Guide);
        let icons = cx.global::<IconSet>();
        let pad_x = theme.px(10., scale);
        let pad_y = theme.px(8., scale);
        let gap = theme.px(6., scale);
        let upper_width = Rc::new(Cell::new(Pixels::ZERO));
        let footer_width = Rc::new(Cell::new(Pixels::ZERO));
        let mut body = div()
            .flex()
            .flex_col()
            .items_start()
            .w(theme.px(MAX_WIDTH, scale))
            .flex_shrink_0()
            .px(pad_x)
            .pt(pad_y)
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
        let marker_width = theme.px(13., scale);
        let line_height = theme.px(theme::LINE_HEIGHT, scale);
        let stroke = theme::border_width(scale);
        let line_count = step.lines.len();
        let mut lines = div().max_w_full().flex().flex_col().items_start().gap(gap);
        // 어느 줄까지 했는지는 모르므로 표시는 모두 같다. 한 줄뿐이면 선택 단계의 `+`만 그린다.
        let marked = line_count > 1 || step.lines.iter().any(|line| line.optional);
        let sub_indent = if marked { marker_width + gap } else { px(0.) };
        for (index, line) in step.lines.into_iter().enumerate() {
            let marker = marked.then(|| {
                let symbol = if line.optional {
                    widgets::icon(widgets::Icon::Plus, marker_width)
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
                    .when(index + 1 < line_count, |row| {
                        row.child(
                            div()
                                .debug_selector(move || format!("guide-link-{index}"))
                                .absolute()
                                .left((marker_width - stroke) / 2.)
                                .top(theme.px(if line.optional { 18. } else { 15. }, scale))
                                .bottom(theme.px(-4., scale))
                                .w(stroke)
                                .bg(theme.colors.muted_text),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(gap)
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
        let small = |color| {
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .line_height(theme.px(15., scale))
                .text_color(color)
        };
        let mut footer = div().flex().items_center().gap(gap);
        let icon_opacity = if self.areas.pointer_over.get() {
            1.
        } else {
            0.4
        };
        let timer = model.session.campaign_timer_display();
        if let Some(timer) = &timer {
            let color = match timer.status {
                TimerStatus::Running | TimerStatus::Completed => theme.colors.text,
                TimerStatus::Stopped => theme.colors.muted_text,
            };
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
                        theme.colors.text
                    } else {
                        theme.colors.muted_text
                    })
                    .debug_selector(move || format!("guide-campaign-target:{target}:{behind}"))
                    .child(format!("최고 {}", format_time(target))),
                );
            }
        } else {
            footer = footer.child(small(theme.colors.muted_text).child(format!("{}막", step.act)));
        }
        if let Some(status) = xp {
            use exile_core::xp::XpStatus;
            let shown = match status {
                XpStatus::Safe { .. } => None,
                XpStatus::Penalty { safezone_diff, .. } => {
                    Some((theme.colors.warning_text, "guide-xp-badge", safezone_diff))
                }
                XpStatus::UnderleveledNextHigher { safezone_diff, .. } => Some((
                    theme.colors.xp_next_higher_text,
                    "guide-xp-badge-next-higher",
                    safezone_diff,
                )),
            };
            if let Some((color, selector, diff)) = shown.filter(|&(_, _, diff)| diff != 0) {
                footer = footer.child(small(color).debug_selector(|| selector.into()).child({
                    let text = format!("{diff:+}레벨");
                    let selector = format!("guide-xp-text:{text}");
                    div().debug_selector(move || selector).child(text)
                }));
            }
        }
        if let Some(level) = next_pob {
            footer = footer.child(
                small(theme.colors.muted_text)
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
        let handle_tx = cx.weak_entity();
        footer = footer
            .child(
                drag_handle(
                    &self.areas,
                    theme.colors.muted_text,
                    theme,
                    scale,
                    move |event, cx| {
                        let _ = handle_tx.update(cx, |_, cx| {
                            cx.emit(GuidePanelEvent::Handle(event));
                        });
                    },
                )
                .opacity(icon_opacity)
                .debug_selector(|| "guide-drag-handle".into()),
            )
            .on_children_prepainted(move |bounds, window, _| {
                let scale = window.scale_factor();
                let timer = bounds.first().filter(|_| timer_button_shown);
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
            .pt(gap)
            .pb(pad_y)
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
                .child(widgets::divider(theme, scale))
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
