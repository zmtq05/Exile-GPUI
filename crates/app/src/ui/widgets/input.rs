use gpui::{App, Div, Entity, SharedString, div, prelude::*};

use crate::session::NoticeLevel;

use super::{
    super::{text_input::TextInput, theme::*},
    settings::{invalid_frame, level_frame, settings_field, settings_field_inset},
};

pub(crate) fn input_field(
    input: &Entity<TextInput>,
    placeholder: Option<&'static str>,
    editable: bool,
    scale: f32,
    cx: &App,
) -> Div {
    let theme = cx.global::<Theme>();
    let state = input.read(cx);
    if !editable {
        return state.read_only(placeholder, theme, scale);
    }
    let field = input_with_placeholder(
        input.clone(),
        placeholder.filter(|_| state.text().is_empty()),
        theme,
        scale,
    );
    let invalid = state.note().is_some_and(|note| note.error);
    invalid_frame(field, invalid, theme, scale)
}

/// 목록이 가득 차면 칸을 잠그고 까닭을 칸 안에 적는다. 적던 글이 있으면 지울 수 있게 열어 두고
/// 주의색으로 두른다.
pub(crate) fn limited_input_field(
    input: &Entity<TextInput>,
    placeholder: Option<&'static str>,
    blocked: Option<&'static str>,
    editable: bool,
    scale: f32,
    cx: &App,
) -> Div {
    let blocked = blocked.filter(|_| editable);
    let empty = input.read(cx).text().is_empty();
    let field = input_field(
        input,
        blocked.filter(|_| empty).or(placeholder),
        editable && !(blocked.is_some() && empty),
        scale,
        cx,
    );
    level_frame(
        field,
        (blocked.is_some() && !empty).then_some(NoticeLevel::Warning),
        cx.global::<Theme>(),
        scale,
    )
}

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
                    .text_color(theme.colors.muted_text)
                    .child(placeholder),
            )
        })
}

pub(crate) fn read_only_field(text: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    settings_field(theme, scale)
        .flex_1()
        .min_w_0()
        .text_color(theme.colors.muted_text)
        .child(div().truncate().child(text.into()))
}
