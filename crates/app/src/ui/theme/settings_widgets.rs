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
        .rounded(theme.px(CONTROL_RADIUS, scale))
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
        .relative()
        .flex()
        .items_center()
        .min_h(theme.px(28., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .px(theme.px(8., scale))
        .when(selected, |row| {
            selected_label(row.bg(SETTINGS_CHOICE)).child(selection_rail(scale))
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
                .rounded(theme.px(RADIUS, scale))
                .border(px(BORDER_WIDTH, scale))
                .border_color(border)
                .p(theme.px(2., scale))
                .bg(background)
                .child(
                    div()
                        .size(theme.px(14., scale))
                        .rounded(theme.px(RADIUS, scale))
                        .bg(knob),
                ),
        )
}

pub(in crate::ui) fn settings_stepper(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(theme.px(RADIUS, scale))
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
        .child(if increase { glyph::PLUS } else { glyph::MINUS })
}

pub(in crate::ui) fn settings_stepper_value(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(theme.px(60., scale))
        .h(theme.px(26., scale))
}

const SETTINGS_KEY_MIN_WIDTH: f32 = 120.;

pub(in crate::ui) fn settings_key(
    label: Option<&str>,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let button = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .min_w(theme.px(SETTINGS_KEY_MIN_WIDTH, scale))
        .min_h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(8., scale))
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(LINE)
        .bg(if enabled {
            SETTINGS_INSET
        } else {
            SETTINGS_DISABLED
        })
        .whitespace_nowrap()
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.bg(SETTINGS_CONTROL_HOVER))
        });
    if let Some(label) = label {
        let caps = if label.contains('+') && label != "+" {
            key_combo(label, false, theme, scale).when(!enabled, |combo| combo.opacity(0.55))
        } else {
            settings_keycap(label, enabled, theme, scale)
        };
        button.child(caps.debug_selector(|| format!("settings-keycaps:{label}")))
    } else {
        button
            .text_color(if enabled {
                SETTINGS_LABEL
            } else {
                SETTINGS_DISABLED_TEXT
            })
            .child("미지정")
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
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .bg(if selected {
            ACCENT_BG
        } else {
            SETTINGS_CONTROL
        })
        .border_color(if selected {
            ACCENT_BORDER
        } else {
            SETTINGS_CONTROL_BORDER
        })
        .text_color(SETTINGS_BODY_TEXT)
        .when(selected, selected_label)
        .when(enabled, |button| {
            if selected {
                button.cursor_pointer()
            } else {
                settings_control_hover(button, false)
            }
        })
        .child(label)
}

pub(in crate::ui) fn settings_notice(warning: bool, theme: &Theme, scale: f32) -> Div {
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

pub(in crate::ui) fn settings_card(_theme: &Theme, _scale: f32) -> Div {
    // Opus Ledger: flat open ledger rows separated by 1px rules (no redundant card box borders).
    div().flex().flex_col().min_w_0()
}

pub(in crate::ui) fn settings_card_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .min_h(theme.px(38., scale))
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
            row.border_b(px(BORDER_WIDTH, scale)).border_color(LINE)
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

type SetSlider = std::rc::Rc<dyn Fn(Pixels, &mut gpui::Window, &mut gpui::App)>;
pub(in crate::ui) struct SliderDrag(SetSlider);
impl SliderDrag {
    pub(in crate::ui) fn update(&self, window: &mut gpui::Window, cx: &mut gpui::App) {
        (self.0)(window.mouse_position().x, window, cx);
    }
}

fn slider_value(fraction: f32, min: u32, step: u32) -> u32 {
    let offset = fraction.clamp(0., 1.) * (100 - min) as f32;
    (min + (offset / step as f32).round() as u32 * step).min(100)
}

pub(in crate::ui) fn percent_slider(
    id: &'static str,
    value: u32,
    min: u32,
    step: u32,
    theme: &Theme,
    scale: f32,
    change: impl Fn(&u32, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Div {
    use std::rc::Rc;
    let track = Rc::new(std::cell::Cell::new(gpui::Bounds::<Pixels>::default()));
    let measured = track.clone();
    let preferred_track_width = theme.px(124., scale);
    let value_width = theme.px(44., scale);
    let fraction = value.saturating_sub(min) as f32 / (100 - min) as f32;
    let last = std::cell::Cell::new(value);
    let set: SetSlider = Rc::new(
        move |x: Pixels, window: &mut gpui::Window, cx: &mut gpui::App| {
            let bounds = track.get();
            if bounds.size.width <= gpui::px(0.) {
                return;
            }
            let next = slider_value((x - bounds.left()) / bounds.size.width, min, step);
            if last.replace(next) != next {
                change(&next, window, cx);
            }
        },
    );
    let press = set.clone();
    // Keep the track as the value range while accepting presses on the overhanging thumb.
    let radius = theme.px(6., scale);
    let slider = div()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .px(radius)
        .h(theme.px(28., scale))
        .cursor_pointer()
        .child(
            div()
                .relative()
                .w_full()
                .h(theme.px(4., scale))
                .debug_selector(move || format!("settings-{id}-slider"))
                .rounded_full()
                .bg(SETTINGS_CONTROL_BORDER)
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(fraction))
                        .rounded_full()
                        .bg(SETTINGS_ACCENT),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui::relative(fraction))
                        .ml(-radius)
                        .top(theme.px(-4., scale))
                        .size(radius * 2.)
                        .debug_selector(move || format!("settings-{id}-thumb"))
                        .rounded_full()
                        .bg(SETTINGS_ACCENT_TEXT),
                ),
        )
        .on_children_prepainted(move |bounds, _, _| measured.set(bounds[0]))
        .id(SharedString::from(format!("slider-{id}")))
        .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
            press(event.position.x, window, cx)
        })
        .on_drag(SliderDrag(set), |drag, _, window, cx| {
            drag.update(window, cx);
            cx.new(|_| gpui::Empty)
        });
    div()
        .flex()
        .items_center()
        .w(preferred_track_width + radius * 3. + value_width)
        .max_w_full()
        .min_w_0()
        .gap(radius)
        .child(slider)
        .child(
            // Fixed width, so the track stays put while the digits change.
            div()
                .flex()
                .justify_end()
                .w(value_width)
                .flex_shrink_0()
                .whitespace_nowrap()
                .debug_selector(move || format!("settings-{id}-value:{value}%"))
                .child(format!("{value}%")),
        )
}

#[test]
fn slider_snaps_and_clamps() {
    assert_eq!(slider_value(-0.3, 20, 5), 20);
    assert_eq!(slider_value(0.54, 20, 5), 65);
    assert_eq!(slider_value(0.5, 50, 10), 80);
    assert_eq!(slider_value(1.2, 50, 10), 100);
}
