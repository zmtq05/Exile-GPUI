//! 만능 키로 무엇이 열리는지 적는 곳. 기능 화면 제목 아래의 한 줄과 `단축키` 화면의 접힌 목록이다.

use exile_core::{
    game::Game,
    item_icons,
    rune_ninja::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID},
    search_strings::{BETRAYAL_ID, PASSIVE_TREE_ID},
    settings::{Feature, Modifiers, Settings},
    stash_ninja::Unit,
};
use gpui::{Context, Div, SharedString, div, prelude::*};

use super::super::{SettingsSection, SettingsWindow};
use crate::copy::{
    feature,
    hotkey::{self, HintPart},
};
use crate::omni::CalibrationNeed;
use crate::ui::{
    icon_set::IconSet,
    keep_all::keep_all,
    theme::{self, Theme},
    widgets::{self, Pressable as _, dimmed},
};

const TITLE: &str = "만능 키로 여는 것";
const WHILE_HELD: &str = "누르는 동안";
const RUNESHAPING: &str = "보정한 룬형성 화면";
const TURNED_OFF: &str = "꺼짐";
const NEEDS_CALIBRATION: &str = "보정 필요";
const CALIBRATE_IN_MENU: &str =
    "패시브 트리와 배신 화면은 게임에서 그 화면을 열고 빠른 메뉴의 화면 보정으로 보정하세요.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picture {
    Item(&'static str),
    Currency(Unit),
    /// 아이템이 아니라 게임 화면이다.
    Screen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ready,
    Off,
    NoTargets,
    NeedsCalibration,
}

/// 목록의 한 줄.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    /// 요소 이름.
    id: &'static str,
    picture: Picture,
    target: &'static str,
    opens: &'static str,
    state: State,
    /// 누르면 가는 화면.
    section: Option<SettingsSection>,
}

struct Rows {
    short: Vec<Row>,
    long: Vec<Row>,
    held: Vec<Row>,
}

