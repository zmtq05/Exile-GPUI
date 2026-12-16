use gpui::{App, ClickEvent, Div, Window, div, prelude::*, rgba};

use super::{super::theme::*, controls::keycap_sm};

pub(crate) fn modal_frame(
    card: Div,
    backdrop_id: &'static str,
    dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x000000aa))
                .id(backdrop_id)
                .debug_selector(move || backdrop_id.into())
                .on_click(dismiss),
        )
        .child(card)
}

pub(crate) fn modal_card(theme: &Theme, scale: f32) -> Div {
    div()
        .occlude()
        .flex()
        .flex_col()
        .rounded(theme.px(PANEL_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(SETTINGS_CONTROL_BORDER)
        .bg(SETTINGS_BACKGROUND)
}

pub(crate) fn with_esc_keycap(button: Div, theme: &Theme, scale: f32) -> Div {
    button
        .gap(theme.px(5., scale))
        .child(keycap_sm("Esc", theme, scale).text_color(DIM_TEXT))
}
