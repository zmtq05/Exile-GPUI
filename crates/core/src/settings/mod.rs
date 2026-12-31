use std::{io, ops::RangeInclusive, path::Path};

use serde::Deserialize;
use toml::de::{DeTable, DeValue, Deserializer as TomlDeserializer};
use toml_edit::Value;

use crate::chat_macros::ChatMacros;
use crate::game::Game;
use crate::input::bindings::BindingError;
use crate::map_info::MapInfoSettings;
use crate::names;
use crate::stash_ninja::Tab;
use crate::state::store::{StoreError, recover_backup_if_missing, save_atomic_if_matches};
use crate::{Diagnostic, DiagnosticKind, line_col};

mod draft;
mod fields;
mod hotkey;
mod overlays;
mod save;
pub(crate) mod validate;

use fields::{FieldMut, SettingValue};
pub(crate) use hotkey::optional_hotkey;
use validate::{
    auto_close_minutes, copy_wait_ms, font_size, guide_fade_seconds, long_press_ms,
    lookahead_steps, map_event_notice_secs, overlay_opacity, paste_delay_ms, tolerance,
    wheel_throttle_ms,
};

pub use draft::{Draft, ListConflict, SavedDraft};
pub use fields::{PendingValue, carry_changes, changed_count, changed_edits};
pub use overlays::{OverlayFontSizes, OverlayKind, OverlayOpacities};
pub use save::{
    DEFAULT_SETTINGS_TOML, default_font_size_for_dpi, default_settings_toml, save_edits,
    save_live_settings, save_settings,
};
pub use validate::{HotkeyConflict, HotkeyTarget, binding_label, validate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modifiers(pub u8);

impl Modifiers {
    pub const CTRL: u8 = 1;
    pub const SHIFT: u8 = 2;
    pub const ALT: u8 = 4;
    pub const WIN: u8 = 8;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyName {
    /// `F1`~`F24`
    F(u8),
    /// `b'A'..=b'Z'`
    Letter(u8),
    /// `0..=9`
    Digit(u8),
    /// 미국 배열에서 Shift 없이 찍히는 기호. `` ` ``와 `-=[]\;',./`
    Symbol(u8),
    /// 숫자패드에서 찍히는 글자. `0`~`9`와 `.+-*/`
    Numpad(u8),
    CapsLock,
    Tab,
    Space,
    Esc,
    Enter,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub key: KeyName,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HotkeyError {
    #[error("단축키가 비어 있습니다")]
    Empty,
    #[error("알 수 없는 키 이름: {0}")]
    UnknownName(String),
    #[error("수정키가 중복되었습니다: {0}")]
    DuplicateModifier(String),
    #[error("수정키만 있고 주 키가 없습니다")]
    ModifierOnly,
    #[error("주 키가 둘 이상입니다")]
    MultipleKeys,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Paths {
    pub game_dir: String,
    pub log_file: String,
    pub datapack_dir: String,
    pub guide_dir: String,
    pub game_exe_names: Vec<String>,
}

impl Default for Paths {
    fn default() -> Self {
        Paths {
            game_dir: String::new(),
            log_file: String::new(),
            datapack_dir: String::new(),
            guide_dir: String::new(),
            game_exe_names: vec!["PathOfExile_KG.exe".into(), "PathOfExile_x64_KG.exe".into()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub guide_prev: Hotkey,
    pub guide_next: Hotkey,
    #[serde(deserialize_with = "optional_hotkey")]
    pub guide_hint: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub zone_layout: Option<Hotkey>,
    pub omni: Hotkey,
    pub game_passive_tree: Hotkey,
    #[serde(deserialize_with = "optional_hotkey")]
    pub universal: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_guide: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_guide_select: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_settings: Option<Hotkey>,
    /// 비우면 ESC 길게 누르기로 메뉴 위젯을 연다. 키를 정하면 ESC 길게 누르기는 끈다.
    #[serde(deserialize_with = "optional_hotkey")]
    pub menu_widget: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_debug: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_cheatsheet: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_anoints: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_notepad: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub quick_note: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_alarm: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_map_tracker: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub map_info_recall: Option<Hotkey>,
    /// 게임에서 포털을 여는 키. 막지 않고 지켜보기만 하며, 맵 안에서 누르면 감지한 콘텐츠를 알린다.
    /// 비우면 게임 설정 파일의 포털 주문서 키를 쓴다([`crate::game_config`]).
    #[serde(deserialize_with = "optional_hotkey")]
    pub portal_reminder: Option<Hotkey>,
}

/// 길게 누르기 시간(ms)의 허용 범위. 판정이 부호 있는 32비트 거리로 시각을 비교하므로 2^31 미만이어야 한다.
pub const LONG_PRESS_MS_RANGE: RangeInclusive<u32> = 1..=60_000;
pub const COPY_WAIT_MS_RANGE: RangeInclusive<u32> = 0..=2000;
pub const PASTE_DELAY_MS_RANGE: RangeInclusive<u32> = 0..=2000;
pub const WHEEL_THROTTLE_MS_RANGE: RangeInclusive<u32> = 0..=5000;
pub const PICTURE_SCALE_RANGE: RangeInclusive<u32> = 50..=100;
pub const PICTURE_SCALE_STEP: u32 = 10;
pub const LOOKAHEAD_STEPS_RANGE: RangeInclusive<u32> = 0..=20;
pub const MAP_ROLL_THRESHOLD_RANGE: RangeInclusive<u32> = 0..=999;
pub const TOLERANCE_RANGE: RangeInclusive<u32> = 0..=255;
/// 맵 이벤트 알림이 떠 있는 시간(초).
pub const MAP_EVENT_NOTICE_SECS_RANGE: RangeInclusive<u32> = 3..=10;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Timing {
    #[serde(deserialize_with = "long_press_ms")]
    pub long_press_ms: u32,
    #[serde(deserialize_with = "long_press_ms")]
    pub omni_long_press_ms: u32,
    #[serde(deserialize_with = "long_press_ms")]
    pub guide_hint_hold_ms: u32,
    #[serde(deserialize_with = "copy_wait_ms")]
    pub copy_wait_ms: u32,
    #[serde(deserialize_with = "paste_delay_ms")]
    pub paste_delay_ms: u32,
    #[serde(deserialize_with = "wheel_throttle_ms")]
    pub wheel_throttle_ms: u32,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            long_press_ms: 1000,
            omni_long_press_ms: 200,
            guide_hint_hold_ms: 200,
            copy_wait_ms: 100,
            paste_delay_ms: 100,
            wheel_throttle_ms: 300,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Progress {
    #[serde(deserialize_with = "lookahead_steps")]
    pub lookahead_steps: u32,
}

impl Default for Progress {
    fn default() -> Self {
        Progress { lookahead_steps: 3 }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Capture {
    #[serde(deserialize_with = "tolerance")]
    pub tolerance: u32,
}

impl Default for Capture {
    fn default() -> Self {
        Capture { tolerance: 15 }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Debug {
    pub panel: bool,
    pub force_redraw: bool,
    pub save_failed_captures: bool,
}

pub const FONT_SIZE_RANGE: RangeInclusive<u8> = 8..=48;

pub const OVERLAY_OPACITY_RANGE: RangeInclusive<u8> = 20..=100;
pub const AUTO_CLOSE_MINUTES_RANGE: RangeInclusive<u16> = 0..=120;

pub const GUIDE_FADE_SECONDS_RANGE: RangeInclusive<u8> = 0..=60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreset {
    #[default]
    Carbon,
    Obsidian,
}

impl ThemePreset {
    pub const ALL: [Self; 2] = [Self::Carbon, Self::Obsidian];

    pub const fn token(self) -> &'static str {
        match self {
            Self::Carbon => "carbon",
            Self::Obsidian => "obsidian",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DisplaySettings {
    pub theme_preset: ThemePreset,
    pub font_family: String,
    #[serde(deserialize_with = "font_size")]
    pub font_size: u8,
    #[serde(deserialize_with = "overlay_opacity")]
    pub overlay_opacity: u8,
    pub overlay_opacities: OverlayOpacities,
    pub overlay_font_sizes: OverlayFontSizes,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            theme_preset: ThemePreset::default(),
            // 글꼴을 지정하지 않은 기존 파일은 처음 설치할 때 쓰는 글꼴과 구분한다.
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: OverlayOpacities::default(),
            overlay_font_sizes: OverlayFontSizes::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    #[serde(deserialize_with = "auto_close_minutes")]
    pub auto_close_minutes: u16,
    pub datapack_auto_restart: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_close_minutes: 0,
            datapack_auto_restart: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveGuideSettings {
    pub guide_fade_seconds: u8,
    pub campaign_timer: bool,
    pub guide_xp_penalty: bool,
    pub zone_layouts: bool,
    pub lab_layout: bool,
    /// 다른 슬롯의 추적 캐릭터가 로그에 나오면 그 슬롯으로 바꾼다.
    pub slot_switch: bool,
}

impl Default for LiveGuideSettings {
    fn default() -> Self {
        Self {
            guide_fade_seconds: 0,
            campaign_timer: false,
            guide_xp_penalty: true,
            zone_layouts: true,
            lab_layout: false,
            slot_switch: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveSettings {
    pub ui: DisplaySettings,
    pub app: AppSettings,
    pub guide: LiveGuideSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VendorAlert {
    Off,
    #[default]
    Town,
    LevelUp,
}

fn vendor_alert_max_level() -> u32 {
    65
}

pub const VENDOR_ALERT_MAX_LEVEL_RANGE: RangeInclusive<u32> = 1..=100;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct GuideSettings {
    pub enabled: bool,
    #[serde(deserialize_with = "validate::picture_scale")]
    pub layout_scale: u32,
    #[serde(deserialize_with = "validate::picture_scale")]
    pub hint_scale: u32,
    #[serde(deserialize_with = "guide_fade_seconds")]
    pub guide_fade_seconds: u8,
    pub campaign_timer: bool,
    pub guide_xp_penalty: bool,
    pub zone_layouts: bool,
    pub lab_layout: bool,
    /// 다른 슬롯의 추적 캐릭터가 로그에 나오면 그 슬롯으로 바꾼다.
    pub slot_switch: bool,
}

impl Default for GuideSettings {
    fn default() -> Self {
        let live = LiveGuideSettings::default();
        Self {
            enabled: true,
            layout_scale: 70,
            hint_scale: 70,
            guide_fade_seconds: live.guide_fade_seconds,
            campaign_timer: live.campaign_timer,
            guide_xp_penalty: live.guide_xp_penalty,
            zone_layouts: live.zone_layouts,
            lab_layout: live.lab_layout,
            slot_switch: live.slot_switch,
        }
    }
}

impl GuideSettings {
    pub fn live(&self) -> LiveGuideSettings {
        LiveGuideSettings {
            guide_fade_seconds: self.guide_fade_seconds,
            campaign_timer: self.campaign_timer,
            guide_xp_penalty: self.guide_xp_penalty,
            zone_layouts: self.zone_layouts,
            lab_layout: self.lab_layout,
            slot_switch: self.slot_switch,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct MapTrackerSettings {
    pub enabled: bool,
    pub hide_when_paused: bool,
    pub track_side_areas: bool,
    /// 감지하지 않을 리그 콘텐츠의 [`LeagueMechanic::id`]. 순서에 뜻이 없어 이름순으로 둔다.
    #[serde(deserialize_with = "validate::league_mechanics")]
    pub untracked_mechanics: Vec<String>,
}

impl Default for MapTrackerSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            hide_when_paused: false,
            track_side_areas: true,
            untracked_mechanics: Vec::new(),
        }
    }
}

/// PoE1 맵 이벤트 알림. 업스트림 `notifications.ini`의 events 절.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct MapEventsSettings {
    /// 전체 스위치. 파일에 없으면 이미 켠 알림이 있을 때만 켠다.
    pub enabled: bool,
    pub hideout: bool,
    pub hideout_t1: bool,
    pub hideout_t2: bool,
    pub hideout_t3: bool,
    pub infamous: bool,
    pub graftblood: bool,
    /// 알림이 떠 있는 시간(초).
    #[serde(deserialize_with = "map_event_notice_secs")]
    pub notice_secs: u32,
}

impl Default for MapEventsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            hideout: false,
            hideout_t1: true,
            hideout_t2: true,
            hideout_t3: true,
            infamous: false,
            graftblood: false,
            notice_secs: 5,
        }
    }
}

impl MapEventsSettings {
    /// 고른 알림이 하나라도 있는지. 전체 스위치는 보지 않는다. 은신처는 등급을 모두 끄면 알리지 않는다.
    pub fn any(&self) -> bool {
        self.hideout && (1..=3).any(|tier| self.tier(tier)) || self.infamous || self.graftblood
    }

    /// 은신처 등급 1~3을 알릴지. 범위 밖 등급은 알리지 않는다.
    pub fn tier(&self, tier: u8) -> bool {
        match tier {
            1 => self.hideout_t1,
            2 => self.hideout_t2,
            3 => self.hideout_t3,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct CheatSheetsSettings {
    pub enabled: bool,
    pub essence_tooltip: bool,
}

impl Default for CheatSheetsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            essence_tooltip: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct QolSettings {
    pub notepad_enabled: bool,
    pub alarm_enabled: bool,
    pub stash_wheel: bool,
    pub stash_wheel_reverse: bool,
}

impl Default for QolSettings {
    fn default() -> Self {
        Self {
            notepad_enabled: true,
            alarm_enabled: true,
            stash_wheel: false,
            stash_wheel_reverse: false,
        }
    }
}

/// `hotkeys.guide_hint`를 누르는 동안 함께 볼 창.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct HoldViewSettings {
    pub guide_hint: bool,
    pub zone_layout: bool,
    pub faded_guide: bool,
    pub notepad: bool,
    pub alarm: bool,
    pub map_info: bool,
    pub map_tracker: bool,
}

impl Default for HoldViewSettings {
    fn default() -> Self {
        Self {
            guide_hint: true,
            zone_layout: true,
            faded_guide: true,
            notepad: true,
            alarm: true,
            map_info: true,
            map_tracker: true,
        }
    }
}

impl HoldViewSettings {
    pub fn and(self, other: Self) -> Self {
        Self {
            guide_hint: self.guide_hint && other.guide_hint,
            zone_layout: self.zone_layout && other.zone_layout,
            faded_guide: self.faded_guide && other.faded_guide,
            notepad: self.notepad && other.notepad,
            alarm: self.alarm && other.alarm,
            map_info: self.map_info && other.map_info,
            map_tracker: self.map_tracker && other.map_tracker,
        }
    }

    pub fn any(self) -> bool {
        let Self {
            guide_hint,
            zone_layout,
            faded_guide,
            notepad,
            alarm,
            map_info,
            map_tracker,
        } = self;
        guide_hint || zone_layout || faded_guide || notepad || alarm || map_info || map_tracker
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AnointsSettings {
    pub enabled: bool,
}

impl Default for AnointsSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// 정규식 자체는 `search_strings.toml`에 있다. 여기에는 창을 열지만 둔다.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SearchStringsSettings {
    pub enabled: bool,
}

impl Default for SearchStringsSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct RuneNinjaSettings {
    pub enabled: bool,
    pub hold_ctrl: bool,
    pub troubleshoot: bool,
    #[serde(deserialize_with = "validate::ocr_language")]
    pub ocr_language: String,
    #[serde(deserialize_with = "validate::rune_ninja_font_size")]
    pub font_size: u32,
    /// 구버전의 기본 강조색과 사용자가 직접 지정한 같은 RGB를 구분한다.
    #[serde(default)]
    pub theme_badges: bool,
    #[serde(deserialize_with = "validate::theme_color")]
    pub color_high: String,
    #[serde(deserialize_with = "validate::theme_color")]
    pub color_stack: String,
    #[serde(deserialize_with = "validate::theme_color")]
    pub color_unknown: String,
    #[serde(deserialize_with = "validate::autocorrect")]
    pub autocorrect: Vec<String>,
}
impl Default for RuneNinjaSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            hold_ctrl: false,
            troubleshoot: false,
            ocr_language: "auto".into(),
            font_size: 20,
            theme_badges: true,
            color_high: String::new(),
            color_stack: String::new(),
            color_unknown: String::new(),
            autocorrect: crate::rune_ninja::default_autocorrect_entries(),
        }
    }
}

/// 룬 닌자와 창고 시세가 함께 쓰는 값.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct PriceSettings {
    /// PoE2 리그. 비우면 poe.ninja의 첫 경제 리그를 쓴다.
    pub league: String,
    /// PoE1 리그. 설정 파일은 두 게임이 함께 쓰므로 따로 둔다.
    pub league_poe1: String,
    /// 상류 `settings.general.input_method`: 컨트롤러 화면이면 룬형성 화면과 창고 칸 좌표가 다르다.
    pub controller_mode: bool,
}

impl PriceSettings {
    pub fn league(&self, game: Game) -> &str {
        match game {
            Game::Poe1 => &self.league_poe1,
            Game::Poe2 => &self.league,
        }
    }
}

/// 상류 Exile-UI `stash-ninja.ini`의 [settings] 칸. 탭별 값은 상태 폴더에 따로 둔다.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct StashNinjaSettings {
    pub enabled: bool,
    /// 0이면 상류처럼 앱 글자 크기를 따른다.
    #[serde(deserialize_with = "validate::stash_ninja_font_size")]
    pub font_size: u32,
    pub history: bool,
    pub show_exalt: bool,
    /// 예전 템플릿과 같은 RGB를 사용자가 다시 지정한 경우를 구분한다.
    #[serde(default)]
    pub theme_badges: bool,
    /// 빈 값은 현재 테마의 색을 따른다.
    #[serde(deserialize_with = "validate::theme_color")]
    pub text_color: String,
    #[serde(deserialize_with = "validate::theme_color")]
    pub background_color: String,
    /// 상류 배지 색 5·6: 북마크한 칸의 글자, 배경.
    #[serde(deserialize_with = "validate::theme_color")]
    pub bookmark_text_color: String,
    #[serde(deserialize_with = "validate::theme_color")]
    pub bookmark_background_color: String,
    /// PoE2 조각 탭과 겹치는 아이템을 커서 없이 길게 누르면 조각 탭 대신 이 전용 탭을 연다.
    pub open_breach_tab: bool,
    pub open_delirium_tab: bool,
    pub open_ritual_tab: bool,
    pub open_abyss_tab: bool,
}

impl StashNinjaSettings {
    /// 조각 탭과 겹치는 아이템을 이 전용 탭으로 열지.
    pub fn opens_dedicated_tab(&self, tab: Tab) -> bool {
        match tab {
            Tab::Breach => self.open_breach_tab,
            Tab::Delirium => self.open_delirium_tab,
            Tab::Ritual => self.open_ritual_tab,
            Tab::Abyss => self.open_abyss_tab,
            Tab::Blight
            | Tab::Currency1
            | Tab::Currency2
            | Tab::Currency3
            | Tab::Delve
            | Tab::Essences
            | Tab::Expedition
            | Tab::Fragments
            | Tab::Idols
            | Tab::Runes1
            | Tab::Runes2
            | Tab::SoulCores
            | Tab::Threads
            | Tab::Ultimatum => false,
        }
    }
}

impl Default for StashNinjaSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            font_size: 0,
            history: true,
            show_exalt: true,
            theme_badges: true,
            text_color: String::new(),
            background_color: String::new(),
            bookmark_text_color: String::new(),
            bookmark_background_color: String::new(),
            open_breach_tab: false,
            open_delirium_tab: false,
            open_ritual_tab: false,
            open_abyss_tab: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSettings {
    pub settings: Settings,
    pub hint_warning: Option<&'static str>,
    pub group_warning: Option<&'static str>,
    /// 이 버전에 없는 키. 값은 읽지 않고 파일에는 그대로 둔다.
    pub ignored_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub prices: PriceSettings,
    pub rune_ninja: RuneNinjaSettings,
    pub stash_ninja: StashNinjaSettings,
    /// 시작 때 감지한 게임. 설정 파일에는 저장하지 않는다.
    #[serde(skip)]
    pub game: Game,
    pub paths: Paths,
    pub hotkeys: Hotkeys,
    pub guide: GuideSettings,
    pub chat_macros: ChatMacros,
    pub map_info: MapInfoSettings,
    pub map_tracker: MapTrackerSettings,
    pub map_events: MapEventsSettings,
    pub cheatsheets: CheatSheetsSettings,
    pub anoints: AnointsSettings,
    pub search_strings: SearchStringsSettings,
    pub qol: QolSettings,
    pub hold_view: HoldViewSettings,
    pub timing: Timing,
    pub progress: Progress,
    pub capture: Capture,
    pub debug: Debug,
    pub ui: DisplaySettings,
    pub app: AppSettings,
    pub vendor_alert: VendorAlert,
    #[serde(deserialize_with = "validate::vendor_alert_max_level")]
    pub vendor_alert_max_level: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game: Game::default(),
            prices: PriceSettings::default(),
            rune_ninja: RuneNinjaSettings::default(),
            stash_ninja: StashNinjaSettings::default(),
            paths: Paths::default(),
            hotkeys: Hotkeys::default(),
            guide: GuideSettings::default(),
            chat_macros: ChatMacros::default(),
            map_info: MapInfoSettings::default(),
            map_tracker: MapTrackerSettings::default(),
            map_events: MapEventsSettings::default(),
            cheatsheets: CheatSheetsSettings::default(),
            anoints: AnointsSettings::default(),
            search_strings: SearchStringsSettings::default(),
            qol: QolSettings::default(),
            hold_view: HoldViewSettings::default(),
            timing: Timing::default(),
            progress: Progress::default(),
            capture: Capture::default(),
            debug: Debug::default(),
            ui: DisplaySettings::default(),
            app: AppSettings::default(),
            vendor_alert: VendorAlert::default(),
            vendor_alert_max_level: vendor_alert_max_level(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Guide,
    MapInfo,
    MapTracker,
    MapEvents,
    CheatSheets,
    Notepad,
    Alarm,
    RuneNinja,
    StashNinja,
    Anoints,
    ChatMacros,
    SearchStrings,
}

impl Feature {
    pub fn is_on(self, settings: &Settings) -> bool {
        self.is_on_for(settings, settings.game)
    }

    /// 재시작 전에는 설정 파일의 게임과 실행 중인 게임이 다를 수 있다.
    pub fn is_on_for(self, settings: &Settings, game: Game) -> bool {
        match self {
            Self::Guide => settings.guide.enabled,
            Self::MapInfo => settings.map_info.enabled,
            Self::MapTracker => settings.map_tracker.enabled,
            Self::MapEvents => game == Game::Poe1 && settings.map_events.enabled,
            Self::CheatSheets => settings.cheatsheets.enabled,
            Self::Notepad => settings.qol.notepad_enabled,
            Self::Alarm => settings.qol.alarm_enabled,
            Self::RuneNinja => game == Game::Poe2 && settings.rune_ninja.enabled,
            Self::StashNinja => settings.stash_ninja.enabled,
            Self::Anoints => settings.anoints.enabled,
            Self::ChatMacros => settings.chat_macros.enabled,
            Self::SearchStrings => settings.search_strings.enabled,
        }
    }
}

impl Settings {
    /// `next`를 실행 중인 앱에 바로 반영할 수 없으면 `true`.
    /// 게임 종류와 데이터 팩·가이드 폴더는 시작할 때 읽은 데이터 전체를 바꾼다.
    /// 나머지는 저장한 뒤 바로 반영한다.
    pub fn needs_restart(&self, next: &Settings) -> bool {
        let Settings {
            prices: _,
            rune_ninja: _,
            stash_ninja: _,
            game,
            paths,
            hotkeys: _,
            guide: _,
            chat_macros: _,
            map_info: _,
            map_tracker: _,
            map_events: _,
            cheatsheets: _,
            anoints: _,
            search_strings: _,
            qol: _,
            hold_view: _,
            timing: _,
            progress: _,
            capture: _,
            debug: _,
            ui: _,
            app: _,
            vendor_alert: _,
            vendor_alert_max_level: _,
        } = self;
        let Paths {
            game_dir: _,
            log_file: _,
            datapack_dir,
            guide_dir,
            game_exe_names: _,
        } = paths;
        *game != next.game
            || *datapack_dir != next.paths.datapack_dir
            || *guide_dir != next.paths.guide_dir
    }

    /// 저장한 설정을 재시작 없이 반영한 값. 재시작이 필요한 값은 지금 값을 지킨다.
    pub fn applying_without_restart(&self, saved: &Settings) -> Settings {
        let mut next = self.clone();
        carry_changes(self, saved, &mut next, |key| !key.needs_restart());
        next
    }

    /// 고른 창 가운데 기능도 켜 둔 것.
    pub fn hold_views(&self) -> HoldViewSettings {
        self.hold_views_for(self.game)
    }

    pub fn hold_views_for(&self, game: Game) -> HoldViewSettings {
        let guide = Feature::Guide.is_on_for(self, game);
        self.hold_view.and(HoldViewSettings {
            guide_hint: guide,
            zone_layout: guide,
            faded_guide: guide,
            notepad: Feature::Notepad.is_on_for(self, game),
            alarm: Feature::Alarm.is_on_for(self, game),
            map_info: Feature::MapInfo.is_on_for(self, game),
            map_tracker: Feature::MapTracker.is_on_for(self, game),
        })
    }

    pub fn live_settings(&self) -> LiveSettings {
        LiveSettings {
            ui: self.ui.clone(),
            app: self.app.clone(),
            guide: self.guide.live(),
        }
    }

    /// 설정 파일이 없을 때만 지정한 기본 글자 크기로 새 파일을 만든다.
    pub fn ensure_file_with_font_size(path: &Path, font_size: u8) -> Result<(), SettingsSaveError> {
        recover_backup_if_missing(path).map_err(SettingsSaveError::Backup)?;
        if !path.try_exists().map_err(SettingsSaveError::Read)? {
            let contents = default_settings_toml(font_size);
            save_atomic_if_matches(path, None, contents.as_bytes())?;
        }
        Ok(())
    }

    pub fn parse(file: &Path, text: &str) -> Result<Settings, Diagnostic> {
        Self::parse_reporting(file, text).map(|parsed| parsed.settings)
    }

    /// 시작할 때 건너뛴 키와 기존 단축키를 보존하느라 비운 키를 알린다.
    pub fn parse_reporting(file: &Path, text: &str) -> Result<ParsedSettings, Diagnostic> {
        let diagnostic = |e: toml::de::Error| {
            let start = e.span().map_or(0, |s| s.start);
            let (line, column) = line_col(text, start);
            Diagnostic {
                file: file.to_path_buf(),
                line,
                column,
                severity: DiagnosticKind::Parse.severity(),
                kind: DiagnosticKind::Parse,
                message: e.message().to_owned(),
                suggestions: Vec::new(),
            }
        };
        let root = DeTable::parse(text).map_err(diagnostic)?;
        let explicit = |section: &str, key: &str| {
            root.get_ref().get(section).is_some_and(
                |item| matches!(item.get_ref(), DeValue::Table(table) if table.get(key).is_some()),
            )
        };
        let hint_explicit = explicit("hotkeys", "guide_hint");
        let layout_explicit = explicit("hotkeys", "zone_layout");
        let legacy = !root.get_ref().contains_key("hold_view");
        let hold_layout_explicit = explicit("hold_view", "zone_layout");
        let groups_span = root.get_ref().get("chat_macros").and_then(|item| {
            let DeValue::Table(table) = item.get_ref() else {
                return None;
            };
            Some(table.get("groups")?.span())
        });
        let map_events_explicit = explicit("map_events", "enabled");

        let mut ignored_keys = Vec::new();
        let mut settings: Settings =
            serde_ignored::deserialize(TomlDeserializer::from(root), |path| {
                ignored_keys.push(path.to_string());
            })
            .map_err(diagnostic)?;

        // 룬형성 강조색은 각각 독립적으로 설정한다. 예전 템플릿의 기본값만 옮긴다.
        let rune = &mut settings.rune_ninja;
        if !rune.theme_badges {
            for (color, legacy) in [
                (&mut rune.color_high, "00FF00"),
                (&mut rune.color_stack, "FFFF00"),
                (&mut rune.color_unknown, "FF8000"),
            ] {
                if color == legacy {
                    color.clear();
                }
            }
            rune.theme_badges = true;
        }

        // 예전 템플릿과 정확히 같은 쌍만 테마로 옮긴다. 한쪽만 바꾼 조합도 보존한다.
        let stash = &mut settings.stash_ninja;
        if !stash.theme_badges {
            if stash.text_color == "000000" && stash.background_color == "00CC00" {
                stash.text_color.clear();
                stash.background_color.clear();
            }
            if stash.bookmark_text_color == "000000" && stash.bookmark_background_color == "00CCCC"
            {
                stash.bookmark_text_color.clear();
                stash.bookmark_background_color.clear();
            }
            stash.theme_badges = true;
        }
        // 예전에는 두 키가 같을 때만 퀵뷰에 배치도를 넣었다. 아직 고르지 않은 파일은 그대로 둔다.
        if !hold_layout_explicit
            && layout_explicit
            && (settings.hotkeys.zone_layout.is_none()
                || settings.hotkeys.zone_layout != settings.hotkeys.guide_hint)
        {
            settings.hold_view.zone_layout = false;
        }
        // 전체 스위치가 없던 파일에서 켜 둔 알림은 계속 켠다.
        if !map_events_explicit {
            settings.map_events.enabled = settings.map_events.any();
        }
        // 이전 기본 템플릿은 두 키에 모두 Tab을 썼다. 같으면 별도 배치도 키를 비워 퀵뷰만 남긴다.
        if settings.hotkeys.zone_layout.is_some()
            && settings.hotkeys.zone_layout == settings.hotkeys.guide_hint
        {
            settings.hotkeys.zone_layout = None;
        }
        // 기본 채팅 그룹은 파일에 없어도 생기므로, 이미 쓰는 키는 넘겨주지 않는다.
        let mut group_warning = None;
        if let Some(span) = groups_span {
            settings.chat_macros.remember_duplicate_list(&text[span]);
        } else if let Some(key) = settings.chat_macros.groups.first().and_then(|g| g.key)
            && SettingKey::ALL
                .into_iter()
                .filter(|setting| setting.section() == "hotkeys")
                .any(|setting| setting.hotkey(&settings) == Some(key))
        {
            settings.chat_macros.groups[0].key = None;
            group_warning = settings
                .chat_macros
                .enabled
                .then_some("기존 F5 단축키를 유지하기 위해 빠른 이동에는 키를 배정하지 않았습니다");
        }
        // 퀵뷰가 없던 버전에서는 가이드를 끄면 힌트 키를 다른 기능에 쓸 수 있었다.
        let hint_warning = if (!hint_explicit || (legacy && !settings.guide.enabled))
            && crate::input::ActionKey::GuideHint.enabled(&settings)
            && let Some(hint) = settings.hotkeys.guide_hint
            && crate::input::bindings::conflicts_with_hint(&settings, hint)
        {
            settings.hotkeys.guide_hint = None;
            Some(
                if hint.key == KeyName::Tab && hint.modifiers == Modifiers(0) {
                    "기존 Tab 단축키를 유지하기 위해 퀵뷰 키를 배정하지 않았습니다"
                } else {
                    "기존 단축키와 겹쳐 퀵뷰 키를 배정하지 않았습니다"
                },
            )
        } else {
            None
        };
        Ok(ParsedSettings {
            settings,
            hint_warning,
            group_warning,
            ignored_keys,
        })
    }
}

macro_rules! setting_keys {
    (@mut ChatGroups, $field:expr) => { FieldMut::ChatGroups };
    (@mut $kind:ident, $field:expr) => { FieldMut::$kind(&mut $field) };
    (
        root { $($root_key:ident => $root_field:ident: $root_value:ident),+ $(,)? },
        $($section:ident { $($key:ident => $field:ident: $value:ident),+ $(,)? }),+ $(,)?
    ) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum SettingKey {
            $($root_key,)+
            $($( $key, )+)+
        }

        impl SettingKey {
            pub const ALL: [Self; 99] = [$(Self::$root_key,)+ $($( Self::$key, )+)+];

            pub const fn section(self) -> &'static str {
                match self {
                    $(Self::$root_key)|+ => "",
                    $($( Self::$key )|+ => stringify!($section),)+
                }
            }

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$root_key => stringify!($root_field),)+
                    $($( Self::$key => stringify!($field), )+)+
                }
            }

            pub fn copy(self, from: &Settings, to: &mut Settings) {
                match self {
                    $(Self::$root_key => to.$root_field.clone_from(&from.$root_field),)+
                    $($( Self::$key => to.$section.$field.clone_from(&from.$section.$field), )+)+
                }
            }

            fn field_mut(self, settings: &mut Settings) -> FieldMut<'_> {
                match self {
                    $(Self::$root_key => setting_keys!(@mut $root_value, settings.$root_field),)+
                    $($( Self::$key => setting_keys!(@mut $value, settings.$section.$field), )+)+
                }
            }

            fn value(self, settings: &Settings) -> SettingValue<'_> {
                match self {
                    $(Self::$root_key => SettingValue::$root_value(&settings.$root_field),)+
                    $($( Self::$key => SettingValue::$value(&settings.$section.$field), )+)+
                }
            }
        }
    };
}

setting_keys! {
    root {
        VendorAlert => vendor_alert: VendorAlert,
        VendorAlertMaxLevel => vendor_alert_max_level: Number,
    },
    prices {
        PricesLeague => league: Text,
        PricesLeaguePoe1 => league_poe1: Text,
        PricesControllerMode => controller_mode: Flag,
    },
    rune_ninja {
        RuneNinjaEnabled => enabled: Flag,
        RuneNinjaHoldCtrl => hold_ctrl: Flag,
        RuneNinjaTroubleshoot => troubleshoot: Flag,
        RuneNinjaOcrLanguage => ocr_language: Text,
        RuneNinjaFontSize => font_size: Number,
        RuneNinjaColorHigh => color_high: Text,
        RuneNinjaColorStack => color_stack: Text,
        RuneNinjaColorUnknown => color_unknown: Text,
        RuneNinjaAutocorrect => autocorrect: Strings,
    },
    stash_ninja {
        StashNinjaEnabled => enabled: Flag,
        StashNinjaFontSize => font_size: Number,
        StashNinjaHistory => history: Flag,
        StashNinjaShowExalt => show_exalt: Flag,
        StashNinjaTextColor => text_color: Text,
        StashNinjaBackgroundColor => background_color: Text,
        StashNinjaBookmarkTextColor => bookmark_text_color: Text,
        StashNinjaBookmarkBackgroundColor => bookmark_background_color: Text,
        StashNinjaOpenBreachTab => open_breach_tab: Flag,
        StashNinjaOpenDeliriumTab => open_delirium_tab: Flag,
        StashNinjaOpenRitualTab => open_ritual_tab: Flag,
        StashNinjaOpenAbyssTab => open_abyss_tab: Flag,
    },
    paths {
        GameDir => game_dir: Text,
        LogFile => log_file: Text,
        DatapackDir => datapack_dir: Text,
        GuideDir => guide_dir: Text,
        GameExeNames => game_exe_names: Strings,
    },
    hotkeys {
        GuidePrev => guide_prev: Hotkey,
        GuideNext => guide_next: Hotkey,
        GuideHint => guide_hint: OptionalHotkey,
        ZoneLayout => zone_layout: OptionalHotkey,
        Omni => omni: Hotkey,
        GamePassiveTree => game_passive_tree: Hotkey,
        Universal => universal: OptionalHotkey,
        ToggleGuide => toggle_guide: OptionalHotkey,
        ToggleGuideSelect => toggle_guide_select: OptionalHotkey,
        ToggleSettings => toggle_settings: OptionalHotkey,
        MenuWidget => menu_widget: OptionalHotkey,
        ToggleDebug => toggle_debug: OptionalHotkey,
        ToggleCheatSheet => toggle_cheatsheet: OptionalHotkey,
        ToggleAnoints => toggle_anoints: OptionalHotkey,
        ToggleNotepad => toggle_notepad: OptionalHotkey,
        QuickNote => quick_note: OptionalHotkey,
        ToggleAlarm => toggle_alarm: OptionalHotkey,
        ToggleMapTracker => toggle_map_tracker: OptionalHotkey,
        MapInfoRecall => map_info_recall: OptionalHotkey,
        PortalReminder => portal_reminder: OptionalHotkey,
    },
    guide {
        GuideEnabled => enabled: Flag,
        LayoutScale => layout_scale: Number,
        HintScale => hint_scale: Number,
    },
    chat_macros {
        ChatMacrosEnabled => enabled: Flag,
        ChatMacroGroups => groups: ChatGroups,
    },
    map_info {
        MapInfoEnabled => enabled: Flag,
        MapInfoMinQuantity => min_quantity: Number,
        MapInfoMinRarity => min_rarity: Number,
        MapInfoMinPackSize => min_pack_size: Number,
        MapInfoRecallHold => recall_hold: Flag,
    },
    map_tracker {
        MapTrackerEnabled => enabled: Flag,
        MapTrackerHideWhenPaused => hide_when_paused: Flag,
        MapTrackerTrackSideAreas => track_side_areas: Flag,
        MapTrackerUntrackedMechanics => untracked_mechanics: Strings,
    },
    map_events {
        MapEventsEnabled => enabled: Flag,
        MapEventHideout => hideout: Flag,
        MapEventHideoutT1 => hideout_t1: Flag,
        MapEventHideoutT2 => hideout_t2: Flag,
        MapEventHideoutT3 => hideout_t3: Flag,
        MapEventInfamous => infamous: Flag,
        MapEventGraftblood => graftblood: Flag,
        MapEventNoticeSecs => notice_secs: Number,
    },
    qol {
        NotepadEnabled => notepad_enabled: Flag,
        AlarmEnabled => alarm_enabled: Flag,
        StashWheel => stash_wheel: Flag,
        StashWheelReverse => stash_wheel_reverse: Flag,
    },
    hold_view {
        HoldViewGuideHint => guide_hint: Flag,
        HoldViewZoneLayout => zone_layout: Flag,
        HoldViewFadedGuide => faded_guide: Flag,
        HoldViewNotepad => notepad: Flag,
        HoldViewAlarm => alarm: Flag,
        HoldViewMapInfo => map_info: Flag,
        HoldViewMapTracker => map_tracker: Flag,
    },
    anoints {
        AnointsEnabled => enabled: Flag,
    },
    search_strings {
        SearchStringsEnabled => enabled: Flag,
    },
    cheatsheets {
        CheatSheetsEnabled => enabled: Flag,
        CheatSheetsEssenceTooltip => essence_tooltip: Flag,
    },
    timing {
        LongPressMs => long_press_ms: Number,
        OmniLongPressMs => omni_long_press_ms: Number,
        GuideHintHoldMs => guide_hint_hold_ms: Number,
        CopyWaitMs => copy_wait_ms: Number,
        PasteDelayMs => paste_delay_ms: Number,
        WheelThrottleMs => wheel_throttle_ms: Number,
    },
    progress { LookaheadSteps => lookahead_steps: Number },
    capture { Tolerance => tolerance: Number },
    debug {
        Panel => panel: Flag,
        ForceRedraw => force_redraw: Flag,
        SaveFailedCaptures => save_failed_captures: Flag,
    },
}

impl SettingKey {
    /// 단축키가 아닌 설정의 이름. 단축키는 `binding_label`이 이름을 준다.
    pub fn label(self, game: Game) -> &'static str {
        match self {
            Self::PricesLeague | Self::PricesLeaguePoe1 => "리그",
            Self::VendorAlert => "상인 알림 시점",
            Self::VendorAlertMaxLevel => "상인 알림 레벨 상한",
            Self::PricesControllerMode => "컨트롤러 화면",
            Self::RuneNinjaEnabled => names::RUNE_PRICES,
            Self::RuneNinjaHoldCtrl => concat!(names::omni_key!(), " 누르는 동안 Ctrl 유지"),
            Self::RuneNinjaTroubleshoot => {
                concat!("문제 해결 모드 (Alt + ", names::omni_key!(), ")")
            }
            Self::RuneNinjaOcrLanguage => "OCR 언어",
            Self::RuneNinjaFontSize => "가격 글자 크기 (px)",
            Self::RuneNinjaColorHigh => "최고가 색",
            Self::RuneNinjaColorStack => "수량 미확인 색",
            Self::RuneNinjaColorUnknown => "시세 미확인 색",
            Self::RuneNinjaAutocorrect => "자동 교정 사전",
            Self::StashNinjaEnabled => names::STASH_PRICES,
            Self::StashNinjaFontSize => "글자 크기 (px, 0이면 앱 글자 크기)",
            Self::StashNinjaHistory => "7일 시세 흐름 표시",
            Self::StashNinjaShowExalt => "엑잘티드 오브 환산 표시",
            Self::StashNinjaTextColor => "배지 글자 색",
            Self::StashNinjaBackgroundColor => "배지 배경 색",
            Self::StashNinjaBookmarkTextColor => "북마크 글자 색",
            Self::StashNinjaBookmarkBackgroundColor => "북마크 배경 색",
            Self::StashNinjaOpenBreachTab => "균열 탭",
            Self::StashNinjaOpenDeliriumTab => "환영 탭",
            Self::StashNinjaOpenRitualTab => "의식 탭",
            Self::StashNinjaOpenAbyssTab => "심연 탭",
            Self::GameDir => "게임 폴더",
            Self::LogFile => "로그 파일",
            Self::DatapackDir => "데이터 팩",
            Self::GuideDir => "사용자 가이드 폴더",
            Self::GameExeNames => "실행 파일",
            Self::GuideEnabled => names::ACT_GUIDE,
            Self::LayoutScale => concat!(names::zone_layout!(), " 크기"),
            Self::HintScale => concat!(names::guide_hint!(), " 크기"),
            Self::ChatMacrosEnabled => names::CHAT_COMMANDS,
            Self::ChatMacroGroups => concat!(names::chat_commands!(), " 묶음"),
            Self::MapInfoEnabled => names::MOD_RISK,
            Self::MapInfoMinQuantity => "수량",
            Self::MapInfoMinRarity => "희귀도",
            Self::MapInfoMinPackSize => "무리 규모",
            Self::MapInfoRecallHold => "누르는 동안만 표시",
            Self::MapTrackerEnabled => names::MAP_TRACKER,
            Self::MapTrackerHideWhenPaused => "게임 로그 읽기 일시정지 시 숨김",
            Self::MapTrackerTrackSideAreas => "사이드 구역 시간 포함",
            Self::MapTrackerUntrackedMechanics => "감지할 콘텐츠",
            Self::MapEventsEnabled => names::MAP_EVENTS,
            Self::MapEventHideout => concat!(names::map_events!(), ": 은신처"),
            Self::MapEventHideoutT1 => "은신처 1등급",
            Self::MapEventHideoutT2 => "은신처 2등급",
            Self::MapEventHideoutT3 => "은신처 3등급",
            Self::MapEventInfamous => "악명 높은 용병",
            Self::MapEventGraftblood => "벌레집 피 거의 참",
            Self::MapEventNoticeSecs => "알림 표시 시간 (초)",
            Self::NotepadEnabled => names::MEMO,
            Self::AlarmEnabled => names::ALARM,
            Self::StashWheel => "Ctrl + 휠로 보관함 탭 전환",
            Self::StashWheelReverse => "보관함 탭 전환 방향 반전",
            Self::HoldViewGuideHint => concat!(names::hold_view!(), ": ", names::guide_hint!()),
            Self::HoldViewZoneLayout => concat!(names::hold_view!(), ": ", names::zone_layout!()),
            Self::HoldViewFadedGuide => concat!(names::hold_view!(), ": 숨은 가이드"),
            Self::HoldViewNotepad => concat!(names::hold_view!(), ": ", names::sticky_note!()),
            Self::HoldViewAlarm => concat!(names::hold_view!(), ": ", names::alarm!()),
            Self::HoldViewMapInfo => concat!(names::hold_view!(), ": 마지막 ", names::map_info!()),
            Self::HoldViewMapTracker => concat!(names::hold_view!(), ": ", names::map_tracker!()),
            Self::CheatSheetsEnabled => names::CHEAT_SHEETS,
            Self::CheatSheetsEssenceTooltip => "에센스 안내",
            Self::LongPressMs => "단계 키 길게 누르기 (ms)",
            Self::OmniLongPressMs => concat!(names::omni_key!(), " 길게 누르기 (ms)"),
            Self::GuideHintHoldMs => concat!(names::hold_view!(), " (ms)"),
            Self::CopyWaitMs => "복사 대기 (ms)",
            Self::PasteDelayMs => "붙여넣기 간격 (ms)",
            Self::WheelThrottleMs => "휠 간격 (ms)",
            Self::LookaheadSteps => "자동 진행 확인 범위",
            Self::Tolerance => "감지 오차 (0~255)",
            Self::Panel => names::DEBUG_PANEL,
            Self::ForceRedraw => "이벤트별 화면 갱신",
            Self::SaveFailedCaptures => "실패 캡처 저장",
            Self::AnointsEnabled => names::anoints(game),
            Self::SearchStringsEnabled => names::REGEX,
            Self::GuidePrev
            | Self::GuideNext
            | Self::GuideHint
            | Self::ZoneLayout
            | Self::Omni
            | Self::GamePassiveTree
            | Self::Universal
            | Self::ToggleGuide
            | Self::ToggleGuideSelect
            | Self::ToggleSettings
            | Self::MenuWidget
            | Self::ToggleDebug
            | Self::ToggleCheatSheet
            | Self::ToggleAnoints
            | Self::ToggleNotepad
            | Self::QuickNote
            | Self::ToggleAlarm
            | Self::ToggleMapTracker
            | Self::MapInfoRecall
            | Self::PortalReminder => binding_label(self.name(), game),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SettingEdit {
    pub section: &'static str,
    pub key: &'static str,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    /// 편집할 칸이 없는 오류는 `None`이다.
    pub key: Option<SettingKey>,
    pub message: String,
    pub warning: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsSaveError {
    #[error("설정 백업을 복원하지 못했습니다: {0}")]
    Backup(#[source] io::Error),
    #[error("설정 파일을 읽지 못했습니다: {0}")]
    Read(#[source] io::Error),
    #[error("설정 파일을 해석하지 못했습니다 ({}행 {}열): {}", .0.line, .0.column, .0.message)]
    InvalidSettings(Diagnostic),
    #[error("설정 파일을 해석하지 못했습니다: {0}")]
    Parse(#[from] toml_edit::TomlError),
    #[error("설정 파일의 편집할 절이 표가 아닙니다")]
    NotATable,
    #[error(
        "settings.toml의 [[chat_macros.groups]] 형식은 앱에서 고치지 못합니다. [chat_macros]의 groups = [ ... ] 형식으로 바꾸세요"
    )]
    ChatGroupTables,
    #[error("settings.toml: {}.{}", .0.key.section(), .0.key.name())]
    ListChanged(ListConflict),
    #[error("설정 파일의 편집 위치를 찾을 수 없습니다")]
    MissingSpan,
    #[error("{}", validate::font_size_message(.0))]
    InvalidFontSize(u8),
    #[error("오버레이 불투명도 {0}%는 20~100% 사이여야 합니다")]
    InvalidOverlayOpacity(u8),
    #[error("자동 종료 시간 {0}분은 0~120분 사이여야 합니다")]
    InvalidAutoCloseMinutes(u16),
    #[error(
        "{0}초는 허용 범위 {min}~{max}초 밖입니다",
        min = GUIDE_FADE_SECONDS_RANGE.start(),
        max = GUIDE_FADE_SECONDS_RANGE.end()
    )]
    InvalidGuideFadeSeconds(u8),
    #[error("편집한 설정이 입력한 값과 일치하지 않습니다")]
    Mismatch,
    #[error("저장하는 동안 설정 파일이 계속 변경되었습니다. 파일을 확인한 뒤 다시 저장하세요.")]
    ConcurrentEdit,
    #[error("실행 파일 이름이 하나 이상 있어야 합니다")]
    NoGameExecutable,
    #[error("{}", BindingSaveMessage(.0, *.1))]
    Binding(BindingError, Game),
    #[error("설정을 저장하지 못했습니다: {0}")]
    Save(#[from] StoreError),
}

struct BindingSaveMessage<'a>(&'a BindingError, Game);
