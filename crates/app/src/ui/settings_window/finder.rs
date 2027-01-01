use exile_core::{
    game::Game,
    settings::{Hotkey, KeyName, Modifiers, OverlayFontSizes, OverlayOpacities, SettingKey},
    typed_text::contains_composed,
};
use gpui::{
    App, Context, Div, Entity, Focusable, ScrollHandle, Subscription, Window, div, point,
    prelude::*, px,
};

use super::{
    SettingsSection, SettingsWindow,
    finder_routes::{FinderLive, destination},
};
use crate::{
    copy::{display, feature},
    ui::{
        text_input::{TextInput, TextInputEvent},
        theme::{self, Theme},
        widgets::{self, HintInput, Pressable as _},
    },
};

mod aliases;

pub(super) struct Finder {
    pub(super) input: Entity<TextInput>,
    text: String,
    rows: Vec<ResultRow>,
    selected: usize,
    scroll: ScrollHandle,
    _updates: Subscription,
    _submit: Subscription,
}

impl Finder {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsWindow>) -> Self {
        let input = cx.new(|cx| TextInput::new("", cx).frameless());
        // 검색만으로 설정 저장을 예약하지 않도록 창만 다시 그린다.
        let updates = cx.observe_in(&input, window, |this, _, window, cx| {
            this.refresh_finder(cx);
            window.refresh();
        });
        let submit = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &TextInputEvent, window, cx| match event {
                TextInputEvent::Submit => {
                    if this.finder.is_focused(window, cx) {
                        this.refresh_finder(cx);
                        if let Some(row) = this.finder.rows.get(this.finder.selected) {
                            this.open_hit(row.hit, window, cx);
                        }
                    }
                }
            },
        );
        Self {
            input,
            text: String::new(),
            rows: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            _updates: updates,
            _submit: submit,
        }
    }

    pub(super) fn query<'a>(&self, cx: &'a App) -> &'a str {
        self.input.read(cx).text().trim()
    }

    pub(super) fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.input.read(cx).focus_handle(cx), cx);
        self.input.update(cx, |input, cx| input.select_all(cx));
    }

    pub(super) fn clear(&self, cx: &mut App) {
        if !self.input.read(cx).text().is_empty() {
            self.input.update(cx, |input, cx| input.set_text("", cx));
        }
    }
}

#[derive(Clone, Copy)]
enum Hit {
    Section(SettingsSection),
    Live(FinderLive),
    Key(SettingKey),
}

struct ResultRow {
    hit: Hit,
    section: SettingsSection,
    label: &'static str,
    location: gpui::SharedString,
}

