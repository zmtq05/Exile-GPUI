//! A passive, intrinsically sized guide. Measure the body, not the clipped window.
use std::borrow::Cow;

use exile_core::timer::{TimerStatus, format_time};
use gpui::{Context, Entity, EventEmitter, Subscription, Window, div, prelude::*};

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
        }
    }
}

impl Render for GuidePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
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
        let indent = theme.px(14., scale);
        for line in step.lines {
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
        let view = cx.weak_entity();
        let viewport = div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(body)
            .on_children_prepainted(move |bounds, window, cx| {
                let scale = window.scale_factor();
                // hide() shrinks the native window to 1×1. That is not the guide's wrap width.
                if f32::from(window.viewport_size().width) * scale <= 1. {
                    return;
                }
                // The measured child includes padding, but not the fixed frame's two borders.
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
