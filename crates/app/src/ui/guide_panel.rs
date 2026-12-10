use std::{borrow::Cow, cell::Cell, rc::Rc, time::Duration};

use exile_core::{
    geometry::PhysicalSize,
    guide::Icon,
    timer::{TimerStatus, format_time},
};
use gpui::{Context, Entity, EventEmitter, Pixels, Subscription, Task, Window, div, prelude::*};

use crate::session::VendorBadgeUpdate;

use super::{
    SessionModel,
    icon_set::IconSet,
    theme::{self, Theme},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuidePanelEvent {
    ContentSize(PhysicalSize),
}

const MAX_WIDTH: f32 = 640.;

pub struct GuidePanel {
    session: Entity<SessionModel>,
    content_size: PhysicalSize,
    vendor_wake: Option<(u32, Task<()>)>,
    _session_subscription: Subscription,
    _theme_subscription: Subscription,
}

impl EventEmitter<GuidePanelEvent> for GuidePanel {}

impl GuidePanel {
    pub fn new(session: Entity<SessionModel>, cx: &mut Context<Self>) -> Self {
        Self {
            _session_subscription: cx.observe(&session, |_, _, cx| cx.notify()),
            _theme_subscription: cx.observe_global::<Theme>(|_, cx| cx.notify()),
            session,
            content_size: PhysicalSize::default(),
            vendor_wake: None,
        }
    }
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
            body = body.child(
                div()
                    .text_color(theme::MUTED_TEXT)
                    .child("PoE2 가이드는 아직 없습니다"),
            );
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
                .text_size(theme.px(11.5, scale))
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
            footer = footer.child(small(color).child(format!(
                "{} {} · {}",
                timer.act,
                format_time(timer.current),
                format_time(timer.total),
            )));
            if let Some(target) = model.session.campaign_target() {
                let behind = timer.total > target;
                footer = footer.child(
                    small(if behind {
                        theme::WARNING_TEXT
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
                    .child(format!("PoB Lv {level}")),
            );
        }
        if let Some(badge) = badge {
            let height = theme.px(14., scale);
            footer = footer.child(
                small(theme::WARNING_TEXT)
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
