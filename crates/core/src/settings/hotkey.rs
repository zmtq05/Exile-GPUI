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
            toggle_alarm: None,
            toggle_map_tracker: None,
            map_info_recall: None,
            portal_reminder: None,
            fast_travel: Some(plain(KeyName::F(5))),
            custom_macros: Some(plain(KeyName::F(9))),
        }
    }
}
