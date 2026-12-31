use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use serde::{Deserialize, Deserializer, de};

use crate::{
    game::Game,
    settings::{Hotkey, KeyName, Modifiers, optional_hotkey},
};

pub const FAST_TRAVEL_DESTINATIONS: [&str; 7] = [
    "kingsmarch",
    "monastery",
    "menagerie",
    "heist",
    "sanctum",
    "delve",
    "guild",
];
pub const MAX_CHAT_GROUPS: usize = 9;
pub const MAX_CHAT_COMMANDS: usize = 9;
const DEFAULT_FAST_TRAVEL_KEY: Hotkey = Hotkey {
    modifiers: Modifiers(0),
    key: KeyName::F(5),
};
pub const CHAT_GROUP_SETTING_NAMES: [&str; MAX_CHAT_GROUPS] = [
    "chat_group_0",
    "chat_group_1",
    "chat_group_2",
    "chat_group_3",
    "chat_group_4",
    "chat_group_5",
    "chat_group_6",
    "chat_group_7",
    "chat_group_8",
];

pub fn chat_group_setting_index(name: &str) -> Option<usize> {
    CHAT_GROUP_SETTING_NAMES
        .iter()
        .position(|&candidate| candidate == name)
}

#[derive(Debug, Clone, Default)]
pub struct ChatGroupSource {
    pub(crate) id: Arc<()>,
    pub(crate) original_list: Option<Arc<str>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ChatGroup {
    #[serde(deserialize_with = "group_name")]
    pub name: String,
    #[serde(deserialize_with = "optional_hotkey")]
    pub key: Option<Hotkey>,
    #[serde(deserialize_with = "group_commands")]
    pub commands: Vec<String>,
    #[serde(skip)]
    pub source: ChatGroupSource,
}

impl PartialEq for ChatGroup {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.key == other.key && self.commands == other.commands
    }
}

impl Eq for ChatGroup {}

impl ChatGroup {
    pub fn title(&self) -> &str {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            crate::names::CHAT_COMMANDS
        } else {
            trimmed
        }
    }

    pub fn short_command(&self, game: Game) -> Option<&str> {
        self.commands
            .first()
            .map(String::as_str)
            .filter(|command| command_available(command, game))
    }

    pub fn menu_commands(&self, game: Game) -> Vec<String> {
        self.commands
            .get(1..)
            .unwrap_or_default()
            .iter()
            .filter(|command| command_available(command, game))
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ChatMacros {
    pub enabled: bool,
    #[serde(deserialize_with = "chat_groups")]
    pub groups: Vec<ChatGroup>,
}

impl Default for ChatMacros {
    fn default() -> Self {
        Self {
            enabled: true,
            groups: vec![default_fast_travel_group()],
        }
    }
}

pub fn default_fast_travel_group() -> ChatGroup {
    ChatGroup {
        name: "빠른 이동".into(),
        key: Some(DEFAULT_FAST_TRAVEL_KEY),
        commands: std::iter::once(fast_travel_short().to_owned())
            .chain(
                FAST_TRAVEL_DESTINATIONS
                    .into_iter()
                    .map(|destination| format!("/{destination}")),
            )
            .collect(),
        ..Default::default()
    }
}

/// 단축키가 가리키는 그룹. 번호만 보면 그룹을 옮기거나 지운 뒤 늦게 온 입력이 다른 그룹의
/// 명령을 보내므로, 키를 정할 때의 내용도 함께 견준다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatGroupId {
    index: u8,
    content: u32,
}

impl ChatMacros {
    pub(crate) fn remember_duplicate_list(&mut self, text: &str) {
        if self
            .groups
            .iter()
            .enumerate()
            .any(|(i, group)| self.groups[..i].contains(group))
        {
            let original: Arc<str> = text.into();
            for group in &mut self.groups {
                group.source.original_list = Some(original.clone());
            }
        }
    }

    pub(crate) fn duplicate_list(&self) -> Option<&str> {
        self.groups.first()?.source.original_list.as_deref()
    }

    pub fn id(&self, index: usize) -> Option<ChatGroupId> {
        let ChatGroup {
            name,
            key,
            commands,
            ..
        } = self.groups.get(index)?;
        let mut hasher = DefaultHasher::new();
        (name, key.map(|key| key.label()), commands).hash(&mut hasher);
        Some(ChatGroupId {
            index: u8::try_from(index).ok()?,
            content: hasher.finish() as u32,
        })
    }

