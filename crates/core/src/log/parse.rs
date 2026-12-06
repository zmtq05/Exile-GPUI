use crate::ids::AreaId;

/// 주의: `Debug`에 캐릭터명이 나오므로 로그 기록에 쓰지 않는다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogEvent {
    AreaGenerated {
        level: u32,
        area: AreaId,
        seed: Option<u64>,
    },
    AreaEntered {
        name: String,
    },
    LevelUp {
        character: String,
        level: u32,
    },
    PlayerDeath,
    WebRoot {
        patch: String,
    },
}

/// 로그 한 줄에서 첫 `"] "` 뒤의 문장만 보고 이벤트를 뽑는다.
pub fn parse_line(line: &str) -> Option<LogEvent> {
    let bytes = line.as_bytes();
    let mut end = bytes.len();
    while end > 0 && matches!(bytes[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    let trimmed = &line[..end];
    let (_, msg) = trimmed.split_once("] ")?;
    match *msg.as_bytes().first()? {
        b'G' => parse_area(msg),
        b':' => parse_notice(msg.strip_prefix(": ")?),
        b'W' => Some(LogEvent::WebRoot {
            patch: web_root_patch(msg)?.to_owned(),
        }),
        _ => None,
    }
}

fn parse_area(msg: &str) -> Option<LogEvent> {
    let (level, rest) = msg
        .strip_prefix("Generating level ")?
        .split_once(" area \"")?;
    let (area, suffix) = rest.split_once('"')?;
    if area.is_empty() {
        return None;
    }
    let seed = suffix.strip_prefix(" with seed ").and_then(|seed| {
        let end = seed.bytes().take_while(u8::is_ascii_digit).count();
        if seed[end..]
            .chars()
            .next()
            .is_some_and(|ch| !ch.is_whitespace())
        {
            return None;
        }
        seed[..end].parse().ok()
    });
    Some(LogEvent::AreaGenerated {
        level: parse_level(level)?,
        area: AreaId(area.to_owned()),
        seed,
    })
}

fn parse_level(level: &str) -> Option<u32> {
    if !level.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    level.parse().ok()
}

fn parse_notice(msg: &str) -> Option<LogEvent> {
    if !msg.ends_with('.') {
        return None;
    }
    if let Some(name) = msg.strip_suffix("에 진입했습니다.")
        && !name.is_empty()
        && !name.contains('\n')
    {
        return Some(LogEvent::AreaEntered {
            name: name.to_owned(),
        });
    }
    if let Some(body) = msg.strip_suffix("레벨이 되었습니다.") {
        let (character, rest) = body.split_once('(')?;
        let (class, level) = rest.split_once(") 님이 ")?;
        if character.is_empty() || character.contains(')') || class.contains(['(', ')']) {
            return None;
        }
        return Some(LogEvent::LevelUp {
            level: parse_level(level)?,
            character: character.to_owned(),
        });
    }
    msg.strip_suffix(" 님이 사망했습니다.")
        .filter(|name| !name.is_empty())
        .map(|_| LogEvent::PlayerDeath)
}

fn web_root_patch(msg: &str) -> Option<&str> {
    let url = msg.strip_prefix("Web root: ")?;
    let url = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = url.split_once('/')?;
    let (prefix, patch) = path.strip_suffix('/').unwrap_or(path).rsplit_once('/')?;
    if host.is_empty()
        || host.contains(char::is_whitespace)
        || !prefix.ends_with("patch")
        || prefix.contains('\n')
        || patch.is_empty()
        || patch.contains(char::is_whitespace)
    {
        return None;
    }
    Some(patch)
}

pub(crate) fn parse_web_root_bytes(line: &[u8]) -> Option<String> {
    let at = line
        .iter()
        .enumerate()
        .find_map(|(at, &byte)| (byte == b']' && line.get(at + 1) == Some(&b' ')).then_some(at))?;
    if !line[at..].starts_with(b"] Web root: ") {
        return None;
    }
    let msg = String::from_utf8_lossy(&line[at + 2..]);
    web_root_patch(msg.trim_end_matches(['\r', '\n'])).map(str::to_owned)
}

/// 로그 줄 앞머리의 게임 시각 `YYYY/MM/DD HH:MM:SS`. 줄의 나머지는 읽지도 보관하지도 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// 이벤트가 아닌 줄도 시각은 읽는다. 앞머리가 맞지 않으면 `None`이다.
pub fn parse_log_time(line: &str) -> Option<LogTime> {
    let bytes = line.as_bytes();
    if bytes.len() < 19 || bytes.get(19).is_some_and(|&b| b != b' ') {
        return None;
    }
    for (at, sep) in [(4, b'/'), (7, b'/'), (10, b' '), (13, b':'), (16, b':')] {
        if bytes[at] != sep {
            return None;
        }
    }
    let number = |from: usize, to: usize| -> Option<u16> {
        bytes[from..to].iter().try_fold(0u16, |acc, &b| {
            b.is_ascii_digit().then(|| acc * 10 + u16::from(b - b'0'))
        })
    };
    let (month, day) = (number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    Some(LogTime {
        year: number(0, 4)?,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
    })
}
