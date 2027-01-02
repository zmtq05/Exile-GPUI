use exile_core::settings::{Hotkey, KeyName, Modifiers as HotkeyModifiers, SettingKey};
use gpui::{Keystroke, Modifiers};

use super::settings_window::LocalKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordOutcome {
    Recorded(Hotkey),
    Cancel,
    Unsupported,
    Pending,
}

const NAMED_KEYS: [(KeyName, &str); 14] = [
    (KeyName::Tab, "tab"),
    (KeyName::Space, "space"),
    (KeyName::Esc, "escape"),
    (KeyName::Enter, "enter"),
    (KeyName::Home, "home"),
    (KeyName::End, "end"),
    (KeyName::PageUp, "pageup"),
    (KeyName::PageDown, "pagedown"),
    (KeyName::Insert, "insert"),
    (KeyName::Delete, "delete"),
    (KeyName::Up, "up"),
    (KeyName::Down, "down"),
    (KeyName::Left, "left"),
    (KeyName::Right, "right"),
];

const SYMBOLS: &[u8] = b"`-=[]\\;',./";

pub(super) fn gpui_key_name(key: KeyName) -> Option<String> {
    match key {
        KeyName::F(n) => Some(format!("f{n}")),
        KeyName::Letter(c) | KeyName::Symbol(c) | KeyName::Numpad(c) => {
            Some(char::from(c).to_ascii_lowercase().to_string())
        }
        KeyName::Digit(n) => Some(n.to_string()),
        KeyName::CapsLock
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
        | KeyName::Right => NAMED_KEYS
            .iter()
            .find_map(|&(candidate, name)| (candidate == key).then(|| name.to_owned())),
    }
}

fn from_gpui_key_name(name: &str) -> Option<KeyName> {
    match name.as_bytes() {
        [c @ b'a'..=b'z'] => Some(KeyName::Letter(c.to_ascii_uppercase())),
        [n @ b'0'..=b'9'] => Some(KeyName::Digit(n - b'0')),
        [c] if SYMBOLS.contains(c) => Some(KeyName::Symbol(*c)),
        [b'f', n @ b'1'..=b'9'] => Some(KeyName::F(n - b'0')),
        [b'f', tens @ b'1'..=b'2', ones @ b'0'..=b'9'] => {
            let n = (tens - b'0') * 10 + (ones - b'0');
            (n <= 24).then_some(KeyName::F(n))
        }
        _ => NAMED_KEYS
            .iter()
            .find_map(|&(key, candidate)| (candidate == name).then_some(key)),
    }
}

fn hotkey(key: KeyName, modifiers: Modifiers) -> Hotkey {
    let mut bits = 0;
    for (pressed, bit) in [
        (modifiers.control, HotkeyModifiers::CTRL),
        (modifiers.shift, HotkeyModifiers::SHIFT),
        (modifiers.alt, HotkeyModifiers::ALT),
        (modifiers.platform, HotkeyModifiers::WIN),
    ] {
        if pressed {
            bits |= bit;
        }
    }
    Hotkey {
        modifiers: HotkeyModifiers(bits),
        key,
    }
}

pub(super) fn allows_esc(key: SettingKey) -> bool {
    key == SettingKey::GamePassiveTree
}

pub(super) fn cancel_hint(key: SettingKey) -> &'static str {
    if allows_esc(key) {
        crate::copy::hotkey::CANCEL_OUTSIDE
    } else {
        crate::copy::hotkey::CANCEL
    }
}

pub fn record_key(
    key: LocalKey<'_>,
    shifted: &dyn Fn(Keystroke) -> Keystroke,
    allow_esc: bool,
) -> RecordOutcome {
    let (keystroke, numpad) = match key {
        LocalKey::Down { is_held: true, .. } => return RecordOutcome::Pending,
        LocalKey::Down {
            keystroke, numpad, ..
        } => (keystroke, numpad),
        LocalKey::Capslock { was_on, event } => {
            return if was_on == event.capslock.on {
                RecordOutcome::Pending
            } else {
                RecordOutcome::Recorded(hotkey(KeyName::CapsLock, event.modifiers))
            };
        }
    };
    let name = keystroke.key.as_str();
    let mut modifiers = keystroke.modifiers;
    modifiers.function = false;
    if matches!(
        name,
        "" | "control" | "ctrl" | "shift" | "alt" | "win" | "platform" | "function"
    ) {
        return RecordOutcome::Pending;
    }
    let named = match name.as_bytes() {
        &[c] if numpad => Some(KeyName::Numpad(c)),
        _ => from_gpui_key_name(name),
    };
    if let Some(key) = named {
        let hotkey = hotkey(key, modifiers);
        return if key == KeyName::Esc && hotkey.modifiers.0 == 0 && !allow_esc {
            RecordOutcome::Cancel
        } else {
            RecordOutcome::Recorded(hotkey)
        };
    }

    // Windows GPUI는 Shift+숫자·기호를 자판의 바뀐 글자와 Shift 없는 수정키로 보낸다.
    if !modifiers.shift {
        modifiers.shift = true;
        for key in (0..=9)
            .map(KeyName::Digit)
            .chain(SYMBOLS.iter().map(|&c| KeyName::Symbol(c)))
        {
            let Some(name_for_key) = gpui_key_name(key) else {
                continue;
            };
            let expected = Keystroke {
                modifiers,
                key: name_for_key,
                key_char: None,
            };
            if shifted(expected).key == name {
                return RecordOutcome::Recorded(hotkey(key, modifiers));
            }
        }
    }
    RecordOutcome::Unsupported
}
