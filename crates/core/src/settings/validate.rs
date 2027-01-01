use std::{borrow::Cow, fmt, ops::RangeInclusive};

use serde::Deserialize;
use serde::de::{self, Deserializer};

use crate::chat_macros::{
    CHAT_GROUP_SETTING_NAMES, chat_group_setting_index, check_command_count, check_group_count,
    check_group_name, normalize_command,
};
use crate::game::Game;
use crate::guide::{particle::choose, placeholder::Particle};
use crate::input::bindings::{BindingError, BindingScope, ResolvedKey, build_tables_for};
use crate::map_tracker::LeagueMechanic;
use crate::names;

use super::{
    AUTO_CLOSE_MINUTES_RANGE, BindingSaveMessage, COPY_WAIT_MS_RANGE, FONT_SIZE_RANGE, FieldError,
    GUIDE_FADE_SECONDS_RANGE, Hotkey, LONG_PRESS_MS_RANGE, LOOKAHEAD_STEPS_RANGE,
    MAP_EVENT_NOTICE_SECS_RANGE, OVERLAY_OPACITY_RANGE, PASTE_DELAY_MS_RANGE, SettingKey, Settings,
    SettingsSaveError, TOLERANCE_RANGE, VENDOR_ALERT_MAX_LEVEL_RANGE, WHEEL_THROTTLE_MS_RANGE,
};
use super::{
    MAP_ROLL_THRESHOLD_RANGE, PICTURE_SCALE_RANGE, PICTURE_SCALE_STEP, RUNE_NINJA_FONT_SIZE_RANGE,
    STASH_NINJA_FONT_SIZE_RANGE,
};

pub(super) fn long_press_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let ms = u32::deserialize(d)?;
    if LONG_PRESS_MS_RANGE.contains(&ms) {
        Ok(ms)
    } else {
        Err(de::Error::custom(format!(
            "{ms}{} 허용 범위 {}~{}ms 밖입니다",
            choose(&ms.to_string(), Particle::Eun),
            LONG_PRESS_MS_RANGE.start(),
            LONG_PRESS_MS_RANGE.end()
        )))
    }
}

pub(super) fn ocr_language<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?;
    crate::rune_ninja::OcrLanguage::parse(&s)
        .map(|_| s)
        .ok_or_else(|| de::Error::custom("OCR 언어는 auto, ko, en 중 하나여야 합니다"))
}

const NUMBER_RANGES: &[(SettingKey, RangeInclusive<u32>)] = {
    use SettingKey::*;
    &[
        (MapInfoMinQuantity, MAP_ROLL_THRESHOLD_RANGE),
        (MapInfoMinRarity, MAP_ROLL_THRESHOLD_RANGE),
        (MapInfoMinPackSize, MAP_ROLL_THRESHOLD_RANGE),
        (LongPressMs, LONG_PRESS_MS_RANGE),
        (OmniLongPressMs, LONG_PRESS_MS_RANGE),
        (GuideHintHoldMs, LONG_PRESS_MS_RANGE),
        (CopyWaitMs, COPY_WAIT_MS_RANGE),
        (PasteDelayMs, PASTE_DELAY_MS_RANGE),
        (WheelThrottleMs, WHEEL_THROTTLE_MS_RANGE),
        (LookaheadSteps, LOOKAHEAD_STEPS_RANGE),
        (Tolerance, TOLERANCE_RANGE),
        (MapEventNoticeSecs, MAP_EVENT_NOTICE_SECS_RANGE),
        (VendorAlertMaxLevel, VENDOR_ALERT_MAX_LEVEL_RANGE),
    ]
};

