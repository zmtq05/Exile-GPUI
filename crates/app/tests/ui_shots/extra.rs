//! 화면마다 끝까지 내린 모습, 큰 글자, PoE2, 긴 글과 빈 상태, 툴팁을 찍는다.

use exile_app::ui::{SessionModel, map_tracker::MapDisplay, notepad::QolModel};
use exile_core::{game::Game, geometry::PhysicalRect, map_tracker::MapTrackerSnapshot};

use super::*;

type Prepare = fn(&Entity<SettingsWindow>, &mut VisualTestContext);

pub struct Extra<'a> {
    pub base: Settings,
    pub home: &'a Path,
    pub fixtures: &'a Path,
    pub fonts: &'a [String],
    pub model: &'a Entity<SessionModel>,
    pub settings_size: (u32, u32),
}

const LARGE: u8 = 48;
const DOUBLE: u8 = 28;

fn hover(cx: &mut VisualTestContext, selector: &'static str) {
    let Some(bounds) = cx.debug_bounds(selector) else {
        eprintln!("extra: missing hover target {selector}");
        return;
    };
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: bounds.center(),
                ..Default::default()
            }),
            cx,
        );
    });
}

fn try_click(cx: &mut VisualTestContext, selector: &'static str) {
    if cx.debug_bounds(selector).is_some() {
        click(cx, selector);
    } else {
        eprintln!("extra: missing click target {selector}");
    }
}

fn nothing(_: &Entity<SettingsWindow>, _: &mut VisualTestContext) {}

fn to_end(_: &Entity<SettingsWindow>, cx: &mut VisualTestContext) {
    scroll_down(cx);
}

fn stash_tabs(view: &Entity<SettingsWindow>, cx: &mut VisualTestContext) {
    set_stash(view, Game::Poe1, cx);
    scroll_down(cx);
}

fn stash_tabs_poe2(view: &Entity<SettingsWindow>, cx: &mut VisualTestContext) {
    set_stash(view, Game::Poe2, cx);
    scroll_down(cx);
}

fn set_stash(view: &Entity<SettingsWindow>, game: Game, cx: &mut VisualTestContext) {
    use exile_core::stash_ninja::config::Config;

    view.update(cx, |view, cx| {
        view.set_stash_config(Ok(Some(Config::new(game))), None, cx);
    });
    cx.run_until_parked();
}

fn notes_model() -> QolModel {
    let mut model = QolModel::default();
    for title in [
        "액트 진행 순서",
        "아틀라스 전략과 지도 고르는 기준",
        "사야 할 장비 목록",
        "보스 공략",
        "거래",
        "다음 리그에 시도할 빌드",
    ] {
        model.notes.add_tab();
        model.notes.rename_tab(title);
    }
    model.notes.toggle_pin(1);
    model.notes.set_body("견본 메모 한 줄");
    model.set_quick_note("포탈 2개 남음, 물약부터 채우기");
    for (name, secs) in [
        ("플라스크 재사용", 60),
        ("아주 긴 이름을 붙인 리그 이벤트 다시 시작 알람", 5_400),
    ] {
        model.notes.save_timer(name, secs);
    }
    model
}

