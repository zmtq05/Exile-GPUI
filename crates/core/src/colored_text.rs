use std::ops::Range;

use serde::{Deserialize, Serialize};

pub fn parse_hex_rgb(text: &str) -> Option<u32> {
    parse_rgb_digits(text.strip_prefix('#').unwrap_or(text))
}

/// `RRGGBB`(앞의 `#`은 있어도 됨)를 읽는다.
pub fn parse_hex(text: &str) -> Option<u32> {
    parse_hex_rgb(text.trim())
}

pub fn hex_label(rgb: u32) -> String {
    format!("{:06X}", rgb & 0xFF_FFFF)
}

pub(crate) fn single_line_text(text: &str, max_chars: usize) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .take(max_chars)
        .collect()
}

pub(crate) fn parse_rgb_digits(text: &str) -> Option<u32> {
    if text.len() != 6 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(text, 16).ok()
}

/// 글과 그 글에 칠한 색. 색은 글자에 섞지 않고 바이트 범위로 따로 둔다.
///
/// 범위는 비어 있거나 겹치지 않고 앞에서부터 놓이며, 맞닿은 같은 색은 하나로 잇는다. 줄바꿈은
/// 칠하지 않는다. 그래서 같게 보이는 글은 항상 같은 값이다.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct ColoredText {
    text: String,
    colors: Vec<(Range<usize>, u32)>,
}

/// 색이 없으면 글만, 있으면 색이 바뀌는 곳마다 나눈 조각을 저장한다.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Saved {
    Plain(String),
    Runs(Vec<SavedRun>),
}

#[derive(Serialize, Deserialize)]
struct SavedRun {
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
}

impl From<Saved> for ColoredText {
    fn from(saved: Saved) -> Self {
        match saved {
            Saved::Plain(text) => text.into(),
            Saved::Runs(runs) => {
                let mut text = Self::default();
                for run in runs {
                    text.push_str(&run.text, run.color.as_deref().and_then(parse_hex));
                }
                text
            }
        }
    }
}

impl From<ColoredText> for Saved {
    fn from(text: ColoredText) -> Self {
        if text.colors.is_empty() {
            return Self::Plain(text.text);
        }
        Self::Runs(
            text.runs()
                .map(|(text, color)| SavedRun {
                    text: text.to_owned(),
                    color: color.map(hex_label),
                })
                .collect(),
        )
    }
}

impl From<String> for ColoredText {
    fn from(text: String) -> Self {
        Self {
            text,
            colors: Vec::new(),
        }
    }
}

impl From<&str> for ColoredText {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl ColoredText {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn colors(&self) -> &[(Range<usize>, u32)] {
        &self.colors
    }

    /// 색이 바뀌는 곳마다 나눈 조각.
    pub fn runs(&self) -> impl Iterator<Item = (&str, Option<u32>)> {
        let mut at = 0;
        let mut runs = Vec::with_capacity(self.colors.len() * 2 + 1);
        for (range, rgb) in &self.colors {
            runs.push((&self.text[at..range.start], None));
            runs.push((&self.text[range.clone()], Some(*rgb)));
            at = range.end;
        }
        runs.push((&self.text[at..], None));
        runs.into_iter().filter(|(text, _)| !text.is_empty())
    }

    pub fn push_str(&mut self, text: &str, color: Option<u32>) {
        let color = color.map(|rgb| rgb & 0xFF_FFFF);
        for piece in text.split_inclusive(['\r', '\n']) {
            let start = self.text.len();
            self.text.push_str(piece);
            let end = start + piece.trim_end_matches(['\r', '\n']).len();
            let Some(rgb) = color.filter(|_| start < end) else {
                continue;
            };
            match self.colors.last_mut() {
                Some((range, last)) if range.end == start && *last == rgb => range.end = end,
                _ => self.colors.push((start..end, rgb)),
            }
        }
    }

    pub fn push(&mut self, other: &Self) {
        for (text, color) in other.runs() {
            self.push_str(text, color);
        }
    }

    pub fn slice(&self, range: Range<usize>) -> Self {
        Self {
            text: self.text[range.clone()].to_owned(),
            colors: self
                .colors
                .iter()
                .filter_map(|(color, rgb)| {
                    let start = color.start.max(range.start);
                    let end = color.end.min(range.end);
                    (start < end).then(|| (start - range.start..end - range.start, *rgb))
                })
                .collect(),
        }
    }

    pub fn replace(&mut self, range: Range<usize>, with: &Self) {
        let mut replaced = self.slice(0..range.start);
        replaced.push(with);
        replaced.push(&self.slice(range.end..self.text.len()));
        *self = replaced;
    }

    /// `range`의 색을 바꾼다. `None`은 색을 지운다.
    pub fn set_color(&mut self, range: Range<usize>, color: Option<u32>) {
        let mut painted = Self::default();
        painted.push_str(&self.text[range.clone()], color);
        self.replace(range, &painted);
    }

