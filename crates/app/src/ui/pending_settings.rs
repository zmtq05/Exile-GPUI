use std::sync::Arc;

use exile_core::{
    chat_macros::ChatGroup,
    game::Game,
    input::ResolvedKey,
    settings::{
        FieldError, Hotkey, HotkeyConflict, HotkeyTarget, Hotkeys, SettingKey, Settings,
        carry_changes, changed_count,
    },
};

pub use exile_core::settings::PendingValue;

type Resolve = dyn Fn(&Hotkey) -> Result<ResolvedKey, String>;

/// 첫 그룹만 기본 단축키가 있다.
pub struct PendingSettings {
    game: Game,
    base: Arc<Settings>,
    pending: Arc<Settings>,
    invalid_text: Vec<(SettingKey, String)>,
    errors: Vec<FieldError>,
    resolve: Box<Resolve>,
}

impl PendingSettings {
    pub fn new(base: Settings) -> Self {
        Self::new_with(base, exile_platform::keys::resolve)
    }

    pub(super) fn new_for_game(base: Arc<Settings>, game: Game) -> Self {
        Self::new_with_resolver(base, game, exile_platform::keys::resolve)
    }

    pub fn new_with(
        base: Settings,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String> + 'static,
    ) -> Self {
        let game = base.game;
        Self::new_with_resolver(Arc::new(base), game, resolve)
    }

    fn new_with_resolver(
        base: Arc<Settings>,
        game: Game,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String> + 'static,
    ) -> Self {
        let errors = base.validate_for_game(game, None, &resolve);
        Self {
            game,
            pending: base.clone(),
            base,
            invalid_text: Vec::new(),
            errors,
            resolve: Box::new(resolve),
        }
    }

    pub fn base(&self) -> &Settings {
        &self.base
    }

    pub fn pending(&self) -> &Settings {
        &self.pending
    }

    pub fn set(&mut self, key: SettingKey, value: PendingValue) {
        if let PendingValue::Text(text) = &value
            && self.path(key).is_some_and(|path| path != text)
        {
            self.errors
                .retain(|error| error.key != Some(key) || !error.warning);
        }
        if matches!(
            key,
            SettingKey::RuneNinjaColorHigh
                | SettingKey::RuneNinjaColorStack
                | SettingKey::RuneNinjaColorUnknown
                | SettingKey::StashNinjaTextColor
                | SettingKey::StashNinjaBackgroundColor
                | SettingKey::StashNinjaBookmarkTextColor
                | SettingKey::StashNinjaBookmarkBackgroundColor
        ) && let PendingValue::Text(text) = &value
            && exile_core::rune_ninja::parse_hex_rgb(text).is_none()
        {
            self.set_invalid_text(key, "색은 6자리 16진수여야 합니다".into());
            return;
        }
        let pending = Arc::make_mut(&mut self.pending);
        key.assign(pending, value);
        let events = &mut pending.map_events;
        // 고른 알림 없이 전체를 켜면 아무 일도 없으므로 모두 고른다.
        if key == SettingKey::MapEventsEnabled && events.enabled && !events.any() {
            events.hideout = true;
            events.infamous = true;
            events.graftblood = true;
            if ![1, 2, 3].iter().any(|&tier| events.tier(tier)) {
                events.hideout_t1 = true;
            }
        }
        if events.hideout && !events.hideout_t1 && !events.hideout_t2 && !events.hideout_t3 {
            if key == SettingKey::MapEventHideout {
                events.hideout_t1 = true;
            } else if matches!(
                key,
                SettingKey::MapEventHideoutT1
                    | SettingKey::MapEventHideoutT2
                    | SettingKey::MapEventHideoutT3
            ) {
                events.hideout = false;
            }
        }
        self.clear_invalid_text(key);
        self.revalidate(Some(key));
    }

    /// The binding that `hotkey` would clash with if it were set on `target`.
    pub fn hotkey_conflict(&self, target: HotkeyTarget, hotkey: Hotkey) -> Option<HotkeyConflict> {
        let mut trial = (*self.pending).clone();
        match target {
            HotkeyTarget::Setting(key) => {
                key.assign(&mut trial, PendingValue::Hotkey(Some(hotkey)))
            }
            HotkeyTarget::ChatGroup(index) => {
                trial.chat_macros.groups.get_mut(index)?.key = Some(hotkey);
            }
        }
        trial.hotkey_conflict(self.game, target, &self.resolve)
    }

