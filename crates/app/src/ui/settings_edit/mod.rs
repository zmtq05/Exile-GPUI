use std::ops::RangeInclusive;

use exile_core::game::Game;
use exile_core::settings::{
    COPY_WAIT_MS_RANGE, Feature, LONG_PRESS_MS_RANGE, LOOKAHEAD_STEPS_RANGE, PASTE_DELAY_MS_RANGE,
    SettingKey, TOLERANCE_RANGE, WHEEL_THROTTLE_MS_RANGE,
};
use gpui::{
    Context, Div, SharedString, Stateful, Window, canvas, div, fill, point, prelude::*, size,
};

use super::{SettingsSection, SettingsWindow};
use crate::ui::theme::{self, Theme};
use crate::ui::widgets::{self, ButtonKind};

use SettingKey::*;

mod apply;
mod chat_macro_rows;
mod datapack_row;
mod focus;
mod hotkey_rows;
mod map_info_rows;
mod omni_guide;
mod preset_bar;
mod prices;
mod reorder;
mod rows;
mod rune_ninja;
mod stash_ninja;
mod stash_tabs;
pub(super) use prices::PriceLeagues;
pub(super) use rune_ninja::RunePage;
pub(super) use stash_tabs::StashTabs;
mod search;
mod state;

pub(super) use self::{
    apply::key_section,
    chat_macro_rows::chat_group_title,
    preset_bar::{PresetDraft, PresetKind},
    reorder::move_item,
    search::{
        Action as SearchAction, Edit as SearchEdit, RowAction, SEARCH_COLUMN_GAP,
        SEARCH_TREE_WIDTH, SearchEdits, SearchPageNotice, SearchTarget,
    },
    state::SettingsEdits,
};

type PathField = (SettingKey, &'static str, Option<&'static str>);
const GUIDE_PATH: PathField = (GuideDir, "사용자 가이드 폴더", Some("자동"));
const PACK_PATH: PathField = (DatapackDir, "데이터 팩", Some("자동"));
const CLIENT_PATHS: [PathField; 2] = [
    (GameDir, "게임 폴더", Some("자동")),
    (LogFile, "로그 파일", Some("자동")),
];
const PATHS: [PathField; 4] = [PACK_PATH, GUIDE_PATH, CLIENT_PATHS[0], CLIENT_PATHS[1]];
const GAME_EXE_NAMES_LABEL: &str = "실행 파일";

struct NumberField {
    key: SettingKey,
    label: &'static str,
    range: RangeInclusive<u32>,
    step: i32,
}

const HOLD_TIMES: [NumberField; 3] = [
    NumberField {
        key: OmniLongPressMs,
        label: "만능 키 길게 누르기 (ms)",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
    },
    NumberField {
        key: GuideHintHoldMs,
        label: "모아 보기 (ms)",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
    },
    NumberField {
        key: LongPressMs,
        label: "단계 키 길게 누르기 (ms)",
        range: LONG_PRESS_MS_RANGE,
        step: 10,
    },
];

const TIMINGS: [NumberField; 3] = [
    NumberField {
        key: CopyWaitMs,
        label: "복사 대기 (ms)",
        range: COPY_WAIT_MS_RANGE,
        step: 10,
    },
    NumberField {
        key: PasteDelayMs,
        label: "붙여넣기 간격 (ms)",
        range: PASTE_DELAY_MS_RANGE,
        step: 10,
    },
    NumberField {
        key: WheelThrottleMs,
        label: "휠 간격 (ms)",
        range: WHEEL_THROTTLE_MS_RANGE,
        step: 10,
    },
];

const LOOKAHEAD: NumberField = NumberField {
    key: LookaheadSteps,
    label: "자동 진행 확인 범위",
    range: LOOKAHEAD_STEPS_RANGE,
    step: 1,
};
const CAPTURE_TOLERANCE: NumberField = NumberField {
    key: Tolerance,
    label: "감지 오차 (0~255)",
    range: TOLERANCE_RANGE,
    step: 1,
};

