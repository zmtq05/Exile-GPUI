//! 글자 칸(`TextInput`)을 감싸는 모양: 안내 글, 읽기 전용.

use gpui::{Div, Entity, SharedString, div, prelude::*};

use super::{
    super::{text_input::TextInput, theme::*},
    settings::{settings_field, settings_field_inset},
};

/// 남은 폭을 채우는 글자 칸. `placeholder`는 칸이 비었을 때만 넘긴다.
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
                    .text_color(SETTINGS_PLACEHOLDER)
                    .child(placeholder),
            )
        })
}

/// 지금 고칠 수 없는 글자 칸. 값은 한 줄로 잘라 보인다.
pub(crate) fn read_only_field(text: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    settings_field(theme, scale)
        .flex_1()
        .min_w_0()
        .text_color(MUTED_TEXT)
        .child(div().truncate().child(text.into()))
}