impl Hit {
    fn location(self, section: SettingsSection, game: Game) -> gpui::SharedString {
        use FinderLive::*;
        use SettingKey::*;
        let page = section.label(game);
        let group = match self {
            Hit::Section(section) => {
                return if SettingsSection::GROUPS[1].1.contains(&section) {
                    SettingsSection::GROUPS[1].0
                } else {
                    SettingsSection::General.label(game)
                }
                .into();
            }
            Hit::Live(Theme | Font | Size | Opacity | AutoClose | Hold) => return page.into(),
            Hit::Live(GuideFade | CampaignTimer | XpPenalty | ZoneLayouts | LabLayout) => "표시",
            Hit::Live(SlotSwitch) => feature::SLOT,
            Hit::Live(AutoRestart) => "데이터 팩",
            Hit::Key(key) => match key {
                GuideEnabled | MapInfoEnabled | MapTrackerEnabled | MapEventsEnabled
                | CheatSheetsEnabled | NotepadEnabled | AlarmEnabled | RuneNinjaEnabled
                | StashNinjaEnabled | AnointsEnabled | ChatMacrosEnabled | SearchStringsEnabled => {
                    "사용 여부"
                }
                GuideHint | GuidePrev | GuideNext | ZoneLayout | GamePassiveTree | Universal
                | ToggleGuide | ToggleGuideSelect | ToggleCheatSheet | ToggleAnoints
                | ToggleNotepad | QuickNote | ToggleAlarm | ToggleMapTracker | PortalReminder
                | MapInfoRecall | MapInfoRecallHold => "단축키",
                Omni | ToggleSettings | MenuWidget | StashWheel | StashWheelReverse => "앱",
                LongPressMs | OmniLongPressMs | GuideHintHoldMs => "길게 누르는 시간",
                HoldViewGuideHint | HoldViewZoneLayout | HoldViewFadedGuide | HoldViewNotepad
                | HoldViewAlarm | HoldViewMapInfo | HoldViewMapTracker => feature::HOLD_VIEW,
                PricesLeague | PricesLeaguePoe1 | PricesControllerMode => "게임",
                LayoutScale | HintScale => "그림 크기",
                VendorAlert | VendorAlertMaxLevel | LookaheadSteps => "진행",
                MapInfoMinQuantity | MapInfoMinRarity | MapInfoMinPackSize => "기준",
                MapTrackerHideWhenPaused
                | MapTrackerTrackSideAreas
                | MapTrackerUntrackedMechanics => "기록",
                MapEventHideout | MapEventHideoutT1 | MapEventHideoutT2 | MapEventHideoutT3
                | MapEventInfamous | MapEventGraftblood => "알림",
                MapEventNoticeSecs
                | CheatSheetsEssenceTooltip
                | RuneNinjaFontSize
                | RuneNinjaColorHigh
                | RuneNinjaColorStack
                | RuneNinjaColorUnknown
                | StashNinjaFontSize
                | StashNinjaTextColor
                | StashNinjaBackgroundColor
                | StashNinjaBookmarkTextColor
                | StashNinjaBookmarkBackgroundColor => "표시",
                RuneNinjaHoldCtrl
                | RuneNinjaTroubleshoot
                | RuneNinjaOcrLanguage
                | StashNinjaHistory
                | StashNinjaShowExalt => "시세",
                RuneNinjaAutocorrect => "자동 교정",
                StashNinjaOpenBreachTab
                | StashNinjaOpenDeliriumTab
                | StashNinjaOpenRitualTab
                | StashNinjaOpenAbyssTab => "전용 탭",
                ChatMacroGroups => "묶음",
                GameDir | LogFile | GameExeNames => "게임 연결",
                DatapackDir => "데이터 팩",
                GuideDir => "가이드 파일",
                CopyWaitMs | PasteDelayMs | WheelThrottleMs => "입력 간격",
                Tolerance => "화면 감지",
                Panel | ForceRedraw | SaveFailedCaptures | ToggleDebug => feature::DEBUG,
            },
        };
        format!("{page} > {group}").into()
    }
}

fn window_path(query: &str) -> bool {
    let Some((section, key)) = query.rsplit_once('.') else {
        return false;
    };
    let kinds = match section {
        "ui.overlay_font_sizes" => OverlayFontSizes::KINDS,
        "ui.overlay_opacities" => OverlayOpacities::KINDS,
        _ => return false,
    };
    kinds.iter().any(|kind| kind.name() == key)
}

