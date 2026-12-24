use std::fmt::Display;

use gpui::{Div, div, prelude::*};

use super::super::{keep_all::keep_all, theme::*};

pub(crate) fn warning_banner(text: impl AsRef<str>, theme: &Theme, scale: f32) -> Div {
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
        .child(keep_all(text.as_ref()))
}

pub(crate) fn level_label(level: impl Display, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .text_size(theme.px(TEXT_SM, scale))
        .text_color(MUTED_TEXT)
        .child(format!("Lv.{level}"))
}

pub(crate) fn settings_notice(
    warning: bool,
    text: impl AsRef<str>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let (background, color) = if warning {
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
        .text_color(color)
        .border_l(theme.px(2., scale))
        .border_color(color)
        .child(div().flex_1().min_w_0().child(keep_all(text.as_ref())))
}
