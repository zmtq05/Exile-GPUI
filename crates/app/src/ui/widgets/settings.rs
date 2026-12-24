use gpui::{Div, FontWeight, Pixels, Rgba, SharedString, div, prelude::*};

use super::{
    super::{keep_all::keep_all, theme::*},
    controls::{ButtonKind, Look, key_combo, keycap, selected_label, selection_rail},
    icons::trash_icon,
    panel::section_title,
};

pub(crate) fn settings_control(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let look = kind.look(SETTINGS_BUTTON, SETTINGS_DISABLED);
    settings_control_look(label, kind, look, theme, scale)
}

/// A settings button whose text carries a severity `tone`, such as a warning
/// or error color.
pub(crate) fn settings_control_toned(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    tone: Rgba,
    theme: &Theme,
    scale: f32,
) -> Div {
    let look = kind.look(SETTINGS_BUTTON, SETTINGS_DISABLED).toned(tone);
    settings_control_look(label, kind, look, theme, scale)
}

fn settings_control_look(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    look: Look,
    theme: &Theme,
    scale: f32,
) -> Div {
    let button = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .min_w(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(10., scale))
        .rounded(radius(scale))
        .border(border_width(scale))
        .when(kind.bold(), |button| button.font_weight(FontWeight::BOLD))
        .whitespace_nowrap()
        .child(label.into());
    look.apply(button)
}

pub(crate) fn settings_control_hover(element: Div, selected: bool) -> Div {
    element.cursor_pointer().hover(move |style| {
        style.bg(if selected {
            SETTINGS_SELECTED_HOVER
        } else {
            SETTINGS_CONTROL_HOVER
        })
    })
}

pub(crate) fn settings_choice(selected: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .relative()
        .flex()
        .items_center()
        .min_h(theme.px(28., scale))
        .rounded(radius(scale))
        .px(theme.px(8., scale))
        .when(selected, |row| {
            selected_label(row.bg(SETTINGS_CHOICE)).child(selection_rail(scale))
        })
}

pub(crate) fn settings_field(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .justify_center()
        .min_h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(SETTINGS_FIELD_PADDING, scale))
        .bg(SETTINGS_INSET)
        .rounded(radius(scale))
        .border(border_width(scale))
        .border_color(SETTINGS_INSET_BORDER)
}

pub(crate) fn settings_field_inset(theme: &Theme, scale: f32) -> Pixels {
    theme.px(SETTINGS_FIELD_PADDING, scale) + border_width(scale)
}

pub(crate) fn settings_toggle(checked: bool, theme: &Theme, scale: f32) -> Div {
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
        .rounded(radius(scale))
        .child(
            div()
                .flex()
                .items_center()
                .when(checked, |track| track.justify_end())
                .w(theme.px(36., scale))
                .h(theme.px(20., scale))
                .rounded(radius(scale))
                .border(border_width(scale))
                .border_color(border)
                .p(theme.px(2., scale))
                .bg(background)
                .child(
                    div()
                        .size(theme.px(14., scale))
                        .rounded(radius(scale))
                        .bg(knob),
                ),
        )
}

pub(crate) fn settings_stepper(scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(radius(scale))
        .border(border_width(scale))
        .border_color(SETTINGS_CONTROL_BORDER)
        .overflow_hidden()
        .bg(SETTINGS_INSET)
}

pub(crate) fn settings_stepper_button(
    increase: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let border = border_width(scale);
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

pub(crate) fn settings_stepper_value(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(theme.px(60., scale))
        .h(theme.px(26., scale))
}

pub(crate) fn number_stepper(
    minus: impl IntoElement,
    value: impl IntoElement,
    plus: impl IntoElement,
    scale: f32,
) -> Div {
    settings_stepper(scale)
        .child(minus)
        .child(value)
        .child(plus)
}

const SETTINGS_KEY_MIN_WIDTH: f32 = 120.;

pub(crate) fn settings_key(label: Option<&str>, theme: &Theme, scale: f32) -> Div {
    let button = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .min_w(theme.px(SETTINGS_KEY_MIN_WIDTH, scale))
        .min_h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(8., scale))
        .rounded(radius(scale))
        .border(border_width(scale))
        .border_color(LINE)
        .bg(SETTINGS_INSET)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|style| style.bg(SETTINGS_CONTROL_HOVER));
    if let Some(label) = label {
        let caps = if label.contains('+') && label != "+" {
            key_combo(label, false, theme, scale)
        } else {
            keycap(label.to_owned(), theme, scale)
        };
        button.child(caps.debug_selector(|| format!("settings-keycaps:{label}")))
    } else {
        button
            .text_color(SETTINGS_LABEL)
            .child(crate::copy::status::NONE)
    }
}

