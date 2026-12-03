use std::ops::RangeInclusive;

use exile_core::settings::{
    COPY_WAIT_MS_RANGE, LONG_PRESS_MS_RANGE, LOOKAHEAD_STEPS_RANGE, PASTE_DELAY_MS_RANGE,
    SettingKey, Settings, TOLERANCE_RANGE, WHEEL_THROTTLE_MS_RANGE, binding_label,
};
use gpui::{Context, Div, SharedString, Window, div, prelude::*};

use super::{ERROR_TEXT, SettingsSection, SettingsWindow};
use crate::ui::theme::{self, ButtonKind, Theme};

use SettingKey::*;

mod apply;
mod focus;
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

const TIMINGS: [NumberField; 5] = [
    NumberField {
        key: OmniLongPressMs,
        label: "omni 키 길게",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.omni_long_press_ms,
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
    label: "감지 오차",
    range: TOLERANCE_RANGE,
    step: 1,
    value: |s| s.capture.tolerance,
};
const OTHER_NUMBERS: [NumberField; 2] = [LOOKAHEAD, CAPTURE_TOLERANCE];

const HOTKEYS: [SettingKey; 13] = [
    GuidePrev,
    GuideNext,
    GuideHint,
    Omni,
    Universal,
    ToggleGuide,
    ToggleGuideSelect,
    ToggleSettings,
    ToggleDebug,
    ToggleCheatSheet,
    ToggleMapTracker,
    FastTravel,
    CustomMacros,
];
const DEBUG_FLAGS: [(SettingKey, &str); 2] =
    [(Panel, "디버그 패널"), (ForceRedraw, "강제 다시 그리기")];
const SAVE_FAILED_CAPTURE_LABEL: &str = "실패 캡처 저장";

pub(super) fn measure_labels(
    section: SettingsSection,
    theme: &Theme,
    scale: f32,
    window: &Window,
) -> gpui::Pixels {
    let font = gpui::font(theme.font_family.clone());
    let font_size = theme.px(theme::FONT_SIZE, scale);
    let width = |label: &'static str| {
        let run = gpui::TextRun {
            len: label.len(),
            font: font.clone(),
            color: gpui::white(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .layout_line(label, font_size, &[run], None)
            .width
    };
    let widest = match section {
        SettingsSection::General => ["글꼴", "글자 크기", binding_label(MapInfoEnabled.name())]
            .into_iter()
            .chain(DEBUG_FLAGS.map(|(_, label)| label))
            .map(width)
            .fold(gpui::px(0.), gpui::Pixels::max),
        SettingsSection::Client => CLIENT_PATHS
            .iter()
            .map(|&(_, label, _)| label)
            .chain([GAME_EXE_NAMES_LABEL])
            .map(width)
            .fold(gpui::px(0.), gpui::Pixels::max),
        SettingsSection::Hotkeys => HOTKEYS
            .into_iter()
            .chain([GamePassiveTree])
            .map(|key| width(binding_label(key.name())))
            .chain(TIMINGS.iter().map(|field| width(field.label)))
            .chain([width(FAST_TRAVEL_LABEL), width(CUSTOM_MACRO_LABEL)])
            .fold(gpui::px(0.), gpui::Pixels::max),
        SettingsSection::ScreenChecks => {
            width(CAPTURE_TOLERANCE.label).max(width(SAVE_FAILED_CAPTURE_LABEL))
        }
        SettingsSection::Guide => width("자동 숨김")
            .max(width(LOOKAHEAD.label))
            .max(width(GUIDE_PATH.1)),
        SettingsSection::SearchStrings => ["목록 id", "이름", "값", "시작", "최소", "최대"]
            .into_iter()
            .map(width)
            .fold(gpui::px(0.), gpui::Pixels::max),
    };
    gpui::px(f32::from(widest).ceil()) + theme.px(9., scale)
}

struct SettingHint(&'static str);

impl gpui::Render for SettingHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        theme::panel(theme, scale)
            .bg(gpui::rgb(0x202020))
            .max_w(theme.px(280., scale))
            .text_color(gpui::white())
            .child(self.0)
    }
}

impl SettingsWindow {
    pub(super) fn setting_label(
        &self,
        label: &'static str,
        help: Option<&'static str>,
        scale: f32,
        theme: &Theme,
    ) -> Div {
        let row = div()
            .w(self.label_width)
            .flex_shrink_0()
            .pr(theme.px(9., scale));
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

fn issue(message: SharedString, warning: bool) -> Div {
    div()
        .min_w_0()
        .text_color(if warning {
            theme::WARNING
        } else {
            gpui::rgb(ERROR_TEXT)
        })
        .child(message)
}
