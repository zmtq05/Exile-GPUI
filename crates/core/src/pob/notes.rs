//! PoB "Notes" tab text, split into colored lines and act or level sections for display.
//!
//! Notes are the user's own build text. They are shown on screen only and never logged.

use quick_xml::Reader;
use quick_xml::events::Event;

use super::decode::decode;

/// Longest note text kept, in characters. Longer notes are cut.
pub const MAX_NOTE_CHARS: usize = 64 * 1024;
/// A heading is a short line, so body sentences that start with "Level 12 …" stay body text.
const MAX_HEADING_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSpan {
    /// `0xRRGGBB` from a PoB color code; `None` is the normal text color.
    pub color: Option<u32>,
    pub text: String,
}

pub type NoteLine = Vec<NoteSpan>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKey {
    Act(u8),
    Level(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSection {
    /// Set when the first line is an act or level heading.
    pub key: Option<SectionKey>,
    pub lines: Vec<NoteLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PobNotes {
    pub sections: Vec<NoteSection>,
}

impl PobNotes {
    /// The section to show for the current act and character level.
    ///
    /// Act headings win over level headings. `None` means start at the top.
    pub fn current_section(&self, act: u8, level: Option<u32>) -> Option<usize> {
        let last_at_or_before = |matches: &dyn Fn(SectionKey) -> Option<bool>| {
            let mut any = false;
            let mut found = None;
            for (index, section) in self.sections.iter().enumerate() {
                if let Some(reached) = section.key.and_then(matches) {
                    any = true;
                    if reached {
                        found = Some(index);
                    }
                }
            }
            any.then_some(found)
        };
        if let Some(found) = last_at_or_before(&|key| match key {
            SectionKey::Act(start) => Some(start <= act),
            SectionKey::Level(_) => None,
        }) {
            return found;
        }
        let level = level?;
        last_at_or_before(&|key| match key {
            SectionKey::Level(start) => Some(start <= level),
            SectionKey::Act(_) => None,
        })
        .flatten()
    }
}

/// Notes of a stored PoB (raw XML or an export code). `None` when there are none.
pub fn notes_from_raw(raw: &str) -> Option<PobNotes> {
    parse_notes(&notes_text(&decode(raw).ok()?)?)
}

/// Text inside the root's `<Notes>` element, with entities resolved.
pub fn notes_text(xml: &[u8]) -> Option<String> {
    let mut reader = Reader::from_reader(xml);
    let mut depth = 0usize;
    let mut inside = None;
    let mut text = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(element) => {
                depth += 1;
                if inside.is_none() && depth == 2 && element.name().as_ref() == "Notes" {
                    inside = Some(depth);
                }
            }
            Event::End(_) => {
                if inside == Some(depth) {
                    break;
                }
                depth = depth.checked_sub(1)?;
            }
            Event::Text(chunk) if inside.is_some() => {
                text.push_str(chunk.as_ref());
            }
            Event::CData(chunk) if inside.is_some() => {
                text.push_str(chunk.as_ref());
            }
            Event::GeneralRef(reference) if inside.is_some() => {
                if let Some(ch) = reference.resolve_char_ref().ok()? {
                    text.push(ch);
                } else {
                    text.push_str(quick_xml::escape::resolve_predefined_entity(&reference)?);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        if text.len() > MAX_NOTE_CHARS * 4 {
            break;
        }
    }
    Some(text)
}

/// Splits note text into sections at act or level heading lines.
pub fn parse_notes(text: &str) -> Option<PobNotes> {
    let text: String = text.chars().take(MAX_NOTE_CHARS).collect();
    let mut lines: Vec<NoteLine> = text
        .replace("\r\n", "\n")
        .split(['\n', '\r'])
        .map(|line| colored_spans(line.trim_end()))
        .collect();
    while lines
        .first()
        .is_some_and(|line| plain(line).trim().is_empty())
    {
        lines.remove(0);
    }
    while lines
        .last()
        .is_some_and(|line| plain(line).trim().is_empty())
    {
        lines.pop();
    }
    if lines.is_empty() {
        return None;
    }
    let mut sections: Vec<NoteSection> = Vec::new();
    for line in lines {
        let key = heading_key(&plain(&line));
        match sections.last_mut() {
            Some(section) if key.is_none() => section.lines.push(line),
            _ => sections.push(NoteSection {
                key,
                lines: vec![line],
            }),
        }
    }
    Some(PobNotes { sections })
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
    let mut spans: NoteLine = Vec::new();
    let mut color = None;
    let mut text = String::new();
    let mut rest = line;
    while let Some(caret) = rest.find('^') {
        text.push_str(&rest[..caret]);
        let after = &rest[caret + 1..];
        let code = if let Some(digit) = after.chars().next().and_then(|ch| ch.to_digit(10)) {
            Some((digit_color(digit), 1))
        } else if let Some(hex) = after
            .strip_prefix(['x', 'X'])
            .and_then(|hex| hex.get(..6))
            .filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            let rgb = u32::from_str_radix(hex, 16).expect("six hex digits");
            Some(((rgb != 0xff_ffff && rgb != 0).then_some(rgb), 7))
        } else {
            None
        };
        match code {
            Some((next, len)) => {
                if !text.is_empty() {
                    spans.push(NoteSpan {
                        color,
                        text: std::mem::take(&mut text),
                    });
                }
                color = next;
                rest = &after[len..];
            }
            None => {
                text.push('^');
                rest = after;
            }
        }
    }
    text.push_str(rest);
    if !text.is_empty() || spans.is_empty() {
        spans.push(NoteSpan { color, text });
    }
    spans
}

/// Reads "Act 3", "Acts 1-3", "3막", "Level 12", "Lvl 28", "레벨 12" style headings.
fn heading_key(line: &str) -> Option<SectionKey> {
    let trimmed = line.trim_matches(|ch: char| {
        ch.is_whitespace() || matches!(ch, '#' | '-' | '=' | '*' | '_' | '[' | ']' | '|' | ':')
    });
    if trimmed.is_empty() || trimmed.chars().count() > MAX_HEADING_CHARS {
        return None;
    }
    let lower = trimmed.to_lowercase();
    let number_after = |prefix: &str| -> Option<u32> {
        let rest = lower
            .strip_prefix(prefix)?
            .trim_start_matches([' ', '.', ':']);
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        // "Act 1 - start" and "Level 12-28" are headings; "level 12 you should" is a sentence.
        let after = rest[digits.len()..].trim_start();
        let heading_end = after.is_empty()
            || after.starts_with(['-', '~', ':', '–', '—', '(', '|', '/', '+'])
            || after.starts_with("to ");
        if digits.is_empty() || !heading_end {
            return None;
        }
        digits.parse().ok()
    };
    for prefix in ["acts", "act"] {
        if let Some(act) = number_after(prefix) {
            return u8::try_from(act).ok().map(SectionKey::Act);
        }
    }
    for prefix in ["levels", "level", "lvls", "lvl", "lv", "레벨"] {
        if let Some(level) = number_after(prefix) {
            return Some(SectionKey::Level(level));
        }
    }
    let digits: String = lower.chars().take_while(char::is_ascii_digit).collect();
    let rest = lower[digits.len()..].trim_start();
    let rest = rest
        .strip_prefix(['~', '-'])
        .map(|after| {
            after
                .trim_start()
                .trim_start_matches(|ch: char| ch.is_ascii_digit())
        })
        .unwrap_or(rest)
        .trim_start();
    (!digits.is_empty() && rest.starts_with('막'))
        .then(|| digits.parse().ok().map(SectionKey::Act))
        .flatten()
}
