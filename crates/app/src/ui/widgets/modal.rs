use gpui::{App, ClickEvent, Div, Window, div, prelude::*, rgba};

use super::{super::theme::*, controls::keycap_sm, interaction::is_press};

pub(crate) fn modal_frame(
    card: Div,
    backdrop_id: &'static str,
    theme: &Theme,
    scale: f32,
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
                .rounded(theme.radius(Radius::Window, scale))
                .bg(rgba(0x000000aa))
                .id(backdrop_id)
                .debug_selector(move || backdrop_id.into())
                // 누르는 것이 아니라 바깥을 눌러 닫는 막이라 커서와 hover를 바꾸지 않는다.
                .map(|backdrop| {
                    #[allow(clippy::disallowed_methods, reason = "누름이 아닌 배경 막")]
                    backdrop.on_click(move |event, window, cx| {
                        if is_press(event) {
                            dismiss(event, window, cx);
                        }
                    })
                }),
        )
        .child(card)
}

pub(crate) fn modal_card(theme: &Theme, scale: f32) -> Div {
    div()
        .occlude()
        .flex()
        .flex_col()
        .rounded(theme.radius(Radius::Card, scale))
        .border(border_width(scale))
        .border_color(theme.colors.line_strong)
        .bg(theme.colors.settings_box)
}

pub(crate) fn with_esc_keycap(button: Div, theme: &Theme, scale: f32) -> Div {
    button
        .gap(theme.px(5., scale))
        .child(keycap_sm("ESC", theme, scale).text_color(theme.colors.muted_text))
}
