use toml_edit::{Array, InlineTable, Value};

use crate::chat_macros::ChatGroup;

use super::{Hotkey, HotkeyTarget, SettingEdit, SettingKey, Settings, VendorAlert};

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
    ChatGroups,
    Hotkey(&'a mut Hotkey),
    OptionalHotkey(&'a mut Option<Hotkey>),
    VendorAlert(&'a mut VendorAlert),
    Number(&'a mut u32),
    Flag(&'a mut bool),
}

impl HotkeyTarget {
    pub fn can_clear(self, settings: &Settings) -> bool {
        match self {
            Self::Setting(key) => matches!(key.value(settings), SettingValue::OptionalHotkey(_)),
            Self::ChatGroup(_) => true,
        }
    }
}

impl SettingKey {
    pub const RUNE_NINJA_COLORS: [Self; 3] = [
        Self::RuneNinjaColorHigh,
        Self::RuneNinjaColorStack,
        Self::RuneNinjaColorUnknown,
    ];
    pub const STASH_BOOKMARK_COLORS: [Self; 2] = [
        Self::StashNinjaBookmarkTextColor,
        Self::StashNinjaBookmarkBackgroundColor,
    ];
    pub const STASH_NINJA_COLORS: [Self; 4] = {
        let [text, background] = Self::STASH_BOOKMARK_COLORS;
        [
            Self::StashNinjaTextColor,
            Self::StashNinjaBackgroundColor,
            text,
            background,
        ]
    };
    pub const THEME_COLOR_GROUPS: [&'static [Self]; 2] =
        [&Self::RUNE_NINJA_COLORS, &Self::STASH_NINJA_COLORS];

    pub fn text(self, settings: &Settings) -> &str {
        match self.value(settings) {
            SettingValue::Text(text) => text,
            SettingValue::Strings(_)
            | SettingValue::ChatGroups(_)
            | SettingValue::Hotkey(_)
            | SettingValue::OptionalHotkey(_)
            | SettingValue::VendorAlert(_)
            | SettingValue::Number(_)
            | SettingValue::Flag(_) => "",
        }
    }

    pub fn number(self, settings: &Settings) -> u32 {
        match self.value(settings) {
            SettingValue::Number(value) => *value,
            SettingValue::Text(_)
            | SettingValue::Strings(_)
            | SettingValue::ChatGroups(_)
            | SettingValue::Hotkey(_)
            | SettingValue::OptionalHotkey(_)
            | SettingValue::VendorAlert(_)
            | SettingValue::Flag(_) => 0,
        }
    }

    pub fn flag(self, settings: &Settings) -> bool {
        match self.value(settings) {
            SettingValue::Flag(value) => *value,
            SettingValue::Text(_)
            | SettingValue::Strings(_)
            | SettingValue::ChatGroups(_)
            | SettingValue::Hotkey(_)
            | SettingValue::OptionalHotkey(_)
            | SettingValue::VendorAlert(_)
            | SettingValue::Number(_) => false,
        }
    }

    pub fn hotkey(self, settings: &Settings) -> Option<Hotkey> {
        match self.value(settings) {
            SettingValue::Hotkey(key) => Some(*key),
            SettingValue::OptionalHotkey(key) => *key,
            SettingValue::Text(_)
            | SettingValue::Strings(_)
            | SettingValue::ChatGroups(_)
            | SettingValue::VendorAlert(_)
            | SettingValue::Number(_)
            | SettingValue::Flag(_) => None,
        }
    }

    #[must_use]
    pub fn assign(self, settings: &mut Settings, value: PendingValue) -> bool {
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
                | FieldMut::ChatGroups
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
            ) => return false,
        }
        true
    }

    pub(super) const RESTART_KEYS: [Self; 2] = [Self::DatapackDir, Self::GuideDir];

    /// 저장해도 앱을 재시작해야 바뀌는 값. [`Settings::needs_restart`]와 같은 필드를 가리킨다.
    pub fn needs_restart(self) -> bool {
        Self::RESTART_KEYS.contains(&self)
    }

    pub fn same(self, left: &Settings, right: &Settings) -> bool {
        self.value(left) == self.value(right)
    }

    pub fn same_list_source(self, seen: &Settings, file: &Settings) -> bool {
        self.same(seen, file) && self.same_group_source(seen, file)
    }

    pub(super) fn same_group_source(self, seen: &Settings, file: &Settings) -> bool {
        self != Self::ChatMacroGroups
            || seen.chat_macros.duplicate_list() == file.chat_macros.duplicate_list()
    }

    pub(super) fn is_list(self, settings: &Settings) -> bool {
        match self.value(settings) {
            SettingValue::Strings(_) | SettingValue::ChatGroups(_) => true,
            SettingValue::Text(_)
            | SettingValue::Hotkey(_)
            | SettingValue::OptionalHotkey(_)
            | SettingValue::VendorAlert(_)
            | SettingValue::Number(_)
            | SettingValue::Flag(_) => false,
        }
    }

    pub fn strings_mut(self, settings: &mut Settings) -> Option<&mut Vec<String>> {
        match self.field_mut(settings) {
            FieldMut::Strings(strings) => Some(strings),
            FieldMut::Text(_)
            | FieldMut::ChatGroups
            | FieldMut::Hotkey(_)
            | FieldMut::OptionalHotkey(_)
            | FieldMut::VendorAlert(_)
            | FieldMut::Number(_)
            | FieldMut::Flag(_) => None,
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum SettingValue<'a> {
    Text(&'a str),
    Strings(&'a [String]),
    ChatGroups(&'a [ChatGroup]),
    Hotkey(&'a Hotkey),
    OptionalHotkey(&'a Option<Hotkey>),
    VendorAlert(&'a VendorAlert),
    Number(&'a u32),
    Flag(&'a bool),
}

pub(super) fn chat_groups_to_toml(groups: &[ChatGroup]) -> Array {
    let mut array = Array::new();
    for group in groups {
        let mut table = InlineTable::new();
        table.insert("name", Value::from(group.name.as_str()));
        table.insert(
            "key",
            Value::from(group.key.map(|k| k.label()).unwrap_or_default()),
        );
        table.insert(
            "commands",
            Value::Array(group.commands.iter().map(String::as_str).collect()),
        );
        table.decor_mut().set_prefix("\n  ");
        array.push_formatted(Value::InlineTable(table));
    }
    if !groups.is_empty() {
        array.set_trailing_comma(true);
        array.set_trailing("\n");
    }
    array
}

impl SettingValue<'_> {
    fn into_toml(self) -> Value {
        match self {
            Self::Text(text) => Value::from(text),
            Self::Strings(strings) => Value::Array(strings.iter().map(String::as_str).collect()),
            Self::ChatGroups(groups) => Value::Array(chat_groups_to_toml(groups)),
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

/// `from`에서 `to`로 바뀐 키 가운데 `include`가 고른 것만 `onto`에 옮긴다.
pub fn carry_changes(
    from: &Settings,
    to: &Settings,
    onto: &mut Settings,
    include: impl Fn(SettingKey) -> bool,
) {
    for (key, _) in changed_values(from, to) {
        if include(key) {
            key.copy(to, onto);
        }
    }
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
        expected.chat_macros.groups[0].commands.push("/test".into());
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
            assert!(key.assign(&mut draft, value));
        }
        draft.chat_macros.groups[0].commands.push("/test".into());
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
                ("chat_macros", "groups")
            ]
        );
        assert!(GuideHint.assign(&mut draft, PendingValue::Hotkey(None)));
        assert_eq!(draft.hotkeys.guide_hint, None);
    }

    #[test]
    fn required_hotkey_rejects_clear() {
        let mut settings = Settings::default();
        assert!(!SettingKey::GuideNext.assign(&mut settings, PendingValue::Hotkey(None)));
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn clearable_hotkeys_match_the_writable_fields_and_chat_groups() {
        let mut settings = Settings::default();
        for key in SettingKey::ALL {
            assert_eq!(
                HotkeyTarget::Setting(key).can_clear(&settings),
                matches!(key.field_mut(&mut settings), FieldMut::OptionalHotkey(_)),
                "{key:?}"
            );
        }
        assert!(HotkeyTarget::ChatGroup(0).can_clear(&settings));
    }

    #[test]
    fn restart_keys_stay_at_the_running_value_when_applying_other_changes() {
        use SettingKey::*;
        let running = Settings::default();
        for key in [DatapackDir, GuideDir, GameDir, LogFile] {
            let mut saved = running.clone();
            assert!(key.assign(&mut saved, PendingValue::Text("new".into())));
            assert_eq!(key.needs_restart(), matches!(key, DatapackDir | GuideDir));
            assert_eq!(running.needs_restart(&saved), key.needs_restart());
            let live = running.applying_without_restart(&saved);
            assert_eq!(key.same(&running, &live), key.needs_restart());
        }
        let mut switched = running.clone();
        switched.game = crate::game::Game::Poe2;
        assert!(running.needs_restart(&switched));
        assert_eq!(running.applying_without_restart(&switched), running);
    }

    #[test]
    fn carried_changes_keep_other_values_and_leave_out_restart_values() {
        let from = Settings::default();
        let mut to = from.clone();
        to.timing.copy_wait_ms += 10;
        to.paths.datapack_dir = "pack".into();
        to.paths.guide_dir = "guide".into();
        assert!(from.needs_restart(&to));

        let mut running = from.clone();
        running.timing.paste_delay_ms += 10;
        let mut merged = running.clone();
        carry_changes(&from, &to, &mut merged, |_| true);
        assert_eq!(merged.timing.paste_delay_ms, running.timing.paste_delay_ms);
        assert_eq!(merged.timing.copy_wait_ms, to.timing.copy_wait_ms);
        assert_eq!(merged.paths, to.paths);

        let live = from.applying_without_restart(&to);
        assert!(!from.needs_restart(&live));
        assert_eq!(live.timing, to.timing);
        assert_eq!(changed_count(&live, &to), 2);
    }
}
