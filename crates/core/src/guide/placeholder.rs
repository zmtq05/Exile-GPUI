//! 문장 자리표시(`{name}`, `{name:조사}`) 읽기와 이름 채우기.

use std::collections::BTreeMap;

use crate::datapack::{DataPack, GemColor, Names};
use crate::ids::TypedRef;

use super::particle::choose;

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
    Slot {
        name: String,
        particle: Option<Particle>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub kind: SpanKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    Plain,
    Muted,
    Area,
    Quest,
    Npc,
    Monster,
    Buy,
    Key,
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
    #[error("짝 없는 '}}'입니다 (위치 {at})")]
    StrayClose { at: usize },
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

/// 자리표시를 `refs`가 가리키는 대상의 한국어 이름으로 바꾸고 조사를 붙인다.
/// 대상을 못 찾으면 조사 없이 `{name}`을 그대로 둔다.
pub fn render(pieces: &[Piece], refs: &BTreeMap<String, String>, names: &Names) -> String {
    let mut out = String::new();
    write_chunks(pieces, refs, names, |text, _| out.push_str(text));
    out
}

/// 해석한 이름만 종류별로 표시한다. 조사·일반 글자·해석 못한 자리표시는 일반색이다.
pub fn render_spans(pieces: &[Piece], refs: &BTreeMap<String, String>, pack: &DataPack) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    write_chunks(pieces, refs, &pack.names, |text, reference| {
        let kind = match reference {
            None => SpanKind::Plain,
            Some(TypedRef::Area(_)) => SpanKind::Area,
            Some(TypedRef::Quest(_)) => SpanKind::Quest,
            Some(TypedRef::Npc(_)) => SpanKind::Npc,
            Some(TypedRef::Monster(_)) => SpanKind::Monster,
            Some(TypedRef::Gem(id)) => {
                SpanKind::Gem(pack.gems.get(id).map_or(GemColor::White, |gem| gem.color))
            }
        };
        if kind == SpanKind::Plain
            && let Some(last) = out.last_mut().filter(|last| last.kind == kind)
        {
            last.text.push_str(text);
        } else {
            out.push(Span {
                text: text.to_owned(),
                kind,
            });
        }
    });
    out
}

fn write_chunks(
    pieces: &[Piece],
    refs: &BTreeMap<String, String>,
    names: &Names,
    mut write: impl FnMut(&str, Option<&TypedRef>),
) {
    for piece in pieces {
        match piece {
            Piece::Text(text) => write(text, None),
            Piece::Slot { name, particle } => {
                if let Some(reference) = refs.get(name).and_then(|r| TypedRef::parse(r).ok())
                    && let Some(ko) = names.ko(&reference)
                {
                    write(ko, Some(&reference));
                    if let Some(particle) = particle {
                        write(choose(ko, *particle), None);
                    }
                } else {
                    write("{", None);
                    write(name, None);
                    write("}", None);
                }
            }
        }
    }
}
