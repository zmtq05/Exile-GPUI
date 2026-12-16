//! 경고·오류 띠와 작은 레벨 표시.

use std::fmt::Display;

use gpui::{Div, div, prelude::*};

use super::super::theme::*;

/// 오버레이 본문 안의 경고 띠.
pub(crate) fn warning_banner(theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .px(theme.px(8., scale))
        .py(theme.px(4., scale))
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(WARNING_BORDER)
        .bg(WARNING_BG)
        .text_size(theme.px(TEXT_MD, scale))
        .text_color(WARNING_TEXT)
}

/// 이름 옆에 붙는 작은 `Lv.{level}`.
pub(crate) fn level_label(level: impl Display, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .text_size(theme.px(TEXT_SM, scale))
        .text_color(MUTED_TEXT)
        .child(format!("Lv.{level}"))
}

/// 설정 창의 경고(`warning`)·오류 띠.
pub(crate) fn settings_notice(warning: bool, theme: &Theme, scale: f32) -> Div {
    let (background, text) = if warning {
        (WARNING_BG, WARNING)
    } else {
        (SETTINGS_ERROR_BACKGROUND, SETTINGS_ERROR)
    };
    div()
        .flex_shrink_0()
        .min_w_0()
        .px(theme.px(10., scale))
        .py(theme.px(6., scale))
        .bg(background)
        .text_color(text)
        .border_l(theme.px(2., scale))
        .border_color(text)
}
