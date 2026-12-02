use toml_edit::Value;

use crate::chat_macros::{check_destinations, normalize_commands};

use super::{Hotkey, SettingEdit, SettingKey, Settings};

#[derive(PartialEq, Eq)]
pub(super) enum SettingValue<'a> {
    Text(&'a str),
    Strings(&'a [String]),
    Hotkey(&'a Hotkey),
    OptionalHotkey(&'a Option<Hotkey>),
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
            Self::Number(number) => Value::from(i64::from(*number)),
            Self::Flag(flag) => Value::from(*flag),
        }
    }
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
