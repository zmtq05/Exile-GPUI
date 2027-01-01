use exile_core::settings::OverlayKind;
use gpui::{App, Context, Div, Entity, Render, Stateful, Window, prelude::*};

use super::{super::theme::*, panel};

pub(crate) trait HoverHint: 'static {
    const OVERLAY: Option<OverlayKind>;

    fn render_hint(&self, panel: Div, theme: &Theme, window: &mut Window, cx: &mut App) -> Div;
}

pub(crate) struct HintView<H>(pub(crate) H);

impl<H: HoverHint> Render for HintView<H> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let theme = match H::OVERLAY {
            Some(kind) => theme.for_overlay(kind),
            None => theme.clone(),
        };
        let scale = window.scale_factor();
        // 툴팁은 창의 뿌리 바깥에 그려져 글꼴을 물려받지 않는다.
        let panel = panel(&theme, scale)
            .font(theme.font())
            .text_size(theme.px(TEXT_SUB, scale));
        self.0.render_hint(panel, &theme, window, cx)
    }
}

pub(crate) trait Hinted: Sized {
    fn hover_hint<H: HoverHint>(self, build: impl Fn(&mut App) -> H + 'static) -> Self;

    fn live_hover_hint<H: HoverHint>(self, view: Entity<HintView<H>>) -> Self;
}

#[allow(clippy::disallowed_methods, reason = "툴팁의 모양을 정하는 한 곳")]
impl Hinted for Stateful<Div> {
    fn hover_hint<H: HoverHint>(self, build: impl Fn(&mut App) -> H + 'static) -> Self {
        self.tooltip(move |_, cx| {
            let hint = build(cx);
            cx.new(|_| HintView(hint)).into()
        })
    }

    fn live_hover_hint<H: HoverHint>(self, view: Entity<HintView<H>>) -> Self {
        self.tooltip(move |_, _| view.clone().into())
    }
}
