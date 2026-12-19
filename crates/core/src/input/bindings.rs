use super::machine::ActionKey;
use crate::game::Game;
use crate::settings::{Hotkey, KeyName, Modifiers, Settings};

pub const KEYS: usize = 512;
pub const MODIFIER_SETS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingKind {
    ShortLong,
    PressRelease,
    Observe,
    HoldTap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub action: ActionKey,
    pub consume: bool,
    pub kind: BindingKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedKey {
    pub vk: u16,
    pub scan: u16,
    pub extended: bool,
    pub modifiers: u8,
}

impl ResolvedKey {
    pub fn index(&self) -> u16 {
        self.scan | (self.extended as u16) << 8
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Default = 0,
    Tree = 1,
    Wheel = 2,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OmniProfile {
    Immediate = 0,
    ShortLong = 1,
}

/// 512 키 × 수정키 조합 16개. 만들 때 한 번만 힙에 잡고 조회는 할당하지 않는다.
#[derive(Clone, PartialEq, Eq)]
pub struct Bindings {
    slots: Box<[[Option<Binding>; MODIFIER_SETS]]>,
}

impl Bindings {
    pub fn empty() -> Self {
        Bindings {
            slots: vec![[None; MODIFIER_SETS]; KEYS].into_boxed_slice(),
        }
    }

    /// 수정키 집합이 정확히 같을 때만 돌려준다.
    pub fn get(&self, index: u16, modifiers: u8) -> Option<Binding> {
        self.slots
            .get(index as usize)?
            .get(modifiers as usize)
            .copied()
            .flatten()
    }

    fn slot_mut(&mut self, index: u16, modifiers: u8) -> Option<&mut Option<Binding>> {
        self.slots
            .get_mut(index as usize)?
            .get_mut(modifiers as usize)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingError {
    Resolve {
        setting: &'static str,
        message: String,
    },
    Conflict {
        first: &'static str,
        second: &'static str,
    },
}

pub fn build_tables(
    settings: &Settings,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<[Bindings; 3], BindingError> {
    build_tables_for_game(settings, settings.game, resolve)
}

pub(crate) fn build_tables_for_game(
    settings: &Settings,
    game: Game,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<[Bindings; 3], BindingError> {
    build_tables_focused(settings, game, BindingScope::Runtime, resolve)
}

pub(crate) enum BindingScope<'a> {
    Runtime,
    SharedFile { focus: Option<&'a str> },
}

pub(crate) fn build_tables_focused(
    settings: &Settings,
    game: Game,
    scope: BindingScope<'_>,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<[Bindings; 3], BindingError> {
    let focus = match scope {
        BindingScope::Runtime => None,
        BindingScope::SharedFile { focus } => focus,
    };
    const COMMON_BINDINGS: usize = 18;
    const TREE_KEYS: [(&str, u8, u16, ActionKey); 6] = [
        ("tree_q", b'Q', 0x10, ActionKey::TreePrev),
        ("tree_e", b'E', 0x12, ActionKey::TreeNext),
        ("tree_1", b'1', 0x02, ActionKey::TreeAscendancy(1)),
        ("tree_2", b'2', 0x03, ActionKey::TreeAscendancy(2)),
        ("tree_3", b'3', 0x04, ActionKey::TreeAscendancy(3)),
        ("tree_4", b'4', 0x05, ActionKey::TreeAscendancy(4)),
    ];
    let entries: [_; COMMON_BINDINGS] = [
        (
            "guide_prev",
            settings.guide.enabled,
            Some(&settings.hotkeys.guide_prev),
            ActionKey::GuidePrev,
            BindingKind::ShortLong,
        ),
        (
            "guide_next",
            settings.guide.enabled,
            Some(&settings.hotkeys.guide_next),
            ActionKey::GuideNext,
            BindingKind::ShortLong,
        ),
        (
            "guide_hint",
            settings.guide.enabled,
            settings.hotkeys.guide_hint.as_ref(),
            ActionKey::GuideHint,
            BindingKind::HoldTap,
        ),
        (
            "zone_layout",
            settings.guide.enabled && !settings.hotkeys.shared_guide_key(),
            settings.hotkeys.zone_layout.as_ref(),
            ActionKey::ZoneLayout,
            BindingKind::HoldTap,
        ),
        (
            "omni",
            true,
            Some(&settings.hotkeys.omni),
            ActionKey::Omni,
            BindingKind::PressRelease,
        ),
        (
            "universal",
            true,
            settings.hotkeys.universal.as_ref(),
            ActionKey::Universal,
            BindingKind::PressRelease,
        ),
        (
            "toggle_guide",
            settings.guide.enabled,
            settings.hotkeys.toggle_guide.as_ref(),
            ActionKey::ToggleGuide,
            BindingKind::PressRelease,
        ),
        (
            "toggle_guide_select",
            settings.guide.enabled,
            settings.hotkeys.toggle_guide_select.as_ref(),
            ActionKey::ToggleGuideSelect,
            BindingKind::PressRelease,
        ),
        (
            "toggle_settings",
            true,
            settings.hotkeys.toggle_settings.as_ref(),
            ActionKey::ToggleSettings,
            BindingKind::PressRelease,
        ),
        (
            "toggle_debug",
            true,
            settings.hotkeys.toggle_debug.as_ref(),
            ActionKey::ToggleDebug,
            BindingKind::PressRelease,
        ),
        (
            "toggle_cheatsheet",
            settings.cheatsheets.enabled,
            settings.hotkeys.toggle_cheatsheet.as_ref(),
            ActionKey::ToggleCheatSheet,
            BindingKind::PressRelease,
        ),
        (
            "toggle_notepad",
            settings.qol.notepad_enabled,
            settings.hotkeys.toggle_notepad.as_ref(),
            ActionKey::ToggleNotepad,
            BindingKind::PressRelease,
        ),
        (
            "toggle_alarm",
            settings.qol.alarm_enabled,
            settings.hotkeys.toggle_alarm.as_ref(),
            ActionKey::ToggleAlarm,
            BindingKind::PressRelease,
        ),
        (
            "toggle_anoints",
            settings.anoints.enabled,
            settings.hotkeys.toggle_anoints.as_ref(),
            ActionKey::ToggleAnoints,
            BindingKind::PressRelease,
        ),
        (
            "toggle_map_tracker",
            settings.map_tracker.enabled,
            settings.hotkeys.toggle_map_tracker.as_ref(),
            ActionKey::ToggleMapTracker,
            BindingKind::PressRelease,
        ),
        (
            "map_info_recall",
            settings.map_info.enabled,
            settings.hotkeys.map_info_recall.as_ref(),
            ActionKey::MapInfoRecall,
            BindingKind::PressRelease,
        ),
        (
            "fast_travel",
            settings.chat_macros.enabled,
            settings.hotkeys.fast_travel.as_ref(),
            ActionKey::FastTravel,
            BindingKind::ShortLong,
        ),
        (
            "custom_macros",
            settings.chat_macros.enabled,
            settings.hotkeys.custom_macros.as_ref(),
            ActionKey::CustomMacros,
            BindingKind::ShortLong,
        ),
    ];
    let mut placed = [None::<(u16, u8, &str, Option<Mode>)>; COMMON_BINDINGS + TREE_KEYS.len() + 8];
    let mut placed_len = 0;
    let resolve_setting = |setting, hotkey: &Hotkey| {
        resolve(hotkey).map_err(|message| BindingError::Resolve { setting, message })
    };
    // `owner`가 `None`이면 세 표에 모두 복제되는 공통 키, `Some(mode)`면 그 모드 표에만 있는 키다.
    let mut insert = |table: &mut Bindings, owner, setting, key: ResolvedKey, action, kind| {
        let index = key.index();
        let slot = table
            .slot_mut(index, key.modifiers)
            .ok_or_else(|| BindingError::Resolve {
                setting,
                message: format!(
                    "대응표 범위를 벗어난 키: 색인 {index}, 수정키 {}",
                    key.modifiers
                ),
            })?;
        if slot.is_some() {
            let first = placed
                .iter()
                .flatten()
                .find(|(i, m, _, placed_owner)| {
                    *i == index
                        && *m == key.modifiers
                        && (placed_owner.is_none() || *placed_owner == owner)
                })
                .map_or(setting, |p| p.2);
            if focus.is_some_and(|focus| focus != first && focus != setting) {
                return Ok(());
            }
            return Err(BindingError::Conflict {
                first,
                second: setting,
            });
        }
        *slot = Some(Binding {
            action,
            consume: kind != BindingKind::Observe,
            kind,
        });
        placed[placed_len] = Some((index, key.modifiers, setting, owner));
        placed_len += 1;
        Ok(())
    };
    let mut default = Bindings::empty();
    for (setting, enabled, hotkey, action, kind) in entries {
        if enabled && let Some(hotkey) = hotkey {
            insert(
                &mut default,
                None,
                setting,
                resolve_setting(setting, hotkey)?,
                action,
                kind,
            )?;
        }
    }
    let mut wheel = default.clone();
    insert(
        &mut wheel,
        Some(Mode::Wheel),
        "wheel_exit",
        resolve_setting(
            "wheel_exit",
            &Hotkey {
                modifiers: Modifiers(0),
                key: KeyName::Esc,
            },
        )?,
        ActionKey::WheelExit,
        BindingKind::PressRelease,
    )?;

    let mut tree = default.clone();
    if let Some(hotkey) = &settings.hotkeys.menu_widget {
        insert(
            &mut default,
            Some(Mode::Default),
            "menu_widget",
            resolve_setting("menu_widget", hotkey)?,
            ActionKey::MenuWidget,
            BindingKind::PressRelease,
        )?;
    }
    // 포털 키는 맵에서만 쓴다. 트리·휠 표에 넣으면 트리의 고정 Q·E·1~4나 휠의 Esc와 부딪친다.
    if settings.map_tracker.enabled
        && let Some(hotkey) = &settings.hotkeys.portal_reminder
    {
        insert(
            &mut default,
            Some(Mode::Default),
            "portal_reminder",
            resolve_setting("portal_reminder", hotkey)?,
            ActionKey::PortalReminder,
            BindingKind::Observe,
        )?;
    }
    if game == Game::Poe2 {
        let rune = &settings.rune_ninja;
        if rune.enabled
            && rune.troubleshoot
            && settings.hotkeys.omni.modifiers.0 & Modifiers::ALT == 0
        {
            let key = resolve_setting("omni", &settings.hotkeys.omni)?;
            if let Some(slot) = default.slot_mut(key.index(), key.modifiers | Modifiers::ALT) {
                slot.get_or_insert(Binding {
                    action: ActionKey::RuneNinjaDebug,
                    consume: true,
                    kind: BindingKind::PressRelease,
                });
            }
        }
        return Ok([default, tree, wheel]);
    }
    // 상류 omni-key.ahk:282: PoE1 Stash-Ninja를 켜 두면 Alt+Omni로 정수 표를 연다.
    // 상류 Omni는 수정키와 상관없이 눌리므로 Alt를 더한 자리에도 같은 Omni를 둔다.
    if settings.stash_ninja.enabled && settings.hotkeys.omni.modifiers.0 & Modifiers::ALT == 0 {
        let key = resolve_setting("omni", &settings.hotkeys.omni)?;
        if let Some(omni) = default.get(key.index(), key.modifiers)
            && let Some(slot) = default.slot_mut(key.index(), key.modifiers | Modifiers::ALT)
        {
            slot.get_or_insert(omni);
        }
    }
    for (setting, vk, scan, action) in TREE_KEYS {
        insert(
            &mut tree,
            Some(Mode::Tree),
            setting,
            ResolvedKey {
                vk: vk.into(),
                scan,
                extended: false,
                modifiers: 0,
            },
            action,
            BindingKind::PressRelease,
        )?;
    }
    let escape = ResolvedKey {
        vk: 0x1B,
        scan: 0x01,
        extended: false,
        modifiers: 0,
    };
    insert(
        &mut tree,
        Some(Mode::Tree),
        "tree_esc",
        escape,
        ActionKey::TreeClose,
        BindingKind::Observe,
    )?;
    let passive_tree = resolve_setting("game_passive_tree", &settings.hotkeys.game_passive_tree)?;
    if (passive_tree.index(), passive_tree.modifiers) != (escape.index(), escape.modifiers) {
        insert(
            &mut tree,
            Some(Mode::Tree),
            "game_passive_tree",
            passive_tree,
            ActionKey::TreeClose,
            BindingKind::Observe,
        )?;
    }
    for (setting, vk, extended) in [("tree_lalt", 0xA4, false), ("tree_ralt", 0xA5, true)] {
        insert(
            &mut tree,
            Some(Mode::Tree),
            setting,
            ResolvedKey {
                vk,
                scan: 0x38,
                extended,
                modifiers: 0,
            },
            ActionKey::TreeHide,
            BindingKind::Observe,
        )?;
    }
    // W 전체 보기는 나중에 더한 고정 키다. 이미 W를 쓰는 설정은 그 키를 지키고 전체 보기만 뺀다.
    let overview = ResolvedKey {
        vk: b'W'.into(),
        scan: 0x11,
        extended: false,
        modifiers: 0,
    };
    if tree.get(overview.index(), 0).is_none() {
        insert(
            &mut tree,
            Some(Mode::Tree),
            "tree_w",
            overview,
            ActionKey::TreeOverview,
            BindingKind::PressRelease,
        )?;
    }
    Ok([default, tree, wheel])
}