/// 지금 설정에서 만능 키가 실제로 여는 것. `omni::press::decide_by`의 판정을 따른다.
fn rows(game: Game, settings: &Settings, calibration: impl Fn(Option<&str>) -> State) -> Rows {
    let feature_row = |id, picture, target, opens, feature: Feature, section| Row {
        id,
        picture,
        target,
        opens,
        state: if feature.is_on_for(settings, game) {
            State::Ready
        } else {
            State::Off
        },
        section: Some(section),
    };
    // 꺼진 기능은 보정보다 켜는 것이 먼저다. 보정이 없으면 보정하는 화면으로 가고,
    // 설정에 그런 화면이 없으면 아무 데도 가지 않는다.
    let screen_row = |mut row: Row, screen: Option<&str>, calibrate: Option<SettingsSection>| {
        if row.state == State::Ready {
            row.state = calibration(screen);
            if row.state == State::NeedsCalibration {
                row.section = calibrate;
            }
        }
        row
    };
    let plain = |id, picture, target, opens, section| Row {
        id,
        picture,
        target,
        opens,
        state: State::Ready,
        section,
    };
    let regex = screen_row(
        feature_row(
            "regex",
            Picture::Screen,
            "보정한 상점이나 보관함 화면",
            feature::REGEX,
            Feature::SearchStrings,
            SettingsSection::SearchStrings,
        ),
        None,
        Some(SettingsSection::SearchStrings),
    );
    let stash = feature_row(
        "stash",
        Picture::Currency(Unit::Chaos),
        "보관함 고정 칸의 아이템",
        feature::STASH_PRICES,
        Feature::StashNinja,
        SettingsSection::StashNinja,
    );
    match game {
        Game::Poe1 => {
            let stash_on = Feature::StashNinja.is_on_for(settings, game);
            let essence = Row {
                state: if settings.cheatsheets.enabled && settings.cheatsheets.essence_tooltip {
                    State::Ready
                } else {
                    State::Off
                },
                ..feature_row(
                    "essence",
                    Picture::Item(item_icons::ESSENCE),
                    // 보관함 시세가 켜져 있으면 처음에는 에센스도 시세를 연다.
                    if stash_on {
                        "등급 있는 에센스 (시세가 떠 있을 때)"
                    } else {
                        "등급 있는 에센스"
                    },
                    feature::ESSENCE_TABLE,
                    Feature::CheatSheets,
                    SettingsSection::CheatSheets,
                )
            };
            Rows {
                short: vec![
                    feature_row(
                        "map",
                        Picture::Item(item_icons::MAP),
                        "지도",
                        feature::MAP_INFO,
                        Feature::MapInfo,
                        SettingsSection::MapInfo,
                    ),
                    feature_row(
                        "anoints",
                        Picture::Item(item_icons::OIL),
                        "성유",
                        feature::anoints(game),
                        Feature::Anoints,
                        SettingsSection::Anoints,
                    ),
                    plain(
                        "item",
                        Picture::Item(item_icons::RING_POE1),
                        "그 밖의 아이템",
                        feature::ITEM_INFO,
                        None,
                    ),
                    regex,
                    screen_row(
                        plain(
                            "tree",
                            Picture::Screen,
                            "보정한 패시브 트리",
                            "트리 도식",
                            Some(SettingsSection::Guide),
                        ),
                        Some(PASSIVE_TREE_ID),
                        None,
                    ),
                    screen_row(
                        feature_row(
                            "betrayal",
                            Picture::Screen,
                            "보정한 배신 화면",
                            "치트시트의 배신 탭",
                            Feature::CheatSheets,
                            SettingsSection::CheatSheets,
                        ),
                        Some(BETRAYAL_ID),
                        None,
                    ),
                ],
                long: vec![
                    plain(
                        "gem-links",
                        Picture::Item(item_icons::GEM),
                        "젬",
                        feature::GEM_LINKS,
                        Some(SettingsSection::Guide),
                    ),
                    essence,
                    stash,
                    feature_row(
                        "purchase",
                        Picture::Screen,
                        "마을, 은신처의 빈 곳 (살 젬이 있을 때)",
                        "상인 젬 구매",
                        Feature::Guide,
                        SettingsSection::Guide,
                    ),
                ],
                held: vec![],
            }
        }
        Game::Poe2 => Rows {
            short: vec![
                feature_row(
                    "map",
                    Picture::Item(item_icons::WAYSTONE),
                    "경로석",
                    feature::MAP_INFO,
                    Feature::MapInfo,
                    SettingsSection::MapInfo,
                ),
                feature_row(
                    "anoints",
                    Picture::Item(item_icons::EMOTION),
                    "감정",
                    feature::anoints(game),
                    Feature::Anoints,
                    SettingsSection::Anoints,
                ),
                plain(
                    "gem-cut",
                    Picture::Item(item_icons::UNCUT_GEM),
                    "미가공 젬",
                    feature::GEM_CUT,
                    Some(SettingsSection::Guide),
                ),
                plain(
                    "item",
                    Picture::Item(item_icons::RING_POE2),
                    "그 밖의 아이템",
                    feature::ITEM_INFO,
                    None,
                ),
                regex,
            ],
            long: vec![
                plain(
                    "gem-links",
                    Picture::Item(item_icons::UNCUT_GEM),
                    "젬",
                    feature::GEM_LINKS,
                    Some(SettingsSection::Guide),
                ),
                stash,
            ],
            held: vec![screen_row(
                feature_row(
                    "rune",
                    Picture::Screen,
                    RUNESHAPING,
                    feature::RUNE_PRICES,
                    Feature::RuneNinja,
                    SettingsSection::RuneNinja,
                ),
                Some(if settings.prices.controller_mode {
                    RUNESHAPING_CONTROLLER_ID
                } else {
                    RUNESHAPING_ID
                }),
                Some(SettingsSection::RuneNinja),
            )],
        },
    }
}

fn hold_instruction(label: &str, action: &str) -> String {
    format!("{label} {}", hotkey::omni_hold_suffix(label, action))
}