fn matches(game: Game, query: &str) -> Vec<ResultRow> {
    let query = query.to_lowercase();
    let mut hits = Vec::new();
    let mut consider = |hit: Hit, section: SettingsSection, label: &'static str, paths: &[&str]| {
        let location = hit.location(section, game);
        let label_lower = label.to_lowercase();
        let former = aliases::former_label(&label_lower);
        let alias = former.as_deref();
        let rank = if query == label_lower
            || alias == Some(query.as_str())
            || paths.contains(&query.as_str())
            || (section == SettingsSection::Windows && window_path(&query))
        {
            0
        } else if contains_composed(&label_lower, &query)
            || alias.is_some_and(|name| contains_composed(name, &query))
        {
            1
        } else if paths.iter().any(|path| contains_composed(path, &query))
            || (matches!(hit, Hit::Key(key) if key.section() == "hotkeys")
                && contains_composed("단축키", &query))
            || contains_composed(&section.label(game).to_lowercase(), &query)
            || {
                let location = location.to_lowercase();
                contains_composed(&location, &query)
                    || aliases::former_label(&location)
                        .is_some_and(|name| contains_composed(&name, &query))
            }
        {
            2
        } else {
            return;
        };
        hits.push((
            rank,
            ResultRow {
                hit,
                section,
                label,
                location,
            },
        ));
    };

    use FinderLive::*;
    const LIVE: &[(FinderLive, &str, &[&str])] = &[
        (Theme, display::THEME, &["ui.theme_preset"]),
        (Font, "글꼴", &["ui.font_family"]),
        (Size, "글자 크기", &["ui.font_size"]),
        (Opacity, display::OPACITY, &["ui.overlay_opacity"]),
        (
            AutoClose,
            "게임 종료 후 자동 종료",
            &["app.auto_close_minutes"],
        ),
        (Hold, feature::HOLD_VIEW, &["hold_view"]),
        (GuideFade, "자동 숨김", &["guide.guide_fade_seconds"]),
        (CampaignTimer, "캠페인 타이머", &["guide.campaign_timer"]),
        (XpPenalty, "경험치 패널티", &["guide.guide_xp_penalty"]),
        (ZoneLayouts, feature::ZONE_LAYOUT, &["guide.zone_layouts"]),
        (LabLayout, "미궁 배치 오버레이", &["guide.lab_layout"]),
        (
            SlotSwitch,
            display::SLOT_SWITCH,
            &[
                "guide.slot_switch",
                "레벨업하면 슬롯 전환",
                "추적 캐릭터에 맞춰 슬롯 전환",
            ],
        ),
        (
            AutoRestart,
            "업데이트 자동 재시작",
            &["app.datapack_auto_restart"],
        ),
    ];
    for &(field, label, paths) in LIVE {
        if let Some(section) = field.section(game) {
            consider(Hit::Live(field), section, label, paths);
        }
    }
    for (_, sections) in SettingsSection::GROUPS {
        for &section in sections {
            if section.shown_in(game) {
                let paths: &[&str] = if section == SettingsSection::Windows {
                    &["ui.overlay_font_sizes", "ui.overlay_opacities"]
                } else {
                    &[]
                };
                consider(Hit::Section(section), section, section.label(game), paths);
            }
        }
    }
    for key in SettingKey::ALL {
        if let Some(section) = destination(game, key) {
            let path = if key.section().is_empty() {
                key.name().to_owned()
            } else {
                format!("{}.{}", key.section(), key.name())
            };
            consider(Hit::Key(key), section, key.label(game), &[&path]);
        }
    }
    hits.sort_by_key(|(rank, _)| *rank);
    hits.into_iter().map(|(_, row)| row).collect()
}

impl SettingsWindow {
    pub(super) fn is_finding(&self, cx: &App) -> bool {
        !self.finder.query(cx).is_empty()
    }

    // 입력 알림이나 다음 그리기보다 먼저 방향키·Enter가 올 수 있다.
    fn refresh_finder(&mut self, cx: &App) {
        let text = self.finder.input.read(cx).text();
        if text == self.finder.text {
            return;
        }
        text.clone_into(&mut self.finder.text);
        let query = text.trim();
        self.finder.rows = if query.is_empty() {
            Vec::new()
        } else {
            matches(self.game(), query)
        };
        self.finder.selected = 0;
        self.finder.scroll.set_offset(point(px(0.), px(0.)));
        // 다시 그리기 전이라면 이전 검색에서 방향키로 예약한 이동도 바꾼다.
        self.finder.scroll.scroll_to_item(0);
    }

    pub(super) fn move_finder_selection(&mut self, down: bool, window: &mut Window, cx: &App) {
        self.refresh_finder(cx);
        let count = self.finder.rows.len();
        if count == 0 {
            return;
        }
        let selected = &mut self.finder.selected;
        *selected = if down {
            (*selected + 1).min(count - 1)
        } else {
            selected.saturating_sub(1)
        };
        self.finder.scroll.scroll_to_item(*selected);
        window.refresh();
    }