    pub fn group(&self, id: ChatGroupId) -> Option<&ChatGroup> {
        let index = usize::from(id.index);
        (self.id(index) == Some(id)).then(|| &self.groups[index])
    }

    /// 단축키 기본값을 받을 그룹. 이동 명령만 있는 첫 그룹이고, 없으면 아무 그룹에도 주지 않는다.
    pub fn default_key(&self, index: usize) -> Option<Hotkey> {
        let travel = self
            .groups
            .iter()
            .position(|group| is_travel_menu(&group.commands));
        (travel == Some(index)).then_some(DEFAULT_FAST_TRAVEL_KEY)
    }
}

fn chat_groups<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ChatGroup>, D::Error> {
    let groups = Vec::<ChatGroup>::deserialize(d)?;
    check_group_count(&groups).map_err(de::Error::custom)?;
    Ok(groups)
}

pub(crate) fn check_group_count(groups: &[ChatGroup]) -> Result<(), &'static str> {
    if groups.len() > MAX_CHAT_GROUPS {
        return Err("채팅 명령 묶음은 최대 9개입니다");
    }
    Ok(())
}

fn group_name<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let name = String::deserialize(d)?;
    check_group_name(&name).map_err(de::Error::custom)?;
    Ok(name)
}

pub fn check_group_name(name: &str) -> Result<(), &'static str> {
    if name.contains('\0') {
        return Err("그룹 이름에는 NUL 문자를 사용할 수 없습니다");
    }
    if name.contains(['\r', '\n', '\u{0085}', '\u{2028}', '\u{2029}']) {
        return Err("그룹 이름은 한 줄이어야 합니다");
    }
    Ok(())
}

fn group_commands<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let mut commands = Vec::<String>::deserialize(d)?;
    check_command_count(&commands).map_err(de::Error::custom)?;
    for command in &mut commands {
        let normalized = normalize_command(command).map_err(de::Error::custom)?;
        if normalized != command {
            *command = normalized.to_owned();
        }
    }
    Ok(commands)
}

pub(crate) fn check_command_count(commands: &[String]) -> Result<(), &'static str> {
    if commands.len() > MAX_CHAT_COMMANDS {
        return Err("그룹당 명령은 최대 9개입니다");
    }
    Ok(())
}

pub fn normalize_command(command: &str) -> Result<&str, &'static str> {
    if command.contains('\0') {
        return Err("채팅 명령에는 NUL 문자를 사용할 수 없습니다");
    }
    let trimmed = command.trim();
    if command.contains(['\r', '\n', '\u{0085}', '\u{2028}', '\u{2029}']) || trimmed.is_empty() {
        return Err("채팅 명령은 비어 있지 않은 한 줄이어야 합니다");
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

/// 알려진 빠른 이동 목적지 명령(`/hideout`, `/kingsmarch` 등)이면 목적지 이름을 돌려준다.
pub fn known_travel_destination(command: &str) -> Option<&'static str> {
    let destination = command.strip_prefix('/')?;
    if destination == FAST_TRAVEL_SHORT {
        return Some(FAST_TRAVEL_SHORT);
    }
    FAST_TRAVEL_DESTINATIONS
        .into_iter()
        .find(|&known| known == destination)
}

/// PoE2에서는 길드 은신처와 은신처 외의 PoE1 전용 빠른 이동 목적지를 숨긴다.
pub fn command_available(command: &str, game: Game) -> bool {
    match game {
        Game::Poe1 => true,
        Game::Poe2 => {
            let Some(destination) = command.strip_prefix('/') else {
                return true;
            };
            !FAST_TRAVEL_DESTINATIONS.contains(&destination)
                || fast_travel_available(destination, game)
        }
    }
}

/// 메뉴의 모든 명령이 알려진 빠른 이동 목적지일 때만 아이콘 줄을 쓴다.
pub fn is_travel_menu<S: AsRef<str>>(commands: &[S]) -> bool {
    !commands.is_empty()
        && commands
            .iter()
            .all(|command| known_travel_destination(command.as_ref()).is_some())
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
