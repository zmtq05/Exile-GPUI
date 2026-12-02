use std::{
    cmp::Reverse,
    fmt::{self, Write as _},
    fs, io,
    ops::{Range, RangeInclusive},
    path::Path,
};

use serde::Deserialize;
use serde::de::{self, Deserializer};
use toml::de::{DeTable, DeValue, Deserializer as TomlDeserializer};
use toml_edit::{Array, Document, Item, RawString, Table, Value};

use crate::chat_macros::{ChatMacros, check_destinations, normalize_commands};
use crate::game::Game;
use crate::input::bindings::{BindingError, ResolvedKey, build_tables};
use crate::map_info::MapInfoSettings;
use crate::state::store::{StoreError, save_atomic_bytes};
use crate::{Diagnostic, DiagnosticKind, line_col};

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
    CapsLock,
    Tab,
    Space,
    Esc,
    Enter,
    Backtick,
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

fn modifier_bit(piece: &str) -> Option<u8> {
    if piece.eq_ignore_ascii_case("ctrl") {
        Some(Modifiers::CTRL)
    } else if piece.eq_ignore_ascii_case("shift") {
        Some(Modifiers::SHIFT)
    } else if piece.eq_ignore_ascii_case("alt") {
        Some(Modifiers::ALT)
    } else if piece.eq_ignore_ascii_case("win") {
        Some(Modifiers::WIN)
    } else {
        None
    }
}

fn key_name(piece: &str) -> Option<KeyName> {
    const NAMED: [(&str, KeyName); 6] = [
        ("capslock", KeyName::CapsLock),
        ("tab", KeyName::Tab),
        ("space", KeyName::Space),
        ("esc", KeyName::Esc),
        ("enter", KeyName::Enter),
        ("`", KeyName::Backtick),
    ];
    if let Some(&(_, k)) = NAMED.iter().find(|(n, _)| piece.eq_ignore_ascii_case(n)) {
        return Some(k);
    }
    match piece.as_bytes() {
        [c] if c.is_ascii_alphabetic() => Some(KeyName::Letter(c.to_ascii_uppercase())),
        [c] if c.is_ascii_digit() => Some(KeyName::Digit(c - b'0')),
        [f, digits @ ..]
            if f.eq_ignore_ascii_case(&b'f')
                && !digits.is_empty()
                && digits.len() <= 2
                && digits[0] != b'0'
                && digits.iter().all(u8::is_ascii_digit) =>
        {
            let n: u8 = piece[1..].parse().ok()?;
            (1..=24).contains(&n).then_some(KeyName::F(n))
        }
        _ => None,
    }
}

impl Hotkey {
    pub fn parse(s: &str) -> Result<Hotkey, HotkeyError> {
        if s.is_empty() {
            return Err(HotkeyError::Empty);
        }
        let mut modifiers = 0u8;
        let mut key = None;
        for piece in s.split('+') {
            if piece.is_empty() {
                return Err(HotkeyError::Empty);
            }
            if let Some(bit) = modifier_bit(piece) {
                if modifiers & bit != 0 {
                    return Err(HotkeyError::DuplicateModifier(piece.to_owned()));
                }
                modifiers |= bit;
            } else {
                let k =
                    key_name(piece).ok_or_else(|| HotkeyError::UnknownName(piece.to_owned()))?;
                if key.replace(k).is_some() {
                    return Err(HotkeyError::MultipleKeys);
                }
            }
        }
        let key = key.ok_or(HotkeyError::ModifierOnly)?;
        Ok(Hotkey {
            modifiers: Modifiers(modifiers),
            key,
        })
    }

    pub fn label(&self) -> String {
        let mut label = String::with_capacity("Ctrl+Shift+Alt+Win+CapsLock".len());
        for (modifier, prefix) in [
            (Modifiers::CTRL, "Ctrl+"),
            (Modifiers::SHIFT, "Shift+"),
            (Modifiers::ALT, "Alt+"),
            (Modifiers::WIN, "Win+"),
        ] {
            if self.modifiers.0 & modifier != 0 {
                label.push_str(prefix);
            }
        }
        match self.key {
            KeyName::F(n) => write!(label, "F{n}").unwrap(),
            KeyName::Letter(c) => label.push(char::from(c)),
            KeyName::Digit(n) => write!(label, "{n}").unwrap(),
            KeyName::CapsLock => label.push_str("CapsLock"),
            KeyName::Tab => label.push_str("Tab"),
            KeyName::Space => label.push_str("Space"),
            KeyName::Esc => label.push_str("Esc"),
            KeyName::Enter => label.push_str("Enter"),
            KeyName::Backtick => label.push('`'),
        }
        label
    }
}

