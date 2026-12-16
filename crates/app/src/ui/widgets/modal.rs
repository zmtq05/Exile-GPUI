//! 창 안에 뜨는 모달: 어두운 배경 막, 가운데 카드, Esc 표시가 붙은 버튼.

use gpui::{App, ClickEvent, Div, Window, div, prelude::*, rgba};

use super::{super::theme::*, controls::keycap_sm};

/// 배경 막 위 가운데에 `card`를 놓는다. 막을 누르면 `dismiss`를 부르므로, 받을 클릭은 부르는 쪽이
/// `is_left_click`이나 `is_action_click`으로 거른다.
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

/// 모달 카드의 바탕과 테두리. 크기와 안쪽 여백은 부르는 쪽이 정한다.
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

/// Esc로도 되는 버튼에 키 모양을 붙인다.
pub(crate) fn with_esc_keycap(button: Div, theme: &Theme, scale: f32) -> Div {
    button
        .gap(theme.px(5., scale))
        .child(keycap_sm("Esc", theme, scale).text_color(DIM_TEXT))
}