    pub(super) fn finder_bar(&self, window: &Window, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let empty = self.finder.input.read(cx).text().is_empty();
        let closes_window = self.settings.read(cx).running().hotkeys.toggle_settings
            == Some(Hotkey {
                modifiers: Modifiers(Modifiers::CTRL),
                key: KeyName::Letter(b'F'),
            });
        let show_shortcut = empty && !closes_window;
        let shortcut = widgets::key_combo("Ctrl+F", theme, scale)
            .when_else(
                show_shortcut,
                |keys| keys.debug_selector(|| "settings-finder-shortcut".into()),
                |keys| keys.invisible(),
            )
            .pressable(
                "finder-focus",
                show_shortcut,
                cx.listener(|this, _, window, cx| this.finder.focus(window, cx)),
            );
        // 키캡의 실제 폭을 남겨 두고 같은 자리에 지우기 단추를 보인다.
        let trailing = div()
            .relative()
            .flex()
            .flex_shrink_0()
            .items_center()
            .child(shortcut)
            .when(!empty, |slot| {
                slot.child(
                    widgets::settings_control_hover(
                        widgets::settings_choice(false, theme, scale),
                        false,
                        theme,
                    )
                    .absolute()
                    .right_0()
                    .child(widgets::icon(widgets::Icon::Close, theme.px(14., scale)))
                    .debug_selector(|| "settings-finder-clear".into())
                    .pressable(
                        "finder-clear",
                        true,
                        cx.listener(|this, _, window, cx| {
                            this.finder.clear(cx);
                            this.finder.focus(window, cx);
                        }),
                    ),
                )
            });
        widgets::settings_field(theme, scale)
            .flex_row()
            .flex_1()
            .min_w_0()
            .items_center()
            .h(theme.px(32., scale))
            .pl(theme.px(10., scale))
            .pr(theme.px(6., scale))
            .border_color(theme.colors.line_strong)
            .when(self.finder.is_focused(window, cx), |row| {
                row.border_color(theme.colors.focus_border)
            })
            .child(
                widgets::icon(widgets::Icon::Search, theme.px(16., scale))
                    .text_color(theme.colors.muted_text)
                    .pressable(
                        "finder-search",
                        true,
                        cx.listener(|this, _, window, cx| {
                            this.finder.focus(window, cx);
                        }),
                    ),
            )
            .child(
                widgets::input_with_placeholder(
                    self.finder.input.clone(),
                    empty.then_some("설정 찾기"),
                    theme,
                    scale,
                )
                .mx(theme.px(8., scale) - widgets::settings_field_inset(theme, scale))
                .debug_selector(|| "settings-finder-input".into()),
            )
            .child(trailing)
    }

    fn open_hit(&mut self, hit: Hit, window: &mut Window, cx: &mut Context<Self>) {
        match hit {
            Hit::Section(section) => self.select_section(section, window, cx),
            Hit::Live(field) => self.open_finder_live(field, window, cx),
            Hit::Key(key) => self.open_finder_key(key, window, cx),
        }
    }