impl<'de> Deserialize<'de> for Hotkey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Hotkey::parse(&s).map_err(de::Error::custom)
    }
}

fn optional_hotkey<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Hotkey>, D::Error> {
    let s = String::deserialize(d)?;
    if s.is_empty() {
        Ok(None)
    } else {
        Hotkey::parse(&s).map(Some).map_err(de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
#[serde(default, deny_unknown_fields)]
pub struct Hotkeys {
    pub guide_prev: Hotkey,
    pub guide_next: Hotkey,
    #[serde(deserialize_with = "optional_hotkey")]
    pub guide_hint: Option<Hotkey>,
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
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_debug: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub toggle_cheatsheet: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub fast_travel: Option<Hotkey>,
    #[serde(deserialize_with = "optional_hotkey")]
    pub custom_macros: Option<Hotkey>,
}

impl Default for Hotkeys {
    fn default() -> Self {
        let plain = |key| Hotkey {
            modifiers: Modifiers(0),
            key,
        };
        Hotkeys {
            guide_prev: plain(KeyName::F(3)),
            guide_next: plain(KeyName::F(4)),
            guide_hint: Some(plain(KeyName::Tab)),
            omni: plain(KeyName::CapsLock),
            game_passive_tree: plain(KeyName::Letter(b'P')),
            universal: None,
            toggle_guide: None,
            toggle_guide_select: None,
            toggle_settings: None,
            toggle_debug: None,
            toggle_cheatsheet: None,
            fast_travel: None,
            custom_macros: None,
        }
    }
}

/// 길게 누르기 시간(ms)의 허용 범위. 판정이 부호 있는 32비트 거리로 시각을 비교하므로 2^31 미만이어야 한다.
pub const LONG_PRESS_MS_RANGE: RangeInclusive<u32> = 1..=60_000;
pub const COPY_WAIT_MS_RANGE: RangeInclusive<u32> = 0..=2000;
pub const PASTE_DELAY_MS_RANGE: RangeInclusive<u32> = 0..=2000;
pub const WHEEL_THROTTLE_MS_RANGE: RangeInclusive<u32> = 0..=5000;
pub const LOOKAHEAD_STEPS_RANGE: RangeInclusive<u32> = 0..=20;
pub const TOLERANCE_RANGE: RangeInclusive<u32> = 0..=255;

fn long_press_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let ms = u32::deserialize(d)?;
    if LONG_PRESS_MS_RANGE.contains(&ms) {
        Ok(ms)
    } else {
        Err(de::Error::custom(format!(
            "{ms}은(는) 허용 범위 {}..={}(ms) 밖입니다",
            LONG_PRESS_MS_RANGE.start(),
            LONG_PRESS_MS_RANGE.end()
        )))
    }
}

fn range_message(range: &RangeInclusive<u32>) -> String {
    format!("{}~{} 사이여야 합니다", range.start(), range.end())
}

fn in_range<'de, D: Deserializer<'de>>(d: D, range: RangeInclusive<u32>) -> Result<u32, D::Error> {
    let value = u32::deserialize(d)?;
    if range.contains(&value) {
        Ok(value)
    } else {
        Err(de::Error::custom(range_message(&range)))
    }
}

fn copy_wait_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, COPY_WAIT_MS_RANGE)
}

fn paste_delay_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, PASTE_DELAY_MS_RANGE)
}

fn wheel_throttle_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, WHEEL_THROTTLE_MS_RANGE)
}

fn lookahead_steps<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, LOOKAHEAD_STEPS_RANGE)
}

fn tolerance<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, TOLERANCE_RANGE)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Timing {
    #[serde(deserialize_with = "long_press_ms")]
    pub long_press_ms: u32,
    #[serde(deserialize_with = "long_press_ms")]
    pub omni_long_press_ms: u32,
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
            copy_wait_ms: 100,
            paste_delay_ms: 100,
            wheel_throttle_ms: 300,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
#[serde(default, deny_unknown_fields)]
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
#[serde(default, deny_unknown_fields)]
pub struct Debug {
    pub panel: bool,
    pub force_redraw: bool,
    pub save_failed_captures: bool,
}

const FONT_SIZE_RANGE: std::ops::RangeInclusive<u8> = 8..=48;

fn font_size<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let size = u8::deserialize(d)?;
    if FONT_SIZE_RANGE.contains(&size) {
        Ok(size)
    } else {
        Err(de::Error::custom(format!(
            "{size}은(는) 허용 범위 {}..={}px 밖입니다",
            FONT_SIZE_RANGE.start(),
            FONT_SIZE_RANGE.end()
        )))
    }
}

