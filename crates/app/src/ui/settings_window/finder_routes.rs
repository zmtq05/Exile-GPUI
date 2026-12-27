use exile_core::{
    game::Game,
    settings::{Feature, SettingKey, SettingKey::*},
};
use gpui::{Context, Div, ScrollAnchor, Window, div, prelude::*};

use super::{GuideTab, SettingsSection, SettingsWindow, editing::key_section};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FinderLive {
    Theme,
    Font,
    Size,
    Opacity,
    AutoClose,
    Windows,
    Hold,
    GuideFade,
    CampaignTimer,
    XpPenalty,
    ZoneLayouts,
    LabLayout,
    SlotSwitch,
    AutoRestart,
}

impl FinderLive {
    pub(super) fn section(self, game: Game) -> Option<SettingsSection> {
        use FinderLive::*;
        match self {
            Theme | Font | Size | Opacity | AutoClose | Windows | Hold => {
                Some(SettingsSection::General)
            }
            GuideFade | CampaignTimer | XpPenalty | ZoneLayouts | SlotSwitch => {
                Some(SettingsSection::Guide)
            }
            LabLayout => (game == Game::Poe1).then_some(SettingsSection::Guide),
            AutoRestart => Some(SettingsSection::Advanced),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RevealTarget {
    Field(SettingKey),
    Live(FinderLive),
    StashTabs,
}

pub(super) struct FinderDestination {
    pub(super) section: SettingsSection,
    guide_tab: Option<GuideTab>,
    reveal: Option<RevealTarget>,
}

pub(super) fn shown_in_game(game: Game, key: SettingKey) -> bool {
    let section = key_section(key);
    section.shown_in(game)
        && match game {
            Game::Poe1 => {
                section != SettingsSection::RuneNinja
                    && !matches!(
                        key,
                        PricesLeague
                            | VendorAlert
                            | VendorAlertMaxLevel
                            | StashNinjaShowExalt
                            | StashNinjaOpenBreachTab
                            | StashNinjaOpenDeliriumTab
                            | StashNinjaOpenRitualTab
                            | StashNinjaOpenAbyssTab
                    )
            }
            Game::Poe2 => !matches!(key, PricesLeaguePoe1 | MapInfoMinQuantity | GamePassiveTree),
        }
}

pub(super) fn destination(game: Game, key: SettingKey) -> Option<FinderDestination> {
    if !shown_in_game(game, key) {
        return None;
    }
    let section = key_section(key);
    // 조건부 칩과 모드 단추가 없어도 부모 줄에는 항상 도달할 수 있다.
    let reveal = if key.section() == "hold_view" {
        Some(RevealTarget::Live(FinderLive::Hold))
    } else if key == MapInfoRecallHold {
        Some(RevealTarget::Field(MapInfoRecall))
    } else if key == Universal || SettingsWindow::section_switch(section, game) == Some(key) {
        None
    } else {
        Some(RevealTarget::Field(key))
    };
    Some(FinderDestination {
        section,
        guide_tab: (section == SettingsSection::Guide).then_some(GuideTab::General),
        reveal,
    })
}

impl SettingsWindow {
    pub(super) fn open_finder_key(
        &mut self,
        key: SettingKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut dest) = destination(self.game(), key) else {
            return;
        };
        self.select_section(dest.section, window, cx);
        if let Some(tab) = dest.guide_tab {
            self.section.guide_tab = tab;
        }
        if key == Universal {
            self.search.reveal_universal();
        }
        if matches!(
            key,
            StashNinjaBookmarkTextColor | StashNinjaBookmarkBackgroundColor
        ) && !self.stash.read(cx).any_bookmarking()
        {
            // 북마크 색을 켤 수 있는 탭 설정, 기능을 껐을 때는 제목의 주 스위치.
            dest.reveal = Feature::StashNinja
                .is_on(self.edits.pending.base())
                .then_some(RevealTarget::StashTabs);
        }
        self.reveal = dest.reveal.map(|target| {
            (
                target,
                ScrollAnchor::for_handle(self.content_scroll.clone()),
            )
        });
    }

    pub(super) fn open_finder_live(
        &mut self,
        field: FinderLive,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(section) = field.section(self.game()) else {
            return;
        };
        self.select_section(section, window, cx);
        let anchor = ScrollAnchor::for_handle(self.content_scroll.clone());
        if field == FinderLive::SlotSwitch {
            self.section.guide_tab = GuideTab::Character;
            self.character.update(cx, |view, cx| {
                view.slot_switch_anchor = Some(anchor.clone());
                cx.notify();
            });
        } else if section == SettingsSection::Guide {
            self.section.guide_tab = GuideTab::General;
        }
        self.reveal = Some((RevealTarget::Live(field), anchor));
    }

    pub(super) fn live_row(&self, field: FinderLive, row: Div) -> Div {
        row.children(self.reveal_anchor(RevealTarget::Live(field)))
    }

    pub(super) fn reveal_anchor(&self, target: RevealTarget) -> Option<gpui::Stateful<Div>> {
        let (requested, anchor) = self.reveal.as_ref()?;
        (*requested == target).then(|| {
            div()
                .id("finder-anchor")
                .absolute()
                .top_0()
                .left_0()
                .anchor_scroll(Some(anchor.clone()))
        })
    }

    pub(super) fn finder_row(&self, key: SettingKey, row: Div) -> Div {
        row.children(self.reveal_anchor(RevealTarget::Field(key)))
            .debug_selector(move || format!("settings-finder-target:{key:?}"))
    }
}
