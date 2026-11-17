//! 문장 자리표시(`{name}`, `{name:조사}`) 읽기와 이름 채우기.

use std::collections::BTreeMap;

use crate::datapack::Names;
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
    for piece in pieces {
        match piece {
            Piece::Text(t) => out.push_str(t),
            Piece::Slot { name, particle } => {
                let ko = refs
                    .get(name)
                    .and_then(|r| TypedRef::parse(r).ok())
                    .and_then(|r| names.ko(&r));
                match ko {
                    Some(ko) => {
                        out.push_str(ko);
                        if let Some(particle) = particle {
                            out.push_str(choose(ko, *particle));
                        }
                    }
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
            }
        }
    }
    out
}
