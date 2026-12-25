//! 만능 키로 무엇이 열리는지 적는 곳. 기능 화면 제목 아래의 한 줄과 `단축키` 화면의 접힌 목록이다.

use exile_core::{
    game::Game,
    item_icons,
    rune_ninja::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID},
    search_strings::{BETRAYAL_ID, PASSIVE_TREE_ID},
    settings::{Feature, Settings},
    stash_ninja::Unit,
};
use gpui::{Context, Div, SharedString, div, prelude::*};

use super::super::{SettingsSection, SettingsWindow};
use crate::copy::{feature, hotkey};
use crate::omni::CalibrationNeed;
use crate::ui::{
    icon_set::IconSet,
    keep_all::keep_all,
    theme::{self, Theme},
    widgets::{self, Pressable as _, dimmed},
};

const TITLE: &str = "만능 키로 여는 것";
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
}

/// 지금 설정에서 만능 키가 실제로 여는 것. `omni::press::decide_by`의 판정을 따른다.
fn rows(game: Game, settings: &Settings, calibrated: impl Fn(&[&str]) -> bool) -> Rows {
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
    let screen_row = |row: Row, lists: &[&str], calibrate: Option<SettingsSection>| {
        if row.state == State::Ready && !calibrated(lists) {
            Row {
                state: State::NeedsCalibration,
                section: calibrate,
                ..row
            }
        } else {
            row
        }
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
        &[],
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
                        &[PASSIVE_TREE_ID],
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
                        &[BETRAYAL_ID],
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
                screen_row(
                    feature_row(
                        "rune",
                        Picture::Screen,
                        "보정한 룬형성 화면 (누르는 동안)",
                        feature::RUNE_PRICES,
                        Feature::RuneNinja,
                        SettingsSection::RuneNinja,
                    ),
                    &[if settings.prices.controller_mode {
                        RUNESHAPING_CONTROLLER_ID
                    } else {
                        RUNESHAPING_ID
                    }],
                    Some(SettingsSection::RuneNinja),
                ),
            ],
        },
    }
}

