//! Controls for the settings window: buttons, toggles, steppers, key fields and cards.

use super::*;

pub fn settings_button(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let button = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .px(theme.px(8., scale))
        .py(theme.px(2., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .whitespace_nowrap()
        .text_color(if kind == ButtonKind::Primary {
            BONE
        } else {
            kind.colors(FILL, FILL).2
        })
        .when(kind.bold(), |button| button.font_weight(FontWeight::BOLD))
        .child(label.into());
    if kind.interactive() {
        settings_hover(button)
    } else {
        button
    }
}

fn settings_hover(element: Div) -> Div {
    element
        .cursor_pointer()
        .hover(|style| style.bg(FILL_STRONG).text_color(BONE))
}

pub(in crate::ui) fn settings_control(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let (background, border, text, hover) = kind.colors(SETTINGS_BUTTON, SETTINGS_DISABLED);
    let button = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .min_w(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(10., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(border)
        .bg(background)
        .text_color(text)
        .when(kind.bold(), |button| button.font_weight(FontWeight::BOLD))
        .whitespace_nowrap()
        .child(label.into());
    button.when(kind.interactive(), |button| {
        button
            .cursor_pointer()
            .hover(move |style| style.bg(hover).text_color(kind.hover_text()))
    })
}

pub(in crate::ui) fn settings_control_hover(element: Div, selected: bool) -> Div {
    element.cursor_pointer().hover(move |style| {
        style.bg(if selected {
            SETTINGS_SELECTED_HOVER
        } else {
            SETTINGS_CONTROL_HOVER
        })
    })
}

pub(in crate::ui) fn settings_choice(selected: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(theme.px(28., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .border_l(theme.px(2., scale))
        .border_color(if selected {
            SETTINGS_ACCENT
        } else {
            gpui::transparent_black().into()
        })
        .px(theme.px(8., scale))
        .when(selected, |row| {
            row.text_color(SETTINGS_ACCENT_TEXT).bg(SETTINGS_CHOICE)
        })
}

pub(in crate::ui) fn settings_field(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .justify_center()
        .min_h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(SETTINGS_FIELD_PADDING, scale))
        .bg(SETTINGS_INSET)
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(SETTINGS_INSET_BORDER)
}

pub(in crate::ui) fn settings_field_inset(theme: &Theme, scale: f32) -> Pixels {
    theme.px(SETTINGS_FIELD_PADDING, scale) + px(BORDER_WIDTH, scale)
}

pub(in crate::ui) fn settings_toggle(checked: bool, theme: &Theme, scale: f32) -> Div {
    let (background, border, knob) = if checked {
        (ACCENT_BG, SETTINGS_ACCENT, SETTINGS_ACCENT)
    } else {
        (SETTINGS_TOGGLE_OFF, SETTINGS_CONTROL_BORDER, SETTINGS_LABEL)
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .min_h(theme.px(28., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .child(
            div()
                .flex()
                .items_center()
                .when(checked, |track| track.justify_end())
                .w(theme.px(36., scale))
                .h(theme.px(20., scale))
                .rounded_full()
                .border(px(BORDER_WIDTH, scale))
                .border_color(border)
                .p(theme.px(2., scale))
                .bg(background)
                .child(div().size(theme.px(14., scale)).rounded_full().bg(knob)),
        )
}

pub(in crate::ui) fn settings_stepper(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(SETTINGS_CONTROL_BORDER)
        .overflow_hidden()
        .bg(SETTINGS_INSET)
}

pub(in crate::ui) fn settings_stepper_button(
    increase: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let border = px(BORDER_WIDTH, scale);
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(theme.px(28., scale))
        .h(theme.px(26., scale))
        .when(increase, |button| button.border_l(border))
        .when(!increase, |button| button.border_r(border))
        .border_color(SETTINGS_CONTROL_BORDER)
        .bg(if enabled {
            SETTINGS_CONTROL
        } else {
            SETTINGS_DISABLED
        })
        .text_color(if enabled {
            SETTINGS_BODY_TEXT
        } else {
            SETTINGS_DISABLED_TEXT
        })
        .when(enabled, |button| settings_control_hover(button, false))
        .child(if increase { "+" } else { "−" })
}

pub(in crate::ui) fn settings_stepper_value(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(theme.px(60., scale))
        .h(theme.px(26., scale))
}

const SETTINGS_KEY_WIDTH: f32 = 120.;

pub(in crate::ui) fn settings_key(
    label: Option<&str>,
    recording: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let radius = theme.px(SETTINGS_RADIUS, scale);
    let button = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .when(recording || label.is_none(), |button| {
            button.w(theme.px(SETTINGS_KEY_WIDTH, scale))
        })
        .min_h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .rounded(radius)
        .whitespace_nowrap()
        .when(enabled, |button| button.cursor_pointer());
    if recording {
        button
            .px(theme.px(8., scale))
            .border(px(BORDER_WIDTH, scale))
            .border_color(SETTINGS_ACCENT)
            .bg(SETTINGS_SELECTED)
            .text_color(SETTINGS_ACCENT_TEXT)
            .child("키를 누르세요…")
    } else if let Some(label) = label {
        let caps = if label.contains('+') && label != "+" {
            key_combo(label, false, theme, scale).when(!enabled, |combo| combo.opacity(0.55))
        } else {
            settings_keycap(label, enabled, theme, scale)
        };
        button
            .px(theme.px(4., scale))
            .when(enabled, |button| {
                button.hover(|style| style.bg(SETTINGS_CONTROL_HOVER))
            })
            .child(caps.debug_selector(|| format!("settings-keycaps:{label}")))
    } else {
        button
            .px(theme.px(8., scale))
            .border(px(BORDER_WIDTH, scale))
            .border_color(LINE)
            .bg(if enabled {
                SETTINGS_INSET
            } else {
                SETTINGS_DISABLED
            })
            .text_color(DIM_TEXT)
            .when(enabled, |button| {
                button.hover(|style| style.bg(SETTINGS_KEY_BACKGROUND))
            })
            .child("지정 안 함")
    }
}

fn settings_keycap(label: &str, enabled: bool, theme: &Theme, scale: f32) -> Div {
    keycap(label.to_owned(), theme, scale).when(!enabled, |cap| {
        cap.bg(SETTINGS_DISABLED).text_color(SETTINGS_DISABLED_TEXT)
    })
}

pub(in crate::ui) fn settings_gem_choice(
    label: String,
    selected: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(24., scale))
        .px(theme.px(8., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .bg(if selected {
            SETTINGS_SELECTED
        } else {
            SETTINGS_CONTROL
        })
        .border_color(if selected {
            SETTINGS_ACCENT
        } else {
            SETTINGS_CONTROL_BORDER
        })
        .text_color(if selected {
            SETTINGS_ACCENT_TEXT
        } else {
            SETTINGS_BODY_TEXT
        })
        .when(enabled, |button| settings_control_hover(button, selected))
        .child(label)
}

pub(in crate::ui) fn settings_clear(enabled: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(28., scale))
        .px(theme.px(10., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .text_color(if enabled {
            SETTINGS_LABEL
        } else {
            SETTINGS_DISABLED_TEXT
        })
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.bg(SETTINGS_CONTROL_HOVER).text_color(DANGER_TEXT))
        })
        .child("해제")
}

pub(in crate::ui) fn settings_notice(warning: bool, theme: &Theme, scale: f32) -> Div {
    let (background, text) = if warning {
        (SETTINGS_SELECTED, WARNING_TEXT)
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

pub(in crate::ui) fn settings_card(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .px(theme.px(SETTINGS_CARD_PADDING, scale))
        .py(theme.px(4., scale))
        .rounded(theme.px(SETTINGS_CARD_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(SETTINGS_CARD_BORDER)
        .bg(SETTINGS_CARD)
}

pub(in crate::ui) fn settings_card_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .min_h(theme.px(40., scale))
        .py(theme.px(4., scale))
        .justify_center()
}

pub(in crate::ui) fn settings_card_rows(
    rows: impl IntoIterator<Item = Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let mut rows = rows.into_iter().peekable();
    let mut card = settings_card(theme, scale);
    while let Some(row) = rows.next() {
        card = card.child(row.when(rows.peek().is_some(), |row| {
            row.border_b(px(BORDER_WIDTH, scale))
                .border_color(SETTINGS_CARD_RULE)
        }));
    }
    card
}

pub(in crate::ui) fn settings_group(
    label: &'static str,
    card: Div,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(
            section_rule(label, theme, scale)
                .debug_selector(move || format!("settings-group-{label}")),
        )
        .child(card)
}

pub(in crate::ui) fn settings_single_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.px(16., scale))
}

pub(in crate::ui) fn settings_secondary(theme: &Theme, scale: f32) -> Div {
    div()
        .text_color(SETTINGS_LABEL)
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(16., scale))
}
