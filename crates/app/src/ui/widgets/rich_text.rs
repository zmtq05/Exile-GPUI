use exile_core::guide::{Span, SpanKind};
use gpui::{Div, FontWeight, HighlightStyle, Pixels, StyledText, div, prelude::*};

use super::{
    super::{
        icon_set::IconSet,
        keep_all::{keep_all, push_keep_all},
        theme::*,
    },
    controls::keycap,
};

/// 한글 단어가 중간에서 끊기지 않게 감싼 문장.
pub(crate) fn sentence(text: impl AsRef<str>) -> Div {
    div().child(keep_all(text.as_ref()))
}

fn span_highlight(kind: SpanKind, muted: bool, theme: &Theme) -> Option<HighlightStyle> {
    (kind != SpanKind::Plain && (!muted || kind == SpanKind::Hint)).then(|| HighlightStyle {
        color: Some(theme.span_color(kind).into()),
        ..Default::default()
    })
}

fn styled_run(spans: impl Iterator<Item = Span>, muted: bool, theme: &Theme) -> StyledText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for span in spans {
        let start = text.len();
        push_keep_all(&mut text, &span.text);
        if let Some(style) = span_highlight(span.kind, muted, theme) {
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

pub(crate) fn rich_line(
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
        .text_color(if muted {
            theme.colors.muted_text
        } else {
            theme.colors.text
        });
    let is_inline = |span: &Span| {
        matches!(
            span.kind,
            SpanKind::Key | SpanKind::Direction | SpanKind::Icon(_)
        )
    };
    let Some(first_inline) = spans.iter().position(is_inline) else {
        return row.child(styled_run(spans.into_iter(), muted, theme));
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
                        .font_family(SYMBOL_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.span_color(SpanKind::Direction))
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
                    let text = keep_all(&span.text[..end]);
                    let len = text.len();
                    let mut word = StyledText::new(text);
                    if let Some(style) = span_highlight(span.kind, muted, theme) {
                        word = word.with_highlights([(0..len, style)]);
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
            SpanKind::Plain
            | SpanKind::Muted
            | SpanKind::Area
            | SpanKind::Quest
            | SpanKind::QuestItem
            | SpanKind::Hint
            | SpanKind::Npc
            | SpanKind::Monster
            | SpanKind::Buy
            | SpanKind::Gem(_) => {
                let run = std::iter::from_fn(|| spans.next_if(|span| !is_inline(span)));
                row = row.child(div().min_w_0().child(styled_run(run, muted, theme)));
            }
        }
    }
    row
}

pub(crate) fn single_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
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