/// 기능 화면 제목 아래에 적는 여는 방법. 단축키 칸이 이미 말하는 것은 다시 적지 않는다.
fn how_to_open(
    section: SettingsSection,
    game: Game,
    omni: &str,
    menu: &str,
) -> Option<SharedString> {
    let menu = format!("{} ({menu})", feature::QUICK_MENU);
    let poe1 = game == Game::Poe1;
    let text = match section {
        SettingsSection::Guide
        | SettingsSection::MapTracker
        | SettingsSection::Memo
        | SettingsSection::Alarm => menu,
        SettingsSection::MapInfo if poe1 => format!("지도 위에서 {omni}"),
        SettingsSection::MapInfo => format!("경로석 위에서 {omni}"),
        SettingsSection::Anoints if poe1 => format!("성유 위에서 {omni} | {menu}"),
        SettingsSection::Anoints => format!("감정 위에서 {omni} | {menu}"),
        SettingsSection::CheatSheets if poe1 => {
            format!("{menu} | 보정한 배신 화면에서 {omni}")
        }
        SettingsSection::CheatSheets => menu,
        SettingsSection::RuneNinja if poe1 => return None,
        SettingsSection::RuneNinja => format!("보정한 룬형성 화면에서 {omni} 길게 누르는 동안"),
        SettingsSection::StashNinja => format!("보관함 고정 칸의 아이템 위에서 {omni} 길게"),
        SettingsSection::SearchStrings => format!("보정한 상점이나 보관함 화면에서 {omni}"),
        SettingsSection::MapEvents
        | SettingsSection::ChatMacros
        | SettingsSection::General
        | SettingsSection::Hotkeys
        | SettingsSection::Advanced => return None,
    };
    Some(format!("여는 방법: {text}").into())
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
        let menu = keys
            .menu_widget
            .as_ref()
            .map_or_else(|| hotkey::ESC_HOLD.to_owned(), |key| key.label());
        let text = how_to_open(section, self.game(), &keys.omni.label(), &menu)?;
        let selector = format!("settings-how-to-open:{text}");
        Some(
            widgets::settings_secondary(&text, cx.global::<Theme>(), scale)
                .flex_shrink_0()
                .debug_selector(move || selector),
        )
    }

    fn omni_calibrated(&self, lists: &[&str]) -> bool {
        // 보정 상태를 아직 받지 못했으면 없다고 말하지 않는다.
        if !self.search.calibration_loaded {
            return true;
        }
        let special = [
            PASSIVE_TREE_ID,
            BETRAYAL_ID,
            RUNESHAPING_ID,
            RUNESHAPING_CONTROLLER_ID,
        ];
        self.search.calibration.iter().any(|(id, (need, _))| {
            *need == CalibrationNeed::Ready
                && if lists.is_empty() {
                    !special.contains(&id.as_str())
                } else {
                    lists.contains(&id.as_str())
                }
        })
    }

    /// `만능 키` 칸 아래의 접힌 목록.
    pub(super) fn omni_guide(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let open = self.omni_guide_open;
        let mark = if open {
            theme::glyph::EXPANDED
        } else {
            theme::glyph::COLLAPSED
        };
        let header = widgets::settings_secondary_box(
            div()
                .flex()
                .items_center()
                .gap(theme.px(6., scale))
                .child(widgets::symbol(mark))
                .child(TITLE),
            theme,
            scale,
        )
        .hover(|style| style.text_color(theme::BONE))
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
        let rows = rows(self.game(), settings, |lists| self.omni_calibrated(lists));
        let needs_menu = rows
            .short
            .iter()
            .any(|row| row.state == State::NeedsCalibration && row.section.is_none());
        let long = format!("길게 ({}ms)", settings.timing.omni_long_press_ms);
        column.child(
            widgets::settings_box(theme, scale)
                .mt(theme.px(6., scale))
                .debug_selector(|| "settings-omni-guide-list".into())
                .children(self.omni_guide_group("짧게".into(), "short", rows.short, scale, cx))
                .children(self.omni_guide_group(long, "long", rows.long, scale, cx))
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
        let theme = cx.global::<Theme>();
        let icons = cx.try_global::<IconSet>();
        let size = theme.px(20., scale);
        let picture = |picture| match picture {
            Picture::Item(kind) => icons?.item(kind, size),
            Picture::Currency(unit) => icons?.currency(unit, size),
            Picture::Screen => None,
        };
        // 그림이 하나도 없는 옛 데이터 팩에서는 빈 칸도 두지 않는다.
        let has_pictures = rows.iter().any(|row| picture(row.picture).is_some());
        let title = widgets::settings_secondary(&title, theme, scale)
            .mt(theme.px(6., scale))
            .mb(theme.px(2., scale))
            .px(theme.px(4., scale))
            .text_color(theme::BONE)
            .into_any_element();
        std::iter::once(title)
            .chain(rows.into_iter().map(|row| {
                let name = format!("settings-omni-guide-{press}-{}", row.id);
                let selector = name.clone();
                let state = match row.state {
                    State::Ready => None,
                    State::Off => Some((TURNED_OFF, theme::MUTED_TEXT)),
                    State::NeedsCalibration => Some((NEEDS_CALIBRATION, theme::WARNING_TEXT)),
                };
                let line = div()
                    .flex()
                    .items_center()
                    .gap(theme.px(8., scale))
                    .min_h(theme.px(26., scale))
                    .px(theme.px(4., scale))
                    .rounded(theme::radius(scale))
                    .text_size(theme.px(theme::TEXT_MD, scale))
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
                            .text_color(theme::BONE)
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
                    Some(section) => widgets::settings_control_hover(line, false)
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
            let rows = rows(Game::Poe1, &settings, |_| true);
            let essence = find(&rows.long, "essence");
            assert_eq!((essence.target, essence.state), (target, State::Ready));
        }
        settings.cheatsheets.essence_tooltip = false;
        let rows = rows(Game::Poe1, &settings, |_| true);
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
            let rows = rows(Game::Poe1, &settings, |_| false);
            let betrayal = find(&rows.short, "betrayal");
            assert_eq!((betrayal.state, betrayal.section), (state, section));
        }
    }

    #[test]
    fn rune_prices_check_the_calibration_of_the_chosen_controls() {
        let mut settings = Settings::default();
        settings.rune_ninja.enabled = true;
        let ready = |lists: &[&str]| lists == [RUNESHAPING_CONTROLLER_ID];
        for (controller, state) in [(false, State::NeedsCalibration), (true, State::Ready)] {
            settings.prices.controller_mode = controller;
            let rows = rows(Game::Poe2, &settings, ready);
            assert_eq!(find(&rows.long, "rune").state, state);
        }
    }

    #[test]
    fn every_item_picture_is_in_that_games_pack() {
        for game in [Game::Poe1, Game::Poe2] {
            let rows = rows(game, &Settings::default(), |_| true);
            for row in rows.short.iter().chain(&rows.long) {
                if let Picture::Item(kind) = row.picture {
                    assert!(item_icons::kinds(game).contains(&kind), "{game:?} {kind}");
                }
            }
        }
    }
}