    pub fn game(&self) -> Game {
        self.game
    }

    pub fn set_number_text(&mut self, key: SettingKey, text: &str) {
        use exile_core::settings::{
            MAP_EVENT_NOTICE_SECS_RANGE, MAP_ROLL_THRESHOLD_RANGE as LIMITS, SettingKey::*,
        };
        if let Ok(value) = text.trim().parse() {
            if key == RuneNinjaFontSize && !(10..=48).contains(&value) {
                self.set_invalid_text(key, "10~48 사이여야 합니다".into());
                return;
            }
            if key == StashNinjaFontSize && value != 0 && !(8..=48).contains(&value) {
                self.set_invalid_text(key, "0 또는 8~48 사이여야 합니다".into());
                return;
            }
            if key == MapEventNoticeSecs && !MAP_EVENT_NOTICE_SECS_RANGE.contains(&value) {
                self.set_invalid_text(
                    key,
                    format!(
                        "{}~{} 사이여야 합니다",
                        MAP_EVENT_NOTICE_SECS_RANGE.start(),
                        MAP_EVENT_NOTICE_SECS_RANGE.end()
                    ),
                );
                return;
            }
            if matches!(
                key,
                MapInfoMinQuantity | MapInfoMinRarity | MapInfoMinPackSize
            ) && !LIMITS.contains(&value)
            {
                self.set_invalid_text(
                    key,
                    format!("{}~{} 사이여야 합니다", LIMITS.start(), LIMITS.end()),
                );
                return;
            }
            self.set(key, PendingValue::Number(value));
        } else {
            self.set_invalid_text(key, "숫자 입력".into());
        }
    }

    pub fn edit_string_list(&mut self, key: SettingKey, edit: impl FnOnce(&mut Vec<String>)) {
        let pending = Arc::make_mut(&mut self.pending);
        edit(key.strings_mut(pending));
        self.revalidate(Some(key));
    }

    pub fn edit_chat_groups(&mut self, edit: impl FnOnce(&mut Vec<ChatGroup>)) {
        let pending = Arc::make_mut(&mut self.pending);
        edit(&mut pending.chat_macros.groups);
        self.revalidate(Some(SettingKey::ChatMacroGroups));
    }

    pub fn add_game_exe_name(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        self.edit_string_list(SettingKey::GameExeNames, |list| list.push(name.into()));
        true
    }

    pub fn restore_hotkey_defaults(&mut self) {
        let pending = Arc::make_mut(&mut self.pending);
        pending.hotkeys = Hotkeys::default();
        // 단축키 쪽에 함께 보이는 채팅 그룹 키도 되돌린다.
        for index in 0..pending.chat_macros.groups.len() {
            pending.chat_macros.groups[index].key = pending.chat_macros.default_key(index);
        }
        self.revalidate(None);
    }

    fn clear_invalid_text(&mut self, key: SettingKey) {
        self.invalid_text.retain(|(invalid, _)| *invalid != key);
    }

    fn set_invalid_text(&mut self, key: SettingKey, message: String) {
        self.clear_invalid_text(key);
        self.invalid_text.push((key, message));
        self.revalidate(Some(key));
    }

    pub fn path(&self, key: SettingKey) -> Option<&str> {
        use SettingKey::*;
        matches!(key, GameDir | LogFile | GuideDir | DatapackDir).then(|| key.text(&self.pending))
    }

    pub fn path_checked(&mut self, key: SettingKey, path: &str, exists: bool) {
        if path.is_empty() || self.path(key) != Some(path) {
            return;
        }
        self.errors
            .retain(|error| error.key != Some(key) || !error.warning);
        if !exists {
            self.errors.push(FieldError {
                key: Some(key),
                message: "경로 없음".into(),
                warning: true,
            });
        }
    }

    fn revalidate(&mut self, last_edited: Option<SettingKey>) {
        let mut errors = self
            .pending
            .validate_for_game(self.game, last_edited, &self.resolve);
        errors.extend(self.errors.drain(..).filter(|error| error.warning));
        self.errors = errors;
        for (key, message) in &self.invalid_text {
            self.errors.retain(|error| error.key != Some(*key));
            self.errors.push(FieldError {
                key: Some(*key),
                message: message.clone(),
                warning: false,
            });
        }
    }

    pub(super) fn snapshot(&self) -> Arc<Settings> {
        self.pending.clone()
    }