impl SettingKey {
    pub fn theme_color_error(self, text: &str) -> Option<&'static str> {
        (Self::THEME_COLOR_GROUPS
            .iter()
            .any(|keys| keys.contains(&self))
            && !valid_theme_color(text))
        .then_some("색은 6자리 16진수여야 합니다")
    }

    pub fn stepper_range(self) -> Option<&'static RangeInclusive<u32>> {
        if self == Self::RuneNinjaFontSize {
            return Some(&RUNE_NINJA_FONT_SIZE_RANGE);
        }
        if self == Self::StashNinjaFontSize {
            return Some(&STASH_NINJA_FONT_SIZE_RANGE);
        }
        NUMBER_RANGES
            .iter()
            .find_map(|(key, range)| (*key == self).then_some(range))
    }

    pub fn number_text_error(self, value: u32) -> Option<String> {
        use SettingKey::*;
        if matches!(
            self,
            LookaheadSteps
                | MapEventNoticeSecs
                | MapInfoMinQuantity
                | MapInfoMinRarity
                | MapInfoMinPackSize
        ) {
            return range_error(value, self.stepper_range()?);
        }
        self.price_font_size_error(value)
    }

    pub fn price_font_size_error(self, value: u32) -> Option<String> {
        if self == Self::RuneNinjaFontSize && !RUNE_NINJA_FONT_SIZE_RANGE.contains(&value) {
            Some(range_message(&RUNE_NINJA_FONT_SIZE_RANGE))
        } else if self == Self::StashNinjaFontSize
            && value != 0
            && !STASH_NINJA_FONT_SIZE_RANGE.contains(&value)
        {
            Some(format!(
                "0 또는 {}",
                range_message(&STASH_NINJA_FONT_SIZE_RANGE)
            ))
        } else {
            None
        }
    }
}

fn price_font_size<'de, D: Deserializer<'de>>(d: D, key: SettingKey) -> Result<u32, D::Error> {
    let value = u32::deserialize(d)?;
    if let Some(message) = key.price_font_size_error(value) {
        return Err(de::Error::custom(message));
    }
    Ok(value)
}

pub(super) fn rune_ninja_font_size<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    price_font_size(d, SettingKey::RuneNinjaFontSize)
}
pub(super) fn stash_ninja_font_size<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    price_font_size(d, SettingKey::StashNinjaFontSize)
}

fn valid_theme_color(text: &str) -> bool {
    text.is_empty() || crate::rune_ninja::parse_hex_rgb(text).is_some()
}

pub(super) fn theme_color<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?;
    if valid_theme_color(&s) {
        Ok(s)
    } else {
        Err(de::Error::custom(
            "테마 색을 쓰려면 비우고, 직접 지정하려면 6자리 16진수를 입력하세요",
        ))
    }
}
pub(super) fn autocorrect<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Vec::<String>::deserialize(d)?
        .iter()
        .map(|s| {
            crate::rune_ninja::AutocorrectRule::parse(s)
                .map(|rule| rule.to_string())
                .ok_or_else(|| de::Error::custom("자동 교정 형식은 원문=>치환문입니다"))
        })
        .collect()
}

fn range_message(range: &RangeInclusive<u32>) -> String {
    format!("{}~{} 사이여야 합니다", range.start(), range.end())
}

fn range_error(value: u32, range: &RangeInclusive<u32>) -> Option<String> {
    (!range.contains(&value)).then(|| range_message(range))
}

fn in_range<'de, D: Deserializer<'de>>(d: D, range: RangeInclusive<u32>) -> Result<u32, D::Error> {
    let value = u32::deserialize(d)?;
    if let Some(message) = range_error(value, &range) {
        return Err(de::Error::custom(message));
    }
    Ok(value)
}

pub(crate) fn map_roll_threshold<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, MAP_ROLL_THRESHOLD_RANGE)
}

pub(super) fn copy_wait_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, COPY_WAIT_MS_RANGE)
}

pub(super) fn paste_delay_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, PASTE_DELAY_MS_RANGE)
}

pub(super) fn wheel_throttle_ms<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, WHEEL_THROTTLE_MS_RANGE)
}

const SCALE_ERROR: &str = "크기는 50~100% 사이에서 10% 단위로 지정하세요";

fn valid_picture_scale(value: u32) -> bool {
    PICTURE_SCALE_RANGE.contains(&value) && value.is_multiple_of(PICTURE_SCALE_STEP)
}

pub(super) fn picture_scale<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let value = u32::deserialize(d)?;
    if valid_picture_scale(value) {
        Ok(value)
    } else {
        Err(de::Error::custom(SCALE_ERROR))
    }
}

pub(super) fn lookahead_steps<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, LOOKAHEAD_STEPS_RANGE)
}

pub(super) fn map_event_notice_secs<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, MAP_EVENT_NOTICE_SECS_RANGE)
}

pub(super) fn vendor_alert_max_level<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, VENDOR_ALERT_MAX_LEVEL_RANGE)
}

pub(super) fn tolerance<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    in_range(d, TOLERANCE_RANGE)
}