pub const GUIDE_FADE_SECONDS_RANGE: RangeInclusive<u8> = 1..=60;

fn guide_fade_seconds<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let seconds = u8::deserialize(d)?;
    if GUIDE_FADE_SECONDS_RANGE.contains(&seconds) {
        Ok(seconds)
    } else {
        Err(de::Error::custom(
            SettingsSaveError::InvalidGuideFadeSeconds(seconds),
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ui {
    pub font_family: String,
    #[serde(deserialize_with = "font_size")]
    pub font_size: u8,
    pub guide_fade: bool,
    #[serde(deserialize_with = "guide_fade_seconds")]
    pub guide_fade_seconds: u8,
    pub campaign_timer: bool,
    pub zone_layouts: bool,
    pub lab_layout: bool,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            font_family: "Spoqa Han Sans Neo".into(),
            font_size: 14,
            guide_fade: false,
            guide_fade_seconds: 5,
            campaign_timer: false,
            zone_layouts: true,
            lab_layout: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// 시작 때 감지한 게임. 설정 파일에는 저장하지 않는다.
    #[serde(skip)]
    pub game: Game,
    pub paths: Paths,
    pub hotkeys: Hotkeys,
    pub chat_macros: ChatMacros,
    pub map_info: MapInfoSettings,
    pub timing: Timing,
    pub progress: Progress,
    pub capture: Capture,
    pub debug: Debug,
    pub ui: Ui,
}

pub const DEFAULT_SETTINGS_TOML: &str = r#"[paths]
game_dir = ""        # 비우면 실행 중인 게임 프로세스 경로
log_file = ""        # 비우면 <game_dir>\logs\KakaoClient.txt
datapack_dir = ""    # 비우면 실행 파일 옆, 그다음 사용자 폴더의 datapack(PoE1) 또는 datapack-poe2(PoE2)
guide_dir = ""       # 유지관리자용
game_exe_names = ["PathOfExile_KG.exe", "PathOfExile_x64_KG.exe"]

[hotkeys]
guide_prev = "F3"
guide_next = "F4"
guide_hint = "Tab"
omni = "CapsLock"
game_passive_tree = "P"   # 게임 설정과 같게 맞춘다
universal = ""           # 범용 목록 키. 비우면 끈다
toggle_guide = ""
toggle_guide_select = ""
toggle_settings = ""
toggle_debug = ""
toggle_cheatsheet = ""
fast_travel = ""
custom_macros = ""

[chat_macros]
fast_travel = ["kingsmarch", "monastery", "menagerie", "heist", "sanctum", "delve", "guild"]
custom = ["/exit", "/dnd"]

[map_info]
enabled = true
critical = []
warn = []
ignored = []

[timing]
long_press_ms = 1000
omni_long_press_ms = 200
copy_wait_ms = 100
paste_delay_ms = 100
wheel_throttle_ms = 300

[progress]
lookahead_steps = 3

[capture]
tolerance = 15

[debug]
panel = false
force_redraw = false
save_failed_captures = false

[ui]
font_family = "Spoqa Han Sans Neo"
font_size = 14        # 물리 픽셀, 8~48
guide_fade = false       # 가이드 자동 숨김
guide_fade_seconds = 5   # 자동 숨김까지의 시간(초), 1~60
campaign_timer = false  # 캠페인 타이머
zone_layouts = true     # 지역 배치 그림
lab_layout = false      # 미궁 배치 오버레이(PoE1)
"#;

impl Settings {
    pub fn parse(file: &Path, text: &str) -> Result<Settings, Diagnostic> {
        Self::parse_with_warning(file, text).map(|(settings, _)| settings)
    }

    /// 시작할 때만 기존 단축키를 보존하며 생략된 그림 힌트의 배정 여부를 알린다.
    pub fn parse_with_warning(
        file: &Path,
        text: &str,
    ) -> Result<(Settings, Option<&'static str>), Diagnostic> {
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
        let hint_explicit = root.get_ref().get("hotkeys").is_some_and(|item| {
            matches!(item.get_ref(), DeValue::Table(table) if table.get("guide_hint").is_some())
        });
        let mut settings =
            Settings::deserialize(TomlDeserializer::from(root)).map_err(diagnostic)?;
        let default_hint = settings.hotkeys.guide_hint;
        if !hint_explicit
            && SettingKey::ALL.into_iter().any(|key| {
                key != SettingKey::GuideHint
                    && match key.value(&settings) {
                        SettingValue::Hotkey(other) => Some(*other) == default_hint,
                        SettingValue::OptionalHotkey(other) => *other == default_hint,
                        _ => false,
                    }
            })
        {
            settings.hotkeys.guide_hint = None;
            return Ok((
                settings,
                Some("기존 Tab 단축키를 유지하기 위해 그림 힌트 키를 배정하지 않았습니다"),
            ));
        }
        Ok((settings, None))
    }
}

#[derive(PartialEq, Eq)]
enum SettingValue<'a> {
    Text(&'a str),
    Names(&'a [String]),
    Hotkey(&'a Hotkey),
    OptionalHotkey(&'a Option<Hotkey>),
    Number(&'a u32),
    Flag(&'a bool),
}

impl SettingValue<'_> {
    fn into_toml(self) -> Value {
        match self {
            Self::Text(text) => Value::from(text),
            Self::Names(names) => Value::Array(names.iter().map(String::as_str).collect()),
            Self::Hotkey(hotkey) | Self::OptionalHotkey(Some(hotkey)) => {
                Value::from(hotkey.label())
            }
            Self::OptionalHotkey(None) => Value::from(""),
            Self::Number(number) => Value::from(i64::from(*number)),
            Self::Flag(flag) => Value::from(*flag),
        }
    }
}

macro_rules! setting_keys {
    ($($section:ident { $($key:ident => $field:ident: $value:ident),+ $(,)? }),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum SettingKey {
            $($( $key, )+)+
        }

        impl SettingKey {
            pub const ALL: [Self; 31] = [$($( Self::$key, )+)+];

            pub const fn section(self) -> &'static str {
                match self {
                    $($( Self::$key )|+ => stringify!($section),)+
                }
            }

            pub const fn name(self) -> &'static str {
                match self {
                    $($( Self::$key => stringify!($field), )+)+
                }
            }

            fn value(self, settings: &Settings) -> SettingValue<'_> {
                match self {
                    $($( Self::$key => SettingValue::$value(&settings.$section.$field), )+)+
                }
            }
        }
    };
}

setting_keys! {
    paths {
        GameDir => game_dir: Text,
        LogFile => log_file: Text,
        DatapackDir => datapack_dir: Text,
        GuideDir => guide_dir: Text,
        GameExeNames => game_exe_names: Names,
    },
    hotkeys {
        GuidePrev => guide_prev: Hotkey,
        GuideNext => guide_next: Hotkey,
        GuideHint => guide_hint: OptionalHotkey,
        Omni => omni: Hotkey,
        GamePassiveTree => game_passive_tree: Hotkey,
        Universal => universal: OptionalHotkey,
        ToggleGuide => toggle_guide: OptionalHotkey,
        ToggleGuideSelect => toggle_guide_select: OptionalHotkey,
        ToggleSettings => toggle_settings: OptionalHotkey,
        ToggleDebug => toggle_debug: OptionalHotkey,
        ToggleCheatSheet => toggle_cheatsheet: OptionalHotkey,
        FastTravel => fast_travel: OptionalHotkey,
        CustomMacros => custom_macros: OptionalHotkey,
    },
    chat_macros {
        FastTravelDestinations => fast_travel: Names,
        CustomMacroCommands => custom: Names,
    },
    map_info { MapInfoEnabled => enabled: Flag },
    timing {
        LongPressMs => long_press_ms: Number,
        OmniLongPressMs => omni_long_press_ms: Number,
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

/// 한 줄 설정 칸에서도 설정 파일과 같은 배열 표기를 쓴다.
pub fn chat_macro_list_text(settings: &Settings, key: SettingKey) -> String {
    key.value(settings).into_toml().to_string()
}

pub fn parse_chat_macro_list(key: SettingKey, text: &str) -> Result<Vec<String>, String> {
    let value = text
        .parse::<Value>()
        .map_err(|error| error.message().to_owned())?;
    let array = value.as_array().ok_or("문자열 배열을 입력해 주세요")?;
    let mut list = array
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or("문자열만 입력해 주세요")
        })
        .collect::<Result<Vec<_>, _>>()?;
    match key {
        SettingKey::FastTravelDestinations => check_destinations(&list),
        SettingKey::CustomMacroCommands => normalize_commands(&mut list),
        _ => unreachable!("채팅 매크로 목록이 아닙니다"),
    }?;
    Ok(list)
}

#[derive(Debug, Clone)]
pub struct SettingEdit {
    pub section: &'static str,
    pub key: &'static str,
    pub value: Value,
}

fn changed_values<'a>(
    base: &'a Settings,
    pending: &'a Settings,
) -> impl Iterator<Item = (SettingKey, SettingValue<'a>)> {
    SettingKey::ALL.into_iter().filter_map(move |key| {
        let value = key.value(pending);
        (key.value(base) != value).then_some((key, value))
    })
}

pub fn changed_count(base: &Settings, pending: &Settings) -> usize {
    changed_values(base, pending).count()
}

pub fn changed_edits(base: &Settings, pending: &Settings) -> Vec<SettingEdit> {
    changed_values(base, pending)
        .map(|(key, value)| SettingEdit {
            section: key.section(),
            key: key.name(),
            value: value.into_toml(),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    /// 편집할 칸이 없는 오류는 `None`이다.
    pub key: Option<SettingKey>,
    pub message: String,
    pub warning: bool,
}

pub fn binding_label(name: &'static str) -> &'static str {
    match name {
        "guide_prev" => "이전 단계",
        "guide_next" => "다음 단계",
        "guide_hint" => "그림 힌트",
        "omni" => "omni 키",
        "game_passive_tree" => "패시브 트리",
        "universal" => "범용 목록",
        "toggle_guide" => "가이드 표시",
        "toggle_guide_select" => "가이드 선택",
        "toggle_settings" => "설정 창",
        "toggle_debug" => "디버그 패널",
        "toggle_cheatsheet" => "치트시트",
        "enabled" => "맵 모드 위험도",
        "fast_travel" => "빠른 이동 매크로",
        "custom_macros" => "사용자 매크로",
        "tree_q" => "트리 도식의 Q",
        "tree_e" => "트리 도식의 E",
        "tree_1" => "트리 도식의 1",
        "tree_2" => "트리 도식의 2",
        "tree_3" => "트리 도식의 3",
        "tree_4" => "트리 도식의 4",
        "tree_esc" => "트리 도식의 Esc",
        "tree_lalt" => "트리 도식의 왼쪽 Alt",
        "tree_ralt" => "트리 도식의 오른쪽 Alt",
        "wheel_exit" => "휠 넘기기의 Esc",
        _ => name,
    }
}

fn binding_key(name: &str) -> Option<SettingKey> {
    SettingKey::ALL
        .into_iter()
        .find(|key| key.section() == "hotkeys" && key.name() == name)
}

const UNRESOLVED_KEY_MESSAGE: &str = "이 키를 이 키보드에서 찾을 수 없습니다";

fn check_game_executables(settings: &Settings) -> Result<(), SettingsSaveError> {
    if settings
        .paths
        .game_exe_names
        .iter()
        .any(|name| !name.trim().is_empty())
    {
        Ok(())
    } else {
        Err(SettingsSaveError::NoGameExecutable)
    }
}

pub fn validate(
    pending: &Settings,
    last_edited: Option<SettingKey>,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Vec<FieldError> {
    use SettingKey::*;

    let mut errors = Vec::new();
    for (key, value, range) in [
        (
            LongPressMs,
            pending.timing.long_press_ms,
            LONG_PRESS_MS_RANGE,
        ),
        (
            OmniLongPressMs,
            pending.timing.omni_long_press_ms,
            LONG_PRESS_MS_RANGE,
        ),
        (CopyWaitMs, pending.timing.copy_wait_ms, COPY_WAIT_MS_RANGE),
        (
            PasteDelayMs,
            pending.timing.paste_delay_ms,
            PASTE_DELAY_MS_RANGE,
        ),
        (
            WheelThrottleMs,
            pending.timing.wheel_throttle_ms,
            WHEEL_THROTTLE_MS_RANGE,
        ),
        (
            LookaheadSteps,
            pending.progress.lookahead_steps,
            LOOKAHEAD_STEPS_RANGE,
        ),
        (Tolerance, pending.capture.tolerance, TOLERANCE_RANGE),
    ] {
        if !range.contains(&value) {
            errors.push(FieldError {
                key: Some(key),
                message: range_message(&range),
                warning: false,
            });
        }
    }
    if let Err(error) = check_game_executables(pending) {
        errors.push(FieldError {
            key: Some(GameExeNames),
            message: error.to_string(),
            warning: false,
        });
    }
    match build_tables(pending, resolve) {
        Err(error @ BindingError::Resolve { setting, .. }) => {
            let key = binding_key(setting);
            errors.push(FieldError {
                key,
                message: if key.is_some() {
                    UNRESOLVED_KEY_MESSAGE.into()
                } else {
                    BindingSaveMessage(&error).to_string()
                },
                warning: false,
            });
        }
        Err(error @ BindingError::Conflict { first, second }) => {
            let first_key = binding_key(first);
            let second_key = binding_key(second);
            if first_key.is_none() && second_key.is_none() {
                errors.push(FieldError {
                    key: None,
                    message: BindingSaveMessage(&error).to_string(),
                    warning: false,
                });
            } else {
                let edited_key = last_edited
                    .filter(|edited| first_key == Some(*edited) || second_key == Some(*edited));
                for (key, other) in [(first_key, second), (second_key, first)] {
                    if let Some(key) =
                        key.filter(|key| edited_key.is_none_or(|edited| edited == *key))
                    {
                        errors.push(FieldError {
                            key: Some(key),
                            message: format!("{}과(와) 같은 키입니다", binding_label(other)),
                            warning: false,
                        });
                    }
                }
            }
        }
        Ok(_) => {}
    }
    errors
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsSaveError {
    #[error("설정 파일을 읽지 못했습니다: {0}")]
    Read(#[source] io::Error),
    #[error("설정 파일을 해석하지 못했습니다 ({}행 {}열): {}", .0.line, .0.column, .0.message)]
    InvalidSettings(Diagnostic),
    #[error("설정 파일을 해석하지 못했습니다: {0}")]
    Parse(#[from] toml_edit::TomlError),
    #[error("설정 파일의 편집할 절이 표가 아닙니다")]
    NotATable,
    #[error("설정 파일의 편집 위치를 찾을 수 없습니다")]
    MissingSpan,
    #[error(
        "{0}은(는) 허용 범위 {min}..={max}px 밖입니다",
        min = FONT_SIZE_RANGE.start(),
        max = FONT_SIZE_RANGE.end()
    )]
    InvalidFontSize(u8),
    #[error(
        "{0}초는 허용 범위 {min}..={max}초 밖입니다",
        min = GUIDE_FADE_SECONDS_RANGE.start(),
        max = GUIDE_FADE_SECONDS_RANGE.end()
    )]
    InvalidGuideFadeSeconds(u8),
    #[error("편집한 설정이 입력한 값과 일치하지 않습니다")]
    Mismatch,
    #[error("실행 파일 이름이 하나 이상 있어야 합니다")]
    NoGameExecutable,
    #[error("{}", BindingSaveMessage(.0))]
    Binding(BindingError),
    #[error("설정을 저장하지 못했습니다: {0}")]
    Save(#[from] StoreError),
}

struct BindingSaveMessage<'a>(&'a BindingError);

impl fmt::Display for BindingSaveMessage<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            BindingError::Resolve { setting, .. } => {
                write!(f, "{}: {UNRESOLVED_KEY_MESSAGE}", binding_label(setting))
            }
            BindingError::Conflict { first, second } => {
                write!(
                    f,
                    "{}과(와) {}에 같은 키가 지정되어 있습니다",
                    binding_label(first),
                    binding_label(second)
                )
            }
        }
    }
}

struct TextEdit {
    span: Range<usize>,
    replacement: Range<usize>,
}

fn adjacent_line_end(text: &str, after: usize) -> (usize, &'static str) {
    let newline_at = |lf: usize| {
        if text[..lf].ends_with('\r') {
            "\r\n"
        } else {
            "\n"
        }
    };
    if let Some(relative) = text[after..].find('\n') {
        let lf = after + relative;
        let newline = newline_at(lf);
        (lf + 1 - newline.len(), newline)
    } else {
        (text.len(), text.rfind('\n').map_or("\n", newline_at))
    }
}

fn insert_into_section(
    text: &str,
    section: &str,
    item: &Item,
    edits: &[&SettingEdit],
    patch: &mut String,
) -> Result<usize, SettingsSaveError> {
    let last_value_end = item
        .as_table_like()
        .ok_or(SettingsSaveError::NotATable)?
        .iter()
        .filter_map(|(_, value)| value.span().map(|span| span.end))
        .max();
    let (at, mut separator, next_separator) = if item.is_inline_table() {
        match last_value_end {
            Some(end) => (end, ", ", ", "),
            None => {
                let start = item.span().ok_or(SettingsSaveError::MissingSpan)?.start;
                (start + 1, "", ", ")
            }
        }
    } else {
        let after = last_value_end
            .or_else(|| item.span().map(|span| span.end))
            .ok_or(SettingsSaveError::MissingSpan)?;
        let (at, newline) = adjacent_line_end(text, after);
        (at, newline, newline)
    };
    let dotted = item.as_table().is_some_and(Table::is_dotted);
    for edit in edits {
        patch.push_str(separator);
        if dotted {
            write!(patch, "{section}.").unwrap();
        }
        write!(patch, "{} = {}", edit.key, edit.value).unwrap();
        separator = next_separator;
    }
    Ok(at)
}

fn raw<'a>(raw: &'a RawString, text: &'a str) -> &'a str {
    raw.as_str()
        .unwrap_or_else(|| &text[raw.span().expect("원문 장식 범위")])
}

// Array의 Display는 장식에서 CR을 제거한다. 기존 슬롯은 원문 범위로 써서
// 줄 끝과 리터럴 표기까지 보존하고, 새 값만 TOML 문자열로 인코딩한다.
fn edit_names_array(text: &str, old: &Array, new: &Array, out: &mut String) {
    let mut slots = old.clone();
    while slots.len() > new.len() {
        slots.remove(slots.len() - 1);
    }
    let mut trailing = raw(old.trailing(), text);
    let last = old.len().checked_sub(1).and_then(|i| old.get(i));
    let last_suffix = last
        .and_then(|v| v.decor().suffix())
        .map_or("", |s| raw(s, text));
    let mut retained_comment = "";
    let mut comment_newline = "";
    if let Some(removed) = old.get(new.len()) {
        // 쉼표 뒤 같은 줄 주석은 다음 값의 prefix에 저장된다. 그 값을 잘라도
        // 남은 마지막 이름의 주석과 닫는 괄호 앞 장식은 버리지 않는다.
        let prefix = removed.decor().prefix().map_or("", |p| raw(p, text));
        if let Some(lf) = prefix.find('\n') {
            let line = prefix[..lf].trim_end_matches('\r');
            if !new.is_empty() && line.contains('#') {
                retained_comment = line;
                comment_newline = &prefix[line.len()..=lf];
            }
        }
        if !old.trailing_comma() && !last_suffix.is_empty() {
            trailing = last_suffix;
        }
    }
    let mut new_prefix = " ";
    if new.len() > old.len() {
        let prefix = last
            .and_then(|v| v.decor().prefix())
            .map_or("", |p| raw(p, text));
        if !old.trailing_comma()
            && !last_suffix.is_empty()
            && let Some(last) = slots.len().checked_sub(1)
        {
            trailing = last_suffix;
            slots.get_mut(last).unwrap().decor_mut().set_suffix("");
        }
        if let Some(lf) = prefix.rfind('\n') {
            new_prefix = &prefix[lf - usize::from(prefix[..lf].ends_with('\r'))..];
        }
    }
    for (index, value) in new.iter().enumerate() {
        if let Some(previous) = slots.get(index) {
            if previous.as_str() != value.as_str() {
                slots.replace(index, value.clone());
            }
        } else {
            let mut value = value.clone();
            if index == old.len()
                && let Some(lf) = trailing.find('\n')
            {
                let line = trailing[..lf].trim_end_matches('\r');
                let newline = if trailing[..lf].ends_with('\r') {
                    "\r\n"
                } else {
                    "\n"
                };
                let indent = new_prefix.rsplit('\n').next().unwrap_or("");
                value
                    .decor_mut()
                    .set_prefix(format!("{line}{newline}{indent}"));
                trailing = &trailing[lf + 1 - newline.len()..];
            } else if index != 0 {
                value.decor_mut().set_prefix(new_prefix);
            }
            slots.push_formatted(value);
        }
    }
    out.push('[');
    for (i, value) in slots.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        if let Some(prefix) = value.decor().prefix() {
            out.push_str(raw(prefix, text));
        }
        if let Some(span) = value.span() {
            out.push_str(&text[span]);
        } else if let Value::String(string) = value {
            out.push_str(&string.display_repr());
        } else {
            write!(out, "{value}").unwrap();
        }
        if let Some(suffix) = value.decor().suffix() {
            out.push_str(raw(suffix, text));
        }
    }
    if slots.trailing_comma() && !slots.is_empty() {
        out.push(',');
    }
    out.push_str(retained_comment);
    if !retained_comment.is_empty() && !trailing.starts_with(['\r', '\n']) {
        out.push_str(comment_newline);
    }
    out.push_str(trailing);
    out.push(']');
}

fn edit_settings_text(text: &mut String, edits: &[SettingEdit]) -> Result<(), SettingsSaveError> {
    let document = Document::parse(text.as_str())?;
    let mut patches = Vec::with_capacity(edits.len());
    let mut replacement = String::new();
    let mut missing: Vec<(&str, Vec<&SettingEdit>)> = Vec::new();
    for edit in edits {
        let value = document
            .get(edit.section)
            .map(|item| item.as_table_like().ok_or(SettingsSaveError::NotATable))
            .transpose()?
            .and_then(|table| table.get(edit.key));
        if let Some(value) = value {
            let span = value.span().ok_or(SettingsSaveError::MissingSpan)?;
            let start = replacement.len();
            if let (Some(old), Some(new)) = (value.as_array(), edit.value.as_array()) {
                edit_names_array(text, old, new, &mut replacement);
            } else {
                write!(replacement, "{}", edit.value).unwrap();
            }
            patches.push(TextEdit {
                span,
                replacement: start..replacement.len(),
            });
        } else if let Some((_, section_edits)) = missing
            .iter_mut()
            .find(|(section, _)| *section == edit.section)
        {
            section_edits.push(edit);
        } else {
            missing.push((edit.section, vec![edit]));
        }
    }

    let (_, newline) = adjacent_line_end(text, text.len());
    let has_final_newline = text.ends_with('\n');
    let mut new_sections = String::new();
    for (section, section_edits) in missing {
        if let Some(item) = document.get(section) {
            let start = replacement.len();
            let at = insert_into_section(text, section, item, &section_edits, &mut replacement)?;
            patches.push(TextEdit {
                span: at..at,
                replacement: start..replacement.len(),
            });
        } else {
            if !new_sections.is_empty() || (!text.is_empty() && !has_final_newline) {
                new_sections.push_str(newline);
            }
            write!(new_sections, "[{section}]").unwrap();
            for edit in section_edits {
                write!(new_sections, "{newline}{} = {}", edit.key, edit.value).unwrap();
            }
        }
    }
    drop(document);

    patches.sort_unstable_by_key(|patch| {
        (Reverse(patch.span.start), Reverse(patch.replacement.start))
    });
    patches.dedup_by(|later, earlier| later.span == earlier.span && !later.span.is_empty());
    let was_empty = text.is_empty();
    for patch in patches {
        text.replace_range(patch.span, &replacement[patch.replacement]);
    }
    if !new_sections.is_empty() {
        text.push_str(&new_sections);
        if was_empty || has_final_newline {
            text.push_str(newline);
        }
    }
    Ok(())
}

fn prepare_save(
    path: &Path,
    edits: &[SettingEdit],
) -> Result<(String, Settings), SettingsSaveError> {
    let mut text = match fs::read_to_string(path) {
        Ok(text) => {
            Settings::parse(path, &text).map_err(SettingsSaveError::InvalidSettings)?;
            text
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_SETTINGS_TOML.to_owned(),
        Err(error) => return Err(SettingsSaveError::Read(error)),
    };
    edit_settings_text(&mut text, edits)?;
    let parsed = Settings::parse(path, &text).map_err(SettingsSaveError::InvalidSettings)?;
    Ok((text, parsed))
}

/// 원문의 다른 값을 보존하며 편집한 설정을 원자적으로 저장하고, 재해석 결과를 돌려준다.
pub fn save_edits(path: &Path, edits: &[SettingEdit]) -> Result<Settings, SettingsSaveError> {
    let (text, parsed) = prepare_save(path, edits)?;
    save_atomic_bytes(path, text.as_bytes())?;
    Ok(parsed)
}

/// 바꾼 키만 최신 파일에 병합하고, 바꾼 값과 병합된 단축키를 확인한 뒤 저장한다.
pub fn save_settings(
    path: &Path,
    base: &Settings,
    pending: &Settings,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<Settings, SettingsSaveError> {
    let (text, mut parsed) = prepare_save(path, &changed_edits(base, pending))?;
    parsed.game = base.game;
    if changed_values(base, pending).any(|(key, value)| key.value(&parsed) != value) {
        return Err(SettingsSaveError::Mismatch);
    }
    check_game_executables(&parsed)?;
    build_tables(&parsed, resolve).map_err(SettingsSaveError::Binding)?;
    save_atomic_bytes(path, text.as_bytes())?;
    Ok(parsed)
}

/// 주석이나 다른 설정을 보존하며 즉시 적용하는 UI 설정만 원자적으로 저장한다.
pub fn save_ui(path: &Path, ui: &Ui) -> Result<(), SettingsSaveError> {
    if !FONT_SIZE_RANGE.contains(&ui.font_size) {
        return Err(SettingsSaveError::InvalidFontSize(ui.font_size));
    }
    if !GUIDE_FADE_SECONDS_RANGE.contains(&ui.guide_fade_seconds) {
        return Err(SettingsSaveError::InvalidGuideFadeSeconds(
            ui.guide_fade_seconds,
        ));
    }
    let edit_for = |key, value| SettingEdit {
        section: "ui",
        key,
        value,
    };
    save_edits(
        path,
        &[
            edit_for("font_family", Value::from(ui.font_family.as_str())),
            edit_for("font_size", Value::from(i64::from(ui.font_size))),
            edit_for("guide_fade", Value::from(ui.guide_fade)),
            edit_for(
                "guide_fade_seconds",
                Value::from(i64::from(ui.guide_fade_seconds)),
            ),
            edit_for("campaign_timer", Value::from(ui.campaign_timer)),
            edit_for("zone_layouts", Value::from(ui.zone_layouts)),
            edit_for("lab_layout", Value::from(ui.lab_layout)),
        ],
    )?;
    Ok(())
}