    pub(super) fn finder_results(&mut self, scale: f32, has_band: bool, cx: &Context<Self>) -> Div {
        self.refresh_finder(cx);
        let theme = cx.global::<Theme>();
        let rows = &self.finder.rows;
        let total = rows.len();
        let margin = theme.px(16., scale);
        let page = div()
            .debug_selector(|| "settings-finder-results".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .pt(theme.px(2., scale))
            .pb(self.page_bottom_padding(has_band, theme, scale));
        if rows.is_empty() {
            return page.child(
                widgets::settings_secondary("맞는 설정이 없습니다", theme, scale).mx(margin),
            );
        }
        let close = self.settings.read(cx).running().hotkeys.toggle_settings;
        let plain_close = close
            .filter(|hotkey| hotkey.modifiers == Modifiers(0))
            .map(|hotkey| hotkey.key);
        let arrows = if plain_close == Some(KeyName::Up) {
            "↓"
        } else if plain_close == Some(KeyName::Down) {
            "↑"
        } else {
            "↑↓"
        };
        let open = if plain_close == Some(KeyName::Enter) {
            HintInput::Mouse(widgets::MousePart::Left)
        } else {
            HintInput::Key("Enter")
        };
        let current = self.finder.selected + 1;
        let summary = div()
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(theme.px(6., scale))
            .mx(margin)
            .mb(theme.px(8., scale))
            .child(
                widgets::settings_title("검색 결과", theme, scale)
                    .flex()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(
                        widgets::stable_fraction(current, total, total).debug_selector(move || {
                            format!("settings-finder-index:{current}/{total}")
                        }),
                    ),
            )
            .child(
                widgets::input_hint(
                    None,
                    &[
                        (&[HintInput::Key(arrows)], "선택"),
                        (&[open], "열기"),
                        (&[HintInput::Key("ESC")], "취소"),
                    ],
                    theme,
                    scale,
                )
                .flex_wrap(),
            );
        // scroll_to_item이 각 결과의 실제 영역을 알도록 목록 바로 아래에 행을 둔다.
        let list = widgets::settings_box(theme, scale)
            .id("finder-list")
            .role(gpui::Role::ListBox)
            .aria_label("검색 결과")
            .p_0()
            .mx(margin)
            .flex_initial()
            .children(rows.iter().enumerate().map(|(index, row)| {
                let selected = index == self.finder.selected;
                let &ResultRow {
                    hit,
                    section,
                    label,
                    ref location,
                } = row;
                let id = match hit {
                    Hit::Section(section) => ("finder-section", section as usize),
                    Hit::Live(field) => ("finder-live", field as usize),
                    Hit::Key(key) => ("finder-field", key as usize),
                };
                widgets::settings_control_hover(
                    widgets::settings_choice(selected, theme, scale),
                    selected,
                    theme,
                )
                .flex_shrink_0()
                .min_h(theme.px(36., scale))
                .px(theme.px(14., scale))
                .gap(theme.px(10., scale))
                .when(selected, |row| {
                    row.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(theme.radius(theme::Radius::Control, scale))
                            .border(theme::border_width(scale))
                            .border_color(theme.colors.focus_border)
                            .debug_selector(|| "settings-finder-current".into()),
                    )
                })
                .child(widgets::section_icon(section, theme.px(16., scale)))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(
                    div()
                        .min_w_0()
                        .max_w(gpui::relative(0.5))
                        .truncate()
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .text_color(theme.colors.muted_text)
                        .child(location.clone()),
                )
                .debug_selector(move || match hit {
                    Hit::Section(section) => {
                        format!("settings-finder-section:{}", section.token())
                    }
                    Hit::Live(field) if section == SettingsSection::General => {
                        format!("settings-finder-home:{field:?}")
                    }
                    Hit::Live(field) => format!("settings-finder-live:{field:?}"),
                    Hit::Key(key) => format!("settings-finder-result:{key:?}"),
                })
                .pressable(
                    id,
                    true,
                    cx.listener(move |this, _, window, cx| this.open_hit(hit, window, cx)),
                )
                .role(gpui::Role::ListBoxOption)
                .aria_label(label)
                .aria_description(location.clone())
                .aria_selected(selected)
                .aria_position_in_set(index + 1)
                .aria_size_of_set(total)
            }));
        page.child(summary).child(
            widgets::scroll_area(list, &self.finder.scroll, "settings-finder", scale)
                .flex_1()
                .min_h_0()
                .min_w_0(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn former_feature_names_find_current_settings_while_composing() {
        for game in [Game::Poe1, Game::Poe2] {
            for (name, composing, key) in [
                ("만능 키", "만능 ㅋ", SettingKey::Omni),
                ("빠른 메뉴", "빠른 메ㄴ", SettingKey::MenuWidget),
                ("빠른 메모", "빠른 메ㅁ", SettingKey::QuickNote),
                ("그림 힌트", "그림 힌ㅌ", SettingKey::HoldViewGuideHint),
                ("그림 힌트 크기", "그림 힌트 ㅋ", SettingKey::HintScale),
                (
                    "모아 보기 (ms)",
                    "모아 보기 (m",
                    SettingKey::GuideHintHoldMs,
                ),
                (
                    "모아 보기: 그림 힌트",
                    "모아 보기: 그림 힌ㅌ",
                    SettingKey::HoldViewGuideHint,
                ),
                (
                    "만능 키 길게 누르기 (ms)",
                    "만능 키 길게 ㄴ",
                    SettingKey::OmniLongPressMs,
                ),
            ] {
                for query in [name, composing] {
                    assert!(
                        matches(game, query)
                            .iter()
                            .any(|row| matches!(row.hit, Hit::Key(found) if found == key)),
                        "{game:?} {query}"
                    );
                }
            }
            for query in ["모아 보기", "모아 보ㄱ"] {
                assert!(matches!(
                    matches(game, query).first().map(|row| row.hit),
                    Some(Hit::Live(FinderLive::Hold))
                ));
            }
            for query in ["룬형성 시세", "룬형성 시ㅅ"] {
                let rows = matches(game, query);
                let shown = game == Game::Poe2;
                assert_eq!(
                    matches!(
                        rows.first().map(|row| row.hit),
                        Some(Hit::Section(SettingsSection::RuneNinja))
                    ),
                    shown
                );
                assert_eq!(
                    rows.iter()
                        .any(|row| matches!(row.hit, Hit::Key(SettingKey::RuneNinjaEnabled))),
                    shown
                );
            }
        }
    }
}
