use gpui::{Div, FontWeight, Pixels, Rgba, SharedString, div, prelude::*};

use super::{
    super::{keep_all::keep_all, theme::*},
    controls::{ButtonKind, Look, Surface, selected_label, selection_rail},
    icons::{Icon, icon},
    notice::notice_icon,
    panel::section_title,
};
use crate::session::NoticeLevel;

pub(crate) fn settings_control(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    settings_control_content(label.into(), kind, theme, scale)
}

pub(crate) fn settings_control_content(
    content: impl IntoElement,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let look = kind.look(Surface::Settings.fills(theme));
    settings_control_look(content, kind, look, theme, scale)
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
    let look = kind.look(Surface::Settings.fills(theme)).toned(tone);
    settings_control_look(label.into(), kind, look, theme, scale)
}

fn settings_control_look(
    content: impl IntoElement,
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
        .rounded(theme.radius(Radius::Control, scale))
        .when(kind.bold(), |button| button.font_weight(FontWeight::BOLD))
        .whitespace_nowrap()
        .child(content);
    look.apply(button)
}

/// 목록 아래에서 하나를 더하는, 너비를 채운 단추(R12).
pub(crate) fn settings_add(label: &str, enabled: bool, theme: &Theme, scale: f32) -> Div {
    let content = div()
        .flex()
        .items_center()
        .gap(theme.px(4., scale))
        .child(icon(Icon::Plus, theme.px(14., scale)))
        .child(label.to_owned());
    settings_control_content(content, ButtonKind::Normal.enabled(enabled), theme, scale)
        .w_full()
        .h(theme.px(30., scale))
}

pub(crate) fn settings_control_hover(element: Div, selected: bool, theme: &Theme) -> Div {
    element.cursor_pointer().hover(move |style| {
        style.bg(if selected {
            theme.colors.settings_selected_hover
        } else {
            theme.colors.settings_control_hover
        })
    })
}

pub(crate) fn settings_choice(selected: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .relative()
        .flex()
        .items_center()
        .min_h(theme.px(28., scale))
        .rounded(theme.radius(Radius::Control, scale))
        .px(theme.px(8., scale))
        .when(selected, |row| {
            selected_label(row.bg(theme.colors.settings_choice), theme)
                .child(selection_rail(theme, scale))
        })
}

pub(crate) fn settings_field(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .justify_center()
        .min_h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(SETTINGS_FIELD_PADDING, scale))
        .bg(theme.colors.settings_inset)
        .rounded(theme.radius(Radius::Control, scale))
        .border(border_width(scale))
        .border_color(theme.colors.line)
}

pub(crate) fn settings_field_inset(theme: &Theme, scale: f32) -> Pixels {
    theme.px(SETTINGS_FIELD_PADDING, scale) + border_width(scale)
}

/// 저장을 막는 틀린 값의 빨간 테두리.
pub(crate) fn invalid_frame(field: Div, invalid: bool, theme: &Theme, scale: f32) -> Div {
    level_frame(field, invalid.then_some(NoticeLevel::Error), theme, scale)
}

/// 값의 문제를 단계의 색으로 두른다. 포커스 테두리 위에 겹쳐서 고치는 동안에도 남는다(R5).
pub(crate) fn level_frame(
    field: Div,
    level: Option<NoticeLevel>,
    theme: &Theme,
    scale: f32,
) -> Div {
    field.relative().when_some(level, |field, level| {
        let selector = match level {
            NoticeLevel::Success => "input-success",
            NoticeLevel::Info => "input-info",
            NoticeLevel::Warning => "input-warning",
            NoticeLevel::Error => "input-invalid",
        };
        field.child(
            div()
                .absolute()
                .inset_0()
                .rounded(theme.radius(Radius::Control, scale))
                .border(border_width(scale))
                .border_color(super::notice_look(level, theme).rail)
                .debug_selector(move || selector.into()),
        )
    })
}

/// 색 견본. 검은색도 보이게 테두리를 둔다.
pub(crate) fn color_swatch(rgb: u32, theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(20., scale))
        .flex_shrink_0()
        .rounded(theme.radius(Radius::Key, scale))
        .border(border_width(scale))
        .border_color(theme.colors.line_strong)
        .bg(gpui::rgb(rgb))
}

