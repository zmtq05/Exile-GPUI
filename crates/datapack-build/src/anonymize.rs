use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write};

use exile_core::log::{DEATH_SUFFIXES, LogEvent, parse_line};
use exile_core::patch::PatchVersion;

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

fn split_standard_header(line: &str) -> Option<(&str, &str)> {
    const TIMESTAMP: &[u8] = b"0000/00/00 00:00:00";

    let (header, message) = line.split_once("] ")?;
    let (timestamp, fields) = header.split_at_checked(TIMESTAMP.len())?;
    let (numbers, client) = fields.strip_prefix(' ')?.split_once(" [")?;
    let (tick, code) = numbers.split_once(' ')?;
    let (level, pid) = client.split_once(" Client ")?;

    let timestamp_matches = timestamp.bytes().zip(TIMESTAMP).all(|(byte, &pattern)| {
        if pattern == b'0' {
            byte.is_ascii_digit()
        } else {
            byte == pattern
        }
    });
    let is_decimal = |field: &str| !field.is_empty() && field.bytes().all(|b| b.is_ascii_digit());
    (timestamp_matches
        && is_decimal(tick)
        && !code.is_empty()
        && code.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && !level.is_empty()
        && level.bytes().all(|b| b.is_ascii_uppercase())
        && is_decimal(pid))
    .then_some((header, message))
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
            for suffix in DEATH_SUFFIXES
                .into_iter()
                .chain([" 님이 지역에 들어왔습니다.", " 님이 지역에서 나갔습니다."])
            {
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
        let Some((header, message)) = split_standard_header(line) else {
            continue;
        };
        let Some(event) = parse_line(line) else {
            continue;
        };
        match event {
            LogEvent::LevelUp { character, .. } => {
                let rest = message
                    .strip_prefix(": ")
                    .and_then(|s| s.strip_prefix(character.as_str()))
                    .expect("LevelUp message starts with ': <character>'");
                let next = replacements.len() + 1;
                let replacement = replacements
                    .entry(character)
                    .or_insert_with(|| format!("캐릭터{next}"));
                output.push_str(header);
                output.push_str("] : ");
                output.push_str(replacement);
                output.push_str(rest);
            }
            LogEvent::WebRoot { patch } => {
                let Ok(patch) = PatchVersion::parse(&patch) else {
                    continue;
                };
                write!(
                    output,
                    "{header}] Web root: https://patch.example/patch/{patch}/"
                )
                .expect("writing to String");
            }
            LogEvent::AreaGenerated { level, area, seed } => {
                write!(
                    output,
                    r#"{header}] Generating level {level} area "{area}""#
                )
                .expect("writing to String");
                if let Some(seed) = seed {
                    write!(output, " with seed {seed}").expect("writing to String");
                }
            }
            LogEvent::HideoutSpawned => {
                write!(
                    output,
                    "{header}] {}",
                    exile_core::map_events::HIDEOUT_SPAWN_PREFIX
                )
                .expect("writing to String");
            }
            LogEvent::NpcDialogue { .. }
            | LogEvent::InfamousMercenary
            | LogEvent::GraftbloodWarning => continue,
            LogEvent::AreaEntered { .. } | LogEvent::LoginServerConnected => continue,
            LogEvent::PlayerDeath { .. } | LogEvent::PermanentReward { .. } => continue,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymization_keeps_area_generation_but_not_display_names() {
        let generated = "2026/01/01 00:00:00 1 a [DEBUG Client 1] Generating level 5 area \"MockArea\" with seed 1\n";
        let entered = "2026/01/01 00:00:01 2 a [INFO Client 1] : 가상의 회랑에 진입했습니다.\n";
        assert_eq!(
            anonymize_range(&format!("{generated}{entered}"), None, None).unwrap(),
            generated
        );
    }
}
