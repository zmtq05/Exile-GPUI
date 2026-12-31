use super::machine::ActionKey;
use super::scene::DigitRow;
use crate::chat_macros::{CHAT_GROUP_SETTING_NAMES, MAX_CHAT_GROUPS, command_available};
use crate::game::Game;
use crate::game_config::{GameKeys, with_game_keys};
use crate::settings::{Feature, Hotkey, Hotkeys, KeyName, Modifiers, Settings};
use crate::tree::{ASCENDANCY_COUNT, ASCENDANCY_NUMBERS};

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
    pub stash_wheel: bool,
    pub stash_wheel_reverse: bool,
    slots: Box<[[Option<Binding>; MODIFIER_SETS]]>,
}

impl Bindings {
    pub fn empty() -> Self {
        Bindings {
            stash_wheel: false,
            stash_wheel_reverse: false,
            slots: vec![[None; MODIFIER_SETS]; KEYS].into_boxed_slice(),
        }
    }

    /// 키와 수정키 순으로 등록된 단축키만 순회한다.
    pub fn assigned(&self) -> impl Iterator<Item = Binding> {
        self.slots.iter().flatten().flatten().copied()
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
    build_tables_for(settings, settings.game, BindingScope::All, resolve)
}

/// 게임 키를 반영한 실행용 표를 만든다. 게임 키가 없어도 실행 시에는 이 함수를 쓴다.
pub fn build_tables_with_game_keys(
    settings: &Settings,
    keys: GameKeys,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<[Bindings; 3], BindingError> {
    build_runtime_tables(settings, keys, keys, resolve)
}

/// `keys`는 앱이 쓸 게임 키, `read`는 앱이 쓰지 않더라도 게임이 쓰는 키다.
fn build_runtime_tables(
    settings: &Settings,
    keys: GameKeys,
    read: GameKeys,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<[Bindings; 3], BindingError> {
    let hotkeys = with_game_keys(&settings.hotkeys, keys);
    build_tables_for(
        settings,
        settings.game,
        BindingScope::Runtime(&hotkeys, read),
        resolve,
    )
}

/// 사용한 게임 키와 실행용 표를 돌려준다. 게임 키를 모두 뺀 뒤에도 실패하면 그 오류를 반환한다.
pub fn build_tables_with_game_key_fallback(
    settings: &Settings,
    keys: GameKeys,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
    mut on_rejected: impl FnMut(&BindingError),
) -> Result<(GameKeys, [Bindings; 3]), BindingError> {
    let only_portal = GameKeys {
        passive_tree: None,
        ..keys
    };
    let only_tree = GameKeys {
        portal: None,
        ..keys
    };
    for candidate in [keys, only_portal, only_tree] {
        if candidate == GameKeys::default() {
            continue;
        }
        match build_runtime_tables(settings, candidate, keys, &resolve) {
            Ok(tables) => return Ok((candidate, tables)),
            Err(error) => on_rejected(&error),
        }
    }
    build_runtime_tables(settings, GameKeys::default(), keys, resolve)
        .map(|tables| (GameKeys::default(), tables))
}

impl ActionKey {
    /// 등록 이후 설정이 바뀔 수 있어 대기 중인 입력도 같은 모듈 설정으로 확인한다.
    pub fn enabled(self, settings: &Settings) -> bool {
        self.enabled_for(settings, settings.game)
    }

    fn enabled_for(self, settings: &Settings, game: Game) -> bool {
        use ActionKey::*;
        let on = |feature: Feature| feature.is_on_for(settings, game);
        match self {
            GuidePrev | GuideNext | ZoneLayout | ToggleGuide | ToggleGuideSelect => {
                on(Feature::Guide)
            }
            GuideHint => settings.hold_views_for(game).any(),
            ToggleMapTracker | PortalReminder => on(Feature::MapTracker),
            MapInfoRecall => on(Feature::MapInfo),
            ToggleNotepad | QuickNote => on(Feature::Notepad),
            ToggleAlarm => on(Feature::Alarm),
            ToggleAnoints => on(Feature::Anoints),
            ToggleCheatSheet => on(Feature::CheatSheets),
            ChatMacro(id) => on(Feature::ChatMacros) && settings.chat_macros.group(id).is_some(),
            RuneNinjaDebug => on(Feature::RuneNinja) && settings.rune_ninja.troubleshoot,
            Universal => on(Feature::SearchStrings),
            Omni | ToggleSettings | MenuWidget | ToggleDebug | TreePrev | TreeNext
            | TreeAscendancy(..) | TreeOverview | TreeHide | TreeClose | WheelExit => true,
        }
    }
}

const CONFIGURED_KEYS: usize = 19;
const WHEEL_EXIT_KEY: Hotkey = Hotkey {
    modifiers: Modifiers(0),
    key: KeyName::Esc,
};

fn configured_hotkeys<'a>(
    settings: &'a Settings,
    game: Game,
    h: &'a Hotkeys,
    game_keys: Option<GameKeys>,
) -> impl Iterator<Item = (&'static str, Hotkey, ActionKey, BindingKind)> + Clone + 'a {
    use ActionKey::*;
    use BindingKind::*;

    let entries: [_; CONFIGURED_KEYS] = [
        ("guide_prev", Some(h.guide_prev), GuidePrev, ShortLong),
        ("guide_next", Some(h.guide_next), GuideNext, ShortLong),
        ("guide_hint", h.guide_hint, GuideHint, HoldTap),
        ("zone_layout", h.zone_layout, ZoneLayout, HoldTap),
        ("omni", Some(h.omni), Omni, PressRelease),
        ("universal", h.universal, Universal, PressRelease),
        ("toggle_guide", h.toggle_guide, ToggleGuide, PressRelease),
        (
            "toggle_guide_select",
            h.toggle_guide_select,
            ToggleGuideSelect,
            PressRelease,
        ),
        (
            "toggle_settings",
            h.toggle_settings,
            ToggleSettings,
            PressRelease,
        ),
        ("toggle_debug", h.toggle_debug, ToggleDebug, PressRelease),
        (
            "toggle_cheatsheet",
            h.toggle_cheatsheet,
            ToggleCheatSheet,
            PressRelease,
        ),
        (
            "toggle_notepad",
            h.toggle_notepad,
            ToggleNotepad,
            PressRelease,
        ),
        ("quick_note", h.quick_note, QuickNote, PressRelease),
        ("toggle_alarm", h.toggle_alarm, ToggleAlarm, PressRelease),
        (
            "toggle_anoints",
            h.toggle_anoints,
            ToggleAnoints,
            PressRelease,
        ),
        (
            "toggle_map_tracker",
            h.toggle_map_tracker,
            ToggleMapTracker,
            PressRelease,
        ),
        (
            "map_info_recall",
            h.map_info_recall,
            MapInfoRecall,
            PressRelease,
        ),
        ("menu_widget", h.menu_widget, MenuWidget, PressRelease),
        (
            "portal_reminder",
            h.portal_reminder,
            PortalReminder,
            Observe,
        ),
    ];
    let fixed = entries
        .into_iter()
        .filter_map(move |(name, hotkey, action, kind)| {
            let hotkey = hotkey?;
            if !action.enabled_for(settings, game) {
                return None;
            }
            Some((name, hotkey, action, kind))
        });
    let chat_groups = settings
        .chat_macros
        .groups
        .iter()
        .enumerate()
        .take(MAX_CHAT_GROUPS)
        .filter_map(move |(index, group)| {
            let hotkey = group.key?;
            // 설정에서는 실행할 명령이 없는 묶음도 키 중복을 검사한다.
            if game_keys.is_some_and(|keys| {
                keys.clash(group.key).is_some()
                    || !group
                        .commands
                        .iter()
                        .any(|cmd| command_available(cmd, game))
            }) {
                return None;
            }
            let action = ChatMacro(settings.chat_macros.id(index)?);
            if !action.enabled_for(settings, game) {
                return None;
            }
            Some((CHAT_GROUP_SETTING_NAMES[index], hotkey, action, ShortLong))
        });
    fixed.chain(chat_groups)
}

pub fn reserved_hold_digits(settings: &Settings) -> DigitRow {
    configured_hotkeys(settings, settings.game, &settings.hotkeys, None)
        .filter_map(|(_, key, _, kind)| match (kind, key.modifiers, key.key) {
            (BindingKind::HoldTap, Modifiers(0), KeyName::Digit(n)) => Some(n),
            _ => None,
        })
        .collect()
}

/// 퀵뷰 키가 기존 단축키를 덮어쓰지 않게 한다.
pub(crate) fn conflicts_with_hint(settings: &Settings, hint: Hotkey) -> bool {
    hint == WHEEL_EXIT_KEY
        || settings.hotkeys.game_passive_tree == hint
        || configured_hotkeys(settings, settings.game, &settings.hotkeys, None)
            .any(|(_, key, _, kind)| key == hint && kind != BindingKind::HoldTap)
}

fn reserves_windows_shortcut(name: KeyName, key: ResolvedKey) -> bool {
    key.modifiers & Modifiers::WIN != 0
        || matches!(
            name,
            KeyName::Tab | KeyName::Esc | KeyName::Space | KeyName::Enter | KeyName::F(4)
        )
}

/// 상류 Omni는 Shift·Ctrl·Alt를 누르고 있어도 눌린다. 다른 단축키가 없는 조합을 모두 Omni로 채운다.
/// Alt+Tab, Win+Shift+S처럼 Windows가 쓰는 조합이 있는 키와 게임이 쓰는 `game_keys`는 그대로 둔다.
fn accept_held_modifiers(
    tables: &mut [Bindings; 3],
    name: KeyName,
    key: ResolvedKey,
    game_keys: [Option<ResolvedKey>; 4],
) {
    if reserves_windows_shortcut(name, key) {
        return;
    }
    let is_game_key = |modifiers| {
        (modifiers == Modifiers::CTRL && matches!(name, KeyName::Letter(b'C' | b'V' | b'F')))
            || game_keys
                .iter()
                .flatten()
                .any(|game| (game.index(), game.modifiers) == (key.index(), modifiers))
    };
    for table in tables {
        let Some(omni) = table
            .get(key.index(), key.modifiers)
            .filter(|binding| binding.action == ActionKey::Omni)
        else {
            continue;
        };
        for modifiers in (0..Modifiers::WIN).map(|held| key.modifiers | held) {
            if !is_game_key(modifiers)
                && let Some(slot) = table.slot_mut(key.index(), modifiers)
            {
                slot.get_or_insert(omni);
            }
        }
    }
}

pub(crate) enum BindingScope<'a> {
    All,
    Target(&'static str),
    Changes(&'a Settings),
    Runtime(&'a Hotkeys, GameKeys),
}

pub(crate) fn build_tables_for(
    settings: &Settings,
    game: Game,
    scope: BindingScope<'_>,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<[Bindings; 3], BindingError> {
    const TREE_NAV_KEYS: [(&str, u8, u16, ActionKey); 2] = [
        ("tree_q", b'Q', 0x10, ActionKey::TreePrev),
        ("tree_e", b'E', 0x12, ActionKey::TreeNext),
    ];
    const ASCENDANCY_KEYS: [&str; ASCENDANCY_COUNT] = ["tree_1", "tree_2", "tree_3", "tree_4"];
    let mut placed = [None::<(u16, u8, &str, Option<Mode>)>;
        CONFIGURED_KEYS + MAX_CHAT_GROUPS + TREE_NAV_KEYS.len() + ASCENDANCY_COUNT + 6];
    let mut placed_len = 0;
    let resolve_key = |hotkey: &Hotkey| {
        let key = resolve(hotkey)?;
        if key.scan > u16::from(u8::MAX) {
            return Err(format!("스캔 코드가 한 바이트를 넘습니다: {}", key.scan));
        }
        Ok(key)
    };
    let resolve_setting = |setting, hotkey: &Hotkey| {
        resolve_key(hotkey).map_err(|message| BindingError::Resolve { setting, message })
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
            if let BindingScope::Target(focus) = scope
                && focus != first
                && focus != setting
            {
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
    default.stash_wheel = settings.qol.stash_wheel;
    default.stash_wheel_reverse = settings.qol.stash_wheel_reverse;
    let (hotkeys, read) = match scope {
        BindingScope::Runtime(hotkeys, read) => (hotkeys, Some(read)),
        BindingScope::All | BindingScope::Target(_) | BindingScope::Changes(_) => {
            (&settings.hotkeys, None)
        }
    };
    let keys = configured_hotkeys(settings, game, hotkeys, read);
    // 메뉴와 포털 키는 트리·휠 모드의 고정 키와 겹칠 수 있다.
    let default_only = |action| matches!(action, ActionKey::MenuWidget | ActionKey::PortalReminder);
    for (setting, hotkey, action, kind) in keys.clone().filter(|entry| !default_only(entry.2)) {
        insert(
            &mut default,
            None,
            setting,
            resolve_setting(setting, &hotkey)?,
            action,
            kind,
        )?;
    }
    let mut wheel = default.clone();
    insert(
        &mut wheel,
        Some(Mode::Wheel),
        "wheel_exit",
        resolve_setting("wheel_exit", &WHEEL_EXIT_KEY)?,
        ActionKey::WheelExit,
        BindingKind::PressRelease,
    )?;

    let mut tree = default.clone();
    for (setting, hotkey, action, kind) in keys.clone().filter(|entry| default_only(entry.2)) {
        insert(
            &mut default,
            Some(Mode::Default),
            setting,
            resolve_setting(setting, &hotkey)?,
            action,
            kind,
        )?;
    }
    let omni = resolve_setting("omni", &hotkeys.omni)?;
    // 꺼 둔 기능이 보거나 앱이 쓰지 않는 키라도 게임은 쓴다.
    let read = read.unwrap_or_default();
    let reserved = [
        Some(hotkeys.game_passive_tree),
        hotkeys.portal_reminder,
        read.passive_tree,
        read.portal,
    ]
    .map(|hotkey| resolve_key(&hotkey?).ok());
    if game == Game::Poe2 {
        if ActionKey::RuneNinjaDebug.enabled_for(settings, game)
            && !reserves_windows_shortcut(hotkeys.omni.key, omni)
            && hotkeys.omni.modifiers.0 & Modifiers::ALT == 0
            && let Some(slot) = default.slot_mut(omni.index(), omni.modifiers | Modifiers::ALT)
        {
            slot.get_or_insert(Binding {
                action: ActionKey::RuneNinjaDebug,
                consume: true,
                kind: BindingKind::PressRelease,
            });
        }
        let mut tables = [default, tree, wheel];
        accept_held_modifiers(&mut tables, hotkeys.omni.key, omni, reserved);
        return Ok(tables);
    }
    // 실행할 때는 트리에서만 공통 키를 밀어낸다. 편집·저장할 때는 기존 충돌만 허용한다.
    let can_shadow = |binding: Binding| match scope {
        BindingScope::All | BindingScope::Target(_) => false,
        BindingScope::Runtime(..) => true,
        BindingScope::Changes(base) => {
            let Some((name, key, ..)) = keys.clone().find(|entry| entry.2 == binding.action) else {
                return false;
            };
            configured_hotkeys(base, game, &base.hotkeys, None).any(
                |(old_name, old_key, old_action, _)| {
                    if old_key != key {
                        return false;
                    }
                    if let (ActionKey::ChatMacro(id), ActionKey::ChatMacro(old_id)) =
                        (binding.action, old_action)
                    {
                        let (Some(group), Some(old)) = (
                            settings.chat_macros.group(id),
                            base.chat_macros.group(old_id),
                        ) else {
                            return false;
                        };
                        // 이동한 묶음은 내용까지, 제자리에서 편집한 묶음은 바뀌지 않은 이름이나 명령을 확인한다.
                        return group == old
                            || (old_name == name
                                && (group.name == old.name || group.commands == old.commands));
                    }
                    old_name == name
                },
            )
        }
    };
    let ascendancy_keys = ASCENDANCY_NUMBERS.zip(ASCENDANCY_KEYS).map(|(n, name)| {
        let scan = 1 + u16::from(n);
        (name, b'0' + n, scan, ActionKey::TreeAscendancy(n))
    });
    for (setting, vk, scan, action) in TREE_NAV_KEYS.into_iter().chain(ascendancy_keys) {
        if let Some(slot) = tree.slot_mut(scan, 0)
            && slot.is_some_and(can_shadow)
        {
            *slot = None;
        }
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
    let passive_tree = resolve_setting("game_passive_tree", &hotkeys.game_passive_tree)?;
    if (passive_tree.index(), passive_tree.modifiers) != (escape.index(), escape.modifiers) {
        // 게임에서 읽은 다른 키는 충돌 시 설정값으로 돌아가고, 트리의 고정 키는 지킨다.
        let configured = if let BindingScope::Changes(base) = scope {
            base
        } else {
            settings
        };
        if hotkeys.game_passive_tree == configured.hotkeys.game_passive_tree
            && let Some(slot) = tree.slot_mut(passive_tree.index(), passive_tree.modifiers)
            && *slot == default.get(passive_tree.index(), passive_tree.modifiers)
            && slot.is_some_and(can_shadow)
        {
            *slot = None;
        }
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
    let mut tables = [default, tree, wheel];
    accept_held_modifiers(&mut tables, hotkeys.omni.key, omni, reserved);
    Ok(tables)
}
