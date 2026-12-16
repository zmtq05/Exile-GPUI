use serde::{Deserialize, Deserializer, de};

use crate::game::Game;

pub const FAST_TRAVEL_DESTINATIONS: [&str; 7] = [
    "kingsmarch",
    "monastery",
    "menagerie",
    "heist",
    "sanctum",
    "delve",
    "guild",
];
pub const MAX_CUSTOM_COMMANDS: usize = 9;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChatMacros {
    pub enabled: bool,
    #[serde(deserialize_with = "fast_travel_destinations")]
    pub fast_travel: Vec<String>,
    #[serde(deserialize_with = "custom_commands")]
    pub custom: Vec<String>,
}

impl Default for ChatMacros {
    fn default() -> Self {
        Self {
            enabled: true,
            fast_travel: FAST_TRAVEL_DESTINATIONS.map(str::to_owned).into(),
            custom: vec!["/exit".into(), "/dnd".into()],
        }
    }
}

fn fast_travel_destinations<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let destinations = Vec::<String>::deserialize(d)?;
    check_destinations(&destinations).map_err(de::Error::custom)?;
    Ok(destinations)
}

pub(crate) fn check_destinations(destinations: &[String]) -> Result<(), &'static str> {
    for (index, destination) in destinations.iter().enumerate() {
        if !FAST_TRAVEL_DESTINATIONS.contains(&destination.as_str()) {
            return Err("지원하지 않는 빠른 이동 목적지입니다");
        }
        if destinations[..index].contains(destination) {
            return Err("빠른 이동 목적지가 중복되었습니다");
        }
    }
    Ok(())
}

fn custom_commands<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let mut commands = Vec::<String>::deserialize(d)?;
    normalize_commands(&mut commands).map_err(de::Error::custom)?;
    Ok(commands)
}

pub(crate) fn normalize_commands(commands: &mut [String]) -> Result<(), &'static str> {
    if commands.len() > MAX_CUSTOM_COMMANDS {
        return Err("사용자 명령은 최대 9개입니다");
    }
    for command in commands {
        let normalized = normalize_command(command)?;
        if normalized != command {
            *command = normalized.to_owned();
        }
    }
    Ok(())
}

pub fn normalize_command(command: &str) -> Result<&str, &'static str> {
    if command.contains('\0') {
        return Err("사용자 명령에는 NUL 문자를 사용할 수 없습니다");
    }
    let trimmed = command.trim();
    if command.contains(['\r', '\n', '\u{0085}', '\u{2028}', '\u{2029}']) || trimmed.is_empty() {
        return Err("사용자 명령은 비어 있지 않은 한 줄이어야 합니다");
    }
    Ok(trimmed)
}

const FAST_TRAVEL_SHORT: &str = "hideout";

pub fn fast_travel_short() -> &'static str {
    "/hideout"
}

/// PoE2의 길게 누름 메뉴에는 길드 은신처만 나온다.
pub fn fast_travel_available(destination: &str, game: Game) -> bool {
    match game {
        Game::Poe1 => true,
        Game::Poe2 => destination == "guild",
    }
}

pub fn fast_travel_menu(settings: &ChatMacros, game: Game) -> Vec<String> {
    settings
        .fast_travel
        .iter()
        .filter(|destination| fast_travel_available(destination, game))
        .map(|destination| format!("/{destination}"))
        .collect()
}

/// `game` 데이터 팩에 아이콘이 있는 목적지: 짧게 누름의 은신처와 그 게임에서 갈 수 있는 목적지.
pub fn fast_travel_icon_destinations(game: Game) -> impl Iterator<Item = &'static str> {
    std::iter::once(FAST_TRAVEL_SHORT).chain(
        FAST_TRAVEL_DESTINATIONS
            .into_iter()
            .filter(move |destination| fast_travel_available(destination, game)),
    )
}

/// 목적지(`kingsmarch`, `/kingsmarch` 모두 받는다) 아이콘의 데이터 팩 안 경로.
pub fn fast_travel_icon_path(destination: &str) -> String {
    let destination = destination.strip_prefix('/').unwrap_or(destination);
    format!("icons/travel_{destination}.png")
}

pub fn custom_short(settings: &ChatMacros) -> Option<&str> {
    settings.custom.first().map(String::as_str)
}

pub fn custom_menu(settings: &ChatMacros) -> &[String] {
    settings.custom.get(1..).unwrap_or_default()
}
