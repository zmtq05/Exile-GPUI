//! A passive, intrinsically sized guide. Measure the body, not the clipped window.
use gpui::{Context, Entity, EventEmitter, Subscription, Window, div, prelude::*};

use super::{
    SessionModel,
    icon_set::IconSet,
    theme::{self, Theme},
};
use crate::session::PatchState;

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
        let icon_size = theme.px(theme::FONT_SIZE * 1.8, scale);
        let gap = theme.px(6., scale);
        let mut body = theme::padded(div().flex().flex_col(), theme, scale)
            .w_full()
            .flex_shrink_0()
            .gap(theme.px(3., scale));
        if matches!(
            model.session.patch_state(),
            PatchState::DifferentMinor { .. }
        ) {
            body = body.child(
                div()
                    .text_color(theme::WARNING)
                    .child("다른 리그의 데이터 팩입니다. 이름과 가이드가 틀릴 수 있습니다."),
            );
        }
        for line in step.lines {
            let indent = icon_size * line.icons.len().max(1) as f32 + gap;
            let mut cells = div()
                .flex()
                .flex_shrink_0()
                .min_w(icon_size)
                .h(icon_size)
                .when(line.skipped, |cells| cells.opacity(0.55));
            for icon in line.icons {
                cells = cells.child(div().size(icon_size).children(icons.image(icon, icon_size)));
            }
            body = body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(gap)
                        .child(cells)
                        .child(theme::rich_line(line.text, line.skipped, theme, scale).flex_1()),
                )
                .children(
                    line.sub
                        .into_iter()
                        .map(|sub| theme::rich_line(sub, line.skipped, theme, scale).ml(indent)),
                );
        }
        if let Some(level) = step.recommended_level {
            body = body.child(
                div()
                    .ml(icon_size + gap)
                    .text_color(theme::MUTED_TEXT)
                    .child(format!("권장 레벨: {level}")),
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
