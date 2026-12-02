use std::sync::LazyLock;

use regex::Regex;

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

static AREA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^Generating level (\d+) area "([^"]+)"(?: with seed ([0-9]+)(?:\s|$))?"#).unwrap()
});
static AREA_ENTERED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^: (.+)에 진입했습니다\.$").unwrap());
static LEVEL_UP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^: ([^()]+)\([^()]*\) 님이 (\d+)레벨이 되었습니다\.$").unwrap());
static WEB_ROOT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Web root: https?://[^/\s]+/.*?patch/([^/\s]+)/?$").unwrap());

/// 로그 한 줄에서 첫 `"] "` 뒤의 문장만 보고 이벤트를 뽑는다.
pub fn parse_line(line: &str) -> Option<LogEvent> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (_, msg) = line.split_once("] ")?;
    if let Some(c) = AREA.captures(msg) {
        return Some(LogEvent::AreaGenerated {
            level: c[1].parse().ok()?,
            area: AreaId(c[2].to_owned()),
            seed: c.get(3).and_then(|seed| seed.as_str().parse().ok()),
        });
    }
    if let Some(c) = AREA_ENTERED.captures(msg) {
        return Some(LogEvent::AreaEntered {
            name: c[1].to_owned(),
        });
    }
    if let Some(c) = LEVEL_UP.captures(msg) {
        return Some(LogEvent::LevelUp {
            character: c[1].to_owned(),
            level: c[2].parse().ok()?,
        });
    }
    if msg
        .strip_prefix(": ")
        .and_then(|rest| rest.strip_suffix(" 님이 사망했습니다."))
        .is_some_and(|name| !name.is_empty())
    {
        return Some(LogEvent::PlayerDeath);
    }
    if let Some(c) = WEB_ROOT.captures(msg) {
        return Some(LogEvent::WebRoot {
            patch: c[1].to_owned(),
        });
    }
    None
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
