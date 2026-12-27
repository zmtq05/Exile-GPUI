use exile_core::guide::{Span, SpanKind};
use gpui::{Div, HighlightStyle, Pixels, StyledText, div, prelude::*};

use super::{
    super::{
        icon_set::IconSet,
        keep_all::{keep_all, push_keep_all},
        theme::*,
    },
    controls::key_combo,
    icons::{Icon, icon},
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

fn direction_icon(thin: &str) -> Icon {
    match thin {
        "↑" => Icon::Up,
        "↗" => Icon::UpRight,
        "→" => Icon::Right,
        "↘" => Icon::DownRight,
        "↓" => Icon::Down,
        "↙" => Icon::DownLeft,
        "←" => Icon::Left,
        "↖" => Icon::UpLeft,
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
    let font_size = theme.px(if sub { TEXT_SUB } else { FONT_SIZE }, scale);
    let line_height = font_size * (LINE_HEIGHT / FONT_SIZE);
    let row = div()
        .min_w_0()
        .when(sub, |row| row.text_size(font_size).line_height(line_height))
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
    // 젬 구매 안내에서 첫 조합과 떼는 보조 키를 지나 마지막 키만 계속 누른다.
    let purchase_binding = if spans.iter().any(|s| s.kind == SpanKind::Buy) {
        spans
            .iter()
            .find(|s| s.kind == SpanKind::Key)
            .map(|s| s.text.clone())
    } else {
        None
    };
    let mut spans = spans.into_iter().peekable();
    while let Some(next) = spans.peek() {
        match next.kind {
            SpanKind::Key => {
                let label = spans.next().unwrap().text;
                let key = if let Some(binding) = &purchase_binding
                    && binding.rsplit('+').next() == Some(label.as_str())
                {
                    super::key_hold::hold_key(
                        &label,
                        binding,
                        crate::copy::hotkey::HoldKind::Long,
                        theme,
                        scale,
                    )
                } else {
                    key_combo(&label, theme, scale)
                }
                .max_w_full()
                .flex_wrap();
                row = row.child(if keep_text_spacing {
                    key.mx(theme.px(2., scale))
                } else {
                    key
                });
            }
            SpanKind::Direction => {
                let arrow = spans.next().unwrap();
                row = row.child(
                    icon(direction_icon(&arrow.text), font_size)
                        .text_color(theme.span_color(SpanKind::Direction)),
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
    use super::{Icon, direction_icon, icon_word_end};

    #[test]
    fn direction_icon_preserves_all_eight_headings() {
        for (thin, expected) in [
            ("↑", Icon::Up),
            ("↗", Icon::UpRight),
            ("→", Icon::Right),
            ("↘", Icon::DownRight),
            ("↓", Icon::Down),
            ("↙", Icon::DownLeft),
            ("←", Icon::Left),
            ("↖", Icon::UpLeft),
        ] {
            assert_eq!(direction_icon(thin), expected);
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