pub(super) fn checked_font_size(size: u8) -> Result<u8, SettingsSaveError> {
    if FONT_SIZE_RANGE.contains(&size) {
        Ok(size)
    } else {
        Err(SettingsSaveError::InvalidFontSize(size))
    }
}

pub(super) fn font_size<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    checked_font_size(u8::deserialize(d)?).map_err(de::Error::custom)
}

pub(super) fn font_size_override<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    match u8::deserialize(d)? {
        0 => Ok(0),
        size => checked_font_size(size).map_err(de::Error::custom),
    }
}

pub(super) fn checked_overlay_opacity(opacity: u8) -> Result<u8, SettingsSaveError> {
    if OVERLAY_OPACITY_RANGE.contains(&opacity) {
        Ok(opacity)
    } else {
        Err(SettingsSaveError::InvalidOverlayOpacity(opacity))
    }
}

pub(super) fn overlay_opacity<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    checked_overlay_opacity(u8::deserialize(d)?).map_err(de::Error::custom)
}

pub(super) fn overlay_override<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    match u8::deserialize(d)? {
        0 => Ok(0),
        opacity => checked_overlay_opacity(opacity).map_err(de::Error::custom),
    }
}

pub(super) fn auto_close_minutes<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let minutes = u16::deserialize(d)?;
    if AUTO_CLOSE_MINUTES_RANGE.contains(&minutes) {
        Ok(minutes)
    } else {
        Err(de::Error::custom(
            SettingsSaveError::InvalidAutoCloseMinutes(minutes),
        ))
    }
}

pub(super) fn guide_fade_seconds<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let seconds = u8::deserialize(d)?;
    if GUIDE_FADE_SECONDS_RANGE.contains(&seconds) {
        Ok(seconds)
    } else {
        Err(de::Error::custom(
            SettingsSaveError::InvalidGuideFadeSeconds(seconds),
        ))
    }
}