/// 기능 화면 제목 아래에 적는 여는 방법. 단축키 칸이 이미 말하는 것은 다시 적지 않는다.
fn how_to_open<'a>(
    section: SettingsSection,
    game: Game,
    omni: &'a str,
    menu_key: Option<&'a str>,
    no_search_targets: bool,
) -> Option<Vec<HintPart<'a>>> {
    use HintPart::{Keys, Text};
    let mut parts = vec![Text("여는 방법: ")];
    let menu = |parts: &mut Vec<HintPart<'a>>| {
        parts.push(Text(feature::QUICK_MENU));
        if let Some(key) = menu_key {
            parts.extend([Text(" "), Keys(key)]);
        } else {
            parts.extend([Text(" "), Keys("ESC"), Text(" 길게")]);
        }
    };
    let poe1 = game == Game::Poe1;
    match section {
        SettingsSection::Guide
        | SettingsSection::MapTracker
        | SettingsSection::Memo
        | SettingsSection::Alarm => menu(&mut parts),
        SettingsSection::MapInfo => {
            let target = if poe1 {
                "지도 위에서 "
            } else {
                "경로석 위에서 "
            };
            parts.extend([Text(target), Keys(omni)]);
        }
        SettingsSection::Anoints => {
            let target = if poe1 {
                "성유 위에서 "
            } else {
                "감정 위에서 "
            };
            parts.extend([Text(target), Keys(omni), Text(" | ")]);
            menu(&mut parts);
        }
        SettingsSection::CheatSheets => {
            menu(&mut parts);
            if poe1 {
                parts.extend([Text(" | 보정한 배신 화면에서 "), Keys(omni)]);
            }
        }
        SettingsSection::RuneNinja if poe1 => return None,
        SettingsSection::RuneNinja | SettingsSection::StashNinja => {
            let action = if section == SettingsSection::RuneNinja {
                parts.extend([Text(RUNESHAPING), Text("에서 ")]);
                WHILE_HELD
            } else {
                parts.push(Text("보관함 고정 칸의 아이템 위에서 "));
                "길게"
            };
            parts.extend([Keys(omni), Text(" ")]);
            parts.extend(hotkey::hold_steps(omni, action));
        }
        SettingsSection::SearchStrings if no_search_targets => {
            parts.extend([
                Text("빈 곳에서 "),
                Keys(omni),
                Text(" (고를 정규식이 있을 때)"),
            ]);
        }
        SettingsSection::SearchStrings => {
            parts.extend([Text("보정한 상점이나 보관함 화면에서 "), Keys(omni)]);
        }
        SettingsSection::MapEvents
        | SettingsSection::ChatMacros
        | SettingsSection::General
        | SettingsSection::Hotkeys
        | SettingsSection::Windows
        | SettingsSection::Advanced => return None,
    }
    Some(parts)
}

