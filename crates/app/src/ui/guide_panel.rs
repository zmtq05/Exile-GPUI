use std::{borrow::Cow, time::Duration};

use exile_core::timer::{TimerStatus, format_time};
use gpui::{Context, Entity, EventEmitter, Subscription, Task, Window, div, prelude::*};

use crate::session::VendorBadgeUpdate;

use super::{
    SessionModel,
    icon_set::IconSet,
    theme::{self, Theme},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuidePanelEvent {
    ContentHeight(u32),
}

pub struct GuidePanel {
    session: Entity<SessionModel>,
    content_height: u32,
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
            content_height: 0,
            vendor_wake: None,
        }
    }
}

impl Render for GuidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let now = exile_platform::hook::tick_ms();
        let badge = self.session.read(cx).session.vendor_badge(now);
        match badge.map(|(_, _, update)| update) {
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
        let theme = cx.global::<Theme>();
        let icons = cx.global::<IconSet>();
        let mut body = theme::padded(div().flex().flex_col(), theme, scale)
            .w_full()
            .flex_shrink_0()
            .gap(theme.px(3., scale));
        if let Some(warning) = model.session.guide_warning() {
            let banner = div().text_color(theme::WARNING);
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
        let bullets = step.lines.len() > 1;
        let indent = theme.px(18., scale);
        let mut first_active = true;
        for line in step.lines {
            let current = first_active && !line.skipped;
            first_active &= line.skipped;
            let rich_line =
                |spans, sub| theme::rich_line(spans, line.skipped, sub, icons, theme, scale);
            let text = rich_line(line.text, false);
            let text = if bullets {
                div()
                    .flex()
                    .items_start()
                    .child(
                        div()
                            .w(indent)
                            .flex_shrink_0()
                            .font_family("Segoe UI Symbol")
                            .text_color(if current {
                                theme::ACCENT_TEXT
                            } else {
                                theme::MUTED_TEXT
                            })
                            .when(line.skipped, |bullet| bullet.opacity(0.55))
                            .child(if line.optional { "+" } else { "◆" }),
                    )
                    .child(text.flex_1())
            } else {
                text
            };
            body = body.child(text).children(
                line.sub
                    .into_iter()
                    .map(|spans| rich_line(spans, true).ml(indent)),
            );
        }
        if let Some(level) = step.recommended_level {
            body = body.child(
                div()
                    .pb(theme.px(3., scale))
                    .text_color(theme::MUTED_TEXT)
                    .child(format!("Lv.{level}")),
            );
        }
        if let Some(timer) = model.session.campaign_timer_display() {
            let color = match timer.status {
                TimerStatus::Running => gpui::rgb(0xFFFFFF),
                TimerStatus::Stopped => theme::MUTED_TEXT,
                TimerStatus::Completed => gpui::rgb(0x00FF00),
            };
            body = body.child(div().whitespace_nowrap().text_color(color).child(format!(
                "{} | {} | {}",
                format_time(timer.total),
                timer.act,
                format_time(timer.current),
            )));
        }
        if let Some((level, opacity, _)) = badge {
            body = body.child(
                div()
                    .self_end()
                    .opacity(opacity)
                    .text_color(theme::MUTED_TEXT)
                    .child(format!("상점 갱신 · Lv.{level}")),
            );
        }
        let view = cx.weak_entity();
        let viewport = div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(body)
            .on_children_prepainted(move |bounds, window, cx| {
                let scale = window.scale_factor();
                if f32::from(window.viewport_size().width) * scale <= 1. {
                    return;
                }
                let height = (f32::from(bounds[0].size.height) * scale + 2. * theme::BORDER_WIDTH)
                    .ceil() as u32;
                let _ = view.update(cx, |panel, cx| {
                    if height != panel.content_height {
                        panel.content_height = height;
                        cx.emit(GuidePanelEvent::ContentHeight(height));
                    }
                });
            });
        theme::panel_frame(theme, scale).size_full().child(viewport)
    }
}
