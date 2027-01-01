use gpui::{Div, FontWeight, Pixels, Rgba, SharedString, div, prelude::*};

use super::{
    super::{keep_all::keep_all, theme::*},
    controls::{ButtonKind, Look, Surface, selected_label},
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
    let button = kind
        .button_base(theme, scale)
        .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .min_w(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .px(theme.px(10., scale))
        .when_some(kind.border(Surface::Settings, theme), |button, color| {
            button.border(border_width(scale)).border_color(color)
        })
        .child(content);
    look.apply(button)
}

pub(crate) fn settings_add_label(label: &'static str, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme.px(SETTINGS_GAP, scale))
        .child(icon(Icon::Plus, theme.px(14., scale)))
        .child(label)
}

/// 목록 아래에서 하나를 더하는, 너비를 채운 단추(R12).
pub(crate) fn settings_add(label: &'static str, enabled: bool, theme: &Theme, scale: f32) -> Div {
    let content = settings_add_label(label, theme, scale);
    settings_control_content(content, ButtonKind::Normal.enabled(enabled), theme, scale).w_full()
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
            selected_label(row.bg(theme.colors.settings_selected), theme)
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

/// 숫자 조절기는 바깥 테두리를 공유하므로 값에는 오류 표시만 덧그린다.
pub(crate) fn stepper_error(field: Div, invalid: bool, theme: &Theme, scale: f32) -> Div {
    field.relative().when(invalid, |field| {
        field.child(
            div()
                .absolute()
                .inset_0()
                .border_b(px(2., scale))
                .border_color(super::notice_look(NoticeLevel::Error, theme).settings_border)
                .debug_selector(|| "input-invalid".into()),
        )
    })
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
                .border_color(super::notice_look(level, theme).settings_border)
                .debug_selector(move || selector.into()),
        )
    })
}

