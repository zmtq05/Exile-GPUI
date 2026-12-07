use exile_core::{
    datapack::GemColor,
    guide::{Span, SpanKind},
};
use gpui::{
    Div, FontWeight, Global, HighlightStyle, Pixels, Rgba, SharedString, StyledText, div,
    prelude::*,
};

use super::icon_set::IconSet;

const fn color(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.,
        g: ((hex >> 8) & 0xff) as f32 / 255.,
        b: (hex & 0xff) as f32 / 255.,
        a: 1.,
    }
}

pub const BACKGROUND: Rgba = Rgba {
    a: 0.92,
    ..color(0x161616)
};
pub const BORDER: Rgba = color(0x8A8A8A);
pub const BUTTON_BORDER: Rgba = color(0x6A6A6A);
pub const TEXT: Rgba = color(0xE6E6E6);
pub const MUTED_TEXT: Rgba = color(0x999999);
pub const ACCENT: Rgba = color(0xB2A248);
pub const ACCENT_TEXT: Rgba = color(0xE8E1B7);
pub const WARNING: Rgba = color(0xFFCC66);
pub(super) const SETTINGS_BACKGROUND: Rgba = color(0x100E0C);
pub(super) const SETTINGS_CHROME: Rgba = color(0x16120E);
pub(super) const SETTINGS_CARD: Rgba = color(0x1B1612);
pub(super) const SETTINGS_CARD_BORDER: Rgba = color(0x2E261C);
pub(super) const SETTINGS_DIVIDER: Rgba = color(0x2A2219);
pub(super) const SETTINGS_INSET: Rgba = color(0x0C0A08);
pub(super) const SETTINGS_INSET_BORDER: Rgba = color(0x3A3024);
pub(super) const SETTINGS_INK_EDGE: Rgba = color(0x0A0806);
pub(super) const SETTINGS_TITLE: Rgba = color(0xF1E7D0);
// Keep body text at the contrast of the previous neutral palette.
pub(super) const SETTINGS_BODY_TEXT: Rgba = color(0xE9DFCC);
pub(super) const SETTINGS_LABEL: Rgba = color(0x8F8473);
pub(super) const SETTINGS_PLACEHOLDER: Rgba = color(0x5E554A);
pub(super) const SETTINGS_ACCENT: Rgba = color(0xC8A85A);
pub(super) const SETTINGS_ACCENT_TEXT: Rgba = color(0xE9CF8A);
pub(super) const SETTINGS_GOLD_RULE: Rgba = Rgba {
    a: 0.35,
    ..SETTINGS_ACCENT
};
pub(super) const SETTINGS_EMBER: Rgba = color(0xD0643A);
const SETTINGS_EMBER_HOVER: Rgba = color(0xE07A4E);
pub(super) const SETTINGS_CHOICE: Rgba = color(0x241C13);
const SETTINGS_TOGGLE_OFF: Rgba = color(0x241E17);
const SETTINGS_KEY_BACKGROUND: Rgba = color(0x2A231B);
const SETTINGS_KEY_BORDER: Rgba = color(0x3E3427);
const SETTINGS_GHOST_DISABLED: Rgba = color(0x4D4236);
const SETTINGS_DISABLED: Rgba = color(0x191410);
pub(super) const SETTINGS_DISABLED_TEXT: Rgba = color(0x6D604F);
pub(super) const SETTINGS_CONTROL_BORDER: Rgba = SETTINGS_INSET_BORDER;
pub(super) const SETTINGS_ERROR: Rgba = color(0xF2C2B8);
pub(super) const SETTINGS_CRITICAL: Rgba = color(0xE8684A);
pub(super) const SETTINGS_CAUTION: Rgba = color(0xE0A848);
pub(super) const SETTINGS_INFO: Rgba = color(0xB8AE9A);
pub(super) const SETTINGS_SAFE: Rgba = SETTINGS_PLACEHOLDER;
pub(super) const SETTINGS_CONTROL: Rgba = color(0x221C16);
pub(super) const SETTINGS_CONTROL_HOVER: Rgba = color(0x2C241C);
const SETTINGS_SELECTED: Rgba = color(0x2A2115);
const SETTINGS_SELECTED_HOVER: Rgba = color(0x382B1B);
const SETTINGS_ERROR_BACKGROUND: Rgba = color(0x392018);
pub(super) const SETTINGS_GAP: f32 = 6.;
pub(super) const SETTINGS_GROUP_GAP: f32 = 14.;
pub(super) const SETTINGS_RADIUS: f32 = 5.;
pub(super) const SETTINGS_CONTROL_HEIGHT: f32 = 28.;
const SETTINGS_FIELD_PADDING: f32 = 8.;
pub const TREE_KEEP: Rgba = color(0xFFFFFF);
pub const TREE_ADD: Rgba = color(0x4FD04F);
pub const TREE_REMOVE: Rgba = color(0xE5483A);
pub const FONT_FAMILY: &str = "Malgun Gothic";
pub const FONT_SIZE: f32 = 14.;
const LINE_HEIGHT: f32 = FONT_SIZE * 1.35;
pub const BUTTON_HEIGHT: f32 = 28.;
pub const PADDING: f32 = 12.;
pub const GAP: f32 = 8.;
pub const BORDER_WIDTH: f32 = 1.;