impl Extra<'_> {
    fn store(&self, cx: &mut AsyncApp, settings: Settings) -> Entity<SettingsStore> {
        let path = self.home.join("settings.toml");
        let list = self.home.join("search_strings.toml");
        cx.new(|_| SettingsStore::new(settings, path, list, |_| Ok(())))
    }

    pub async fn capture(&self, gallery: &mut Gallery, cx: &mut AsyncApp) -> Result<()> {
        let theme = cx.update(|cx| cx.global::<Theme>().clone());
        self.settings_pages(gallery, cx).await?;
        self.large_settings(gallery, cx, &theme).await;
        cx.update(|cx| cx.set_global(theme.clone()));
        self.overlays(gallery, cx).await;
        self.double_size(gallery, cx, &theme).await;
        cx.update(|cx| cx.set_global(theme.clone()));
        self.passive_tree(gallery, cx).await
    }

    async fn settings_pages(&self, gallery: &mut Gallery, cx: &mut AsyncApp) -> Result<()> {
        let mut enabled = self.base.clone();
        enabled.stash_ninja.enabled = true;
        enabled.rune_ninja.enabled = true;
        enabled.map_events.enabled = true;
        let poe2 = fixtures::poe2_session(self.fixtures, &enabled)?;
        let poe2 = cx.new(|_| poe2);
        let pages: &[(&str, Game, SettingsSection, Prepare)] = &[
            ("hotkeys-end", Game::Poe1, SettingsSection::Hotkeys, to_end),
            (
                "advanced-end",
                Game::Poe1,
                SettingsSection::Advanced,
                to_end,
            ),
            ("guide-end", Game::Poe1, SettingsSection::Guide, to_end),
            (
                "guide-general-end",
                Game::Poe1,
                SettingsSection::Guide,
                |_, cx| {
                    try_click(cx, "settings-guide-tab-general");
                    scroll_down(cx);
                },
            ),
            (
                "rune-ninja-poe1",
                Game::Poe1,
                SettingsSection::RuneNinja,
                nothing,
            ),
            (
                "stash-ninja-on",
                Game::Poe1,
                SettingsSection::StashNinja,
                |view, cx| {
                    set_stash(view, Game::Poe1, cx);
                },
            ),
            (
                "stash-ninja-end",
                Game::Poe1,
                SettingsSection::StashNinja,
                stash_tabs,
            ),
            (
                "poe2-general",
                Game::Poe2,
                SettingsSection::General,
                nothing,
            ),
            (
                "poe2-hotkeys",
                Game::Poe2,
                SettingsSection::Hotkeys,
                nothing,
            ),
            (
                "poe2-hotkeys-omni",
                Game::Poe2,
                SettingsSection::Hotkeys,
                |_, cx| {
                    try_click(cx, "settings-omni-guide:false");
                },
            ),
            ("poe2-guide", Game::Poe2, SettingsSection::Guide, nothing),
            (
                "poe2-guide-general",
                Game::Poe2,
                SettingsSection::Guide,
                |_, cx| {
                    try_click(cx, "settings-guide-tab-general");
                },
            ),
            (
                "poe2-guide-character",
                Game::Poe2,
                SettingsSection::Guide,
                |_, cx| {
                    try_click(cx, "settings-guide-tab-character");
                },
            ),
            (
                "poe2-guide-bonuses",
                Game::Poe2,
                SettingsSection::Guide,
                |_, cx| {
                    try_click(cx, "settings-guide-tab-character");
                    try_click(cx, "character-open-bonuses");
                },
            ),
            (
                "poe2-map-info",
                Game::Poe2,
                SettingsSection::MapInfo,
                nothing,
            ),
            (
                "poe2-map-tracker",
                Game::Poe2,
                SettingsSection::MapTracker,
                nothing,
            ),
            (
                "poe2-cheatsheets",
                Game::Poe2,
                SettingsSection::CheatSheets,
                nothing,
            ),
            (
                "poe2-anoints",
                Game::Poe2,
                SettingsSection::Anoints,
                nothing,
            ),
            (
                "poe2-rune-ninja",
                Game::Poe2,
                SettingsSection::RuneNinja,
                nothing,
            ),
            (
                "poe2-rune-ninja-end",
                Game::Poe2,
                SettingsSection::RuneNinja,
                to_end,
            ),
            (
                "poe2-stash-ninja",
                Game::Poe2,
                SettingsSection::StashNinja,
                |view, cx| {
                    set_stash(view, Game::Poe2, cx);
                },
            ),
            (
                "poe2-stash-ninja-end",
                Game::Poe2,
                SettingsSection::StashNinja,
                stash_tabs_poe2,
            ),
            (
                "poe2-chat-macros",
                Game::Poe2,
                SettingsSection::ChatMacros,
                nothing,
            ),
            (
                "finder-empty",
                Game::Poe1,
                SettingsSection::General,
                |_, cx| {
                    cx.simulate_keystrokes("ctrl-f");
                    cx.simulate_input("없는 설정 이름");
                    cx.run_until_parked();
                },
            ),
            (
                "map-info-search",
                Game::Poe1,
                SettingsSection::MapInfo,
                |_, cx| {
                    try_click(cx, "map-mod-search");
                    cx.simulate_input("없는 모드");
                    cx.run_until_parked();
                },
            ),
            (
                "help-tooltip",
                Game::Poe1,
                SettingsSection::Advanced,
                |_, cx| {
                    hover(cx, "settings-help-업데이트 자동 재시작");
                },
            ),
            (
                "help-map-info-tooltip",
                Game::Poe1,
                SettingsSection::MapInfo,
                |_, cx| {
                    hover(cx, "settings-help-수량");
                },
            ),
            (
                "help-map-events-tooltip",
                Game::Poe1,
                SettingsSection::MapEvents,
                |_, cx| {
                    hover(cx, "settings-help-은신처");
                },
            ),
        ];
        for &(name, game, section, prepare) in pages {
            let store = self.store(cx, enabled.clone());
            let model = match game {
                Game::Poe1 => self.model.clone(),
                Game::Poe2 => poe2.clone(),
            };
            let fonts = self.fonts.to_vec();
            gallery
                .interactive_shot(
                    cx,
                    &format!("settings-{name}"),
                    self.settings_size,
                    |window, cx| SettingsWindow::new(store, model, fonts, section, window, cx),
                    prepare,
                )
                .await;
        }
        let noted: &[(&str, SettingsSection, Prepare)] = &[
            ("memo-many", SettingsSection::Memo, nothing),
            ("memo-quick-long", SettingsSection::Memo, |_, cx| {
                scroll_down(cx);
                try_click(cx, "qol-quick-note-input");
                cx.simulate_input(&"가나다라 ".repeat(80));
                cx.run_until_parked();
                scroll_down(cx);
            }),
            ("alarm-many", SettingsSection::Alarm, nothing),
        ];
        for &(name, section, prepare) in noted {
            let store = self.store(cx, enabled.clone());
            let (model, fonts) = (self.model.clone(), self.fonts.to_vec());
            let qol = cx.new(|_| notes_model());
            gallery
                .interactive_shot(
                    cx,
                    &format!("settings-{name}"),
                    self.settings_size,
                    |window, cx| {
                        SettingsWindow::new(store, model, fonts, section, window, cx)
                            .with_qol(qol, window, cx)
                    },
                    prepare,
                )
                .await;
        }
        cx.update(|cx| {
            cx.set_global(MapDisplay {
                enabled: true,
                notes_writable: true,
                snapshot: Rc::new(fixtures::long_map_tracker()),
            });
        });
        let map_notes: [(&str, Prepare); 2] = [
            ("map-tracker-notes", nothing),
            ("map-tracker-notes-edit", |_, cx| {
                try_click(cx, "settings-map-run-edit-0");
                scroll_down(cx);
            }),
        ];
        for (name, prepare) in map_notes {
            let store = self.store(cx, enabled.clone());
            let (model, fonts) = (self.model.clone(), self.fonts.to_vec());
            gallery
                .interactive_shot(
                    cx,
                    &format!("settings-{name}"),
                    self.settings_size,
                    |window, cx| {
                        let section = SettingsSection::MapTracker;
                        SettingsWindow::new(store, model, fonts, section, window, cx)
                    },
                    prepare,
                )
                .await;
        }
        cx.update(|cx| cx.set_global(MapDisplay::default()));
        Ok(())
    }

    async fn large_settings(&self, gallery: &mut Gallery, cx: &mut AsyncApp, theme: &Theme) {
        let mut large = self.base.clone();
        large.ui.font_size = LARGE;
        large.stash_ninja.enabled = true;
        let laptop = PhysicalRect {
            x: 0,
            y: 0,
            width: 1366,
            height: 768,
        };
        let rect = settings_rect(laptop, SettingsWindow::content_size(LARGE), None);
        cx.update(|cx| cx.set_global(Theme::new(theme.font_family.clone(), &large.ui)));
        for section in SETTINGS {
            if section == SettingsSection::General {
                continue;
            }
            let ends: [(&str, Prepare); 2] = [("", nothing), ("-end", to_end)];
            for (suffix, prepare) in ends {
                let store = self.store(cx, large.clone());
                let (model, fonts) = (self.model.clone(), self.fonts.to_vec());
                gallery
                    .interactive_shot(
                        cx,
                        &format!("settings-{}{suffix}-48px-1366", section.token()),
                        (rect.width, rect.height),
                        |window, cx| SettingsWindow::new(store, model, fonts, section, window, cx),
                        prepare,
                    )
                    .await;
            }
        }
    }

    async fn overlays(&self, gallery: &mut Gallery, cx: &mut AsyncApp) {
        for (game, prefix) in [(Game::Poe1, "poe1"), (Game::Poe2, "poe2")] {
            for &tab in SheetTab::for_game(game) {
                gallery
                    .shot(
                        cx,
                        &format!("cheatsheets-{prefix}-{}", tab.token()),
                        (760, 540),
                        |_, _| CheatSheetView::new(game, tab),
                    )
                    .await;
            }
        }
        gallery
            .shot(
                cx,
                "menu-widget-poe2",
                MenuWidget::physical_size(FONT_SIZE),
                |_, _| {
                    MenuWidget::new(
                        WidgetModules {
                            guide: true,
                            notepad: true,
                            alarm: true,
                            cheatsheets: true,
                            anoints: Some(Game::Poe2),
                            map_tracker: true,
                        },
                        WidgetActive::default(),
                    )
                },
            )
            .await;
        for (name, snapshot) in [
            ("map-tracker-empty", MapTrackerSnapshot::default()),
            ("map-tracker-long", fixtures::long_map_tracker()),
        ] {
            gallery
                .shot(cx, name, (432, 440), |_, _| MapTrackerView::new(snapshot))
                .await;
        }
        for (name, target) in [
            ("map-tracker-long-stats", "map-tracker-tab-maps"),
            ("map-tracker-long-filter", "map-tracker-same-map"),
        ] {
            gallery
                .interactive_shot(
                    cx,
                    name,
                    (432, 440),
                    |_, _| MapTrackerView::new(fixtures::long_map_tracker()),
                    |_, cx| try_click(cx, target),
                )
                .await;
        }
        gallery
            .interactive_shot(
                cx,
                "map-tracker-run-tooltip",
                (432, 440),
                |_, _| MapTrackerView::new(fixtures::long_map_tracker()),
                |_, cx| hover(cx, "map-tracker-run-1"),
            )
            .await;
        gallery
            .shot(cx, "anoints-poe2-empty", (588, 400), |_, _| {
                let missing = exile_core::anoints::LoadStatus::Missing;
                let data = (Default::default(), missing);
                exile_app::ui::anoints::AnointsView::new(Game::Poe2, data, vec![])
            })
            .await;
        let rows: Vec<MenuRow> = (0..14)
            .map(|entry_index| MenuRow::Item {
                list_id: "vendor".into(),
                entry_index,
                name: format!("{entry_index}번째 아주 긴 이름을 붙인 정규식 항목과 저항 조건"),
                category: "보관함 고정 칸".into(),
            })
            .collect();
        gallery
            .shot(cx, "search-menu-long", (360, 420), |_, cx| {
                let mut menu = SearchMenu::default();
                menu.set_rows(rows, cx);
                menu
            })
            .await;
    }

    async fn double_size(&self, gallery: &mut Gallery, cx: &mut AsyncApp, theme: &Theme) {
        let ui = DisplaySettings {
            font_size: DOUBLE,
            ..Default::default()
        };
        cx.update(|cx| cx.set_global(Theme::new(theme.font_family.clone(), &ui)));
        gallery
            .shot(cx, "map-info-28px", (1040, 860), |_, _| {
                MapInfoView::new(fixtures::map_report(), true)
            })
            .await;
        gallery
            .interactive_shot(
                cx,
                "map-tracker-stats-28px",
                (864, 880),
                |_, _| MapTrackerView::new(fixtures::map_tracker()),
                |_, cx| try_click(cx, "map-tracker-tab-maps"),
            )
            .await;
        gallery
            .shot(cx, "cheatsheets-28px", (1520, 1080), |_, _| {
                CheatSheetView::new(Game::Poe1, SheetTab::Betrayal)
            })
            .await;
        gallery
            .shot(cx, "alarm-28px", (840, 720), |_, cx| {
                let model = cx.new(|_| notes_model());
                exile_app::ui::notepad::AlarmView::new(model, cx)
            })
            .await;
        gallery
            .shot(cx, "guide-panel-28px", (880, 464), |_, cx| {
                GuidePanel::new(self.model.clone(), cx)
            })
            .await;
        gallery
            .shot(
                cx,
                "guide-select-28px",
                guide_select::physical_size(DOUBLE, 2, false),
                |_, cx| GuideSelect::new(self.model.clone(), cx),
            )
            .await;
        for (name, mut menu) in [
            ("item-info-28px", item_info_menu()),
            ("item-menu-fast-travel-28px", fast_travel_menu()),
        ] {
            let size = cx.update(|cx| menu.physical_size(cx, 1280));
            gallery.shot(cx, name, size, |_, _| menu).await;
        }
        gallery
            .shot(cx, "essence-table-28px", (1100, 300), |_, _| {
                EssenceTableView::new(
                    exile_core::essence::poe1_table_for("Wailing Essence of Hatred").unwrap(),
                )
            })
            .await;
    }

    async fn passive_tree(&self, gallery: &mut Gallery, cx: &mut AsyncApp) -> Result<()> {
        use exile_app::ui::{gallery as views, tree_view::TreeScreen};
        use exile_core::tree::data::TreeData;

        let model = fixtures::tree_session(self.fixtures, &self.base)?;
        let tree = || TreeData::load(&self.fixtures.join("tree/data-3.29.1.json"));
        for (name, screen, size) in [
            ("tree-main", TreeScreen::Main, (1000, 900)),
            ("tree-overview", TreeScreen::Overview, (960, 940)),
        ] {
            let data = tree().map_err(|error| anyhow!("{error}"))?;
            gallery
                .shot(cx, name, size, |_, _| {
                    views::tree(&model.session, data, screen, 1080)
                })
                .await;
        }
        for (name, width) in [("tree-header", 640), ("tree-header-narrow", 200)] {
            let data = tree().map_err(|error| anyhow!("{error}"))?;
            gallery
                .shot(cx, name, (width, 32), |_, cx| {
                    views::tree_header(&model.session, data, cx)
                })
                .await;
        }
        Ok(())
    }
}
