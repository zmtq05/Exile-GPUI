use gpui::{Div, Pixels, Point, Window, anchored, deferred, div, prelude::*};

use super::super::theme::*;

/// 떠 있는 목록이 놓일 곳.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PopupAt {
    /// 누른 자리.
    Pointer(Point<Pixels>),
    /// 이 요소를 둔 자리. [`dropdown`]이 단추 바로 아래에 둔다.
    Here,
}

/// 떠 있는 목록(R10). 다른 줄을 밀지 않고, 가장자리에서는 창 안으로 들어온다. 바깥 클릭과 ESC는
/// 띄운 창이 받는다(설정 창은 `Layer`).
pub(crate) fn popup(
    at: PopupAt,
    panel: Div,
    theme: &Theme,
    scale: f32,
) -> impl IntoElement + use<> {
    let floating = anchored()
        .snap_to_window_with_margin(theme.px(MENU_EDGE_MARGIN, scale))
        .child(panel.occlude());
    // 스크롤 영역에 잘리지 않고 뒤에 그린 줄보다 위에 오게 미뤄 그린다.
    deferred(match at {
        PopupAt::Pointer(position) => floating.position(position),
        PopupAt::Here => floating,
    })
}

/// 떠 있는 목록의 상자. 줄은 `settings_choice`로 그린다.
pub(crate) fn popup_panel(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .p(theme.px(4., scale))
        .rounded(theme.radius(Radius::Control, scale))
        .border(border_width(scale))
        .border_color(theme.colors.line_strong)
        .bg(theme.colors.settings_popup)
        .shadow_lg()
        .overflow_hidden()
}

/// 선택칸 너비로 열되 창 가장자리 여백을 지킨다.
pub(crate) fn select_panel(window: &Window, theme: &Theme, scale: f32) -> Div {
    let viewport = window.viewport_size();
    let margin = theme.px(MENU_EDGE_MARGIN, scale) * 2.;
    popup_panel(theme, scale)
        .w(theme
            .px(SETTINGS_SELECT_WIDTH, scale)
            .min(viewport.width - margin))
        .max_h(viewport.height - margin)
        .bg(theme.colors.settings_control)
}

/// 좁은 설정 행에서는 왼쪽 이름과 간격에 최소 1/3을 남긴다.
pub(crate) fn select_dropdown(
    button: impl IntoElement,
    panel: Option<Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    dropdown(button, panel, theme, scale)
        .w(theme.px(SETTINGS_SELECT_WIDTH, scale))
        .max_w(gpui::relative(2. / 3.))
}

/// 누르면 바로 아래에 `panel`이 뜨는 단추.
pub(crate) fn dropdown(
    button: impl IntoElement,
    panel: Option<Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .child(button)
        .children(panel.map(|panel| {
            div()
                .absolute()
                .top_full()
                .left_0()
                .pt(theme.px(4., scale))
                .child(popup(PopupAt::Here, panel, theme, scale))
        }))
}
