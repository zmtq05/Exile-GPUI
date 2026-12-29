use quick_xml::Reader;
use quick_xml::events::Event;

use super::decode::decode;

pub const MAX_NOTE_CHARS: usize = 64 * 1024;
const MAX_HEADING_CHARS: usize = 40;
pub(super) const LEVEL_WORDS: [&str; 7] = ["levels", "level", "lvls", "lvl", "lv", "레벨", "렙"];

#[derive(Clone, PartialEq, Eq)]
pub struct NoteSpan {
    pub rgb: Option<u32>,
    pub text: String,
}

impl std::fmt::Debug for NoteSpan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NoteSpan")
            .field("rgb", &self.rgb)
            .field(
                "text",
                &format_args!("<{} chars>", self.text.chars().count()),
            )
            .finish()
    }
}

pub type NoteLine = Vec<NoteSpan>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKey {
    Act(u8),
    Level(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSection {
    pub key: Option<SectionKey>,
    pub lines: Vec<NoteLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PobNotes {
    pub sections: Vec<NoteSection>,
}

impl SectionKey {
    fn act(self) -> Option<u32> {
        match self {
            Self::Act(act) => Some(u32::from(act)),
            Self::Level(_) => None,
        }
    }

    fn level(self) -> Option<u32> {
        match self {
            Self::Level(level) => Some(level),
            Self::Act(_) => None,
        }
    }
}

impl PobNotes {
    pub fn current_section(&self, act: u8, level: Option<u32>) -> Option<usize> {
        let highest_reached = |start: fn(SectionKey) -> Option<u32>, reached: u32| {
            self.sections
                .iter()
                .enumerate()
                .filter_map(|(index, section)| {
                    let threshold = start(section.key?)?;
                    (threshold <= reached).then_some((threshold, index))
                })
                .max()
                .map(|(_, index)| index)
        };
        let has_act_headings = self
            .sections
            .iter()
            .any(|section| section.key.and_then(SectionKey::act).is_some());
        if has_act_headings {
            highest_reached(SectionKey::act, u32::from(act))
        } else {
            highest_reached(SectionKey::level, level?)
        }
    }

    /// The heading text of a section that starts exactly at `level`.
    pub fn level_heading(&self, level: u32) -> Option<String> {
        let section = self
            .sections
            .iter()
            .rfind(|section| section.key == Some(SectionKey::Level(level)))?;
        let line = plain(section.lines.first()?);
        let title = heading_parts(&line).title;
        Some(title.to_owned())
    }
}

pub fn notes_from_raw(raw: &str) -> Option<PobNotes> {
    parse_notes(&notes_text(&decode(raw).ok()?)?)
}

/// Read the first direct Notes child, even when empty. A partial document has no notes.
pub fn notes_text(xml: &[u8]) -> Option<String> {
    let mut reader = Reader::from_reader(xml);
    let mut depth = 0usize;
    let mut notes = None;
    let mut reading = false;
    let mut remaining = MAX_NOTE_CHARS;
    let mut append = |text: &mut String, chunk: &str| {
        let mut chars = chunk.chars();
        remaining -= chars.by_ref().take(remaining).count();
        text.push_str(&chunk[..chunk.len() - chars.as_str().len()]);
    };
    loop {
        let event = reader.read_event().ok()?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(element) | Event::Empty(element) => {
                if notes.is_none() && depth == 1 && element.name().as_ref() == "Notes" {
                    notes = Some(String::new());
                    reading = !empty;
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == 1 {
                    reading = false;
                }
            }
            Event::Text(chunk) if reading => append(notes.as_mut()?, chunk.as_ref()),
            Event::CData(chunk) if reading => append(notes.as_mut()?, chunk.as_ref()),
            Event::GeneralRef(reference) if reading => {
                let mut buffer = [0; 4];
                let chunk = if let Some(ch) = reference.resolve_char_ref().ok()? {
                    ch.encode_utf8(&mut buffer)
                } else {
                    quick_xml::escape::resolve_predefined_entity(&reference)?
                };
                append(notes.as_mut()?, chunk);
            }
            Event::Eof => return if depth == 0 { notes } else { None },
            Event::Text(_)
            | Event::CData(_)
            | Event::Comment(_)
            | Event::Decl(_)
            | Event::PI(_)
            | Event::DocType(_)
            | Event::GeneralRef(_) => {}
        }
    }
}

pub fn parse_notes(text: &str) -> Option<PobNotes> {
    let text: String = text.chars().take(MAX_NOTE_CHARS).collect();
    let text = text.replace("\r\n", "\n");
    let lines = text
        .split(['\n', '\r'])
        .map(str::trim_end)
        .skip_while(|line| line.is_empty())
        .map(colored_spans);
    let mut sections: Vec<NoteSection> = Vec::new();
    for line in lines {
        let content = plain(&line);
        if sections.is_empty() && content.trim().is_empty() {
            continue;
        }
        let key = heading_key(&content);
        match sections.last_mut() {
            Some(section) if key.is_none() => section.lines.push(line),
            _ => sections.push(NoteSection {
                key,
                lines: vec![line],
            }),
        }
    }
    for section in &mut sections {
        while section
            .lines
            .last()
            .is_some_and(|line| plain(line).trim().is_empty())
        {
            section.lines.pop();
        }
    }
    (!sections.is_empty()).then_some(PobNotes { sections })
}

pub(super) fn without_colors(text: std::borrow::Cow<'_, str>) -> String {
    if !text.contains('^') {
        return text.into_owned();
    }
    let mut plain = String::with_capacity(text.len());
    visit_color_runs(&text, |_, run| plain.push_str(run));
    plain
}

fn plain(line: &NoteLine) -> String {
    line.iter().map(|span| span.text.as_str()).collect()
}

/// PoB's `^0`-`^9` palette. Black (`^0`) and white (`^7`) use the normal text color.
fn digit_color(digit: u32) -> Option<u32> {
    [
        None,
        Some(0xff_0000),
        Some(0x00_ff00),
        Some(0x00_00ff),
        Some(0xff_ff00),
        Some(0xff_00ff),
        Some(0x00_ffff),
        None,
        Some(0xb3_b3b3),
        Some(0x6e_6e6e),
    ][digit as usize]
}

fn colored_spans(line: &str) -> NoteLine {
    let mut spans = Vec::new();
    visit_color_runs(line, |rgb, text| {
        if !text.is_empty() || spans.is_empty() {
            spans.push(NoteSpan {
                rgb,
                text: text.to_owned(),
            });
        }
    });
    spans
}

fn visit_color_runs(line: &str, mut visit: impl FnMut(Option<u32>, &str)) {
    let mut color = None;
    let mut start = 0;
    for (caret, _) in line.match_indices('^') {
        let after = &line[caret + 1..];
        let code = if let Some(digit) = after.chars().next().and_then(|ch| ch.to_digit(10)) {
            Some((digit_color(digit), 1))
        } else {
            after
                .strip_prefix(['x', 'X'])
                .and_then(|hex| hex.get(..6))
                .and_then(crate::colored_text::parse_rgb_digits)
                .map(|rgb| ((rgb != 0xff_ffff && rgb != 0).then_some(rgb), 7))
        };
        if let Some((next, len)) = code {
            if start < caret {
                visit(color, &line[start..caret]);
            }
            color = next;
            start = caret + 1 + len;
        }
    }
    visit(color, &line[start..]);
}

fn heading_end(after: &str) -> bool {
    after.is_empty()
        || after.starts_with(['-', '~', ':', '–', '—', '(', '|', '/', '+'])
        || after.starts_with("to ")
}

struct HeadingParts<'a> {
    label: &'a str,
    title: &'a str,
}

fn heading_parts(line: &str) -> HeadingParts<'_> {
    let is_decoration =
        |ch: char| ch.is_whitespace() || matches!(ch, '#' | '-' | '=' | '*' | '_' | '|' | ':');
    let title = line.trim_matches(is_decoration);
    if let Some((label, suffix)) = title.strip_prefix('[').and_then(|s| s.split_once(']'))
        && (suffix.starts_with(char::is_whitespace) || heading_end(suffix))
    {
        let label = label.trim_matches(is_decoration);
        return HeadingParts {
            label,
            title: if suffix.is_empty() { label } else { title },
        };
    }
    HeadingParts {
        label: title,
        title,
    }
}

fn heading_key(line: &str) -> Option<SectionKey> {
    let HeadingParts { label, title } = heading_parts(line);
    if label.is_empty() || title.chars().count() > MAX_HEADING_CHARS {
        return None;
    }
    let lower = label.to_lowercase();
    let number_after = |prefix: &str| -> Option<u32> {
        let rest = lower
            .strip_prefix(prefix)?
            .trim_start_matches(|ch: char| ch.is_whitespace() || matches!(ch, '.' | ':'));
        let count = rest.bytes().take_while(u8::is_ascii_digit).count();
        if count == 0 || !heading_end(rest[count..].trim_start()) {
            return None;
        }
        rest[..count].parse().ok()
    };
    for prefix in ["acts", "act", "액트"] {
        if let Some(act) = number_after(prefix) {
            return u8::try_from(act).ok().map(SectionKey::Act);
        }
    }
    for prefix in LEVEL_WORDS {
        if let Some(level) = number_after(prefix) {
            return Some(SectionKey::Level(level));
        }
    }
    let count = lower.bytes().take_while(u8::is_ascii_digit).count();
    if count == 0 {
        return None;
    }
    let digits = &lower[..count];
    let mut rest = lower[count..].trim_start();
    if let Some(end) = rest.strip_prefix(['~', '-', '–', '—']) {
        let end = end.trim_start();
        let count = end.bytes().take_while(u8::is_ascii_digit).count();
        if count == 0 {
            return None;
        }
        rest = end[count..].trim_start();
    }
    if let Some(after) = rest.strip_prefix('막')
        && (after.starts_with(char::is_whitespace) || heading_end(after))
    {
        return digits.parse().ok().map(SectionKey::Act);
    }
    let after = rest
        .strip_prefix("레벨")
        .or_else(|| rest.strip_prefix("렙"))?
        .trim_start();
    heading_end(after)
        .then(|| digits.parse().ok().map(SectionKey::Level))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stripping_and_rendering_keep_the_same_literal_text() {
        for (input, expected) in [
            ("", ""),
            ("한글🦀", "한글🦀"),
            ("^0^1^2^3^4^5^6^7^8^9", ""),
            ("^1가^Xab12Ef나^x000000🦀^7", "가나🦀"),
            ("^x1234567^^2글^", "7^글^"),
            ("^x12^3가^X12345", "^x12가^X12345"),
            ("^x12345한^x+12345^z^９", "^x12345한^x+12345^z^９"),
        ] {
            assert_eq!(without_colors(input.into()), expected, "{input}");
            assert_eq!(plain(&colored_spans(input)), expected, "{input}");
        }
    }

    #[test]
    fn adjacent_colors_and_resets_preserve_span_boundaries() {
        let spans = colored_spans("^1^2가^z^2나^Xab12Ef다^xFFFFFF라^1마^x000000바^7");
        assert_eq!(
            spans
                .iter()
                .map(|s| (s.rgb, s.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (Some(0x00_ff00), "가^z"),
                (Some(0x00_ff00), "나"),
                (Some(0xab_12ef), "다"),
                (None, "라"),
                (Some(0xff_0000), "마"),
                (None, "바"),
            ]
        );
        let only_codes = colored_spans("^1^2");
        assert_eq!(only_codes.len(), 1);
        assert_eq!(only_codes[0].rgb, Some(0x00_ff00));
        assert!(only_codes[0].text.is_empty());
    }

    #[test]
    fn stripping_dense_colors_keeps_the_entire_label() {
        let label = "^1가^xABCDEF나^7".repeat(MAX_NOTE_CHARS);
        assert_eq!(without_colors(label.into()), "가나".repeat(MAX_NOTE_CHARS));
    }

    #[test]
    fn plain_owned_labels_reuse_their_buffer() {
        let label = String::from("레벨 12");
        let ptr = label.as_ptr();
        let stripped = without_colors(label.into());
        assert_eq!(stripped, "레벨 12");
        assert_eq!(stripped.as_ptr(), ptr);
    }

    #[test]
    fn leading_color_codes_and_whitespace_leave_the_first_heading_in_place() {
        let blanks = "\r\n ^2\t^7\r^x00aa00\n";
        assert!(parse_notes(blanks).is_none());
        let notes = parse_notes(&format!("{blanks}^4레벨 12^7\r\n\r\n내용\r^2^7\r\n")).unwrap();
        assert_eq!(notes.sections.len(), 1);
        let section = &notes.sections[0];
        assert_eq!(section.key, Some(SectionKey::Level(12)));
        assert_eq!(section.lines.len(), 3);
        assert_eq!(section.lines[0][0].rgb, Some(0xff_ff00));
        assert_eq!(section.lines[1][0].text, "");
        assert_eq!(section.lines[2][0].text, "내용");
    }

    #[test]
    fn leading_crlf_pairs_count_toward_the_character_limit() {
        let blanks = "\r\n".repeat(MAX_NOTE_CHARS / 2 - 1);
        assert_eq!(parse_notes(&format!("{blanks}가나다")), parse_notes("가나"));
    }

    #[test]
    fn unordered_levels_select_the_last_heading_at_the_highest_reached_level() {
        let notes = parse_notes("Level 30: gems\nLevel 30: gear\nLevel 12\nLevel 50").unwrap();
        assert_eq!(notes.current_section(1, Some(30)), Some(1));
        assert_eq!(notes.level_heading(30).as_deref(), Some("Level 30: gear"));
        assert_eq!(notes.current_section(1, Some(35)), Some(1));
        assert_eq!(notes.level_heading(35), None);
    }

    #[test]
    fn nonbreaking_space_in_act_heading_preserves_navigation() {
        let notes = parse_notes("Act 1\nAct\u{a0}2\nAct 3").unwrap();
        let current = notes.current_section(2, None).unwrap();
        assert_eq!(notes.sections[current].key, Some(SectionKey::Act(2)));
    }

    #[test]
    fn korean_act_references_in_prose_do_not_override_level_navigation() {
        let notes =
            parse_notes("레벨 1\n2막에서 젬 구매\n12레벨\n3막까지 사용\n30렙\n4막부터 교체")
                .unwrap();
        assert_eq!(notes.sections.len(), 3);
        assert_eq!(notes.current_section(1, Some(12)), Some(1));
        assert_eq!(notes.current_section(2, Some(30)), Some(2));
        assert_eq!(notes.current_section(2, None), None);
    }

    #[test]
    fn labeled_act_headings_take_priority_over_levels() {
        let notes = parse_notes("안내\n^2[액트 2] 보스^7\n3막 준비\n레벨 30").unwrap();
        assert_eq!(notes.current_section(1, Some(30)), None);
        assert_eq!(notes.current_section(2, Some(30)), Some(1));
        assert_eq!(notes.current_section(3, None), Some(2));
        assert_eq!(notes.sections[1].lines[0][0].rgb, Some(0x00_ff00));
    }

    #[test]
    fn labeled_level_ranges_keep_the_full_title_for_level_up() {
        let notes = notes_from_raw(
            "<PathOfBuilding><Notes>안내\n^3[12–24레벨]^7 젬 교체\n12레벨부터 사용\n25—29렙: 장비\n[레벨 30]</Notes></PathOfBuilding>",
        )
        .unwrap();
        assert_eq!(notes.current_section(1, Some(11)), None);
        assert_eq!(notes.current_section(1, Some(12)), Some(1));
        assert_eq!(notes.current_section(1, Some(24)), Some(1));
        assert_eq!(notes.current_section(1, Some(25)), Some(2));
        assert_eq!(
            notes.level_heading(12).as_deref(),
            Some("[12–24레벨] 젬 교체")
        );
        assert_eq!(notes.level_heading(24), None);
        assert_eq!(notes.level_heading(30).as_deref(), Some("레벨 30"));
    }

    #[test]
    fn decorated_level_labels_restore_navigation_and_level_up_titles() {
        let notes = notes_from_raw(
            "<PathOfBuilding><Notes>안내\n[**30레벨**]\n젬 교체</Notes></PathOfBuilding>",
        )
        .unwrap();
        assert_eq!(notes.current_section(1, Some(29)), None);
        assert_eq!(notes.current_section(1, Some(30)), Some(1));
        assert_eq!(notes.level_heading(30).as_deref(), Some("30레벨"));
    }

    #[test]
    fn decorated_act_labels_still_take_priority_over_levels() {
        let notes = parse_notes("레벨 1\n[== Act 3 ==]\n장비 교체").unwrap();
        assert_eq!(notes.current_section(2, Some(30)), None);
        assert_eq!(notes.current_section(3, Some(30)), Some(1));
    }

    #[test]
    fn incomplete_tags_and_sentences_are_not_headings() {
        let long = format!("[액트 2] {}", "가".repeat(MAX_HEADING_CHARS));
        for text in [
            "[12렙",
            "[**30레벨**",
            "[== 2막 ==]에서 젬 구매",
            "12렙]",
            "[12렙부터] 교체",
            "[2막]에서 젬 구매",
            "[장비] 12렙",
            "12–레벨",
            "12–24레벨부터 사용",
            &long,
        ] {
            assert_eq!(heading_key(text), None, "{text}");
        }
    }
}