pub(crate) fn settings_gem_choice(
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
        .rounded(radius(scale))
        .border(border_width(scale))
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

pub(crate) fn settings_card(_theme: &Theme, _scale: f32) -> Div {
    div().flex().flex_col().min_w_0()
}

pub(crate) fn settings_card_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .min_h(theme.px(34., scale))
        .py(theme.px(3., scale))
        .justify_center()
}

pub(crate) fn settings_card_rows(
    rows: impl IntoIterator<Item = Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    settings_card(theme, scale).children(rows)
}

/// 설정 화면의 구역 제목.
pub(crate) fn settings_title(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    section_title(label, theme, scale)
        .text_size(theme.px(FONT_SIZE, scale))
        .text_color(BONE)
}

/// 제목과 그 아래 줄로 된 한 구역. 줄 사이에 선을 긋지 않는다.
pub(crate) fn settings_section(
    title: &'static str,
    rows: impl IntoIterator<Item = Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    settings_card(theme, scale)
        .flex_shrink_0()
        .child(settings_title(title, theme, scale).mb(theme.px(2., scale)))
        .children(rows)
}

/// 한 화면의 구역들. 구역은 선 대신 빈 자리로 나눈다.
pub(crate) fn settings_groups(
    groups: impl IntoIterator<Item = Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(theme.px(SETTINGS_GROUP_GAP, scale))
        .children(groups)
}

/// 목록에서 한 줄을 지우는 휴지통 버튼.
pub(crate) fn trash_button(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .rounded(radius(scale))
        .text_color(MUTED_TEXT)
        .hover(|style| style.bg(DANGER_BG).text_color(DANGER_TEXT))
        .child(trash_icon(theme.px(16., scale)))
}

pub(crate) fn settings_single_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.px(16., scale))
}

fn settings_secondary_style(theme: &Theme, scale: f32) -> Div {
    div()
        .text_color(SETTINGS_LABEL)
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(16., scale))
}

pub(crate) fn settings_secondary(text: impl AsRef<str>, theme: &Theme, scale: f32) -> Div {
    settings_secondary_style(theme, scale).child(keep_all(text.as_ref()))
}

/// 글자 대신 이미 조립한 요소(표 머리줄, 툴팁 달린 라벨, 파일 이름 목록)에 보조 문구 모양을 입힌다.
pub(crate) fn settings_secondary_box(content: Div, theme: &Theme, scale: f32) -> Div {
    settings_secondary_style(theme, scale).child(content)
}

type SetSlider = std::rc::Rc<dyn Fn(Pixels, &mut gpui::Window, &mut gpui::App)>;

pub(crate) struct SliderDrag(SetSlider);

impl SliderDrag {
    pub(crate) fn update(&self, window: &mut gpui::Window, cx: &mut gpui::App) {
        (self.0)(window.mouse_position().x, window, cx);
    }
}

fn slider_value(fraction: f32, min: u32, step: u32) -> u32 {
    let offset = fraction.clamp(0., 1.) * (100 - min) as f32;
    (min + (offset / step as f32).round() as u32 * step).min(100)
}

pub(crate) fn percent_slider(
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
    let knob_half = theme.px(6., scale);
    let slider = div()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .px(knob_half)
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
                        .ml(-knob_half)
                        .top(theme.px(-4., scale))
                        .size(knob_half * 2.)
                        .debug_selector(move || format!("settings-{id}-thumb"))
                        .rounded(radius(scale))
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
        .w(preferred_track_width + knob_half * 3. + value_width)
        .max_w_full()
        .min_w_0()
        .gap(knob_half)
        .child(slider)
        .child(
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
