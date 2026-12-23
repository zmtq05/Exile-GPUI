use std::fmt::Write as _;

use serde::Deserialize;
use serde::de::{self, Deserializer};

use super::{Hotkey, HotkeyError, Hotkeys, KeyName, Modifiers};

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

/// `F`, 글자, 숫자를 뺀 키의 설정 이름과 Windows 가상 키 번호.
const NAMED: [(KeyName, &str, u16); 41] = [
    (KeyName::CapsLock, "CapsLock", 0x14),
    (KeyName::Tab, "Tab", 0x09),
    (KeyName::Space, "Space", 0x20),
    (KeyName::Esc, "Esc", 0x1B),
    (KeyName::Enter, "Enter", 0x0D),
    (KeyName::Home, "Home", 0x24),
    (KeyName::End, "End", 0x23),
    (KeyName::PageUp, "PageUp", 0x21),
    (KeyName::PageDown, "PageDown", 0x22),
    (KeyName::Insert, "Insert", 0x2D),
    (KeyName::Delete, "Delete", 0x2E),
    (KeyName::Up, "Up", 0x26),
    (KeyName::Down, "Down", 0x28),
    (KeyName::Left, "Left", 0x25),
    (KeyName::Right, "Right", 0x27),
    (KeyName::Symbol(b'`'), "`", 0xC0),
    (KeyName::Symbol(b'-'), "-", 0xBD),
    (KeyName::Symbol(b'='), "=", 0xBB),
    (KeyName::Symbol(b'['), "[", 0xDB),
    (KeyName::Symbol(b']'), "]", 0xDD),
    (KeyName::Symbol(b'\\'), "\\", 0xDC),
    (KeyName::Symbol(b';'), ";", 0xBA),
    (KeyName::Symbol(b'\''), "'", 0xDE),
    (KeyName::Symbol(b','), ",", 0xBC),
    (KeyName::Symbol(b'.'), ".", 0xBE),
    (KeyName::Symbol(b'/'), "/", 0xBF),
    (KeyName::Numpad(b'0'), "Num0", 0x60),
    (KeyName::Numpad(b'1'), "Num1", 0x61),
    (KeyName::Numpad(b'2'), "Num2", 0x62),
    (KeyName::Numpad(b'3'), "Num3", 0x63),
    (KeyName::Numpad(b'4'), "Num4", 0x64),
    (KeyName::Numpad(b'5'), "Num5", 0x65),
    (KeyName::Numpad(b'6'), "Num6", 0x66),
    (KeyName::Numpad(b'7'), "Num7", 0x67),
    (KeyName::Numpad(b'8'), "Num8", 0x68),
    (KeyName::Numpad(b'9'), "Num9", 0x69),
    (KeyName::Numpad(b'.'), "NumDot", 0x6E),
    (KeyName::Numpad(b'+'), "NumAdd", 0x6B),
    (KeyName::Numpad(b'-'), "NumSub", 0x6D),
    (KeyName::Numpad(b'*'), "NumMul", 0x6A),
    (KeyName::Numpad(b'/'), "NumDiv", 0x6F),
];

impl KeyName {
    fn named(self) -> Option<&'static (KeyName, &'static str, u16)> {
        NAMED.iter().find(|(key, ..)| *key == self)
    }

    pub fn virtual_key(self) -> Option<u16> {
        match self {
            KeyName::F(n) => (1..=24).contains(&n).then(|| 0x70 + u16::from(n) - 1),
            KeyName::Letter(c) => c.is_ascii_uppercase().then_some(u16::from(c)),
            KeyName::Digit(n) => (n <= 9).then(|| 0x30 + u16::from(n)),
            KeyName::Symbol(_)
            | KeyName::Numpad(_)
            | KeyName::CapsLock
            | KeyName::Tab
            | KeyName::Space
            | KeyName::Esc
            | KeyName::Enter
            | KeyName::Home
            | KeyName::End
            | KeyName::PageUp
            | KeyName::PageDown
            | KeyName::Insert
            | KeyName::Delete
            | KeyName::Up
            | KeyName::Down
            | KeyName::Left
            | KeyName::Right => self.named().map(|&(.., vk)| vk),
        }
    }

    pub fn from_virtual_key(vk: u16) -> Option<KeyName> {
        match vk {
            0x41..=0x5A => Some(KeyName::Letter(vk as u8)),
            0x30..=0x39 => Some(KeyName::Digit((vk - 0x30) as u8)),
            0x70..=0x87 => Some(KeyName::F((vk - 0x70 + 1) as u8)),
            _ => NAMED
                .iter()
                .find_map(|&(key, _, named)| (named == vk).then_some(key)),
        }
    }
}

fn key_name(piece: &str) -> Option<KeyName> {
    if let Some(&(key, ..)) = NAMED
        .iter()
        .find(|(_, name, _)| piece.eq_ignore_ascii_case(name))
    {
        return Some(key);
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
            key @ (KeyName::Symbol(_)
            | KeyName::Numpad(_)
            | KeyName::CapsLock
            | KeyName::Tab
            | KeyName::Space
            | KeyName::Esc
            | KeyName::Enter
            | KeyName::Home
            | KeyName::End
            | KeyName::PageUp
            | KeyName::PageDown
            | KeyName::Insert
            | KeyName::Delete
            | KeyName::Up
            | KeyName::Down
            | KeyName::Left
            | KeyName::Right) => {
                let &(_, name, _) = key.named().expect("기호와 숫자패드 글자는 이름 표에 있다");
                label.push_str(name);
            }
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

pub(super) fn optional_hotkey<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Hotkey>, D::Error> {
    let s = String::deserialize(d)?;
    if s.is_empty() {
        Ok(None)
    } else {
        Hotkey::parse(&s).map(Some).map_err(de::Error::custom)
    }
}

impl Hotkeys {
    pub fn shared_guide_key(&self) -> bool {
        self.zone_layout.is_some() && self.zone_layout == self.guide_hint
    }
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
            zone_layout: Some(plain(KeyName::Tab)),
            omni: plain(KeyName::CapsLock),
            game_passive_tree: plain(KeyName::Letter(b'P')),
            universal: None,
            toggle_guide: None,
            toggle_guide_select: None,
            toggle_settings: None,
            menu_widget: None,
            toggle_debug: None,
            toggle_cheatsheet: None,
            toggle_anoints: None,
            toggle_notepad: None,
            quick_note: None,
            toggle_alarm: None,
            toggle_map_tracker: None,
            map_info_recall: None,
            portal_reminder: None,
            fast_travel: None,
            custom_macros: None,
        }
    }
}
