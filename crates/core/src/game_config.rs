//! 게임 설정 파일(`production_Config.ini`)에서 앱이 따라야 할 게임 단축키와 설정을 읽는다.

use std::path::{Path, PathBuf};

use crate::game::Game;
use crate::settings::{Hotkey, KeyName, Modifiers, Settings};

/// 게임 설정 파일에서 읽은 키. 지정하지 않았거나 앱이 다루지 못하는 키는 `None`이다.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GameKeys {
    pub portal: Option<Hotkey>,
    pub passive_tree: Option<Hotkey>,
}

/// `문서\My Games` 아래의 게임 설정 파일 경로.
pub fn config_path(documents: &Path, game: Game) -> PathBuf {
    let games = documents.join("My Games");
    match game {
        Game::Poe1 => games.join("Path of Exile").join("production_Config.ini"),
        Game::Poe2 => games
            .join("Path of Exile 2")
            .join("poe2_production_Config.ini"),
    }
}

/// PoE2는 WASD 이동이면 `[WASD_ACTION_KEYS]`, 아니면 `[ACTION_KEYS]`를 쓴다.
pub fn parse_game_keys(text: &str) -> GameKeys {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let wasd = section_value(text, "GENERAL", "user_input_mode")
        .is_some_and(|mode| mode.eq_ignore_ascii_case("wasd"));
    let keys = if wasd && has_section(text, "WASD_ACTION_KEYS") {
        "WASD_ACTION_KEYS"
    } else {
        "ACTION_KEYS"
    };
    let key = |name| section_value(text, keys, name).and_then(hotkey_from_game);
    GameKeys {
        portal: key("use_portal_scroll"),
        passive_tree: key("open_passive_skills_panel"),
    }
}

/// `output_all_dialogue_to_chat=true`가 있으면 `true`다. 키가 없으면 `false`다.
pub fn dialogue_to_chat(text: &str) -> bool {
    text.lines().any(|line| {
        line.split_once('=').is_some_and(|(name, value)| {
            name.trim()
                .eq_ignore_ascii_case("output_all_dialogue_to_chat")
                && value.trim().eq_ignore_ascii_case("true")
        })
    })
}

/// 채팅 매크로 키와 겹쳐 매크로 키를 밀어내는 게임 키.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKey {
    Portal,
    PassiveTree,
}

impl GameKeys {
    /// 매크로 키가 게임 키와 같으면 그 게임 키를 돌려준다. 이때 매크로 키는 빠진다.
    pub fn clash(self, macro_key: Option<Hotkey>) -> Option<GameKey> {
        let macro_key = macro_key?;
        if self.portal == Some(macro_key) {
            Some(GameKey::Portal)
        } else if self.passive_tree == Some(macro_key) {
            Some(GameKey::PassiveTree)
        } else {
            None
        }
    }
}

/// 게임 키를 반영한 설정. 포털 키는 앱 설정이 비었을 때만, 패시브 트리 키는 늘 게임 값을 쓴다.
/// 채팅 매크로 키가 게임 키와 같으면 매크로 키를 빼서 게임 입력을 지킨다.
pub fn with_game_keys(settings: &Settings, keys: GameKeys) -> Settings {
    let mut settings = settings.clone();
    let hotkeys = &mut settings.hotkeys;
    for macro_key in [&mut hotkeys.fast_travel, &mut hotkeys.custom_macros] {
        if keys.clash(*macro_key).is_some() {
            *macro_key = None;
        }
    }
    if settings.hotkeys.portal_reminder.is_none() {
        settings.hotkeys.portal_reminder = keys.portal;
    }
    if let Some(tree) = keys.passive_tree {
        settings.hotkeys.game_passive_tree = tree;
    }
    settings
}

fn sections<'a>(text: &'a str, wanted: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    let mut current = "";
    text.lines().filter_map(move |line| {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name;
            return None;
        }
        current.eq_ignore_ascii_case(wanted).then_some(line)
    })
}

fn has_section(text: &str, wanted: &str) -> bool {
    text.lines().any(|line| {
        line.trim()
            .strip_prefix('[')
            .and_then(|l| l.strip_suffix(']'))
            .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
    })
}

fn section_value<'a>(text: &'a str, section: &'a str, key: &str) -> Option<&'a str> {
    sections(text, section).find_map(|line| {
        let (name, value) = line.split_once('=')?;
        name.trim().eq_ignore_ascii_case(key).then(|| value.trim())
    })
}

/// 값은 Windows 가상 키 번호이고, 공백 뒤 숫자는 수정키다. `0`은 지정 안 함이다.
/// 수정키 번호는 기본 보조 스킬 막대(`Ctrl`+키)로 확인한 `2`만 읽는다.
fn hotkey_from_game(value: &str) -> Option<Hotkey> {
    let mut parts = value.split_whitespace();
    let vk: u16 = parts.next()?.parse().ok()?;
    let modifiers = match parts.next().map(str::parse::<u8>) {
        None | Some(Ok(0)) => 0,
        Some(Ok(2)) => Modifiers::CTRL,
        Some(_) => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    let key = match vk {
        0x41..=0x5A => KeyName::Letter(vk as u8),
        0x30..=0x39 => KeyName::Digit(vk as u8 - b'0'),
        0x70..=0x87 => KeyName::F((vk - 0x70 + 1) as u8),
        0x14 => KeyName::CapsLock,
        0x09 => KeyName::Tab,
        0x20 => KeyName::Space,
        0x1B => KeyName::Esc,
        0x0D => KeyName::Enter,
        0xC0 => KeyName::Backtick,
        _ => return None,
    };
    Some(Hotkey {
        modifiers: Modifiers(modifiers),
        key,
    })
}