pub struct Theme {
    pub font_family: SharedString,
    pub font_size: u8,
}

impl Global for Theme {}

impl Theme {
    pub fn px(&self, base: f32, scale: f32) -> Pixels {
        px(base * f32::from(self.font_size) / FONT_SIZE, scale)
    }
}

pub fn px(physical: f32, scale: f32) -> gpui::Pixels {
    gpui::px(exile_core::geometry::physical_to_logical(physical, scale))
}

pub fn span_color(kind: SpanKind) -> Rgba {
    match kind {
        SpanKind::Plain | SpanKind::Key | SpanKind::Icon(_) | SpanKind::Gem(GemColor::White) => {
            TEXT
        }
        SpanKind::Muted => MUTED_TEXT,
        SpanKind::Area => color(0xFEC076),
        SpanKind::Quest => color(0xFFDB1F),
        SpanKind::QuestItem => color(0x00FF00),
        SpanKind::Hint => color(0x00FFFF),
        SpanKind::Npc => color(0xF2F2F2),
        SpanKind::Monster => color(0xFF8111),
        SpanKind::Buy => color(0xD24DFF),
        SpanKind::Direction => color(0xFFB347),
        SpanKind::Gem(GemColor::Str) => color(0xE5483A),
        SpanKind::Gem(GemColor::Dex) => color(0x4FD04F),
        SpanKind::Gem(GemColor::Int) => color(0x6C9CFF),
    }
}

pub fn panel(theme: &Theme, scale: f32) -> Div {
    padded(panel_frame(theme, scale), theme, scale)
}

pub(super) const PANEL_PADDING_Y: f32 = 8.;

pub(super) fn padded(content: Div, theme: &Theme, scale: f32) -> Div {
    content
        .px(theme.px(10., scale))
        .py(theme.px(PANEL_PADDING_Y, scale))
}

