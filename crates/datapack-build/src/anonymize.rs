//! 허용한 이벤트만 남기는 로그 익명화. 실로그 내용과 이름은 진단에 쓰지 않는다.
//!
//! `datapack-build anonymize-log <입력> <출력> [--from-line N --to-line M]`.
//! 선택 범위의 허용된 줄만 남기고, 입력 전체에서 모은 이름이 남으면 실패한다.

use std::collections::{HashMap, HashSet};
use std::fmt;

use exile_core::log::{LogEvent, parse_line};

#[derive(Debug, PartialEq, Eq)]
pub enum AnonymizeError {
    NameLeft(usize),
    InvalidRange,
}

impl fmt::Display for AnonymizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NameLeft(count) => write!(f, "익명화 출력에 원래 이름 {count}개가 남았습니다"),
            Self::InvalidRange => {
                f.write_str("줄 범위는 1부터 시작하며 끝은 시작 이상이어야 합니다")
            }
        }
    }
}
impl std::error::Error for AnonymizeError {}

/// 전체 입력의 시스템 메시지에서 이름을 모아 검사한다.
/// `/whois` 응답은 허용 목록에 없으므로 출력에서 제거한다.
/// 응답 문장 형식은 확인하지 않았으며 이름 수집 패턴으로 추측하지 않는다.
pub fn anonymize(input: &str) -> Result<String, AnonymizeError> {
    anonymize_range(input, None, None)
}

/// 1부터 세는 양 끝 포함 범위. 이름 유출 검사는 범위 밖 시스템 메시지도 포함한다.
pub fn anonymize_range(
    input: &str,
    from_line: Option<usize>,
    to_line: Option<usize>,
) -> Result<String, AnonymizeError> {
    let from = from_line.unwrap_or(1);
    let to = to_line.unwrap_or(usize::MAX);
    if from == 0 || to < from {
        return Err(AnonymizeError::InvalidRange);
    }
    let mut names = HashSet::new();
    for line in input.lines() {
        if let Some(LogEvent::LevelUp { character, .. }) = parse_line(line) {
            names.insert(character);
        } else if let Some((_, message)) = line.split_once("] ")
            && let Some(message) = message.strip_prefix(": ")
        {
            for suffix in [
                " 님이 사망했습니다.",
                " 님이 지역에 들어왔습니다.",
                " 님이 지역에서 나갔습니다.",
            ] {
                if let Some(name) = message.strip_suffix(suffix) {
                    names.insert(name.to_owned());
                    break;
                }
            }
        }
    }
    let mut replacements = HashMap::new();
    let mut output = String::new();
    for (index, line) in input.lines().enumerate() {
        if index + 1 < from || index + 1 > to {
            continue;
        }
        let Some(event) = parse_line(line) else {
            continue;
        };
        if let LogEvent::LevelUp { character, .. } = event {
            let name_end = 2 + character.len();
            let next = replacements.len() + 1;
            let replacement = replacements
                .entry(character)
                .or_insert_with(|| format!("캐릭터{next}"));
            // parse_line의 레벨업 문법에서 이름은 첫 "] : " 다음에 있다.
            let (prefix, message) = line.split_once("] ").expect("파서가 확인한 구분자");
            output.push_str(prefix);
            output.push_str("] : ");
            output.push_str(replacement);
            output.push_str(&message[name_end..]);
        } else {
            output.push_str(line);
        }
        output.push('\n');
    }
    let count = names
        .iter()
        .filter(|name| output.contains(name.as_str()))
        .count();
    if count > 0 {
        return Err(AnonymizeError::NameLeft(count));
    }
    Ok(output)
}
