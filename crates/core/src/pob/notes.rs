use quick_xml::Reader;
use quick_xml::events::Event;

use super::decode::decode;

pub const MAX_NOTE_CHARS: usize = 64 * 1024;
const MAX_HEADING_CHARS: usize = 40;
/// Words that introduce a character level, longest first so `lvl` wins over `lv`.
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
        let last_reached = |start: fn(SectionKey) -> Option<u32>, reached: u32| {
            self.sections.iter().rposition(|section| {
                section
                    .key
                    .and_then(start)
                    .is_some_and(|start| start <= reached)
            })
        };
        let has_act_headings = self
            .sections
            .iter()
            .any(|section| section.key.and_then(SectionKey::act).is_some());
        if has_act_headings {
            last_reached(SectionKey::act, u32::from(act))
        } else {
            last_reached(SectionKey::level, level?)
        }
    }
}

impl PobNotes {
    /// The heading text of a section that starts exactly at `level`.
    pub fn level_heading(&self, level: u32) -> Option<String> {
        let section = self
            .sections
            .iter()
            .find(|section| section.key == Some(SectionKey::Level(level)))?;
        Some(trim_heading(&plain(section.lines.first()?)).to_owned())
    }
}

pub fn notes_from_raw(raw: &str) -> Option<PobNotes> {
    parse_notes(&notes_text(&decode(raw).ok()?)?)
}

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
    for section in &mut sections {
        while section
            .lines
            .last()
            .is_some_and(|line| plain(line).trim().is_empty())
        {
            section.lines.pop();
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
                        rgb: color,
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
        spans.push(NoteSpan { rgb: color, text });
    }
    spans
}

fn trim_heading(line: &str) -> &str {
    line.trim_matches(|ch: char| {
        ch.is_whitespace() || matches!(ch, '#' | '-' | '=' | '*' | '_' | '[' | ']' | '|' | ':')
    })
}

fn heading_key(line: &str) -> Option<SectionKey> {
    let trimmed = trim_heading(line);
    if trimmed.is_empty() || trimmed.chars().count() > MAX_HEADING_CHARS {
        return None;
    }
    let lower = trimmed.to_lowercase();
    let heading_end = |after: &str| {
        after.is_empty()
            || after.starts_with(['-', '~', ':', '–', '—', '(', '|', '/', '+'])
            || after.starts_with("to ")
    };
    let number_after = |prefix: &str| -> Option<u32> {
        let rest = lower
            .strip_prefix(prefix)?
            .trim_start_matches([' ', '.', ':']);
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() || !heading_end(rest[digits.len()..].trim_start()) {
            return None;
        }
        digits.parse().ok()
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
    if digits.is_empty() {
        return None;
    }
    if rest.starts_with('막') {
        return digits.parse().ok().map(SectionKey::Act);
    }
    // `30레벨`, `12~24렙`: Korean puts the number before the word.
    let after = rest
        .strip_prefix("레벨")
        .or_else(|| rest.strip_prefix("렙"))?
        .trim_start();
    heading_end(after)
        .then(|| digits.parse().ok().map(SectionKey::Level))
        .flatten()
}
