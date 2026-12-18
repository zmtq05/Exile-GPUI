use std::ops::RangeInclusive;

use exile_core::settings::{
    COPY_WAIT_MS_RANGE, Hotkey, Hotkeys, LONG_PRESS_MS_RANGE, LOOKAHEAD_STEPS_RANGE,
    PASTE_DELAY_MS_RANGE, SettingKey, Settings, TOLERANCE_RANGE, WHEEL_THROTTLE_MS_RANGE,
};
use gpui::{Context, Div, SharedString, Window, canvas, div, fill, point, prelude::*, size};

use super::{SettingsSection, SettingsWindow};
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{self, ButtonKind};

use SettingKey::*;

mod apply;
mod chat_macro_rows;
mod datapack_row;
mod focus;
mod map_info_rows;
mod preset_bar;
mod reorder;
mod rows;
mod rune_ninja;
mod stash_ninja;
pub(super) use rune_ninja::RunePage;
pub(super) use stash_ninja::StashPage;
mod search;
mod state;

pub(super) use self::{
    focus::{InputPress, PendingInputFocus},
    preset_bar::{DraftMode, PresetDraft, PresetKind},
    reorder::move_item,
    search::{Action as SearchAction, SearchEdits, SearchTarget},
    state::SettingsEdits,
};

type PathField = (SettingKey, &'static str, Option<&'static str>);
const GUIDE_PATH: PathField = (GuideDir, "사용자 가이드 폴더", Some("자동"));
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
        label: "Omni 키 길게 (ms)",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.omni_long_press_ms,
    },
    NumberField {
        key: GuideHintHoldMs,
        label: "그림 힌트 길게 누르기 (ms)",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.guide_hint_hold_ms,
    },
    NumberField {
        key: LongPressMs,
        label: "단계 키 길게 (ms)",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
        value: |s| s.timing.long_press_ms,
    },
    NumberField {
        key: CopyWaitMs,
        label: "복사 대기 (ms)",
        range: COPY_WAIT_MS_RANGE,
        step: 10,
        value: |s| s.timing.copy_wait_ms,
    },
    NumberField {
        key: PasteDelayMs,
        label: "붙여넣기 간격 (ms)",
        range: PASTE_DELAY_MS_RANGE,
        step: 10,
        value: |s| s.timing.paste_delay_ms,
    },
    NumberField {
        key: WheelThrottleMs,
        label: "휠 간격 (ms)",
        range: WHEEL_THROTTLE_MS_RANGE,
        step: 10,
        value: |s| s.timing.wheel_throttle_ms,
    },
];

const LOOKAHEAD: NumberField = NumberField {
    key: LookaheadSteps,
    label: "자동 진행 확인 범위",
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
const RUNE_FONT: NumberField = NumberField {
    key: RuneNinjaFontSize,
    label: "가격 글자 크기 (px)",
    range: 10..=48,
    step: 1,
    value: |s| s.rune_ninja.font_size,
};
/// 0이면 앱 글자 크기를 따른다. 단추로 0에서 올리면 8이 된다.
const STASH_FONT: NumberField = NumberField {
    key: StashNinjaFontSize,
    label: "글자 크기 (px, 0이면 앱 글자 크기)",
    range: 8..=48,
    step: 1,
    value: |s| s.stash_ninja.font_size,
};
const OTHER_NUMBERS: [NumberField; 7] = {
    let [q, r, p] = MAP_THRESHOLDS;
    [LOOKAHEAD, CAPTURE_TOLERANCE, q, r, p, RUNE_FONT, STASH_FONT]
};

type HotkeyField = (SettingKey, fn(&Hotkeys) -> Option<Hotkey>);
const COMMON_HOTKEYS: [HotkeyField; 3] = [
    (Omni, |keys| Some(keys.omni)),
    (ToggleSettings, |keys| keys.toggle_settings),
    (MenuWidget, |keys| keys.menu_widget),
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
        let text = crate::ui::keep_all::keep_all(self.0);
        let mut style = window.text_style();
        style.font_family = theme.font_family.clone();
        let text_width = window
            .text_system()
            .shape_line(
                text.clone(),
                theme.px(theme::FONT_SIZE, scale),
                &[style.to_run(text.len())],
                None,
            )
            .width;
        let max_width = theme.px(280., scale);
        // GPUI lays tooltips out at min-content width, where text measures as one line. With only
        // a max width the box keeps that height, so wrapped text needs a definite width.
        let wraps = text_width > max_width - theme.px(theme::PADDING * 2., scale);
        widgets::panel(theme, scale)
            .debug_selector(|| "settings-hint".into())
            .bg(theme::SETTINGS_CHROME)
            .border_color(theme::SETTINGS_CONTROL_BORDER)
            .map(|panel| {
                if wraps {
                    panel.w(max_width)
                } else {
                    panel.whitespace_nowrap()
                }
            })
            .child(text)
    }
}

/// Path of Exile marks words that have a tooltip this way. `border_dashed` at 1px draws 2px
/// dashes that read as dots.
fn dashed_underline(group: &'static str, theme: &Theme, scale: f32) -> Div {
    let (dash, gap) = (theme.px(5., scale), theme.px(3., scale));
    div()
        .absolute()
        .left_0()
        .bottom_0()
        .w_full()
        .h(theme::px(theme::BORDER_WIDTH, scale))
        .text_color(theme::SETTINGS_CONTROL_BORDER)
        .group_hover(group, |style| style.text_color(theme::SETTINGS_LABEL))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let color = window.text_style().color;
                    let (dash, gap) = (window.pixel_snap(dash), window.pixel_snap(gap));
                    let mut x = bounds.left();
                    while x < bounds.right() {
                        let width = dash.min(bounds.right() - x);
                        window.paint_quad(fill(
                            gpui::Bounds::new(
                                point(x, bounds.top()),
                                size(width, bounds.size.height),
                            ),
                            color,
                        ));
                        x += dash + gap;
                    }
                },
            )
            .size_full(),
        )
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
            SettingsSection::RuneNinja => !settings.rune_ninja.enabled,
            SettingsSection::StashNinja => !settings.stash_ninja.enabled,
            SettingsSection::Anoints => !settings.anoints.enabled,
            SettingsSection::ChatMacros => !settings.chat_macros.enabled,
            _ => false,
        }
    }

    pub(super) fn setting_label(
        &self,
        label: &'static str,
        help: Option<&'static str>,
        theme: &Theme,
        scale: f32,
    ) -> Div {
        let row = div().min_w_0();
        if let Some(help) = help {
            row.flex().child(
                div()
                    .id(label)
                    .debug_selector(move || format!("settings-help-{label}"))
                    .group(label)
                    .relative()
                    .pb(theme::px(theme::BORDER_WIDTH, scale))
                    .child(label)
                    .child(dashed_underline(label, theme, scale))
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