    /// `range`를 바꿔 넣을 글자가 이어받을 색. 바뀌는 첫 글자를, 바뀌는 글자가 없으면 바로 앞
    /// 글자를 따른다.
    pub fn color_for_insert(&self, range: &Range<usize>) -> Option<u32> {
        self.colors
            .iter()
            .find(|(color, _)| {
                if range.is_empty() {
                    color.start < range.start && range.start <= color.end
                } else {
                    color.contains(&range.start)
                }
            })
            .map(|&(_, rgb)| rgb)
    }

    pub fn lines(&self) -> impl Iterator<Item = Self> {
        let mut start = 0;
        self.text.split('\n').map(move |line| {
            let range = start..start + line.len();
            start = range.end + 1;
            self.slice(range)
        })
    }

    /// 줄바꿈을 뺀 앞의 `max_chars` 글자.
    pub fn single_line(&self, max_chars: usize) -> Self {
        let mut line = Self::default();
        let mut room = max_chars;
        for (text, color) in self.runs() {
            let kept = single_line_text(text, room);
            room -= kept.chars().count();
            line.push_str(&kept, color);
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFF0000;
    const BLUE: u32 = 0x0000FF;

    fn runs(runs: &[(&str, Option<u32>)]) -> ColoredText {
        let mut text = ColoredText::default();
        for &(run, color) in runs {
            text.push_str(run, color);
        }
        text
    }

    #[test]
    fn painting_splits_and_joins_runs_without_touching_the_text() {
        let mut text = ColoredText::from("불 저항");
        text.set_color(0..10, Some(RED));
        assert_eq!(text, runs(&[("불 저항", Some(RED))]));
        text.set_color(4..7, Some(BLUE));
        assert_eq!(
            text,
            runs(&[("불 ", Some(RED)), ("저", Some(BLUE)), ("항", Some(RED))])
        );
        text.set_color(4..7, Some(RED));
        assert_eq!(text.colors(), [(0..10, RED)]);
        text.set_color(0..4, None);
        assert_eq!(text, runs(&[("불 ", None), ("저항", Some(RED))]));
        assert_eq!(text.text(), "불 저항");
    }

    #[test]
    fn line_breaks_are_never_painted() {
        let mut text = ColoredText::from("가\n\n나");
        text.set_color(0..8, Some(RED));
        assert_eq!(text.colors(), [(0..3, RED), (5..8, RED)]);
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [
                runs(&[("가", Some(RED))]),
                ColoredText::default(),
                runs(&[("나", Some(RED))]),
            ]
        );
    }

    #[test]
    fn edits_move_the_colors_after_them() {
        let mut text = runs(&[("a", None), ("bcd", Some(RED)), ("e", None)]);
        text.replace(0..1, &"xyz".into());
        assert_eq!(text.colors(), [(3..6, RED)]);
        // 색 글자 가운데에 넣은 색 없는 글자는 색을 나눈다.
        text.replace(4..5, &"--".into());
        assert_eq!(text.text(), "xyzb--de");
        assert_eq!(text.colors(), [(3..4, RED), (6..7, RED)]);
        text.replace(4..6, &ColoredText::default());
        assert_eq!(text.colors(), [(3..5, RED)]);
    }

    #[test]
    fn inserted_text_follows_the_replaced_or_previous_letter() {
        let text = runs(&[("a", None), ("bc", Some(RED)), ("d", None)]);
        for (range, color) in [
            (0..0, None),
            (1..1, None),
            (2..2, Some(RED)),
            (3..3, Some(RED)),
            (4..4, None),
            (0..2, None),
            (1..4, Some(RED)),
            (3..4, None),
        ] {
            assert_eq!(text.color_for_insert(&range), color, "{range:?}");
        }
    }

    #[test]
    fn plain_text_saves_as_a_string_and_colors_as_runs() {
        let plain = ColoredText::from("보스 §FF0000: 불§");
        let colored = runs(&[("보스 ", None), ("불", Some(RED))]);
        let json = serde_json::to_string(&[&plain, &colored]).unwrap();
        assert_eq!(
            json,
            r#"["보스 §FF0000: 불§",[{"text":"보스 "},{"text":"불","color":"FF0000"}]]"#
        );
        assert_eq!(
            serde_json::from_str::<Vec<ColoredText>>(&json).unwrap(),
            [plain, colored]
        );
        // 읽을 수 없는 색은 글을 남기고 색만 버린다.
        assert_eq!(
            serde_json::from_str::<ColoredText>(r#"[{"text":"불","color":"빨강"}]"#).unwrap(),
            "불".into()
        );
    }

    #[test]
    fn only_note_colors_trim_whitespace_and_raw_digits_never_accept_a_hash() {
        assert_eq!(parse_hex(" #ff0000 "), Some(RED));
        assert_eq!(parse_hex_rgb("#ff0000"), Some(RED));
        assert_eq!(parse_hex_rgb(" #ff0000 "), None);
        assert_eq!(parse_rgb_digits("#ff0000"), None);
        assert_eq!(parse_hex("##ff0000"), None);
    }

    #[test]
    fn cutting_a_line_keeps_the_colors_of_what_is_left() {
        let line = runs(&[("가\n나", Some(RED)), ("다라", Some(BLUE))]);
        assert_eq!(
            line.single_line(3),
            runs(&[("가나", Some(RED)), ("다", Some(BLUE))])
        );
    }
}
