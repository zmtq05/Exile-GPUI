use std::sync::Arc;

use exile_core::{
    game::Game,
    input::ResolvedKey,
    settings::{FieldError, Hotkey, HotkeyConflict, Hotkeys, SettingKey, Settings, changed_count},
};

pub enum PendingValue {
    Hotkey(Option<Hotkey>),
    Number(u32),
    Text(String),
    Bool(bool),
    VendorMode(exile_core::settings::VendorAlert),
}

type Resolve = dyn Fn(&Hotkey) -> Result<ResolvedKey, String>;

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

    pub(super) fn new_for_game(
        base: Arc<Settings>,
        draft: Option<Arc<Settings>>,
        game: Game,
    ) -> Self {
        Self::new_with_resolver(base, draft, game, exile_platform::keys::resolve)
    }

    pub fn new_with(
        base: Settings,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String> + 'static,
    ) -> Self {
        let game = base.game;
        Self::new_with_resolver(Arc::new(base), None, game, resolve)
    }

    fn new_with_resolver(
        base: Arc<Settings>,
        draft: Option<Arc<Settings>>,
        game: Game,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String> + 'static,
    ) -> Self {
        let pending = draft.unwrap_or_else(|| base.clone());
        let errors = pending.validate_for_game(game, None, &resolve);
        Self {
            game,
            pending,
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
            self.set_invalid_text(key, "색상은 6자리 16진수여야 합니다".into());
            return;
        }
        apply(Arc::make_mut(&mut self.pending), key, value);
        self.clear_invalid_text(key);
        self.revalidate(Some(key));
    }

    /// The binding that `hotkey` would clash with if it were set on `key`.
    pub fn hotkey_conflict(&self, key: SettingKey, hotkey: Hotkey) -> Option<HotkeyConflict> {
        let mut trial = (*self.pending).clone();
        apply(&mut trial, key, PendingValue::Hotkey(Some(hotkey)));
        trial.hotkey_conflict(self.game, key, &self.resolve)
    }

    pub fn game(&self) -> Game {
        self.game
    }

    pub fn set_number_text(&mut self, key: SettingKey, text: &str) {
        use exile_core::settings::{MAP_ROLL_THRESHOLD_RANGE as LIMITS, SettingKey::*};
        if let Ok(value) = text.trim().parse() {
            if key == RuneNinjaFontSize && !(10..=48).contains(&value) {
                self.set_invalid_text(key, "10~48 사이여야 합니다".into());
                return;
            }
            if key == StashNinjaFontSize && value != 0 && !(8..=48).contains(&value) {
                self.set_invalid_text(key, "0 또는 8~48 사이여야 합니다".into());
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
        edit(match key {
            SettingKey::RuneNinjaAutocorrect => &mut pending.rune_ninja.autocorrect,
            SettingKey::GameExeNames => &mut pending.paths.game_exe_names,
            SettingKey::FastTravelDestinations => &mut pending.chat_macros.fast_travel,
            SettingKey::CustomMacroCommands => &mut pending.chat_macros.custom,
            SettingKey::MapTrackerUntrackedMechanics => {
                &mut pending.map_tracker.untracked_mechanics
            }
            _ => unreachable!("문자열 목록이 아닙니다"),
        });
        self.revalidate(Some(key));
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
        Arc::make_mut(&mut self.pending).hotkeys = Hotkeys::default();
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
        match key {
            SettingKey::GameDir => Some(&self.pending.paths.game_dir),
            SettingKey::LogFile => Some(&self.pending.paths.log_file),
            SettingKey::GuideDir => Some(&self.pending.paths.guide_dir),
            SettingKey::DatapackDir => Some(&self.pending.paths.datapack_dir),
            _ => None,
        }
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

    pub(super) fn set_base(&mut self, saved: &Arc<Settings>) {
        self.base.clone_from(saved);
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

fn apply(pending: &mut Settings, key: SettingKey, value: PendingValue) {
    use PendingValue::*;
    use SettingKey::*;

    match (key, value) {
        (RuneNinjaEnabled, Bool(v)) => pending.rune_ninja.enabled = v,
        (RuneNinjaLeague, Text(v)) => pending.rune_ninja.league = v,
        (RuneNinjaHoldCtrl, Bool(v)) => pending.rune_ninja.hold_ctrl = v,
        (RuneNinjaControllerMode, Bool(v)) => pending.rune_ninja.controller_mode = v,
        (RuneNinjaTroubleshoot, Bool(v)) => pending.rune_ninja.troubleshoot = v,
        (RuneNinjaOcrLanguage, Text(v)) => pending.rune_ninja.ocr_language = v,
        (RuneNinjaFontSize, Number(v)) => pending.rune_ninja.font_size = v,
        (RuneNinjaColorHigh, Text(v)) => pending.rune_ninja.color_high = v,
        (RuneNinjaColorStack, Text(v)) => pending.rune_ninja.color_stack = v,
        (RuneNinjaColorUnknown, Text(v)) => pending.rune_ninja.color_unknown = v,
        (StashNinjaEnabled, Bool(v)) => pending.stash_ninja.enabled = v,
        (StashNinjaLeague, Text(v)) => pending.stash_ninja.league = v,
        (StashNinjaLeaguePoe1, Text(v)) => pending.stash_ninja.league_poe1 = v,
        (StashNinjaControllerMode, Bool(v)) => pending.stash_ninja.controller_mode = v,
        (StashNinjaFontSize, Number(v)) => pending.stash_ninja.font_size = v,
        (StashNinjaHistory, Bool(v)) => pending.stash_ninja.history = v,
        (StashNinjaShowExalt, Bool(v)) => pending.stash_ninja.show_exalt = v,
        (StashNinjaTextColor, Text(v)) => pending.stash_ninja.text_color = v,
        (StashNinjaBackgroundColor, Text(v)) => pending.stash_ninja.background_color = v,
        (StashNinjaBookmarkTextColor, Text(v)) => pending.stash_ninja.bookmark_text_color = v,
        (StashNinjaBookmarkBackgroundColor, Text(v)) => {
            pending.stash_ninja.bookmark_background_color = v
        }
        (StashNinjaOpenBreachTab, Bool(v)) => pending.stash_ninja.open_breach_tab = v,
        (StashNinjaOpenDeliriumTab, Bool(v)) => pending.stash_ninja.open_delirium_tab = v,
        (StashNinjaOpenRitualTab, Bool(v)) => pending.stash_ninja.open_ritual_tab = v,
        (StashNinjaOpenAbyssTab, Bool(v)) => pending.stash_ninja.open_abyss_tab = v,
        (GameDir, Text(path)) => pending.paths.game_dir = path,
        (LogFile, Text(path)) => pending.paths.log_file = path,
        (DatapackDir, Text(path)) => pending.paths.datapack_dir = path,
        (GuideDir, Text(path)) => pending.paths.guide_dir = path,
        (GuidePrev, Hotkey(Some(key))) => pending.hotkeys.guide_prev = key,
        (GuideNext, Hotkey(Some(key))) => pending.hotkeys.guide_next = key,
        (LayoutScale, Number(value)) => pending.guide.layout_scale = value,
        (HintScale, Number(value)) => pending.guide.hint_scale = value,
        (GuideEnabled, Bool(value)) => pending.guide.enabled = value,
        (MapTrackerEnabled, Bool(value)) => pending.map_tracker.enabled = value,
        (MapTrackerHideWhenPaused, Bool(value)) => pending.map_tracker.hide_when_paused = value,
        (MapTrackerTrackSideAreas, Bool(value)) => pending.map_tracker.track_side_areas = value,
        (MapEventHideout, Bool(value)) => pending.map_events.hideout = value,
        (MapEventHideoutT1, Bool(value)) => pending.map_events.hideout_t1 = value,
        (MapEventHideoutT2, Bool(value)) => pending.map_events.hideout_t2 = value,
        (MapEventHideoutT3, Bool(value)) => pending.map_events.hideout_t3 = value,
        (MapEventInfamous, Bool(value)) => pending.map_events.infamous = value,
        (MapEventGraftblood, Bool(value)) => pending.map_events.graftblood = value,
        (CheatSheetsEnabled, Bool(value)) => pending.cheatsheets.enabled = value,
        (CheatSheetsEssenceTooltip, Bool(value)) => pending.cheatsheets.essence_tooltip = value,
        (ChatMacrosEnabled, Bool(value)) => pending.chat_macros.enabled = value,
        (GuideHint, Hotkey(key)) => pending.hotkeys.guide_hint = key,
        (ZoneLayout, Hotkey(key)) => pending.hotkeys.zone_layout = key,
        (Omni, Hotkey(Some(key))) => pending.hotkeys.omni = key,
        (GamePassiveTree, Hotkey(Some(key))) => pending.hotkeys.game_passive_tree = key,
        (Universal, Hotkey(key)) => pending.hotkeys.universal = key,
        (ToggleGuide, Hotkey(key)) => pending.hotkeys.toggle_guide = key,
        (ToggleGuideSelect, Hotkey(key)) => pending.hotkeys.toggle_guide_select = key,
        (ToggleSettings, Hotkey(key)) => pending.hotkeys.toggle_settings = key,
        (MenuWidget, Hotkey(key)) => pending.hotkeys.menu_widget = key,
        (ToggleDebug, Hotkey(key)) => pending.hotkeys.toggle_debug = key,
        (ToggleCheatSheet, Hotkey(key)) => pending.hotkeys.toggle_cheatsheet = key,
        (ToggleAnoints, Hotkey(key)) => pending.hotkeys.toggle_anoints = key,
        (ToggleNotepad, Hotkey(key)) => pending.hotkeys.toggle_notepad = key,
        (ToggleAlarm, Hotkey(key)) => pending.hotkeys.toggle_alarm = key,
        (NotepadEnabled, Bool(value)) => pending.qol.notepad_enabled = value,
        (AlarmEnabled, Bool(value)) => pending.qol.alarm_enabled = value,
        (AnointsEnabled, Bool(value)) => pending.anoints.enabled = value,
        (ToggleMapTracker, Hotkey(key)) => pending.hotkeys.toggle_map_tracker = key,
        (MapInfoRecall, Hotkey(key)) => pending.hotkeys.map_info_recall = key,
        (PortalReminder, Hotkey(key)) => pending.hotkeys.portal_reminder = key,
        (MapInfoRecallHold, Bool(value)) => pending.map_info.recall_hold = value,
        (FastTravel, Hotkey(key)) => pending.hotkeys.fast_travel = key,
        (CustomMacros, Hotkey(key)) => pending.hotkeys.custom_macros = key,
        (GuideHintHoldMs, Number(value)) => pending.timing.guide_hint_hold_ms = value,
        (LongPressMs, Number(value)) => pending.timing.long_press_ms = value,
        (OmniLongPressMs, Number(value)) => pending.timing.omni_long_press_ms = value,
        (CopyWaitMs, Number(value)) => pending.timing.copy_wait_ms = value,
        (PasteDelayMs, Number(value)) => pending.timing.paste_delay_ms = value,
        (WheelThrottleMs, Number(value)) => pending.timing.wheel_throttle_ms = value,
        (LookaheadSteps, Number(value)) => pending.progress.lookahead_steps = value,
        (VendorAlert, VendorMode(value)) => pending.vendor_alert = value,
        (VendorAlertMaxLevel, Number(value)) => pending.vendor_alert_max_level = value,
        (Tolerance, Number(value)) => pending.capture.tolerance = value,
        (Panel, Bool(value)) => pending.debug.panel = value,
        (ForceRedraw, Bool(value)) => pending.debug.force_redraw = value,
        (SaveFailedCaptures, Bool(value)) => pending.debug.save_failed_captures = value,
        (MapInfoEnabled, Bool(value)) => pending.map_info.enabled = value,
        (MapInfoMinQuantity, Number(value)) => pending.map_info.min_quantity = value,
        (MapInfoMinRarity, Number(value)) => pending.map_info.min_rarity = value,
        (MapInfoMinPackSize, Number(value)) => pending.map_info.min_pack_size = value,
        _ => panic!("{}.{}에 맞지 않는 대기 값", key.section(), key.name()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::settings::save_settings;

    #[test]
    fn chat_list_edits_count_changed_fields_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let source = "[chat_macros]\nfast_travel = ['guild', 'heist', 'delve']\n";
        std::fs::write(&path, source).unwrap();
        let mut settings = PendingSettings::new(Settings::parse(&path, source).unwrap());
        assert_eq!(settings.changed_count(), 0);

        settings.edit_string_list(SettingKey::FastTravelDestinations, |list| list.swap(0, 1));
        assert_eq!(settings.changed_count(), 1);
        settings.edit_string_list(SettingKey::FastTravelDestinations, |list| {
            assert_eq!(list.remove(1), "guild");
            list.push("guild".into());
        });
        assert_eq!(settings.changed_count(), 1);
        settings.edit_string_list(SettingKey::CustomMacroCommands, |list| {
            list.push("/afk 잠시, 곧 돌아옴".into());
        });
        assert_eq!(settings.changed_count(), 2);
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
        assert_eq!(saved.chat_macros.fast_travel, ["heist", "delve", "guild"]);
        assert_eq!(
            saved.chat_macros.custom,
            ["/exit", "/dnd", "/afk 잠시, 곧 돌아옴"]
        );
    }
}