/// 더하려는 것과 같은 줄을 밝힌다. 테두리를 줄 밖에 겹쳐 그려 줄의 크기와 글의 자리가 그대로다.
pub(crate) fn same_entry_frame(row: Div, same: bool, theme: &Theme, scale: f32) -> Div {
    row.relative().when(same, |row| {
        row.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(-theme.px(6., scale))
                .right(-theme.px(6., scale))
                .rounded(theme.radius(Radius::Control, scale))
                .border(border_width(scale))
                .border_color(super::notice_look(NoticeLevel::Warning, theme).settings_border)
                .debug_selector(|| "same-entry".into()),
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

pub(crate) fn settings_toggle(checked: bool, theme: &Theme, scale: f32) -> Div {
    let track_height = theme.px(20., scale);
    let knob_size = theme.px(14., scale);
    let (background, border, knob) = if checked {
        (
            theme.colors.accent,
            theme.colors.accent,
            theme.colors.on_accent,
        )
    } else {
        (
            theme.colors.settings_control_hover,
            theme.colors.line_strong,
            theme.colors.muted_text,
        )
    };
    div()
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
                .border_color(border)
                .bg(background)
                .child(
                    div()
                        .size(knob_size)
                        .rounded(theme.radius(Radius::Knob(knob_size), scale))
                        .bg(knob),
                ),
        )
}

fn icon_button_base(enabled: bool, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .text_color(if enabled {
            theme.colors.muted_text
        } else {
            theme.colors.line_strong
        })
}

pub(crate) fn settings_stepper_button(
    increase: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    // 글자 크기를 연속으로 바꿔도 버튼 중심이 반 픽셀씩 밀리지 않도록 짝수 물리 픽셀로 맞춘다.
    let even = |base: f32| px(2. * whole_px(base * 0.5, theme.font_size) as f32, scale);
    icon_button_base(enabled, theme)
        .w(even(34.))
        .h(even(24.))
        .rounded(theme.radius(Radius::Key, scale))
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.text_color(theme.colors.text))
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
        .w(theme.px(52., scale))
        .h(theme.px(24., scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.colors.text)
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
        .p(theme.px(2., scale))
        .border(border_width(scale))
        .border_color(theme.colors.line_strong)
        .bg(theme.colors.settings_inset)
        .child(minus)
        .child(value)
        .child(plus)
}

pub(crate) enum KeyFace<'a> {
    Key(&'a str),
    Hint(&'static str),
}

pub(crate) fn settings_key_hint(hint: &'static str, theme: &Theme, scale: f32) -> Div {
    let Some(action) = hint.strip_prefix("ESC ") else {
        return settings_secondary(hint, theme, scale);
    };
    div()
        .flex()
        .items_center()
        .gap(theme.px(4., scale))
        .child(if hint == crate::copy::hotkey::ESC_HOLD {
            super::key_hold::hold_key(
                "ESC",
                "ESC",
                crate::copy::hotkey::HoldKind::Menu,
                theme,
                scale,
            )
        } else {
            super::key_combo("ESC", theme, scale)
        })
        .child(
            settings_secondary(action, theme, scale)
                .whitespace_nowrap()
                .debug_selector(move || format!("settings-key-action:{action}")),
        )
}

pub(crate) fn settings_key(face: KeyFace<'_>, theme: &Theme, scale: f32) -> Div {
    match face {
        KeyFace::Key(label) => super::key_combo(label, theme, scale)
            .flex_wrap()
            .flex_shrink(1.)
            .min_w_0()
            .justify_end()
            .debug_selector(|| format!("settings-keycaps:{label}")),
        KeyFace::Hint(hint) => settings_key_hint(hint, theme, scale)
            .whitespace_nowrap()
            .debug_selector(move || format!("settings-key-hint:{hint}")),
    }
}

/// 키캡 왼쪽에 지우기 자리를 둬서 마우스를 올려도 키캡이 움직이지 않는다.
pub(crate) fn settings_key_clear(group: SharedString, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(theme.px(24., scale))
        .rounded(theme.radius(Radius::Key, scale))
        .text_color(gpui::transparent_black())
        .group_hover(group, |style| style.text_color(theme.colors.muted_text))
        .hover(|style| style.text_color(theme.colors.text))
        .child(icon(Icon::Close, theme.px(14., scale)))
}

pub(crate) fn settings_card() -> Div {
    div().flex().flex_col().min_w_0()
}

/// 한 묶음을 담는, 테두리 없이 채운 상자(R2).
pub(crate) fn settings_box(theme: &Theme, scale: f32) -> Div {
    settings_card()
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
        .min_h(theme.px(36., scale))
        .py(theme.px(3., scale))
        .justify_center()
}

/// 바로 위 줄에 딸린 옵션들. 들여쓰고 왼쪽 세로선으로 묶는다.
pub(crate) fn settings_sub_rows(
    rows: impl IntoIterator<Item = Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    settings_card()
        .children(rows)
        .ml(theme.px(4., scale))
        .pl(theme.px(16., scale))
        .border_l(border_width(scale))
        .border_color(theme.colors.line_strong)
}

/// 설정 화면의 구역 제목.
pub(crate) fn settings_title(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    section_title(label, theme, scale)
        .text_size(theme.px(FONT_SIZE, scale))
        .line_height(theme.px(LINE_HEIGHT, scale))
        .font_weight(FontWeight::BOLD)
        .text_color(theme.colors.text)
}

/// 제목과 그 아래 줄로 된 한 구역. 줄 사이에 선을 긋지 않는다.
pub(crate) fn settings_section(
    title: &'static str,
    rows: impl IntoIterator<Item = impl IntoElement>,
    theme: &Theme,
    scale: f32,
) -> Div {
    settings_card()
        .flex_shrink_0()
        .child(settings_title(title, theme, scale).mb(theme.px(6., scale)))
        .children(rows)
}

pub(crate) fn settings_card_inset(theme: &Theme, scale: f32) -> Pixels {
    theme.px(14., scale)
}

pub(crate) struct SettingsCardRow(Div);

impl From<Div> for SettingsCardRow {
    fn from(row: Div) -> Self {
        Self(row)
    }
}

impl SettingsCardRow {
    pub(crate) fn min_h(self, height: Pixels) -> Self {
        Self(self.0.min_h(height))
    }
}

pub(crate) fn settings_card_body(
    rows: impl IntoIterator<Item = SettingsCardRow>,
    theme: &Theme,
    scale: f32,
) -> impl IntoElement {
    settings_box(theme, scale)
        .py_0()
        .px(settings_card_inset(theme, scale))
        .children(rows.into_iter().map(|row| row.0))
}

pub(crate) fn settings_key_section(
    title: &'static str,
    rows: impl IntoIterator<Item = SettingsCardRow>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let body = settings_card_body(rows, theme, scale);
    settings_section(title, [body], theme, scale)
}

pub(crate) fn settings_card_section(
    title: &'static str,
    rows: impl IntoIterator<Item = Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    settings_key_section(title, rows.into_iter().map(SettingsCardRow), theme, scale)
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
    icon_button_base(enabled, theme)
        .size(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .rounded(theme.radius(Radius::Control, scale))
        // Tab으로 닿았을 때 초점 테두리가 놓일 자리.
        .border(border_width(scale))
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
        (theme.colors.settings_control_hover, theme.colors.text),
        theme,
        scale,
    )
}

pub(crate) fn more_button(theme: &Theme, scale: f32) -> Div {
    row_icon_button(
        icon(Icon::More, theme.px(16., scale)),
        true,
        (theme.colors.settings_control_hover, theme.colors.text),
        theme,
        scale,
    )
    .cursor_pointer()
}

pub(crate) fn settings_single_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.px(12., scale))
}

fn settings_secondary_style(theme: &Theme, scale: f32) -> Div {
    div()
        .text_color(theme.colors.muted_text)
        .text_size(theme.px(TEXT_SUB, scale))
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
    let preferred_track_width = theme.px(200., scale);
    let value_width = theme.px(42., scale);
    let gap = theme.px(4., scale);
    let knob_size = theme.px(14., scale);
    let fraction = value.saturating_sub(min) as f32 / (100 - min) as f32;
    let last = std::cell::Cell::new(value);
    let set: SetSlider = Rc::new(
        move |x: Pixels, window: &mut gpui::Window, cx: &mut gpui::App| {
            let bounds = track.get();
            let travel = bounds.size.width - knob_size;
            if travel <= gpui::px(0.) {
                return;
            }
            let next = slider_value((x - bounds.left() - knob_size * 0.5) / travel, min, step);
            if last.replace(next) != next {
                change(&next, window, cx);
            }
        },
    );
    let press = set.clone();
    let halo = theme.px(3., scale);
    let halo_size = knob_size + halo * 2.;
    let slider = div()
        .group(id)
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .h(theme.px(20., scale))
        .cursor_pointer()
        .child(
            div()
                .relative()
                .w_full()
                .h(theme.px(4., scale))
                .debug_selector(move || format!("settings-{id}-slider"))
                .rounded_full()
                .bg(theme.colors.settings_control_hover)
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
                        .ml(-knob_size * fraction)
                        .top(theme.px(-5., scale))
                        .size(knob_size)
                        .debug_selector(move || format!("settings-{id}-thumb"))
                        .rounded(theme.radius(Radius::Knob(knob_size), scale))
                        .bg(theme.colors.accent)
                        .child(
                            div()
                                .absolute()
                                .top(-halo)
                                .left(-halo)
                                .size(halo_size)
                                .rounded(theme.radius(Radius::Knob(halo_size), scale))
                                .group_hover(id, |style| style.bg(theme.colors.focus_border)),
                        ),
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
        .w(preferred_track_width + gap + value_width)
        .max_w_full()
        .min_w_0()
        .gap(gap)
        .child(slider)
        .child(
            div()
                .flex()
                .justify_end()
                .w(value_width)
                .flex_shrink_0()
                .font_weight(FontWeight::BOLD)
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
