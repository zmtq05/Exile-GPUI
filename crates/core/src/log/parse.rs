use std::sync::LazyLock;

use regex::Regex;

use crate::ids::AreaId;

/// 주의: `Debug`에 캐릭터명이 나오므로 로그 기록에 쓰지 않는다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogEvent {
    AreaGenerated { level: u32, area: AreaId },
    LevelUp { character: String, level: u32 },
    WebRoot { patch: String },
}

static AREA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^Generating level (\d+) area "([^"]+)" with seed \d+$"#).unwrap()
});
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
        });
    }
    if let Some(c) = LEVEL_UP.captures(msg) {
        return Some(LogEvent::LevelUp {
            character: c[1].to_owned(),
            level: c[2].parse().ok()?,
        });
    }
    if let Some(c) = WEB_ROOT.captures(msg) {
        return Some(LogEvent::WebRoot {
            patch: c[1].to_owned(),
        });
    }
    None
}
