use gpui::{App, Div, Entity, SharedString, div, prelude::*};

use super::{
    super::{text_input::TextInput, theme::*},
    settings::{settings_field, settings_field_inset},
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
    input_with_placeholder(
        input.clone(),
        placeholder.filter(|_| state.text().is_empty()),
        theme,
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
