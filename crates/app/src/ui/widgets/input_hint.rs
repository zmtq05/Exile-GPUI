use crate::copy::hotkey::{HintPart, hint_text};
use gpui::{Bounds, Div, IntoElement, Pixels, canvas, div, prelude::*};

use super::{
    super::theme::{TEXT_SUB, Theme},
    controls::key_combo,
    icons::paint_mouse_icon,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MousePart {
    Left,
    Right,
    Wheel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HintInput<'a> {
    /// `Shift+F3`처럼 `+`로 이은 키는 키캡을 나눠 그린다.
    Key(&'a str),
    Mouse(MousePart),
    /// 길게 누르기.
    Hold(MousePart),
}

fn mouse_icon(part: MousePart, theme: &Theme, scale: f32) -> Div {
    let fill = theme.colors.text;
    let stroke = theme.colors.muted_text;
    div()
        .flex_shrink_0()
        .size(theme.px(14., scale))
        .debug_selector(move || format!("hint-mouse-{part:?}"))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, (), window, _| {
                    paint_mouse_icon(part, bounds, fill, stroke, window);
                },
            )
            .size_full(),
        )
}

/// 조작을 설명하는 문장. 조합키를 한 덩어리로 두고, 창보다 길 때에만 키 사이를 나눈다.
pub(crate) fn key_hint(
    id: impl Into<gpui::ElementId>,
    parts: &[HintPart<'_>],
    theme: &Theme,
    scale: f32,
) -> gpui::Stateful<Div> {
    // 키와 그 뒤의 행동을 함께 줄바꿈해 조사가 다음 줄 첫머리에 떨어지지 않게 한다.
    let chunks = parts.chunk_by(|_, next| matches!(next, HintPart::Text(_)));
    div()
        .id(id)
        .role(gpui::Role::Label)
        .aria_label(hint_text(parts))
        .flex()
        .flex_wrap()
        .items_center()
        .min_w_0()
        .gap(theme.px(4., scale))
        .whitespace_normal()
        .text_size(theme.px(TEXT_SUB, scale))
        .line_height(theme.px(16., scale))
        .text_color(theme.colors.muted_text)
        .children(chunks.map(|chunk| {
            let mut group = div()
                .flex()
                .flex_wrap()
                .max_w_full()
                .min_w_0()
                .items_center()
                .gap(theme.px(4., scale));
            let keys = match chunk[0] {
                HintPart::Keys(label) => Some(key_combo(label, theme, scale)),
                HintPart::Hold { key, binding, kind } => {
                    Some(super::key_hold::hold_key(key, binding, kind, theme, scale))
                }
                HintPart::Text(_) => None,
            };
            let words = if let Some(keys) = keys {
                group = group.child(keys.max_w_full().flex_wrap());
                &chunk[1..]
            } else {
                chunk
            };
            let text = hint_text(words);
            group.when(!text.trim().is_empty(), |group| {
                group.child(super::sentence(text.trim()).min_w_0())
            })
        }))
}

/// 입력과 하는 일 한 쌍. 입력이 둘이면 어느 쪽이든 같은 일을 한다.
pub(crate) fn hint_pair(
    inputs: &[HintInput<'_>],
    action: impl IntoElement,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(theme.px(4., scale))
        .whitespace_nowrap()
        .children(inputs.iter().map(|input| {
            match *input {
                HintInput::Key(key) => key_combo(key, theme, scale),
                HintInput::Mouse(part) => mouse_icon(part, theme, scale),
                HintInput::Hold(part) => div()
                    .flex()
                    .items_center()
                    .gap(theme.px(2., scale))
                    .child(mouse_icon(part, theme, scale))
                    .child("길게"),
            }
        }))
        .child(action)
}

/// 조작 안내 한 줄. `subject`는 커서를 둬야 하는 곳이다.
pub(crate) fn input_hint(
    subject: Option<&'static str>,
    pairs: &[(&[HintInput<'_>], &'static str)],
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .gap(theme.px(9., scale))
        .whitespace_nowrap()
        .text_size(theme.px(TEXT_SUB, scale))
        .text_color(theme.colors.muted_text)
        .children(subject.map(|subject| {
            div()
                .flex_shrink_0()
                .text_color(theme.colors.muted_text)
                .child(subject)
        }))
        .children(pairs.iter().map(|&(inputs, action)| {
            hint_pair(inputs, action, theme, scale).debug_selector(move || format!("hint:{action}"))
        }))
}