pub(super) fn panel_frame(theme: &Theme, scale: f32) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .gap(theme.px(6., scale))
        .bg(BACKGROUND)
        .rounded(px(3., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(BORDER)
        .font_family(theme.font_family.clone())
        .text_size(theme.px(FONT_SIZE, scale))
        .line_height(theme.px(LINE_HEIGHT, scale))
        .text_color(TEXT)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Normal,
    Primary,
    Disabled,
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind, theme: &Theme, scale: f32) -> Div {
    let (border, text) = match kind {
        ButtonKind::Normal => (BUTTON_BORDER, TEXT),
        ButtonKind::Primary => (ACCENT, ACCENT_TEXT),
        ButtonKind::Disabled => (color(0x3A3A3A), color(0x666666)),
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(BUTTON_HEIGHT, scale))
        .px(theme.px(11., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(border)
        .text_color(text)
        .child(label.into())
}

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
        .px(theme.px(5., scale))
        .py(theme.px(2., scale))
        .whitespace_nowrap()
        .text_color(match kind {
            ButtonKind::Normal => gpui::white(),
            ButtonKind::Primary => ACCENT_TEXT.into(),
            ButtonKind::Disabled => MUTED_TEXT.into(),
        })
        .child(label.into());
    if kind == ButtonKind::Disabled {
        button
    } else {
        settings_hover(button)
    }
}

fn settings_hover(element: Div) -> Div {
    element
        .cursor_pointer()
        .hover(|style| style.bg(color(0x282828)))
}

pub(super) fn settings_control(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let (background, border, text) = match kind {
        ButtonKind::Normal => (
            SETTINGS_CONTROL,
            SETTINGS_CONTROL_BORDER,
            SETTINGS_BODY_TEXT,
        ),
        ButtonKind::Primary => (SETTINGS_SELECTED, SETTINGS_ACCENT, SETTINGS_ACCENT_TEXT),
        ButtonKind::Disabled => (
            SETTINGS_DISABLED,
            SETTINGS_CARD_BORDER,
            SETTINGS_DISABLED_TEXT,
        ),
    };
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
        .whitespace_nowrap()
        .child(label.into());
    button.when(kind != ButtonKind::Disabled, |button| {
        settings_control_hover(button, kind == ButtonKind::Primary)
    })
}

pub(super) fn settings_control_hover(element: Div, selected: bool) -> Div {
    element.cursor_pointer().hover(move |style| {
        style.bg(if selected {
            SETTINGS_SELECTED_HOVER
        } else {
            SETTINGS_CONTROL_HOVER
        })
    })
}

pub(super) fn settings_choice(selected: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(theme.px(BUTTON_HEIGHT, scale))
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

pub(super) fn settings_field(theme: &Theme, scale: f32) -> Div {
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

pub(super) fn settings_field_inset(theme: &Theme, scale: f32) -> Pixels {
    theme.px(SETTINGS_FIELD_PADDING, scale) + px(BORDER_WIDTH, scale)
}

pub(super) fn settings_toggle(checked: bool, theme: &Theme, scale: f32) -> Div {
    let (background, border, knob) = if checked {
        (SETTINGS_ACCENT, SETTINGS_ACCENT, SETTINGS_BACKGROUND)
    } else {
        (SETTINGS_TOGGLE_OFF, SETTINGS_CONTROL_BORDER, SETTINGS_LABEL)
    };
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .min_h(theme.px(28., scale))
        .gap(theme.px(SETTINGS_GAP, scale))
        .px(theme.px(6., scale))
        .rounded(theme.px(SETTINGS_RADIUS, scale))
        .child(
            div()
                .flex()
                .items_center()
                .when(checked, |track| {
                    track.justify_end().shadow(vec![
                        gpui::BoxShadow::new(
                            Pixels::ZERO,
                            Pixels::ZERO,
                            Rgba {
                                a: 0.4,
                                ..SETTINGS_ACCENT
                            }
                            .into(),
                        )
                        .blur_radius(theme.px(6., scale)),
                    ])
                })
                .w(theme.px(36., scale))
                .h(theme.px(20., scale))
                .rounded(theme.px(10., scale))
                .border(px(BORDER_WIDTH, scale))
                .border_color(border)
                .p(theme.px(2., scale))
                .bg(background)
                .child(
                    div()
                        .size(theme.px(14., scale))
                        .rounded(theme.px(7., scale))
                        .bg(knob),
                ),
        )
}

pub(super) fn settings_stepper(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(theme.px(5., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(SETTINGS_CONTROL_BORDER)
        .overflow_hidden()
        .bg(SETTINGS_INSET)
}

pub(super) fn settings_stepper_button(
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

pub(super) fn settings_stepper_value(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(theme.px(60., scale))
        .h(theme.px(26., scale))
}

pub(super) fn settings_key(
    label: Option<&str>,
    recording: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let radius = theme.px(5., scale);
    let gap = theme.px(4., scale);
    let button = div()
        .flex()
        .items_center()
        .justify_center()
        .min_h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .rounded(radius)
        .whitespace_nowrap()
        .when(enabled, |button| button.cursor_pointer());
    if recording {
        button
            .px(theme.px(8., scale))
            .border(px(BORDER_WIDTH, scale))
            .border_color(SETTINGS_EMBER)
            .bg(SETTINGS_SELECTED)
            .text_color(SETTINGS_ACCENT_TEXT)
            .child("키를 누르세요…")
    } else if let Some(label) = label {
        button
            .justify_end()
            .flex_wrap()
            .gap(gap)
            .when(enabled, |button| {
                button.hover(|style| style.bg(SETTINGS_CONTROL_HOVER))
            })
            .children(label.split('+').enumerate().map(|(index, key)| {
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(gap)
                    .when(index > 0, |part| {
                        part.child(div().text_color(SETTINGS_LABEL).child("+"))
                    })
                    .child(settings_keycap(key.to_owned(), enabled, theme, scale))
            }))
    } else {
        button
            .min_w(theme.px(96., scale))
            .px(theme.px(8., scale))
            .border(px(BORDER_WIDTH, scale))
            .border_color(SETTINGS_KEY_BORDER)
            .bg(if enabled {
                SETTINGS_INSET
            } else {
                SETTINGS_DISABLED
            })
            .text_color(if enabled {
                SETTINGS_LABEL
            } else {
                SETTINGS_DISABLED_TEXT
            })
            .when(enabled, |button| {
                button.hover(|style| style.bg(SETTINGS_KEY_BACKGROUND))
            })
            .child("지정 안 함")
    }
}

fn settings_keycap(label: String, enabled: bool, theme: &Theme, scale: f32) -> Div {
    let border = px(BORDER_WIDTH, scale);
    let radius = theme.px(5., scale);
    div()
        .bg(SETTINGS_INK_EDGE)
        .rounded(radius)
        .pb(theme.px(3., scale))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .min_w(theme.px(40., scale))
                .h(theme.px(25., scale))
                .px(theme.px(8., scale))
                .rounded_t(radius)
                .border_l(border)
                .border_t(border)
                .border_r(border)
                .border_color(SETTINGS_KEY_BORDER)
                .bg(if enabled {
                    SETTINGS_KEY_BACKGROUND
                } else {
                    SETTINGS_DISABLED
                })
                .text_color(if enabled {
                    SETTINGS_TITLE
                } else {
                    SETTINGS_DISABLED_TEXT
                })
                .font_weight(FontWeight::BOLD)
                .child(label),
        )
}

pub(super) fn settings_gem_choice(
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
        .rounded(theme.px(4., scale))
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

pub(super) fn settings_clear(enabled: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(28., scale))
        .px(theme.px(10., scale))
        .rounded(theme.px(5., scale))
        .text_color(if enabled {
            SETTINGS_LABEL
        } else {
            SETTINGS_GHOST_DISABLED
        })
        .when(enabled, |button| {
            button.cursor_pointer().hover(|style| {
                style
                    .bg(SETTINGS_CONTROL_HOVER)
                    .text_color(SETTINGS_EMBER_HOVER)
            })
        })
        .child("해제")
}

pub(super) fn settings_notice(warning: bool, theme: &Theme, scale: f32) -> Div {
    let (background, text) = if warning {
        (SETTINGS_SELECTED, WARNING)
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

pub(super) fn settings_subtitle(label: &'static str) -> Div {
    div()
        .flex_shrink_0()
        .font_weight(FontWeight::BOLD)
        .text_color(SETTINGS_ACCENT)
        .child(label)
}

pub(super) fn settings_card(theme: &Theme, scale: f32) -> Div {
    let border = px(BORDER_WIDTH, scale);
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .bg(SETTINGS_CARD)
        .rounded(theme.px(4., scale))
        .border_r(border)
        .border_b(border)
        .border_l(border)
        .border_color(SETTINGS_CARD_BORDER)
        .child(
            div()
                .flex_shrink_0()
                .mx(border)
                .h(border)
                .bg(SETTINGS_GOLD_RULE),
        )
}

pub(super) fn settings_card_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .min_h(theme.px(42., scale))
        .px(theme.px(14., scale))
        .py(theme.px(9., scale))
}

pub(super) fn settings_card_rows(
    rows: impl IntoIterator<Item = Div>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let mut rows = rows.into_iter().peekable();
    let mut card = settings_card(theme, scale);
    while let Some(row) = rows.next() {
        card = card.child(row.when(rows.peek().is_some(), |row| {
            row.border_b(px(BORDER_WIDTH, scale))
                .border_color(SETTINGS_DIVIDER)
        }));
    }
    card
}

pub(super) fn settings_group(label: &'static str, card: Div, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(
            settings_subtitle(label)
                .text_size(theme.px(12., scale))
                .line_height(theme.px(16., scale))
                .mb(theme.px(6., scale)),
        )
        .child(card)
}

pub(super) fn settings_single_row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.px(16., scale))
}

pub(super) fn settings_secondary(theme: &Theme, scale: f32) -> Div {
    div()
        .text_color(SETTINGS_LABEL)
        .text_size(theme.px(12., scale))
        .line_height(theme.px(16., scale))
}

pub fn selectable(selected: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .px(theme.px(6., scale))
        .py(theme.px(2., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(gpui::transparent_black())
        .when(selected, |row| {
            row.border_color(ACCENT).text_color(ACCENT_TEXT)
        })
}

pub fn checkbox(checked: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(14., scale))
        .flex_shrink_0()
        .border(px(BORDER_WIDTH, scale))
        .p(theme.px(2., scale))
        .border_color(BORDER)
        .when(checked, |square| {
            square
                .border_color(ACCENT)
                .child(div().size_full().bg(ACCENT))
        })
}

pub fn close_button(theme: &Theme, scale: f32) -> Div {
    let border = px(BORDER_WIDTH, scale);
    div()
        .absolute()
        .top(-border)
        .right(-border)
        .size(theme.px(18., scale))
        .flex()
        .items_center()
        .justify_center()
        .border(border)
        .border_color(BUTTON_BORDER)
        .text_size(theme.px(11., scale))
        .line_height(theme.px(14., scale))
        .text_color(MUTED_TEXT)
        .hover(|style| style.bg(color(0xB23A2E)).text_color(gpui::white()))
        .child("✕")
}

/// 오버레이 헤더 우측에 공통으로 쓰는 무테 닫기 버튼.
pub fn header_close(theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(20., scale))
        .mr(-theme.px(4., scale))
        .pb(theme.px(1., scale))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(theme.px(4., scale))
        .text_size(theme.px(12., scale))
        .line_height(theme.px(12., scale))
        .text_color(MUTED_TEXT)
        .cursor_pointer()
        .hover(|style| style.bg(color(0xB23A2E)).text_color(gpui::white()))
        .child("✕")
}

pub fn keycap(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .px(theme.px(5., scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(BORDER)
        .text_color(TEXT)
        .child(label.into())
}

fn span_highlight(kind: SpanKind, muted: bool) -> Option<HighlightStyle> {
    (kind != SpanKind::Plain && (!muted || kind == SpanKind::Hint)).then(|| HighlightStyle {
        color: Some(span_color(kind).into()),
        ..Default::default()
    })
}

fn styled_run(spans: impl Iterator<Item = Span>, muted: bool) -> StyledText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for span in spans {
        let start = text.len();
        if start == 0 {
            text = span.text;
        } else {
            text.push_str(&span.text);
        }
        if let Some(style) = span_highlight(span.kind, muted) {
            highlights.push((start..text.len(), style));
        }
    }
    let text = StyledText::new(text);
    if highlights.is_empty() {
        text
    } else {
        text.with_highlights(highlights)
    }
}

fn direction_glyph(thin: &str) -> &'static str {
    match thin {
        "↑" => "⬆",
        "↗" => "⬈",
        "→" => "➡",
        "↘" => "⬊",
        "↓" => "⬇",
        "↙" => "⬋",
        "←" => "⬅",
        "↖" => "⬉",
        _ => unreachable!("unexpected direction span: {thin:?}"),
    }
}

fn icon_word_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    let (_, first) = chars.next()?;
    if first.is_whitespace() {
        return None;
    }
    for (preceding, (index, ch)) in (1..).zip(chars) {
        if ch.is_whitespace() {
            return Some(index);
        }
        if preceding == 8 {
            return Some(first.len_utf8());
        }
    }
    Some(text.len())
}

pub(super) fn rich_line(
    spans: Vec<Span>,
    muted: bool,
    sub: bool,
    icons: &IconSet,
    theme: &Theme,
    scale: f32,
) -> Div {
    let font_size = f32::from(theme.font_size) - if sub { 2. } else { 0. };
    let line_height = px(font_size * (LINE_HEIGHT / FONT_SIZE), scale);
    let row = div()
        .min_w_0()
        .when(muted, |row| row.opacity(0.55))
        .when(sub, |row| {
            row.text_size(px(font_size, scale)).line_height(line_height)
        })
        .text_color(if muted { MUTED_TEXT } else { TEXT });
    let is_inline = |span: &Span| {
        matches!(
            span.kind,
            SpanKind::Key | SpanKind::Direction | SpanKind::Icon(_)
        )
    };
    let Some(first_inline) = spans.iter().position(is_inline) else {
        return row.child(styled_run(spans.into_iter(), muted));
    };
    let keep_text_spacing = spans[first_inline..]
        .iter()
        .any(|span| matches!(span.kind, SpanKind::Direction | SpanKind::Icon(_)));
    let gap = if keep_text_spacing {
        Pixels::ZERO
    } else {
        theme.px(4., scale)
    };
    let mut row = row.flex().flex_wrap().items_center().gap_x(gap);
    let mut spans = spans.into_iter().peekable();
    while let Some(next) = spans.peek() {
        match next.kind {
            SpanKind::Key => {
                let key = keycap(spans.next().unwrap().text, theme, scale);
                row = row.child(if keep_text_spacing {
                    key.mx(theme.px(2., scale))
                } else {
                    key
                });
            }
            SpanKind::Direction => {
                let arrow = spans.next().unwrap();
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .font_family("Segoe UI Symbol")
                        .font_weight(FontWeight::BOLD)
                        .text_color(span_color(SpanKind::Direction))
                        .child(direction_glyph(&arrow.text)),
                );
            }
            SpanKind::Icon(icon) => {
                spans.next();
                let Some(image) = icons.inline(icon, line_height) else {
                    continue;
                };
                let image = image.mr(theme.px(2., scale));
                if let Some(span) = spans.peek_mut().filter(|span| !is_inline(span))
                    && let Some(end) = icon_word_end(&span.text)
                {
                    let mut word = StyledText::new(&span.text[..end]);
                    if let Some(style) = span_highlight(span.kind, muted) {
                        word = word.with_highlights([(0..end, style)]);
                    }
                    if end == span.text.len() {
                        spans.next();
                    } else {
                        span.text.replace_range(..end, "");
                    }
                    row = row.child(
                        div()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .max_w_full()
                            .child(image)
                            .child(div().min_w_0().child(word)),
                    );
                } else {
                    row = row.child(image);
                }
            }
            _ => {
                let run = std::iter::from_fn(|| spans.next_if(|span| !is_inline(span)));
                row = row.child(div().min_w_0().child(styled_run(run, muted)));
            }
        }
    }
    row
}

#[cfg(test)]
mod tests {
    use super::{direction_glyph, icon_word_end};

    #[test]
    fn direction_glyph_preserves_all_eight_headings() {
        for (thin, bold) in [
            ("↑", "⬆"),
            ("↗", "⬈"),
            ("→", "➡"),
            ("↘", "⬊"),
            ("↓", "⬇"),
            ("↙", "⬋"),
            ("←", "⬅"),
            ("↖", "⬉"),
        ] {
            assert_eq!(direction_glyph(thin), bold);
        }
    }

    #[test]
    fn icon_word_ends_at_first_whitespace() {
        assert_eq!(icon_word_end("Go there"), Some(2));
        assert_eq!(icon_word_end("Go"), Some(2));
        assert_eq!(icon_word_end(" Go"), None);
        assert_eq!(icon_word_end(""), None);
    }

    #[test]
    fn long_icon_word_binds_only_its_first_character() {
        assert_eq!(icon_word_end("abcdefghijklmnop"), Some(1));
        assert_eq!(icon_word_end("abcdefghi next"), Some(1));
    }

    #[test]
    fn eight_character_icon_word_binds_in_full() {
        assert_eq!(icon_word_end("abcdefgh next"), Some(8));
        assert_eq!(icon_word_end("abcdefgh"), Some(8));
    }

    #[test]
    fn icon_word_counts_hangul_scalars_but_returns_byte_positions() {
        assert_eq!(icon_word_end("약품 상자"), Some("약품".len()));
        assert_eq!(
            icon_word_end("가나다라마바사아 다음"),
            Some("가나다라마바사아".len())
        );
        assert_eq!(icon_word_end("가나다라마바사아자"), Some("가".len()));
    }
}
