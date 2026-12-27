use exile_core::settings::OverlayKind;
use gpui::{Div, FontWeight, Window, div, prelude::*};

use crate::ui::{
    map_tracker::clock_label,
    theme::{self, Radius, Theme},
    widgets,
};

pub(super) fn display_card(controls: Div, window: &Window, theme: &Theme, scale: f32) -> Div {
    let sample = theme.for_overlay(OverlayKind::MapTracker);
    let width = sample.px(226., scale);
    let side_by_side = window.viewport_size().width >= width + theme.px(484., scale);
    let half = || div().flex_1().h_full();
    let backdrop = div()
        .absolute()
        .inset_0()
        .flex()
        .child(
            half()
                .bg(theme::PREVIEW_DARK)
                .when_else(
                    side_by_side,
                    |side| side.rounded_l(theme.radius(Radius::Card, scale)),
                    |side| side.rounded_bl(theme.radius(Radius::Card, scale)),
                )
                .debug_selector(|| "settings-preview-dark".into()),
        )
        .child(
            half()
                .bg(theme::PREVIEW_LIGHT)
                .when(!side_by_side, |side| {
                    side.rounded_br(theme.radius(Radius::Card, scale))
                })
                .debug_selector(|| "settings-preview-light".into()),
        );
    let preview = div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .py(sample.px(12., scale))
        .child(backdrop)
        .child(
            widgets::panel(&sample, scale)
                .w(sample.px(134., scale))
                .max_w_full()
                .gap_0()
                .px(sample.px(14., scale))
                .py(sample.px(10., scale))
                .debug_selector(|| "settings-map-preview".into())
                .child(div().font_weight(FontWeight::BOLD).child("견본 사원"))
                .child(clock_label(73, &sample, scale))
                .child(
                    div()
                        .text_size(sample.px(theme::TEXT_SUB, scale))
                        .text_color(sample.colors.muted_text)
                        .child("최고 04:41"),
                ),
        );
    let card = widgets::settings_box(theme, scale).p_0();
    if side_by_side {
        card.flex_row()
            .child(preview.w(width))
            .child(controls.flex_1())
    } else {
        // 좁은 창에서는 설정이 먼저 보여야 글자 크기를 다시 줄일 수 있다.
        card.child(controls).child(preview)
    }
}
