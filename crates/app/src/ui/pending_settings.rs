use std::path::Path;

use exile_core::{
    input::ResolvedKey,
    settings::{FieldError, Hotkey, SettingKey, Settings, changed_edits, validate},
};

pub enum PendingValue {
    Hotkey(Option<Hotkey>),
    Number(u32),
    Text(String),
    Bool(bool),
}

type Validate = dyn Fn(&Settings, Option<SettingKey>) -> Vec<FieldError>;

/// 설정 창을 열었을 때의 값과, 다시 시작할 때 적용할 편집 값을 따로 둔다.
pub struct PendingSettings {
    base: Settings,
    pending: Settings,
    invalid_numbers: Vec<SettingKey>,
    errors: Vec<FieldError>,
    validate: Box<Validate>,
}

impl PendingSettings {
    pub fn new(base: Settings) -> Self {
        Self::new_with(
            base,
            |path, is_file| {
                let path = Path::new(path);
                if is_file {
                    path.is_file()
                } else {
                    path.is_dir()
                }
            },
            exile_platform::keys::resolve,
        )
    }

    pub fn new_with(
        base: Settings,
        path_exists: impl Fn(&str, bool) -> bool + 'static,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String> + 'static,
    ) -> Self {
        Self {
            pending: base.clone(),
            base,
            invalid_numbers: Vec::new(),
            errors: Vec::new(),
            validate: Box::new(move |pending, last_edited| {
                validate(pending, last_edited, &path_exists, &resolve)
            }),
        }
    }

    pub fn base(&self) -> &Settings {
        &self.base
    }

    pub fn pending(&self) -> &Settings {
        &self.pending
    }

    /// 칸의 자료형에 맞는 값을 설정한다. 필수 단축키는 비울 수 없다.
    pub fn set(&mut self, key: SettingKey, value: PendingValue) {
        use PendingValue::*;
        use SettingKey::*;

        let pending = &mut self.pending;
        match (key, value) {
            (GameDir, Text(path)) => pending.paths.game_dir = path,
            (LogFile, Text(path)) => pending.paths.log_file = path,
            (DatapackDir, Text(path)) => pending.paths.datapack_dir = path,
            (GuideDir, Text(path)) => pending.paths.guide_dir = path,
            (GameExeNames, Text(names)) => {
                pending.paths.game_exe_names = names
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            (GuidePrev, Hotkey(Some(key))) => pending.hotkeys.guide_prev = key,
            (GuideNext, Hotkey(Some(key))) => pending.hotkeys.guide_next = key,
            (Omni, Hotkey(Some(key))) => pending.hotkeys.omni = key,
            (GamePassiveTree, Hotkey(Some(key))) => pending.hotkeys.game_passive_tree = key,
            (Universal, Hotkey(key)) => pending.hotkeys.universal = key,
            (ToggleGuide, Hotkey(key)) => pending.hotkeys.toggle_guide = key,
            (ToggleGuideSelect, Hotkey(key)) => pending.hotkeys.toggle_guide_select = key,
            (ToggleSettings, Hotkey(key)) => pending.hotkeys.toggle_settings = key,
            (ToggleDebug, Hotkey(key)) => pending.hotkeys.toggle_debug = key,
            (LongPressMs, Number(value)) => pending.timing.long_press_ms = value,
            (OmniLongPressMs, Number(value)) => pending.timing.omni_long_press_ms = value,
            (CopyWaitMs, Number(value)) => pending.timing.copy_wait_ms = value,
            (PasteDelayMs, Number(value)) => pending.timing.paste_delay_ms = value,
            (WheelThrottleMs, Number(value)) => pending.timing.wheel_throttle_ms = value,
            (LookaheadSteps, Number(value)) => pending.progress.lookahead_steps = value,
            (Tolerance, Number(value)) => pending.capture.tolerance = value,
            (Panel, Bool(value)) => pending.debug.panel = value,
            (ForceRedraw, Bool(value)) => pending.debug.force_redraw = value,
            (SaveFailedCaptures, Bool(value)) => pending.debug.save_failed_captures = value,
            _ => panic!("{}.{}에 맞지 않는 대기 값", key.section(), key.name()),
        }
        self.invalid_numbers.retain(|&invalid| invalid != key);
        self.revalidate(key);
    }

    pub fn set_number_text(&mut self, key: SettingKey, text: &str) {
        if let Ok(value) = text.trim().parse() {
            self.set(key, PendingValue::Number(value));
        } else {
            if !self.invalid_numbers.contains(&key) {
                self.invalid_numbers.push(key);
            }
            self.revalidate(key);
        }
    }

    fn revalidate(&mut self, last_edited: SettingKey) {
        self.errors = (self.validate)(&self.pending, Some(last_edited));
        // 해석할 수 없는 글자가 남은 칸에는 이전 숫자의 범위 오류 대신 해석 오류를 보인다.
        self.errors.retain(|error| {
            error
                .key
                .is_none_or(|key| !self.invalid_numbers.contains(&key))
        });
        self.errors
            .extend(self.invalid_numbers.iter().map(|&key| FieldError {
                key: Some(key),
                message: "숫자를 입력해 주세요".into(),
                warning: false,
            }));
    }

    pub fn revert(&mut self) {
        self.pending.clone_from(&self.base);
        self.invalid_numbers.clear();
        self.errors.clear();
    }

    pub fn changed_count(&self) -> usize {
        changed_edits(&self.base, &self.pending).len()
    }

    pub fn errors(&self) -> &[FieldError] {
        &self.errors
    }

    pub fn has_errors(&self) -> bool {
        self.errors.iter().any(|error| !error.warning)
    }
}
