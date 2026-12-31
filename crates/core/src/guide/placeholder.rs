use std::collections::BTreeMap;

use serde::{Deserialize, de::value::StrDeserializer};

use crate::datapack::{DataPack, GemColor};
use crate::ids::TypedRef;
use crate::settings::Hotkey;

use super::{Icon, particle::choose};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Particle {
    /// 을/를
    Eul,
    /// 이/가
    I,
    /// 은/는
    Eun,
    /// 과/와
    Gwa,
    /// 으로/로
    Euro,
    /// 아/야
    A,
}

impl Particle {
    fn parse(s: &str) -> Option<Particle> {
        Some(match s {
            "을" | "를" => Particle::Eul,
            "이" | "가" => Particle::I,
            "은" | "는" => Particle::Eun,
            "과" | "와" => Particle::Gwa,
            "으로" | "로" => Particle::Euro,
            "아" | "야" => Particle::A,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Icon(Icon),
    Slot {
        name: String,
        particle: Option<Particle>,
    },
    /// `{@quest_item:이름}`: 퀘스트 물품 아이콘과 이름.
    QuestItem(String),
    Hint(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub kind: SpanKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    UpRight,
    Right,
    DownRight,
    Down,
    DownLeft,
    Left,
    UpLeft,
}

impl Direction {
    const ARROWS: [(char, Self); 8] = [
        ('↑', Self::Up),
        ('↗', Self::UpRight),
        ('→', Self::Right),
        ('↘', Self::DownRight),
        ('↓', Self::Down),
        ('↙', Self::DownLeft),
        ('←', Self::Left),
        ('↖', Self::UpLeft),
    ];

    pub fn arrow_at(index: u64) -> Option<char> {
        let &(arrow, _) = Self::ARROWS.get(usize::try_from(index).ok()?)?;
        Some(arrow)
    }

    fn from_arrow(ch: char) -> Option<Self> {
        Self::ARROWS
            .iter()
            .find_map(|&(arrow, direction)| (arrow == ch).then_some(direction))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    Plain,
    Muted,
    Area,
    Quest,
    QuestItem,
    Hint,
    Npc,
    Monster,
    Buy,
    Key,
    HoldKey(Hotkey),
    Direction(Direction),
    Icon(Icon),
    Gem(GemColor),
}

/// `at`은 문제가 시작되는 바이트 위치(`{` 또는 `}`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("'{{'가 닫히지 않았습니다 (위치 {at})")]
    Unclosed { at: usize },
    #[error("자리표시 이름이 비었습니다 (위치 {at})")]
    EmptyName { at: usize },
    #[error("알 수 없는 조사 '{text}' (위치 {at})")]
    UnknownParticle { at: usize, text: String },
    #[error("알 수 없는 아이콘 이름 '{name}' (위치 {at})")]
    UnknownIcon { at: usize, name: String },
    #[error("짝 없는 '}}'입니다 (위치 {at})")]
    StrayClose { at: usize },
    #[error("퀘스트 물품 이름이 비었습니다 (위치 {at})")]
    EmptyQuestItem { at: usize },
    #[error("이미지 가이드 강조가 비었습니다 (위치 {at})")]
    EmptyHint { at: usize },
}

fn flush(text: &mut String, pieces: &mut Vec<Piece>) {
    if !text.is_empty() {
        pieces.push(Piece::Text(std::mem::take(text)));
    }
}

pub fn parse_template(s: &str) -> Result<Vec<Piece>, TemplateError> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut chars = s.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '{' => {
                if matches!(chars.peek(), Some((_, '{'))) {
                    chars.next();
                    text.push('{');
                    continue;
                }
                let body_start = at + 1;
                let mut end = None;
                for (i, c) in chars.by_ref() {
                    match c {
                        '}' => {
                            end = Some(i);
                            break;
                        }
                        '{' => return Err(TemplateError::Unclosed { at }),
                        _ => {}
                    }
                }
                let end = end.ok_or(TemplateError::Unclosed { at })?;
                let body = &s[body_start..end];
                if let Some(name) = body.strip_prefix('@') {
                    if let Some(label) = name.strip_prefix("quest_item:") {
                        if label.is_empty() {
                            return Err(TemplateError::EmptyQuestItem { at });
                        }
                        flush(&mut text, &mut pieces);
                        pieces.push(Piece::QuestItem(label.to_owned()));
                        continue;
                    }
                    if let Some(label) = name.strip_prefix("hint:") {
                        if label.trim().is_empty() {
                            return Err(TemplateError::EmptyHint { at });
                        }
                        flush(&mut text, &mut pieces);
                        pieces.push(Piece::Hint(label.to_owned()));
                        continue;
                    }
                    let icon =
                        Icon::deserialize(StrDeserializer::<serde::de::value::Error>::new(name))
                            .map_err(|_| TemplateError::UnknownIcon {
                                at,
                                name: name.to_owned(),
                            })?;
                    flush(&mut text, &mut pieces);
                    pieces.push(Piece::Icon(icon));
                    continue;
                }
                let (name, particle_text) = match body.split_once(':') {
                    Some((name, p)) => (name, Some(p)),
                    None => (body, None),
                };
                if name.is_empty() {
                    return Err(TemplateError::EmptyName { at });
                }
                let particle =
                    match particle_text {
                        Some(p) => Some(Particle::parse(p).ok_or_else(|| {
                            TemplateError::UnknownParticle {
                                at,
                                text: p.to_owned(),
                            }
                        })?),
                        None => None,
                    };
                flush(&mut text, &mut pieces);
                pieces.push(Piece::Slot {
                    name: name.to_owned(),
                    particle,
                });
            }
            '}' => {
                if matches!(chars.peek(), Some((_, '}'))) {
                    chars.next();
                    text.push('}');
                } else {
                    return Err(TemplateError::StrayClose { at });
                }
            }
            c => text.push(c),
        }
    }
    flush(&mut text, &mut pieces);
    Ok(pieces)
}

pub fn render_spans(
    pieces: &[Piece],
    refs: &BTreeMap<String, String>,
    pack: &DataPack,
) -> Vec<Span> {
    let mut out = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Text(text) => push_text(&mut out, text),
            Piece::Icon(icon) => out.push(Span {
                text: String::new(),
                kind: SpanKind::Icon(*icon),
            }),
            Piece::QuestItem(label) => {
                out.push(Span {
                    text: String::new(),
                    kind: SpanKind::Icon(Icon::QuestItem),
                });
                out.push(Span {
                    text: label.clone(),
                    kind: SpanKind::QuestItem,
                });
            }
            Piece::Hint(label) => out.push(Span {
                text: label.clone(),
                kind: SpanKind::Hint,
            }),
            Piece::Slot { name, particle } => {
                if let Some(reference) = refs.get(name).and_then(|r| TypedRef::parse(r).ok())
                    && let Some(ko) = pack.names.ko(&reference)
                {
                    let kind = match &reference {
                        TypedRef::Area(_) => SpanKind::Area,
                        TypedRef::Quest(_) => SpanKind::Quest,
                        TypedRef::Npc(_) => SpanKind::Npc,
                        TypedRef::Monster(_) => SpanKind::Monster,
                        TypedRef::Gem(id) => SpanKind::Gem(
                            pack.gems.get(id).map_or(GemColor::White, |gem| gem.color),
                        ),
                    };
                    out.push(Span {
                        text: ko.to_owned(),
                        kind,
                    });
                    if let Some(particle) = particle {
                        push_plain(&mut out, choose(ko, *particle));
                    }
                } else {
                    push_plain(&mut out, "{");
                    push_text(&mut out, name);
                    push_plain(&mut out, "}");
                }
            }
        }
    }
    out
}

fn push_text(out: &mut Vec<Span>, text: &str) {
    let mut start = 0;
    for (index, arrow) in text.char_indices() {
        let Some(direction) = Direction::from_arrow(arrow) else {
            continue;
        };
        push_plain(out, &text[start..index]);
        out.push(Span {
            text: arrow.to_string(),
            kind: SpanKind::Direction(direction),
        });
        start = index + arrow.len_utf8();
    }
    push_plain(out, &text[start..]);
}

fn push_plain(out: &mut Vec<Span>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut().filter(|last| last.kind == SpanKind::Plain) {
        last.text.push_str(text);
    } else {
        out.push(Span {
            text: text.to_owned(),
            kind: SpanKind::Plain,
        });
    }
}