    /// 지금 저장할 수 있는 값. 오류가 있는 칸과 재시작이 필요한 칸은 `base` 값으로 남긴다.
    /// 어느 칸의 것도 아닌 오류가 있으면 파일을 저장할 수 없으므로 아무것도 옮기지 않는다.
    pub fn committable(&self) -> Settings {
        let mut next = (*self.base).clone();
        let blocked = |key| {
            self.errors
                .iter()
                .any(|error| !error.warning && error.key.is_none_or(|bad| bad == key))
        };
        carry_changes(&self.base, &self.pending, &mut next, |key| {
            !key.needs_restart() && !blocked(key)
        });
        next
    }

    pub(super) fn restore_restart_values(&mut self, draft: &Settings) {
        let mut pending = (*self.pending).clone();
        carry_changes(
            &self.pending,
            draft,
            &mut pending,
            SettingKey::needs_restart,
        );
        self.pending = Arc::new(pending);
        self.revalidate(None);
    }

    /// 저장을 맡긴 값을 새 기준으로 삼는다. 아직 맡기지 않은 편집만 새 기준 위에 다시 얹는다.
    pub fn rebase(&mut self, mut base: Arc<Settings>) {
        let mut pending = (*base).clone();
        carry_changes(&self.base, &self.pending, &mut pending, |_| true);
        // 그룹은 목록을 통째로 쓴다. 맡기지 않은 편집은 고칠 때의 목록을 기준으로 남겨, 그사이 바깥에서
        // 바뀐 그룹을 저장할 때 알아보게 한다.
        let edited_from = &self.base.chat_macros.groups;
        if self.pending.chat_macros.groups != *edited_from
            && pending.chat_macros.groups != base.chat_macros.groups
            && base.chat_macros.groups != *edited_from
        {
            Arc::make_mut(&mut base)
                .chat_macros
                .groups
                .clone_from(edited_from);
        }
        self.base = base;
        if pending != *self.pending {
            self.pending = Arc::new(pending);
            self.revalidate(None);
        }
    }

    pub fn revert(&mut self) {
        self.errors.retain(|error| match error.key {
            Some(SettingKey::GameDir) => self.pending.paths.game_dir == self.base.paths.game_dir,
            Some(SettingKey::LogFile) => self.pending.paths.log_file == self.base.paths.log_file,
            Some(SettingKey::DatapackDir) => {
                self.pending.paths.datapack_dir == self.base.paths.datapack_dir
            }
            Some(SettingKey::GuideDir) => self.pending.paths.guide_dir == self.base.paths.guide_dir,
            _ => false,
        });
        self.pending.clone_from(&self.base);
        self.invalid_text.clear();
        self.revalidate(None);
    }

    pub fn changed_count(&self) -> usize {
        changed_count(&self.base, &self.pending)
    }

    pub fn errors(&self) -> &[FieldError] {
        &self.errors
    }

    pub fn has_errors(&self) -> bool {
        self.errors.iter().any(|error| !error.warning)
    }

    pub fn has_invalid_text(&self) -> bool {
        !self.invalid_text.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::settings::save_settings;

    #[test]
    fn chat_group_edits_count_changed_fields_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let source = "[chat_macros]\ngroups = [\n  { name = '빠른 이동', key = 'F5', commands = ['/hideout', '/guild', '/heist', '/delve'] },\n]\n";
        std::fs::write(&path, source).unwrap();
        let mut settings = PendingSettings::new(Settings::parse(&path, source).unwrap());
        assert_eq!(settings.changed_count(), 0);

        settings.edit_chat_groups(|groups| groups[0].commands.swap(1, 2));
        assert_eq!(settings.changed_count(), 1);
        settings.edit_chat_groups(|groups| {
            groups.push(ChatGroup {
                name: "인사".into(),
                key: Some(Hotkey::parse("F9").unwrap()),
                commands: vec!["/exit".into(), "/afk 잠시, 곧 돌아옴".into()],
            });
        });
        assert_eq!(settings.changed_count(), 1);
        assert!(!settings.has_errors());

        save_settings(
            &path,
            settings.base(),
            settings.pending(),
            exile_platform::keys::resolve,
        )
        .unwrap();
        let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved, *settings.pending());
        assert_eq!(
            saved.chat_macros.groups[0].commands,
            ["/hideout", "/heist", "/guild", "/delve"]
        );
        assert_eq!(
            saved.chat_macros.groups[1].commands,
            ["/exit", "/afk 잠시, 곧 돌아옴"]
        );
    }
}