const MAP_THRESHOLDS: [NumberField; 3] = [
    NumberField {
        key: MapInfoMinQuantity,
        label: "수량",
        range: exile_core::settings::MAP_ROLL_THRESHOLD_RANGE,
        step: 5,
    },
    NumberField {
        key: MapInfoMinRarity,
        label: "희귀도",
        range: exile_core::settings::MAP_ROLL_THRESHOLD_RANGE,
        step: 5,
    },
    NumberField {
        key: MapInfoMinPackSize,
        label: "무리 규모",
        range: exile_core::settings::MAP_ROLL_THRESHOLD_RANGE,
        step: 5,
    },
];
const RUNE_FONT: NumberField = NumberField {
    key: RuneNinjaFontSize,
    label: "가격 글자 크기 (px)",
    range: 10..=48,
    step: 1,
};
/// 0이면 앱 글자 크기를 따른다. 단추로 0에서 올리면 8이 된다.
const STASH_FONT: NumberField = NumberField {
    key: StashNinjaFontSize,
    label: "글자 크기 (px, 0이면 앱 글자 크기)",
    range: 8..=48,
    step: 1,
};
const MAP_EVENT_SECS: NumberField = NumberField {
    key: MapEventNoticeSecs,
    label: "알림 표시 시간 (초)",
    range: exile_core::settings::MAP_EVENT_NOTICE_SECS_RANGE,
    step: 1,
};
const OTHER_NUMBERS: [NumberField; 8] = {
    let [q, r, p] = MAP_THRESHOLDS;
    [
        LOOKAHEAD,
        CAPTURE_TOLERANCE,
        q,
        r,
        p,
        RUNE_FONT,
        STASH_FONT,
        MAP_EVENT_SECS,
    ]
};

