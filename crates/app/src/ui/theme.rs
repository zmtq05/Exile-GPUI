//! 공통 표현. 글꼴·여백·행은 글자 크기에 비례하고 테두리와 모서리는 물리 크기가 고정된다.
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

/// No fixed height: callers choose an intrinsic body or a full-window panel.
pub fn panel(theme: &Theme, scale: f32) -> Div {
    padded(panel_frame(theme, scale), theme, scale)
}

pub(super) fn padded(content: Div, theme: &Theme, scale: f32) -> Div {
    content.px(theme.px(10., scale)).py(theme.px(8., scale))
}

/// Keep chrome outside the guide's clipping viewport.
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

pub fn title_row() -> Div {
    div()
        .flex_shrink_0()
        .font_weight(FontWeight::BOLD)
        .text_color(span_color(SpanKind::Npc))
        .child("설정")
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

/// Compact text controls, used only in the active settings window.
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

pub fn settings_hover(element: Div) -> Div {
    element
        .cursor_pointer()
        .hover(|style| style.bg(color(0x282828)))
}

pub(super) fn settings_choice(selected: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .px(theme.px(5., scale))
        .py(theme.px(2., scale))
        .when(selected, |row| {
            row.text_color(ACCENT_TEXT).bg(color(0x26241A))
        })
}

pub(super) fn settings_heading(label: &'static str, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .pt(theme.px(5., scale))
        .font_weight(FontWeight::BOLD)
        .underline()
        .child(label)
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

/// Byte end of the adjacent word, or of its first scalar if the word exceeds eight.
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

/// Adjacent colored names and particles share one wrapping text layout.
/// Keycaps, direction glyphs and icons interrupt that layout as separate elements.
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
    // Direction glyphs and icons keep the spacing already present in the text.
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
