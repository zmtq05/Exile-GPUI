use std::{cell::Cell, rc::Rc, time::Duration};

use exile_core::{
    geometry::PhysicalSize,
    guide::Icon,
    settings::OverlayKind,
    timer::{TimerStatus, format_time},
};
use gpui::{
    Context, Entity, EventEmitter, MouseButton, Pixels, Subscription, Task, Window, div,
    prelude::*, px,
};

use crate::session::VendorBadgeUpdate;

use super::{
    SessionModel,
    drag_handle::{HandleEvent, HitAreas, drag_handle, inner_physical},
    icon_set::IconSet,
    theme::{self, Theme},
    widgets::{self, ButtonKind},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuidePanelEvent {
    ContentSize(PhysicalSize),
    Handle(HandleEvent),
    /// 타이머 버튼을 왼쪽 버튼으로 눌렀다. 캠페인 타이머를 시작하거나 멈춘다.
    ToggleTimer,
    /// 초기화를 확인받은 뒤 타이머 버튼을 한 번 더 눌렀다. 캠페인 타이머와 가이드 진도를
    /// 처음으로 되돌린다.
    ResetTimer,
}

const MAX_WIDTH: f32 = 640.;
/// 타이머 버튼을 우클릭해 붉게 바뀐 뒤 이 시간 안에 한 번 더 눌러야 초기화한다.
pub const RESET_CONFIRM: Duration = Duration::from_secs(3);

struct ResetArm {
    slot: u8,
    completed: bool,
    _expire: Task<()>,
}

pub struct GuidePanel {
    session: Entity<SessionModel>,
    content_size: PhysicalSize,
    vendor_wake: Option<(u32, Task<()>)>,
    areas: Rc<HitAreas>,
    reset_armed: Option<ResetArm>,
    _session_subscription: Subscription,
    _theme_subscription: Subscription,
}

impl EventEmitter<GuidePanelEvent> for GuidePanel {}

impl GuidePanel {
    pub fn new(session: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _session_subscription: cx.observe(&session, |panel: &mut Self, session, cx| {
                let model = session.read(cx);
                let slot = model.session.active_slot();
                let completed = model
                    .session
                    .campaign_timer_display()
                    .is_some_and(|timer| timer.status == TimerStatus::Completed);
                if !panel.armed_for(slot, completed) {
                    panel.reset_armed = None;
                }
                cx.notify();
            }),
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
            session,
            content_size: PhysicalSize::default(),
            vendor_wake: None,
            areas: Rc::default(),
            reset_armed: None,
        }
    }

    pub fn hit_areas(&self) -> Rc<HitAreas> {
        Rc::clone(&self.areas)
    }

    fn armed_for(&self, slot: u8, completed: bool) -> bool {
        self.reset_armed
            .as_ref()
            .is_some_and(|arm| arm.slot == slot && arm.completed == completed)
    }

    fn press_timer(&mut self, button: MouseButton, completed: bool, cx: &mut Context<Self>) {
        if button == MouseButton::Left && completed {
            return;
        }
        let slot = self.session.read(cx).session.active_slot();
        let confirmed = self.armed_for(slot, completed);
        if self.reset_armed.take().is_some() {
            cx.notify();
        }
        if button == MouseButton::Left {
            cx.emit(GuidePanelEvent::ToggleTimer);
            return;
        }
        if confirmed {
            cx.emit(GuidePanelEvent::ResetTimer);
            return;
        }
        let timer = cx.background_executor().timer(RESET_CONFIRM);
        self.reset_armed = Some(ResetArm {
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

fn timer_button(
    status: TimerStatus,
    armed: bool,
    theme: &Theme,
    scale: f32,
) -> gpui::Stateful<gpui::Div> {
    let kind = if armed {
        ButtonKind::DangerConfirm
    } else {
        ButtonKind::Normal
    };
    let mut look = kind.look(
        gpui::Rgba {
            a: 0.,
            ..theme::BONE
        },
        theme::SETTINGS_DISABLED,
    );
    // 완주한 타이머는 왼쪽 버튼에 반응하지 않으므로 누를 수 있어 보이지 않게 한다.
    if status == TimerStatus::Completed {
        look.hover = None;
    }
    let color = if armed { theme::DANGER } else { look.rest.text };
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
        .rounded(theme.px(theme::RADIUS, scale))
        .border(theme::border_width(scale))
        .child(div().flex().w(theme.px(7., scale)).child(glyph));
    // id가 없으면 GPUI가 호버가 바뀌어도 다시 그리지 않는다.
    look.apply(button).id("guide-timer")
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
                    "가이드 파일을 찾지 못했습니다. 설정 > 고급의 사용자 가이드 폴더를 확인하세요",
                )
                .text_color(theme::MUTED_TEXT),
            );
        }
        let marker_width = theme.px(12., scale);
        let mut lines = div().max_w_full().flex().flex_col().items_start().gap(gap);
        // 어느 줄까지 했는지는 모르므로 표시는 모두 같다. 한 줄뿐이면 선택 단계의 `+`만 그린다.
        let marked = step.lines.len() > 1 || step.lines.iter().any(|line| line.optional);
        let sub_indent = if marked { marker_width + gap } else { px(0.) };
        for (index, line) in step.lines.into_iter().enumerate() {
            let marker = marked.then(|| {
                if line.optional {
                    div().text_color(theme::DIM_TEXT).child("+")
                } else {
                    widgets::diamond(false, theme, scale)
                }
            });
            let rich_line = |spans, sub| widgets::rich_line(spans, false, sub, icons, theme, scale);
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
            let completed = match timer.status {
                TimerStatus::Running | TimerStatus::Stopped => false,
                TimerStatus::Completed => true,
            };
            let reset_armed = self.armed_for(model.session.active_slot(), completed);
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
                footer = footer.child(small(color).debug_selector(|| selector.into()).child({
                    let text = format!("{diff:+}레벨");
                    let selector = format!("guide-xp-text:{text}");
                    div().debug_selector(move || selector).child(text)
                }));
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
        let handle_tx = cx.weak_entity();
        footer = footer
            .child(
                drag_handle(
                    &self.areas,
                    theme::DIM_TEXT,
                    theme,
                    scale,
                    move |event, cx| {
                        let _ = handle_tx.update(cx, |_, cx| {
                            cx.emit(GuidePanelEvent::Handle(event));
                        });
                    },
                )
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
                .child(widgets::divider(scale))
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
    }
}
