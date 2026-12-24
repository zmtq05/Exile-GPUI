use gpui::{Div, Entity, SharedString, div, prelude::*};

use super::{
    super::{keep_all::keep_all, text_input::TextInput, theme::*},
    settings::{settings_field, settings_field_inset},
};

pub(crate) fn input_with_placeholder(
    input: Entity<TextInput>,
    placeholder: Option<&'static str>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let inset = settings_field_inset(theme, scale);
    div()
        .relative()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .child(div().flex().flex_1().min_w_0().child(input))
        .when_some(placeholder, |field, placeholder| {
            field.child(
                div()
                    .absolute()
                    .left(inset)
                    .right(inset)
                    .truncate()
                    .debug_selector(move || format!("placeholder:{placeholder}"))
                    .text_color(SETTINGS_PLACEHOLDER)
                    .child(placeholder),
            )
        })
}

pub(crate) fn read_only_field(text: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    settings_field(theme, scale)
        .flex_1()
        .min_w_0()
        .text_color(MUTED_TEXT)
        .child(div().truncate().child(text.into()))
}

/// 고칠 수 없는 여러 줄 글. 긴 줄은 접는다.
pub(crate) fn read_only_lines(
    lines: impl IntoIterator<Item = String>,
    theme: &Theme,
    scale: f32,
) -> Div {
    settings_field(theme, scale)
        .flex_1()
        .min_w_0()
        .py(theme.px(SETTINGS_FIELD_PADDING, scale))
        .text_color(MUTED_TEXT)
        .children(lines.into_iter().map(|line| {
            // 빈 글은 높이가 없어 빈 줄이 사라진다.
            div().child(if line.is_empty() {
                SharedString::from(" ")
            } else {
                keep_all(&line)
            })
        }))
}
