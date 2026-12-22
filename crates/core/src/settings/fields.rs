use toml_edit::Value;

use super::{Hotkey, SettingEdit, SettingKey, Settings, VendorAlert};

pub enum PendingValue {
    Hotkey(Option<Hotkey>),
    Number(u32),
    Text(String),
    Bool(bool),
    VendorMode(VendorAlert),
}

pub(super) enum FieldMut<'a> {
    Text(&'a mut String),
    Strings(&'a mut Vec<String>),
    Hotkey(&'a mut Hotkey),
    OptionalHotkey(&'a mut Option<Hotkey>),
    VendorAlert(&'a mut VendorAlert),
    Number(&'a mut u32),
    Flag(&'a mut bool),
}

impl SettingKey {
    pub fn text(self, settings: &Settings) -> &str {
        let SettingValue::Text(text) = self.value(settings) else {
            unreachable!("문자열 설정이 아닙니다")
        };
        text
    }

    pub fn number(self, settings: &Settings) -> u32 {
        let SettingValue::Number(value) = self.value(settings) else {
            unreachable!("숫자 설정이 아닙니다")
        };
        *value
    }

    pub fn flag(self, settings: &Settings) -> bool {
        let SettingValue::Flag(value) = self.value(settings) else {
            unreachable!("켜기 설정이 아닙니다")
        };
        *value
    }

    pub fn hotkey(self, settings: &Settings) -> Option<Hotkey> {
        match self.value(settings) {
            SettingValue::Hotkey(key) => Some(*key),
            SettingValue::OptionalHotkey(key) => *key,
            SettingValue::Text(_)
            | SettingValue::Strings(_)
            | SettingValue::VendorAlert(_)
            | SettingValue::Number(_)
            | SettingValue::Flag(_) => unreachable!("단축키 설정이 아닙니다"),
        }
    }

    pub fn assign(self, settings: &mut Settings, value: PendingValue) {
        match (self.field_mut(settings), value) {
            (FieldMut::Text(field), PendingValue::Text(v)) => *field = v,
            (FieldMut::Hotkey(field), PendingValue::Hotkey(Some(v))) => *field = v,
            (FieldMut::OptionalHotkey(field), PendingValue::Hotkey(v)) => *field = v,
            (FieldMut::VendorAlert(field), PendingValue::VendorMode(v)) => *field = v,
            (FieldMut::Number(field), PendingValue::Number(v)) => *field = v,
            (FieldMut::Flag(field), PendingValue::Bool(v)) => *field = v,
            (
                FieldMut::Text(_)
                | FieldMut::Strings(_)
                | FieldMut::Hotkey(_)
                | FieldMut::OptionalHotkey(_)
                | FieldMut::VendorAlert(_)
                | FieldMut::Number(_)
                | FieldMut::Flag(_),
                PendingValue::Hotkey(_)
                | PendingValue::Number(_)
                | PendingValue::Text(_)
                | PendingValue::Bool(_)
                | PendingValue::VendorMode(_),
            ) => panic!("{}.{}에 맞지 않는 대기 값", self.section(), self.name()),
        }
    }

    pub fn strings_mut(self, settings: &mut Settings) -> &mut Vec<String> {
        let FieldMut::Strings(strings) = self.field_mut(settings) else {
            unreachable!("문자열 목록이 아닙니다")
        };
        strings
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum SettingValue<'a> {
    Text(&'a str),
    Strings(&'a [String]),
    Hotkey(&'a Hotkey),
    OptionalHotkey(&'a Option<Hotkey>),
    VendorAlert(&'a VendorAlert),
    Number(&'a u32),
    Flag(&'a bool),
}

impl SettingValue<'_> {
    fn into_toml(self) -> Value {
        match self {
            Self::Text(text) => Value::from(text),
            Self::Strings(strings) => Value::Array(strings.iter().map(String::as_str).collect()),
            Self::Hotkey(hotkey) | Self::OptionalHotkey(Some(hotkey)) => {
                Value::from(hotkey.label())
            }
            Self::OptionalHotkey(None) => Value::from(""),
            Self::VendorAlert(alert) => Value::from(match alert {
                VendorAlert::Off => "off",
                VendorAlert::Town => "town",
                VendorAlert::LevelUp => "level_up",
            }),
            Self::Number(number) => Value::from(i64::from(*number)),
            Self::Flag(flag) => Value::from(*flag),
        }
    }
}

pub(super) fn changed_values<'a>(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_writes_target_the_public_fields_and_diff_keys() {
        use SettingKey::*;
        let base = Settings::default();
        let binding = Hotkey::parse("F11").unwrap();
        let hint = Hotkey::parse("F12").unwrap();
        let mut draft = base.clone();
        let mut expected = base.clone();
        expected.vendor_alert_max_level = 43;
        expected.vendor_alert = super::VendorAlert::Off;
        expected.guide.enabled = !base.guide.enabled;
        expected.paths.game_dir = "test-dir".into();
        expected.hotkeys.guide_next = binding;
        expected.hotkeys.guide_hint = Some(hint);
        expected.chat_macros.custom.push("/test".into());
        for (key, value) in [
            (VendorAlertMaxLevel, PendingValue::Number(43)),
            (
                VendorAlert,
                PendingValue::VendorMode(super::VendorAlert::Off),
            ),
            (GuideEnabled, PendingValue::Bool(!base.guide.enabled)),
            (GameDir, PendingValue::Text("test-dir".into())),
            (GuideNext, PendingValue::Hotkey(Some(binding))),
            (GuideHint, PendingValue::Hotkey(Some(hint))),
        ] {
            key.assign(&mut draft, value);
        }
        CustomMacroCommands
            .strings_mut(&mut draft)
            .push("/test".into());
        assert_eq!(draft, expected);
        let edits = changed_edits(&base, &draft);
        assert_eq!(
            edits
                .iter()
                .map(|edit| (edit.section, edit.key))
                .collect::<Vec<_>>(),
            [
                ("", "vendor_alert"),
                ("", "vendor_alert_max_level"),
                ("paths", "game_dir"),
                ("hotkeys", "guide_next"),
                ("hotkeys", "guide_hint"),
                ("guide", "enabled"),
                ("chat_macros", "custom")
            ]
        );
        GuideHint.assign(&mut draft, PendingValue::Hotkey(None));
        assert_eq!(draft.hotkeys.guide_hint, None);
    }

    #[test]
    #[should_panic(expected = "hotkeys.guide_next")]
    fn required_hotkey_rejects_clear() {
        SettingKey::GuideNext.assign(&mut Settings::default(), PendingValue::Hotkey(None));
    }
}