/// hover 색은 여기서 정하므로 부르는 쪽은 바탕을 더 칠하지 않는다.
pub(crate) fn settings_toggle(checked: bool, theme: &Theme, scale: f32) -> Div {
    const GROUP: &str = "settings-toggle";
    let track_height = theme.px(20., scale);
    let knob_size = theme.px(14., scale);
    let (background, hover, knob) = if checked {
        (
            theme.colors.accent,
            theme.colors.accent.alpha(0.88),
            theme.colors.on_accent,
        )
    } else {
        (
            theme.colors.settings_control,
            theme.colors.settings_control_hover,
            theme.colors.muted_text,
        )
    };
    div()
        .group(GROUP)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .min_h(theme.px(28., scale))
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .when(checked, |track| track.justify_end())
                .w(theme.px(36., scale))
                .h(track_height)
                .rounded(theme.radius(Radius::Pill(track_height), scale))
                .p(theme.px(3., scale) - border_width(scale))
                .border(border_width(scale))
                .border_color(if checked {
                    theme.colors.accent
                } else {
                    theme.colors.line_strong
                })
                .bg(background)
                .group_hover(GROUP, move |track| track.bg(hover))
                .child(
                    div()
                        .size(knob_size)
                        .rounded(theme.radius(Radius::Pill(knob_size), scale))
                        .bg(knob),
                ),
        )
}

pub(crate) fn settings_stepper_button(
    increase: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(theme.px(28., scale))
        .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .rounded(theme.radius(Radius::Control, scale))
        .text_color(if enabled {
            theme.colors.muted_text
        } else {
            theme.colors.line_strong
        })
        .when(enabled, |button| {
            button.cursor_pointer().hover(|style| {
                style
                    .bg(theme.colors.settings_control_hover)
                    .text_color(theme.colors.bone)
            })
        })
        .child(icon(
            if increase { Icon::Plus } else { Icon::Minus },
            theme.px(14., scale),
        ))
}

pub(crate) fn settings_stepper_value(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(theme.px(56., scale))
        .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .text_color(theme.colors.bone)
        // 값이 바뀌어도 숫자가 흔들리지 않게 폭이 같은 숫자를 쓴다.
        .font_features(gpui::FontFeatures(std::sync::Arc::new(vec![(
            "tnum".into(),
            1,
        )])))
}

/// 빼기, 값, 더하기를 한 면에 붙인다.
pub(crate) fn number_stepper(
    minus: impl IntoElement,
    value: impl IntoElement,
    plus: impl IntoElement,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(theme.radius(Radius::Control, scale))
        .overflow_hidden()
        .bg(theme.colors.settings_control)
        .child(minus)
        .child(value)
        .child(plus)
}

const SETTINGS_KEY_MIN_WIDTH: f32 = 120.;

/// 단축키 칸이 보일 것.
pub(crate) enum KeyFace<'a> {
    /// 정한 키. 정하지 않았으면 `None`이다.
    Key(Option<&'a str>),
    /// 키를 기다린다. 받지 않은 키가 있으면 `refused`이고, 그 키를 알면 함께 보인다.
    Recording {
        refused: bool,
        pressed: Option<&'a str>,
    },
}

/// 단축키 칸(R2, R5). 테두리 자리를 늘 두어 포커스와 오류가 크기를 바꾸지 않는다.
pub(crate) fn settings_key(face: KeyFace<'_>, clearable: bool, theme: &Theme, scale: f32) -> Div {
    let key = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .min_w(theme.px(SETTINGS_KEY_MIN_WIDTH, scale))
        .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        // 지우기 단추는 글자를 가리지 않게 제 자리를 따로 둔다.
        .px(theme.px(
            match face {
                KeyFace::Key(_) if clearable => KEY_CLEAR_WIDTH,
                KeyFace::Key(_) | KeyFace::Recording { .. } => 8.,
            },
            scale,
        ))
        .rounded(theme.radius(Radius::Key, scale))
        .border(border_width(scale))
        .border_color(gpui::transparent_black())
        .whitespace_nowrap();
    let caps = |label: &str, color: Rgba| {
        let selector = format!("settings-keycaps:{label}");
        div()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .debug_selector(move || selector)
            .child(label.to_owned())
    };
    let filled = |key: Div| {
        ButtonKind::Normal
            .look(Surface::Settings.fills(theme))
            .apply(key)
    };
    match face {
        KeyFace::Key(Some(label)) => filled(key).child(caps(label, theme.colors.bone)),
        KeyFace::Key(None) => filled(key)
            .text_color(theme.colors.muted_text)
            .child(crate::copy::status::NONE),
        KeyFace::Recording { refused, pressed } => {
            let (border, background) = if refused {
                (theme.colors.danger, theme.colors.settings_refused)
            } else {
                (theme.colors.focus_border, theme.colors.settings_focus)
            };
            key.border_color(border)
                .bg(background)
                .text_color(theme.colors.bone)
                .child(match pressed {
                    Some(label) => caps(label, theme.colors.danger_text),
                    None => div().child(crate::copy::hotkey::PRESS),
                })
        }
    }
}

