use std::path::Path;

use serde::Deserialize;
use serde::de::{self, Deserializer};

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
    const NAMED: [(&str, KeyName); 5] = [
        ("capslock", KeyName::CapsLock),
        ("tab", KeyName::Tab),
        ("space", KeyName::Space),
        ("esc", KeyName::Esc),
        ("enter", KeyName::Enter),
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
    pub omni: Hotkey,
    pub game_passive_tree: Hotkey,
    #[serde(deserialize_with = "optional_hotkey")]
    pub universal: Option<Hotkey>,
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
            omni: plain(KeyName::CapsLock),
            game_passive_tree: plain(KeyName::Letter(b'P')),
            universal: None,
        }
    }
}

/// 길게 누르기 시간(ms)의 허용 범위. 판정이 부호 있는 32비트 거리로 시각을 비교하므로 2^31 미만이어야 한다.
const LONG_PRESS_MS_RANGE: std::ops::RangeInclusive<u32> = 1..=60_000;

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

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Timing {
    #[serde(deserialize_with = "long_press_ms")]
    pub long_press_ms: u32,
    #[serde(deserialize_with = "long_press_ms")]
    pub omni_long_press_ms: u32,
    pub copy_wait_ms: u32,
    pub paste_delay_ms: u32,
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

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub paths: Paths,
    pub hotkeys: Hotkeys,
    pub timing: Timing,
    pub progress: Progress,
    pub capture: Capture,
    pub debug: Debug,
}

pub const DEFAULT_SETTINGS_TOML: &str = r#"[paths]
game_dir = ""        # 비우면 실행 중인 게임 프로세스 경로
log_file = ""        # 비우면 <game_dir>\logs\KakaoClient.txt
datapack_dir = ""    # 비우면 실행 파일 옆 datapack\, 그다음 %APPDATA%\Exile-GPUI\datapack\
guide_dir = ""       # 유지관리자용
game_exe_names = ["PathOfExile_KG.exe", "PathOfExile_x64_KG.exe"]

[hotkeys]
guide_prev = "F3"
guide_next = "F4"
omni = "CapsLock"
game_passive_tree = "P"   # 게임 설정과 같게 맞춘다
universal = ""           # 범용 목록 키. 비우면 끈다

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
"#;

impl Settings {
    pub fn parse(file: &Path, text: &str) -> Result<Settings, Diagnostic> {
        toml::from_str(text).map_err(|e| {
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
        })
    }
}