/// `단축키` 화면의 첫 구역 `앱`. 어느 한 기능에 속하지 않는 키다.
pub(super) const APP_HOTKEYS: [SettingKey; 4] = [Omni, MenuWidget, GuideHint, ToggleSettings];
const GUIDE_HOTKEYS: [SettingKey; 7] = [
    GuidePrev,
    GuideNext,
    ToggleGuide,
    ToggleGuideSelect,
    GamePassiveTree,
    GuideHint,
    ZoneLayout,
];
const DEBUG_FLAGS: [(SettingKey, &str); 2] = [
    (Panel, crate::copy::feature::DEBUG_PANEL),
    (ForceRedraw, "이벤트별 화면 갱신"),
];
const SAVE_FAILED_CAPTURE_LABEL: &str = "실패 캡처 저장";
#[derive(Clone, Copy)]
enum SettingHint {
    Text(&'static str),
    Keys(&'static [&'static [crate::copy::hotkey::HintPart<'static>]]),
}

impl gpui::Render for SettingHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let panel = widgets::panel(theme, scale)
            .font(theme.font())
            .debug_selector(|| "settings-hint".into())
            .bg(theme.colors.settings_chrome)
            .border_color(theme.colors.line_strong);
        let max_width = theme.px(280., scale);
        let text = match self {
            Self::Text(text) => crate::ui::keep_all::keep_all(text),
            Self::Keys(rows) => {
                return panel
                    .w(max_width)
                    .flex()
                    .flex_col()
                    .gap(theme.px(6., scale))
                    .children(rows.iter().enumerate().map(|(i, line)| {
                        widgets::key_hint(("settings-hint-row", i), line, theme, scale)
                            .text_color(theme.colors.text)
                    }));
            }
        };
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
        // GPUI lays tooltips out at min-content width, where text measures as one line. With only
        // a max width the box keeps that height, so wrapped text needs a definite width.
        let wraps = text_width > max_width - theme.px(theme::PADDING * 2., scale);
        panel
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
        .h(theme::border_width(scale))
        .text_color(theme.colors.line_strong)
        .group_hover(group, |style| style.text_color(theme.colors.muted_text))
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

    pub(in crate::ui) fn game(&self) -> Game {
        self.edits.pending.game()
    }

    pub(super) fn feature_on(&self, feature: Feature) -> bool {
        feature.is_on_for(self.edits.pending.pending(), self.edits.pending.game())
    }

    /// 화면 제목 줄에 놓는 주 스위치. PoE1에는 룬형성 시세가 없다.
    pub(super) fn main_switch(&self, section: SettingsSection) -> Option<SettingKey> {
        Self::section_switch(section, self.game())
    }

    pub(super) fn section_switch(section: SettingsSection, game: Game) -> Option<SettingKey> {
        match section {
            SettingsSection::Guide => Some(GuideEnabled),
            SettingsSection::MapInfo => Some(MapInfoEnabled),
            SettingsSection::MapTracker => Some(MapTrackerEnabled),
            SettingsSection::MapEvents => Some(MapEventsEnabled),
            SettingsSection::CheatSheets => Some(CheatSheetsEnabled),
            SettingsSection::Memo => Some(NotepadEnabled),
            SettingsSection::Alarm => Some(AlarmEnabled),
            SettingsSection::RuneNinja => {
                super::finder_routes::shown_in_game(game, RuneNinjaEnabled)
                    .then_some(RuneNinjaEnabled)
            }
            SettingsSection::StashNinja => Some(StashNinjaEnabled),
            SettingsSection::Anoints => Some(AnointsEnabled),
            SettingsSection::ChatMacros => Some(ChatMacrosEnabled),
            SettingsSection::SearchStrings => Some(SearchStringsEnabled),
            SettingsSection::General
            | SettingsSection::Hotkeys
            | SettingsSection::Advanced
            | SettingsSection::Windows => None,
        }
    }

    pub(super) fn feature_is_off(&self, section: SettingsSection) -> bool {
        match section {
            SettingsSection::Guide => !self.feature_on(Feature::Guide),
            SettingsSection::MapInfo => !self.feature_on(Feature::MapInfo),
            SettingsSection::MapTracker => !self.feature_on(Feature::MapTracker),
            SettingsSection::MapEvents => !self.feature_on(Feature::MapEvents),
            SettingsSection::CheatSheets => !self.feature_on(Feature::CheatSheets),
            SettingsSection::Memo => !self.feature_on(Feature::Notepad),
            SettingsSection::Alarm => !self.feature_on(Feature::Alarm),
            SettingsSection::RuneNinja => !self.feature_on(Feature::RuneNinja),
            SettingsSection::StashNinja => !self.feature_on(Feature::StashNinja),
            SettingsSection::Anoints => !self.feature_on(Feature::Anoints),
            SettingsSection::ChatMacros => !self.feature_on(Feature::ChatMacros),
            SettingsSection::SearchStrings => !self.feature_on(Feature::SearchStrings),
            SettingsSection::General
            | SettingsSection::Hotkeys
            | SettingsSection::Advanced
            | SettingsSection::Windows => false,
        }
    }

    pub(super) fn setting_label(
        &self,
        label: &'static str,
        help: Option<&'static str>,
        theme: &Theme,
        scale: f32,
    ) -> Div {
        setting_label(label, help, theme, scale)
    }
}

pub(in crate::ui) fn plain_setting_label(label: &'static str, help: Option<&'static str>) -> Div {
    div()
        .flex()
        .min_w_0()
        .child(
            div()
                .id(label)
                .child(label)
                .when_some(help, |label_view, help| {
                    with_help(label_view, help)
                        .debug_selector(move || format!("settings-help-{label}"))
                }),
        )
}

pub(in crate::ui) fn setting_label(
    label: &'static str,
    help: Option<&'static str>,
    theme: &Theme,
    scale: f32,
) -> Div {
    hint_label(label, label, help.map(SettingHint::Text), theme, scale)
}

fn hint_label(
    label: &'static str,
    content: impl IntoElement,
    hint: Option<SettingHint>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let row = div().min_w_0();
    if let Some(hint) = hint {
        row.flex().child(
            div()
                .id(label)
                .debug_selector(move || format!("settings-help-{label}"))
                .group(label)
                .relative()
                .pb(theme::border_width(scale))
                .child(content)
                .child(dashed_underline(label, theme, scale))
                .tooltip(move |_, cx| cx.new(|_| hint).into()),
        )
    } else {
        row.child(content)
    }
}

/// 이름이 없는 줄에서는 그 줄의 단추가 설명을 보인다.
pub(super) fn with_help(button: Stateful<Div>, help: &'static str) -> Stateful<Div> {
    button.tooltip(move |_, cx| cx.new(|_| SettingHint::Text(help)).into())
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

pub(super) fn issue(theme: &Theme, message: SharedString, warning: bool) -> Div {
    widgets::sentence(message.as_ref())
        .min_w_0()
        .text_color(if warning {
            theme.colors.warning_text
        } else {
            theme.colors.danger_text
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warning_issue_uses_warning_text_color() {
        let theme = Theme::new(theme::FONT_FAMILY.into(), &Default::default());
        let mut warning = issue(&theme, "주의".into(), true);
        assert_eq!(
            warning.style().text.color,
            Some(theme.colors.warning_text.into())
        );
    }

    #[test]
    fn hideout_help_counts_from_detection_and_uses_the_event_delay() {
        let delay = exile_core::map_events::HIDEOUT_DELAY_SECS;
        let help = rows::value_help(MapEventHideout, Game::Poe1).unwrap();
        assert!(help.contains(&format!("은신처 감지 {delay}초 뒤")));
        assert!(help.contains("같은 맵"));
    }

    #[test]
    fn quick_note_says_that_keypad_digits_need_num_lock() {
        let help = rows::value_help(QuickNote, Game::Poe1).unwrap();
        assert!(help.contains("숫자패드의 숫자와 소수점은 Num Lock을 켜야 입력"));
        assert!(help.contains("꺼져 있으면 게임에 전달됩니다"));
        assert!(!help.contains("글쇠는 게임에 가지 않습니다"));
    }

    #[test]
    fn sticky_note_shortcut_shows_or_hides_pinned_notes() {
        let help = rows::value_help(ToggleNotepad, Game::Poe1).unwrap();
        assert!(help.contains("고정한 스티커 메모"));
        assert!(help.contains("보여 주거나 숨깁니다"));
        assert!(help.contains("탭을 우클릭"));
        assert!(help.contains(crate::copy::menu::PIN_NOTE));
        assert!(!help.contains("고정하거나 해제합니다"));
    }

    #[test]
    fn map_recall_names_the_item_for_each_game() {
        for (game, item, other) in [
            (Game::Poe1, "지도", "경로석"),
            (Game::Poe2, "경로석", "지도"),
        ] {
            for text in [
                rows::value_help(MapInfoRecall, game).unwrap(),
                rows::value_help(HoldViewMapInfo, game).unwrap(),
                crate::copy::notice::no_map_info(game),
                crate::copy::notice::map_summary_label(game),
            ] {
                assert!(text.contains(item) && !text.contains(other), "{text}");
            }
        }
    }

    #[test]
    fn copy_wait_help_explains_timeout_and_immediate_read() {
        for game in Game::ALL {
            let help = rows::value_help(CopyWaitMs, game).unwrap();
            assert!(help.contains("클립보드 변경"));
            assert!(help.contains("읽기 재시도"));
            assert!(help.contains("합친 최대 시간"));
            assert!(help.contains("복사되면 바로 읽습니다"));
        }
    }

    #[test]
    fn lookahead_help_explains_continuations_towns_and_zero() {
        for game in Game::ALL {
            let help = rows::value_help(LookaheadSteps, game).unwrap();
            assert!(help.contains("몇 페이지까지"));
            assert!(help.contains("들어간 지역을 찾"));
            assert!(help.contains("현재 지역이 이어지는 페이지는 세지 않습니다"));
            assert!(help.contains("마을은 바로 다음 페이지"));
            assert!(help.contains("현재 지역이 끝난 직후의 페이지에서만"));
            assert!(help.contains("0이면 자동 진행을 끕니다"));
        }
    }

    #[test]
    fn essence_help_names_what_each_game_shows() {
        let help = |game| rows::value_help(CheatSheetsEssenceTooltip, game).unwrap();
        // 길게 눌러 여는 효과 표는 PoE1에만, 합금은 PoE2에만 있다.
        assert!(help(Game::Poe1).contains("효과 표"));
        assert!(!help(Game::Poe1).contains("합금"));
        assert!(help(Game::Poe2).contains("합금"));
        assert!(!help(Game::Poe2).contains("효과 표"));
    }
}