pub(super) fn league_mechanics<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let mut ids = Vec::<String>::deserialize(d)?;
    if let Some(unknown) = ids.iter().find(|id| LeagueMechanic::from_id(id).is_none()) {
        let known = LeagueMechanic::ALL.map(LeagueMechanic::id).join(", ");
        return Err(de::Error::custom(format!(
            "알 수 없는 콘텐츠 `{unknown}`입니다. 쓸 수 있는 이름: {known}"
        )));
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

pub fn binding_label(name: &'static str, game: Game) -> &'static str {
    if let Some(index) = chat_group_setting_index(name) {
        return names::CHAT_GROUPS[index];
    }
    match name {
        "guide_prev" => "이전 단계",
        "guide_next" => "다음 단계",
        "guide_hint" => names::HOLD_VIEW,
        "zone_layout" => names::ZONE_LAYOUT,
        "omni" => names::OMNI_KEY,
        "game_passive_tree" => "패시브 트리",
        "universal" => names::UNIVERSAL_REGEX,
        "toggle_guide" => names::ACT_GUIDE,
        "toggle_guide_select" => names::SLOT_SELECT,
        "toggle_settings" => names::SETTINGS_WINDOW,
        "menu_widget" => names::QUICK_MENU,
        "toggle_debug" => names::DEBUG_PANEL,
        "toggle_cheatsheet" => names::CHEAT_SHEETS,
        "toggle_notepad" => names::STICKY_NOTE,
        "quick_note" => names::QUICK_NOTE,
        "toggle_alarm" => names::ALARM,
        "toggle_anoints" => names::anoints(game),
        "toggle_map_tracker" => names::MAP_TRACKER,
        "map_info_recall" => names::MAP_RECALL,
        "portal_reminder" => "게임 포털 키",
        "tree_q" => "트리 도식의 Q",
        "tree_e" => "트리 도식의 E",
        "tree_w" => "트리 도식의 W",
        "tree_1" => "트리 도식의 1",
        "tree_2" => "트리 도식의 2",
        "tree_3" => "트리 도식의 3",
        "tree_4" => "트리 도식의 4",
        "tree_esc" => "트리 도식의 ESC",
        "tree_lalt" => "트리 도식의 왼쪽 Alt",
        "tree_ralt" => "트리 도식의 오른쪽 Alt",
        "wheel_exit" => "휠 넘기기의 ESC",
        _ => name,
    }
}

pub(super) fn font_size_message(size: &u8) -> String {
    format!(
        "{size}{} 허용 범위 {}~{}px 밖입니다",
        choose(&size.to_string(), Particle::Eun),
        FONT_SIZE_RANGE.start(),
        FONT_SIZE_RANGE.end()
    )
}

fn with_gwa(label: &str) -> String {
    format!("{label}{}", choose(label, Particle::Gwa))
}

fn binding_key(name: &str) -> Option<SettingKey> {
    if chat_group_setting_index(name).is_some() {
        return Some(SettingKey::ChatMacroGroups);
    }
    SettingKey::ALL
        .into_iter()
        .find(|key| key.section() == "hotkeys" && key.name() == name)
}

const UNRESOLVED_KEY_MESSAGE: &str = "이 키를 이 키보드에서 찾을 수 없습니다";

pub(super) fn check_game_executables(settings: &Settings) -> Result<(), SettingsSaveError> {
    if settings
        .paths
        .game_exe_names
        .iter()
        .any(|name| !name.trim().is_empty())
    {
        Ok(())
    } else {
        Err(SettingsSaveError::NoGameExecutable)
    }
}

pub fn validate(
    pending: &Settings,
    last_edited: Option<SettingKey>,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Vec<FieldError> {
    pending.validate_for_game(pending.game, last_edited, resolve)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyTarget {
    Setting(SettingKey),
    ChatGroup(usize),
}

impl HotkeyTarget {
    pub fn setting_name(self) -> Option<&'static str> {
        match self {
            Self::Setting(key) => Some(key.name()),
            Self::ChatGroup(index) => CHAT_GROUP_SETTING_NAMES.get(index).copied(),
        }
    }
}

impl Settings {
    pub(super) fn normalized_chat_commands(&self) -> Result<Cow<'_, Self>, &'static str> {
        let mut settings = Cow::Borrowed(self);
        check_group_count(&self.chat_macros.groups)?;
        for (i, group) in self.chat_macros.groups.iter().enumerate() {
            check_group_name(&group.name)?;
            check_command_count(&group.commands)?;
            for (j, command) in group.commands.iter().enumerate() {
                let normalized = normalize_command(command)?;
                if normalized != command {
                    settings.to_mut().chat_macros.groups[i].commands[j] = normalized.to_owned();
                }
            }
        }
        Ok(settings)
    }

    pub fn validate_for_game(
        &self,
        game: Game,
        last_edited: Option<SettingKey>,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
    ) -> Vec<FieldError> {
        validate_for_game(self, game, BindingScope::All, last_edited, resolve)
    }

    /// 다른 게임에서 저장한 트리 단축키를 유지한 채 나머지 설정을 편집할 수 있다.
    pub fn validate_edits_for_game(
        &self,
        base: &Settings,
        game: Game,
        last_edited: Option<SettingKey>,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
    ) -> Vec<FieldError> {
        let scope = BindingScope::Changes(base);
        validate_for_game(self, game, scope, last_edited, resolve)
    }

    pub fn binding_label(&self, name: &'static str) -> Cow<'static, str> {
        if let Some(index) = chat_group_setting_index(name)
            && let Some(group) = self.chat_macros.groups.get(index)
        {
            let trimmed = group.name.trim();
            if !trimmed.is_empty() {
                return Cow::Owned(trimmed.to_owned());
            }
        }
        Cow::Borrowed(binding_label(name, self.game))
    }

    /// The other binding that shares `target`'s hotkey, as its label and the 과/와 after it.
    pub fn hotkey_conflict(
        &self,
        game: Game,
        target: HotkeyTarget,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
    ) -> Option<HotkeyConflict> {
        let target_name = target.setting_name()?;
        let Err(BindingError::Conflict { first, second }) =
            build_shared_tables(self, game, BindingScope::Target(target_name), resolve)
        else {
            return None;
        };
        let other = if first == target_name {
            second
        } else if second == target_name {
            first
        } else {
            return None;
        };
        let label = self.binding_label(other).into_owned();
        let particle = choose(&label, Particle::Gwa);
        Some(HotkeyConflict { label, particle })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyConflict {
    pub label: String,
    pub particle: &'static str,
}

// 같은 키를 저장하면 다음에 읽을 때 구버전의 공용 키로 해석해 배치도 키가 사라진다.
pub(super) fn check_layout_keys(
    hint: Option<Hotkey>,
    layout: Option<Hotkey>,
) -> Result<(), BindingError> {
    if layout.is_some() && layout == hint {
        return Err(BindingError::Conflict {
            first: "guide_hint",
            second: "zone_layout",
        });
    }
    Ok(())
}

pub(super) fn build_shared_tables(
    settings: &Settings,
    game: Game,
    scope: BindingScope<'_>,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<(), BindingError> {
    if !matches!(scope, BindingScope::Target(name) if name != "guide_hint" && name != "zone_layout")
    {
        check_layout_keys(settings.hotkeys.guide_hint, settings.hotkeys.zone_layout)?;
    }
    build_tables_for(settings, game, scope, resolve).map(|_| ())
}

fn validate_for_game(
    pending: &Settings,
    game: Game,
    scope: BindingScope<'_>,
    last_edited: Option<SettingKey>,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Vec<FieldError> {
    use SettingKey::*;

    let mut errors = Vec::new();
    for key in [RuneNinjaFontSize, StashNinjaFontSize] {
        if let Some(message) = key.price_font_size_error(key.number(pending)) {
            errors.push(FieldError {
                key: Some(key),
                message,
                warning: false,
            });
        }
    }
    for key in [LayoutScale, HintScale] {
        if !valid_picture_scale(key.number(pending)) {
            errors.push(FieldError {
                key: Some(key),
                message: SCALE_ERROR.into(),
                warning: false,
            });
        }
    }
    for (key, range) in NUMBER_RANGES {
        if let Some(message) = range_error(key.number(pending), range) {
            errors.push(FieldError {
                key: Some(*key),
                message,
                warning: false,
            });
        }
    }
    if let Err(error) = check_game_executables(pending) {
        errors.push(FieldError {
            key: Some(GameExeNames),
            message: error.to_string(),
            warning: false,
        });
    }
    if let Err(message) = pending.normalized_chat_commands() {
        errors.push(FieldError {
            key: Some(ChatMacroGroups),
            message: message.into(),
            warning: false,
        });
    }
    match build_shared_tables(pending, game, scope, resolve) {
        Err(error @ BindingError::Resolve { setting, .. }) => {
            let key = binding_key(setting);
            errors.push(FieldError {
                key,
                message: if key.is_some() {
                    UNRESOLVED_KEY_MESSAGE.into()
                } else {
                    BindingSaveMessage(&error, pending.game).to_string()
                },
                warning: false,
            });
        }
        Err(error @ BindingError::Conflict { first, second }) => {
            let first_key = binding_key(first);
            let second_key = binding_key(second);
            if first_key.is_none() && second_key.is_none() {
                errors.push(FieldError {
                    key: None,
                    message: BindingSaveMessage(&error, pending.game).to_string(),
                    warning: false,
                });
            } else if first_key.is_some() && first_key == second_key {
                let first_label = pending.binding_label(first);
                let second_label = pending.binding_label(second);
                errors.push(FieldError {
                    key: first_key,
                    message: format!(
                        "{} {}에 같은 키가 지정되어 있습니다",
                        with_gwa(&first_label),
                        second_label
                    ),
                    warning: false,
                });
            } else {
                let edited_key = last_edited
                    .filter(|edited| first_key == Some(*edited) || second_key == Some(*edited));
                for (key, own, other) in [(first_key, first, second), (second_key, second, first)] {
                    if let Some(key) =
                        key.filter(|key| edited_key.is_none_or(|edited| edited == *key))
                    {
                        let other_label = pending.binding_label(other);
                        let mut message = format!("{} 같은 키입니다", with_gwa(&other_label));
                        // 그룹 오류는 페이지에 모여 보이므로 어느 그룹인지 적는다.
                        if chat_group_setting_index(own).is_some() {
                            message = format!("{}: {message}", pending.binding_label(own));
                        }
                        errors.push(FieldError {
                            key: Some(key),
                            message,
                            warning: false,
                        });
                    }
                }
            }
        }
        Ok(_) => {}
    }
    errors
}

impl fmt::Display for BindingSaveMessage<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            BindingError::Resolve { setting, .. } => {
                write!(
                    f,
                    "{}: {UNRESOLVED_KEY_MESSAGE}",
                    binding_label(setting, self.1)
                )
            }
            BindingError::Conflict { first, second } => {
                write!(
                    f,
                    "{} {}에 같은 키가 지정되어 있습니다",
                    with_gwa(binding_label(first, self.1)),
                    binding_label(second, self.1)
                )
            }
        }
    }
}
