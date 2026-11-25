use std::{
    cmp::Reverse,
    fmt::Write as _,
    fs, io,
    ops::{Range, RangeInclusive},
    path::Path,
};

use serde::Deserialize;
use serde::de::{self, Deserializer};
use toml_edit::{Document, Item, Table, Value};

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
            toggle_guide: None,
            toggle_guide_select: None,
            toggle_settings: None,
            toggle_debug: None,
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
        Err(de::Error::custom(UiSaveError::InvalidGuideFadeSeconds(
            seconds,
        )))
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
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            font_family: "Spoqa Han Sans Neo".into(),
            font_size: 14,
            guide_fade: false,
            guide_fade_seconds: 5,
        }
    }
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
    pub ui: Ui,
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
toggle_guide = ""
toggle_guide_select = ""
toggle_settings = ""
toggle_debug = ""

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

#[derive(Debug, thiserror::Error)]
pub enum UiSaveError {
    #[error("설정 파일을 읽지 못했습니다: {0}")]
    Read(#[source] io::Error),
    #[error("설정 파일을 해석하지 못했습니다 ({}행 {}열): {}", .0.line, .0.column, .0.message)]
    InvalidSettings(Diagnostic),
    #[error("설정 파일을 해석하지 못했습니다: {0}")]
    Parse(#[from] toml_edit::TomlError),
    #[error("설정 파일의 [ui] 절이 표가 아닙니다")]
    NotATable,
    #[error("설정 파일의 [ui] 편집 위치를 찾을 수 없습니다")]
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
    #[error("화면 설정을 저장하지 못했습니다: {0}")]
    Save(#[from] StoreError),
}

struct UiEdit {
    name: &'static str,
    value: Value,
    span: Option<Range<usize>>,
}

// 줄의 내용을 다 지난 뒤 기존 줄 끝을 건드리지 않고 새 줄을 끼워 넣는다.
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

fn missing_ui_insert(
    text: &str,
    section: Option<&Item>,
    edits: &[UiEdit],
    patch: &mut String,
) -> Result<usize, UiSaveError> {
    let last_value_end = edits
        .iter()
        .filter_map(|edit| edit.span.as_ref().map(|span| span.end))
        .max();
    let (at, mut separator, next_separator, key_prefix) = match section {
        Some(item) if item.is_inline_table() => match last_value_end {
            Some(end) => (end, ", ", ", ", ""),
            None => {
                let start = item.span().ok_or(UiSaveError::MissingSpan)?.start;
                (start + 1, "", ", ", "")
            }
        },
        Some(item) => {
            let after = last_value_end
                .or_else(|| item.span().map(|span| span.end))
                .ok_or(UiSaveError::MissingSpan)?;
            let (at, newline) = adjacent_line_end(text, after);
            let key_prefix = if item.as_table().is_some_and(Table::is_dotted) {
                "ui."
            } else {
                ""
            };
            (at, newline, newline, key_prefix)
        }
        None => {
            let (at, newline) = adjacent_line_end(text, text.len());
            if !text.is_empty() && !text.ends_with('\n') {
                patch.push_str(newline);
            }
            patch.push_str("[ui]");
            (at, newline, newline, "")
        }
    };
    for edit in edits.iter().filter(|edit| edit.span.is_none()) {
        write!(
            patch,
            "{separator}{key_prefix}{} = {}",
            edit.name, edit.value
        )
        .unwrap();
        separator = next_separator;
    }
    if section.is_none() && (text.is_empty() || text.ends_with('\n')) {
        patch.push_str(next_separator);
    }
    Ok(at)
}

/// 주석이나 다른 설정을 보존하며 화면 설정 네 값만 원자적으로 저장한다.
pub fn save_ui(path: &Path, ui: &Ui) -> Result<(), UiSaveError> {
    if !FONT_SIZE_RANGE.contains(&ui.font_size) {
        return Err(UiSaveError::InvalidFontSize(ui.font_size));
    }
    if !GUIDE_FADE_SECONDS_RANGE.contains(&ui.guide_fade_seconds) {
        return Err(UiSaveError::InvalidGuideFadeSeconds(ui.guide_fade_seconds));
    }
    let mut text = match fs::read_to_string(path) {
        Ok(text) => {
            Settings::parse(path, &text).map_err(UiSaveError::InvalidSettings)?;
            text
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_SETTINGS_TOML.to_owned(),
        Err(error) => return Err(UiSaveError::Read(error)),
    };
    let document = Document::parse(text.as_str())?;
    let section = document.get("ui");
    let table = section
        .map(|item| item.as_table_like().ok_or(UiSaveError::NotATable))
        .transpose()?;
    let edit_for = |name, value| {
        let span = table
            .and_then(|table| table.get(name))
            .map(|item| item.span().ok_or(UiSaveError::MissingSpan))
            .transpose()?;
        Ok::<_, UiSaveError>(UiEdit { name, value, span })
    };
    let mut edits = [
        edit_for("font_family", Value::from(ui.font_family.as_str()))?,
        edit_for("font_size", Value::from(i64::from(ui.font_size)))?,
        edit_for("guide_fade", Value::from(ui.guide_fade))?,
        edit_for(
            "guide_fade_seconds",
            Value::from(i64::from(ui.guide_fade_seconds)),
        )?,
    ];
    let mut patch = String::new();
    let insertion = if edits.iter().any(|edit| edit.span.is_none()) {
        Some(missing_ui_insert(&text, section, &edits, &mut patch)?)
    } else {
        None
    };
    drop(document);

    // 뒤에서부터 고쳐 앞쪽 값의 원문 바이트 위치를 그대로 쓴다.
    if let Some(at) = insertion {
        text.insert_str(at, &patch);
    }
    edits.sort_unstable_by_key(|edit| Reverse(edit.span.as_ref().map(|span| span.start)));
    for edit in edits {
        if let Some(span) = edit.span {
            patch.clear();
            write!(patch, "{}", edit.value).unwrap();
            text.replace_range(span, &patch);
        }
    }
    save_atomic_bytes(path, text.as_bytes())?;
    Ok(())
}
