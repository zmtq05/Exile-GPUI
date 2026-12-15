use std::ops::RangeInclusive;

use exile_core::settings::{
    COPY_WAIT_MS_RANGE, Hotkey, Hotkeys, LONG_PRESS_MS_RANGE, LOOKAHEAD_STEPS_RANGE,
    PASTE_DELAY_MS_RANGE, SettingKey, Settings, TOLERANCE_RANGE, WHEEL_THROTTLE_MS_RANGE,
};
use gpui::{Context, Div, SharedString, Window, div, prelude::*};

use super::{SettingsSection, SettingsWindow};
use crate::ui::theme::{self, ButtonKind, Theme};

use SettingKey::*;

mod apply;
mod chat_macro_rows;
mod datapack_row;
mod focus;
mod map_info_rows;
mod reorder;
mod rows;
mod search;
mod state;

pub(super) use self::{focus::PendingInputFocus, search::SearchEdits, state::SettingsEdits};

type PathField = (SettingKey, &'static str, Option<&'static str>);
const GUIDE_PATH: PathField = (GuideDir, "가이드 폴더", Some("자동"));
const CLIENT_PATHS: [PathField; 3] = [
    (LogFile, "로그 파일", Some("자동")),
    (GameDir, "게임 폴더", Some("자동")),
    (DatapackDir, "데이터 팩", Some("자동")),
];
const PATHS: [PathField; 4] = [
    CLIENT_PATHS[0],
    CLIENT_PATHS[1],
    CLIENT_PATHS[2],
    GUIDE_PATH,
];
const GAME_EXE_NAMES_LABEL: &str = "실행 파일";
const FAST_TRAVEL_LABEL: &str = "이동 목적지";
const CUSTOM_MACRO_LABEL: &str = "사용자 명령";

struct NumberField {
    key: SettingKey,
    label: &'static str,
    range: RangeInclusive<u32>,
    step: i32,
    value: fn(&Settings) -> u32,
}

const TIMINGS: [NumberField; 6] = [
    NumberField {
        key: OmniLongPressMs,
        label: "Omni 키 길게",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.omni_long_press_ms,
    },
    NumberField {
        key: GuideHintHoldMs,
        label: "그림 힌트 길게 누르기",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.guide_hint_hold_ms,
    },
    NumberField {
        key: LongPressMs,
        label: "단계 키 길게",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.long_press_ms,
    },
    NumberField {
        key: CopyWaitMs,
        label: "복사 대기",
        range: COPY_WAIT_MS_RANGE,
        step: 10,
        value: |s| s.timing.copy_wait_ms,
    },
    NumberField {
        key: PasteDelayMs,
        label: "붙여넣기 간격",
        range: PASTE_DELAY_MS_RANGE,
        step: 10,
        value: |s| s.timing.paste_delay_ms,
    },
    NumberField {
        key: WheelThrottleMs,
        label: "휠 간격",
        range: WHEEL_THROTTLE_MS_RANGE,
        step: 10,
        value: |s| s.timing.wheel_throttle_ms,
    },
];

const LOOKAHEAD: NumberField = NumberField {
    key: LookaheadSteps,
    label: "앞보기",
    range: LOOKAHEAD_STEPS_RANGE,
    step: 1,
    value: |s| s.progress.lookahead_steps,
};
const CAPTURE_TOLERANCE: NumberField = NumberField {
    key: Tolerance,
    label: "감지 오차 (0~255)",
    range: TOLERANCE_RANGE,
    step: 1,
    value: |s| s.capture.tolerance,
};

const MAP_THRESHOLDS: [NumberField; 3] = [
    NumberField {
        key: MapInfoMinQuantity,
        label: "수량",
        range: exile_core::settings::MAP_ROLL_THRESHOLD_RANGE,
        step: 5,
        value: |s| s.map_info.min_quantity,
    },
    NumberField {
        key: MapInfoMinRarity,
        label: "희귀도",
        range: exile_core::settings::MAP_ROLL_THRESHOLD_RANGE,
        step: 5,
        value: |s| s.map_info.min_rarity,
    },
    NumberField {
        key: MapInfoMinPackSize,
        label: "무리 규모",
        range: exile_core::settings::MAP_ROLL_THRESHOLD_RANGE,
        step: 5,
        value: |s| s.map_info.min_pack_size,
    },
];
const OTHER_NUMBERS: [NumberField; 5] = {
    let [q, r, p] = MAP_THRESHOLDS;
    [LOOKAHEAD, CAPTURE_TOLERANCE, q, r, p]
};

type HotkeyField = (SettingKey, fn(&Hotkeys) -> Option<Hotkey>);
const COMMON_HOTKEYS: [HotkeyField; 2] = [
    (Omni, |keys| Some(keys.omni)),
    (ToggleSettings, |keys| keys.toggle_settings),
];
const GUIDE_HOTKEYS: [HotkeyField; 7] = [
    (GuidePrev, |keys| Some(keys.guide_prev)),
    (GuideNext, |keys| Some(keys.guide_next)),
    (ToggleGuide, |keys| keys.toggle_guide),
    (ToggleGuideSelect, |keys| keys.toggle_guide_select),
    (GamePassiveTree, |keys| Some(keys.game_passive_tree)),
    (GuideHint, |keys| keys.guide_hint),
    (ZoneLayout, |keys| keys.zone_layout),
];
const DEBUG_FLAGS: [(SettingKey, &str); 2] =
    [(Panel, "디버그 패널"), (ForceRedraw, "이벤트별 화면 갱신")];
const SAVE_FAILED_CAPTURE_LABEL: &str = "실패 캡처 저장";
struct SettingHint(&'static str);

impl gpui::Render for SettingHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        theme::panel(theme, scale)
            .bg(theme::SETTINGS_CHROME)
            .border_color(theme::SETTINGS_CONTROL_BORDER)
            .max_w(theme.px(280., scale))
            .child(crate::ui::keep_all::keep_all(self.0))
    }
}

impl SettingsWindow {
    pub(crate) fn guide_hint_hold_ms(&self) -> u32 {
        self.edits.pending.pending().timing.guide_hint_hold_ms
    }

    pub(super) fn feature_is_off(&self, section: SettingsSection) -> bool {
        let settings = self.edits.pending.pending();
        match section {
            SettingsSection::Guide => !settings.guide.enabled,
            SettingsSection::MapInfo => !settings.map_info.enabled,
            SettingsSection::MapTracker => !settings.map_tracker.enabled,
            SettingsSection::CheatSheets => !settings.cheatsheets.enabled,
            SettingsSection::Qol => !settings.qol.notepad_enabled && !settings.qol.alarm_enabled,
            SettingsSection::Anoints => !settings.anoints.enabled,
            SettingsSection::ChatMacros => !settings.chat_macros.enabled,
            _ => false,
        }
    }

    pub(super) fn setting_label(&self, label: &'static str, help: Option<&'static str>) -> Div {
        let row = div().min_w_0();
        if let Some(help) = help {
            row.child(
                div()
                    .id(label)
                    .child(label)
                    .tooltip(move |_, cx| cx.new(|_| SettingHint(help)).into()),
            )
        } else {
            row.child(label)
        }
    }
}

fn button_kind(enabled: bool, primary: bool) -> ButtonKind {
    if !enabled {
        ButtonKind::Disabled
    } else if primary {
        ButtonKind::Primary
    } else {
        ButtonKind::Normal
    }
}

pub(super) fn issue(message: SharedString, warning: bool) -> Div {
    div()
        .min_w_0()
        .text_color(if warning {
            theme::WARNING
        } else {
            theme::SETTINGS_ERROR
        })
        .child(message)
}