const KEY_CLEAR_WIDTH: f32 = 24.;

/// 단축키 칸 오른쪽 끝의 지우기 `×`. `group`에 포인터가 있거나 키보드 포커스를 받으면 보인다.
pub(crate) fn settings_key_clear(group: SharedString, theme: &Theme, scale: f32) -> Div {
    div()
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .flex()
        .items_center()
        .justify_center()
        .w(theme.px(KEY_CLEAR_WIDTH, scale))
        .rounded(theme.radius(Radius::Key, scale))
        .text_size(theme.px(TEXT_MD, scale))
        .text_color(gpui::transparent_black())
        .group_hover(group, |style| style.text_color(theme.colors.muted_text))
        .hover(|style| style.text_color(theme.colors.bone))
        .child(icon(Icon::Close, theme.px(14., scale)))
}

pub(crate) fn settings_card(_theme: &Theme, _scale: f32) -> Div {
    div().flex().flex_col().min_w_0()
}

/// 한 묶음을 담는, 테두리 없이 채운 상자(R2).
pub(crate) fn settings_box(theme: &Theme, scale: f32) -> Div {
    settings_card(theme, scale)
        .flex_shrink_0()
        .px(theme.px(12., scale))
        .pt(theme.px(4., scale))
        .pb(theme.px(10., scale))
        .rounded(theme.radius(Radius::Card, scale))
        .bg(theme.colors.settings_box)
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

/// 바로 위 줄에 딸린 옵션들. 들여쓰고 왼쪽 세로선으로 묶는다.
pub(crate) fn settings_sub_rows(
    rows: impl IntoIterator<Item = Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    settings_card_rows(rows, theme, scale)
        .ml(theme.px(4., scale))
        .pl(theme.px(16., scale))
        .border_l(border_width(scale))
        .border_color(theme.colors.line_strong)
}

/// 설정 화면의 구역 제목.
pub(crate) fn settings_title(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    section_title(label, theme, scale)
        .text_size(theme.px(FONT_SIZE, scale))
        .text_color(theme.colors.bone)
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

fn row_icon_button(
    icon: Div,
    enabled: bool,
    hover: (Rgba, Rgba),
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .rounded(theme.radius(Radius::Control, scale))
        .text_color(if enabled {
            theme.colors.muted_text
        } else {
            theme.colors.line_strong
        })
        .when(enabled, |button| {
            button.hover(|style| style.bg(hover.0).text_color(hover.1))
        })
        .child(icon)
}

/// 목록에서 한 줄을 지우는 휴지통 버튼.
pub(crate) fn trash_button(enabled: bool, theme: &Theme, scale: f32) -> Div {
    let icon = icon(Icon::Trash, theme.px(16., scale));
    row_icon_button(
        icon,
        enabled,
        (theme.colors.danger_bg, theme.colors.danger_text),
        theme,
        scale,
    )
}

/// 이름을 붙인 것의 메뉴를 여는 `⋯`.
pub(crate) fn more_button(theme: &Theme, scale: f32) -> Div {
    let icon = icon(Icon::More, theme.px(16., scale));
    row_icon_button(
        icon,
        true,
        (theme.colors.settings_control_hover, theme.colors.bone),
        theme,
        scale,
    )
}

/// 한 줄을 복사하는 버튼. 복사하면 그 자리에서 체크로 바뀐다.
pub(crate) fn copy_button(copied: bool, enabled: bool, theme: &Theme, scale: f32) -> Div {
    let size = theme.px(16., scale);
    let icon = if copied {
        notice_icon(NoticeLevel::Success, size, theme)
    } else {
        icon(Icon::Copy, size)
    };
    row_icon_button(
        icon,
        enabled,
        (theme.colors.settings_control_hover, theme.colors.bone),
        theme,
        scale,
    )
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
        .text_color(theme.colors.muted_text)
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
    let knob_half = theme.px(7., scale);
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
                .bg(theme.colors.line_strong)
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(fraction))
                        .rounded_full()
                        .bg(theme.colors.accent),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui::relative(fraction))
                        .ml(-knob_half)
                        .top(theme.px(-5., scale))
                        .size(knob_half * 2.)
                        .debug_selector(move || format!("settings-{id}-thumb"))
                        .rounded(theme.radius(Radius::Pill(knob_half * 2.), scale))
                        .bg(theme.colors.accent_text),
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