impl SettingsWindow {
    /// 끈 기능에서도 흐려지지 않도록 본문이 아니라 제목 아래에 둔다.
    pub(in crate::ui::settings_window) fn how_to_open_line(
        &self,
        section: SettingsSection,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let keys = &self.edits.pending.pending().hotkeys;
        let no_search_targets = section == SettingsSection::SearchStrings
            && self.feature_on(Feature::SearchStrings)
            && self.omni_calibration(None) == State::NoTargets;
        let omni = keys.omni.label();
        let menu = keys.menu_widget.as_ref().map(|key| key.label());
        let parts = how_to_open(
            section,
            self.game(),
            &omni,
            menu.as_deref(),
            no_search_targets,
        )?;
        let theme = cx.global::<Theme>();
        let text = hotkey::hint_text(&parts);
        let chunks =
            parts.chunk_by(|a, b| matches!((a, b), (HintPart::Text(_), HintPart::Text(_))));
        let row = div()
            .id("settings-how-to-open")
            .role(gpui::Role::Label)
            .aria_label(text.clone())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.px(4., scale))
            .debug_selector(move || format!("settings-how-to-open:{text}"))
            .children(chunks.map(|chunk| {
                match chunk[0] {
                    HintPart::Keys(label) => widgets::key_combo(label, theme, scale)
                        .max_w_full()
                        .flex_wrap(),
                    HintPart::Text(_) => {
                        widgets::settings_secondary(hotkey::hint_text(chunk).trim(), theme, scale)
                            .min_w_0()
                    }
                }
            }));
        Some(div().min_w_0().max_w_full().child(row))
    }

    /// 특정 화면이 없으면 정규식 목록 중 하나라도 보정되었는지 본다.
    fn omni_calibration(&self, screen: Option<&str>) -> State {
        // 보정 상태를 아직 받지 못했으면 없다고 말하지 않는다.
        if !self.search.calibration_loaded {
            return State::Ready;
        }
        let Some(id) = screen else {
            return match self.search_calibration_counts() {
                (_, 0) => State::NoTargets,
                (0, _) => State::NeedsCalibration,
                _ => State::Ready,
            };
        };
        match self.search.calibration.get(id) {
            Some((CalibrationNeed::Ready, _)) => State::Ready,
            Some(_) | None => State::NeedsCalibration,
        }
    }

    /// `만능 키` 칸 아래의 접힌 목록.
    pub(super) fn omni_guide(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let open = self.omni_guide_open;
        let mark = if open {
            widgets::Icon::Expand
        } else {
            widgets::Icon::Forward
        };
        let header = widgets::settings_secondary_box(
            div()
                .flex()
                .items_center()
                .gap(theme.px(6., scale))
                .child(widgets::icon(mark, theme.px(14., scale)))
                .child(TITLE),
            theme,
            scale,
        )
        .hover(|style| style.text_color(theme.colors.text))
        .debug_selector(move || format!("settings-omni-guide:{open}"))
        .pressable(
            "settings-omni-guide",
            true,
            cx.listener(|this, _, _, cx| {
                this.omni_guide_open = !this.omni_guide_open;
                cx.notify();
            }),
        );
        let column = widgets::settings_card_row(theme, scale).child(div().flex().child(header));
        if !open {
            return column;
        }
        let settings = self.edits.pending.pending();
        let rows = rows(self.game(), settings, |screen| {
            self.omni_calibration(screen)
        });
        let needs_menu = rows
            .short
            .iter()
            .any(|row| row.state == State::NeedsCalibration && row.section.is_none());
        let omni = settings.hotkeys.omni;
        let chord = (omni.modifiers != Modifiers(0)).then(|| omni.label());
        let title = |action: &str| match &chord {
            Some(label) => hold_instruction(label, action),
            None => action.to_owned(),
        };
        let ms = settings.timing.omni_long_press_ms;
        let long = format!("{} ({ms}ms)", title("길게"));
        let held = title(WHILE_HELD);
        column.child(
            widgets::settings_box(theme, scale)
                .mt(theme.px(6., scale))
                .debug_selector(|| "settings-omni-guide-list".into())
                .children(self.omni_guide_group("짧게".into(), "short", rows.short, scale, cx))
                .children(self.omni_guide_group(long, "long", rows.long, scale, cx))
                .children(self.omni_guide_group(held, "held", rows.held, scale, cx))
                .when(needs_menu, |list| {
                    list.child(
                        widgets::settings_secondary(CALIBRATE_IN_MENU, theme, scale)
                            .mt(theme.px(6., scale))
                            .px(theme.px(4., scale))
                            .debug_selector(|| "settings-omni-guide-calibrate-in-menu".into()),
                    )
                }),
        )
    }

    fn omni_guide_group(
        &self,
        title: String,
        press: &'static str,
        rows: Vec<Row>,
        scale: f32,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        if rows.is_empty() {
            return vec![];
        }
        let theme = cx.global::<Theme>();
        let icons = cx.try_global::<IconSet>();
        let size = theme.px(20., scale);
        let picture = |picture| match picture {
            Picture::Item(kind) => icons?.item(kind, size),
            Picture::Currency(unit) => icons?.currency_in_cell(unit, size),
            Picture::Screen => None,
        };
        // 그림이 하나도 없는 옛 데이터 팩에서는 빈 칸도 두지 않는다.
        let has_pictures = rows.iter().any(|row| picture(row.picture).is_some());
        let title = widgets::settings_secondary(&title, theme, scale)
            .debug_selector(move || format!("settings-omni-guide-title:{title}"))
            .mt(theme.px(6., scale))
            .mb(theme.px(2., scale))
            .px(theme.px(4., scale))
            .text_color(theme.colors.text)
            .into_any_element();
        std::iter::once(title)
            .chain(rows.into_iter().map(|row| {
                let name = format!("settings-omni-guide-{press}-{}", row.id);
                let selector = name.clone();
                let state = match row.state {
                    State::Ready => None,
                    State::Off => Some((TURNED_OFF, theme.colors.muted_text)),
                    State::NoTargets => Some(("대상 없음", theme.colors.muted_text)),
                    State::NeedsCalibration => Some((NEEDS_CALIBRATION, theme.colors.warning_text)),
                };
                let line = div()
                    .flex()
                    .items_center()
                    .gap(theme.px(8., scale))
                    .min_h(theme.px(26., scale))
                    .px(theme.px(4., scale))
                    .rounded(theme.radius(theme::Radius::Control, scale))
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .debug_selector(move || selector)
                    .when(has_pictures, |line| {
                        line.child(
                            div()
                                .size(size)
                                .flex_shrink_0()
                                .children(picture(row.picture)),
                        )
                    })
                    .child(div().flex_1().min_w_0().child(keep_all(row.target)))
                    .child(
                        div()
                            .w(theme.px(130., scale))
                            .flex_shrink_0()
                            .text_color(theme.colors.text)
                            .child(keep_all(row.opens)),
                    )
                    // 상태가 없어도 자리를 두어 줄마다 여는 창의 자리가 같다.
                    .child(
                        div()
                            .w(theme.px(60., scale))
                            .flex()
                            .flex_shrink_0()
                            .justify_end()
                            .children(state.map(|(label, color)| {
                                let selector = format!("{name}:{label}");
                                div()
                                    .text_color(color)
                                    .debug_selector(move || selector)
                                    .child(label)
                            })),
                    );
                let line = dimmed(line, row.state == State::Off);
                match row.section {
                    Some(section) => widgets::settings_control_hover(line, false, theme)
                        .pressable(
                            SharedString::from(name),
                            true,
                            cx.listener(move |this, _, window, cx| {
                                this.select_section(section, window, cx);
                            }),
                        )
                        .into_any_element(),
                    None => line.into_any_element(),
                }
            }))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(rows: &'a [Row], id: &str) -> &'a Row {
        rows.iter().find(|row| row.id == id).unwrap()
    }

    #[test]
    fn essence_table_waits_for_the_prices_only_while_stash_prices_are_on() {
        let mut settings = Settings::default();
        settings.cheatsheets.enabled = true;
        settings.cheatsheets.essence_tooltip = true;
        for (stash, target) in [
            (false, "등급 있는 에센스"),
            (true, "등급 있는 에센스 (시세가 떠 있을 때)"),
        ] {
            settings.stash_ninja.enabled = stash;
            let rows = rows(Game::Poe1, &settings, |_| State::Ready);
            let essence = find(&rows.long, "essence");
            assert_eq!((essence.target, essence.state), (target, State::Ready));
        }
        settings.cheatsheets.essence_tooltip = false;
        let rows = rows(Game::Poe1, &settings, |_| State::Ready);
        assert_eq!(find(&rows.long, "essence").state, State::Off);
    }

    #[test]
    fn an_off_feature_is_off_before_it_needs_calibration() {
        let mut settings = Settings::default();
        for (enabled, state, section) in [
            (false, State::Off, Some(SettingsSection::CheatSheets)),
            (true, State::NeedsCalibration, None),
        ] {
            settings.cheatsheets.enabled = enabled;
            let rows = rows(Game::Poe1, &settings, |_| State::NeedsCalibration);
            let betrayal = find(&rows.short, "betrayal");
            assert_eq!((betrayal.state, betrayal.section), (state, section));
        }
    }

    #[test]
    fn rune_prices_check_the_calibration_of_the_chosen_controls() {
        let mut settings = Settings::default();
        settings.rune_ninja.enabled = true;
        let calibration = |screen: Option<&str>| {
            if screen == Some(RUNESHAPING_CONTROLLER_ID) {
                State::Ready
            } else {
                State::NeedsCalibration
            }
        };
        for (controller, state) in [(false, State::NeedsCalibration), (true, State::Ready)] {
            settings.prices.controller_mode = controller;
            let rows = rows(Game::Poe2, &settings, calibration);
            assert_eq!(find(&rows.held, "rune").state, state);
        }
    }

    #[test]
    fn every_item_picture_is_in_that_games_pack() {
        for game in [Game::Poe1, Game::Poe2] {
            let rows = rows(game, &Settings::default(), |_| State::Ready);
            for row in rows.short.iter().chain(&rows.long).chain(&rows.held) {
                if let Picture::Item(kind) = row.picture {
                    assert!(item_icons::kinds(game).contains(&kind), "{game:?} {kind}");
                }
            }
        }
    }
}
