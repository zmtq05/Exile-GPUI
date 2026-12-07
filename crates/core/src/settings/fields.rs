use toml_edit::Value;

use super::{Hotkey, SettingEdit, SettingKey, Settings, VendorAlert};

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
