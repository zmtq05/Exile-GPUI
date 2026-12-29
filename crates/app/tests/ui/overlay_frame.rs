use std::{cell::Cell, path::Path, rc::Rc, sync::Arc};

use exile_app::{
    omni::{CalibrationTarget, PasteState},
    paste::PasteOutcome,
    session::Session,
    slots::SlotBank,
    ui::{
        DebugState, SessionModel,
        acquire_popup::{AcquireView, Input as AcquireInput},
        anoints::{AnointsEvent, AnointsView},
        calibrate::{CalibrateEvent, CalibrateView},
        cheatsheets::{CheatSheetEvent, CheatSheetView, UserSheetEntry, scan_user_sheets},
        essence_table::EssenceTableView,
        gem_links::{GemLinksEvent, GemLinksView},
        guide_select::{GuideSelect, GuideSelectEvent},
        item_menu::{ItemMenuEvent, ItemMenuWindow},
        map_info::{MapInfoEvent, MapInfoView},
        map_tracker::{LOG_PAUSED, LOG_STALE, LOG_UNREADABLE, MapTrackerEvent, MapTrackerView},
        notepad::{AlarmEvent, AlarmView, QolModel},
        pob_notes::PobNotesView,
        search_menu::{MenuRow, SearchContext, SearchMenu, SearchMenuEvent},
        startup_window::{StartupInput, StartupState, StartupWindow},
        theme::{self, Theme},
    },
};
use exile_core::{
    anoints::{AnointDatabase, LoadStatus, StockLoadStatus},
    cheatsheets::SheetTab,
    datapack::{Classes, DataPack, GemKind},
    detect::Image,
    essence::poe1_table_for,
    game::Game,
    gem_links::{LinkGem, LinkGroup, LinkSet, LinkTarget},
    geometry::PhysicalSize,
    guide::{guide_files_in, read_guide_files},
    ids::{AreaId, GemId, StepId},
    map_info::{MapReport, MatchedMod, ModCategory, ModDanger},
    map_tracker::{
        ActiveMapSnapshot, MapHistoryStats, MapRunRecord, MapSessionStats, MapTrackerSnapshot,
    },
    progress::StepPos,
    settings::Settings,
    state::{Loaded, PobRaw, SlotState},
};
use gpui::{AppContext, Modifiers, TestAppContext, VisualTestContext, point, px, size};

fn install_theme(app: &mut TestAppContext) {
    app.update(|cx| {
        cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default()));
    });
}

fn fixtures_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures")
}

fn datapack() -> DataPack {
    DataPack::load(&fixtures_dir().join("datapack-mini"), Game::Poe1).unwrap()
}

fn session_model(app: &mut TestAppContext) -> gpui::Entity<SessionModel> {
    let mut pack = datapack();
    pack.quest_rewards.offers.clear();
    let catalog = &mut *pack;
    let vendor = catalog.vendor.as_mut().unwrap();
    vendor.rewards.truncate(1);
    vendor.rewards[0].act = 1;
    vendor.rewards[0].classes = Classes::All;
    let gem_name = catalog.names.gems[&vendor.rewards[0].gem].en.clone();
    let guide = read_guide_files(&guide_files_in(&fixtures_dir().join("guide/valid"))).unwrap();
    let pos = StepPos {
        act: 1,
        step: StepId("a1-001".into()),
    };
    let slot = SlotState {
        progress: exile_core::progress::Progress {
            display: pos.clone(),
            max: pos,
            last_area: Some(AreaId::from("1_1_town")),
            last_manual_at: None,
        },
        pob: Some(PobRaw {
            raw: format!(
                "<PathOfBuilding><Build className=\"Ranger\"/><Skills><SkillSet id=\"1\"><Skill><Gem nameSpec=\"{gem_name}\"/></Skill></SkillSet></Skills><Notes>Act 1\n노트</Notes></PathOfBuilding>"
            ),
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        ..Default::default()
    };
    let loaded = Loaded {
        value: slot,
        writable: true,
        notices: vec![],
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    let session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
    let debug = DebugState {
        game_foreground: true,
        ..Default::default()
    };
    app.new(|_| SessionModel {
        session,
        debug,
        force_redraw: false,
    })
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let center = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("닫기/조작 요소를 찾지 못함: {selector}"))
        .center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked_with_frame();
}

fn scroll_to_bottom(cx: &mut VisualTestContext, track_selector: &'static str) {
    let track = cx
        .debug_bounds(track_selector)
        .unwrap_or_else(|| panic!("스크롤바를 찾지 못함: {track_selector}"));
    cx.simulate_click(
        point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_until_parked_with_frame();
}

#[test]
fn every_public_title_bar_overlay_has_a_working_close_button() {
    // AcquireView
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let model = session_model(&mut app);
        let purchase = app.read(|cx| {
            let session = &model.read(cx).session;
            let mut paste = PasteState::default();
            let id = paste.purchase(session).unwrap().id;
            paste.complete(PasteOutcome::Done { id, restored: true }, session, true);
            paste.popup.unwrap()
        });
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let (_, mut cx) = app.add_window_view(|_, cx| {
            AcquireView::new(
                model,
                purchase,
                220,
                Rc::default(),
                Rc::new(move |_, input| {
                    if matches!(input, AcquireInput::Close) {
                        flag.set(true);
                    }
                }),
                cx,
            )
        });
        cx.simulate_resize(size(px(220.), px(200.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "purchase-close");
        assert!(closed.get(), "AcquireView close");
    }

    // AnointsView
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let db = AnointDatabase::parse(
            Game::Poe1,
            r#"{"amulets":[{"name":"Ward","oils":[1,1,1],"stats":["생명력 5%"]}],"rings":[]}"#,
        )
        .unwrap();
        let (view, mut cx) = app.add_window_view(|_, _| {
            AnointsView::new(Game::Poe1, (Arc::new(db), LoadStatus::Loaded(1)), vec![])
        });
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, AnointsEvent::Close) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(480.), px(420.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "anoints-close");
        assert!(closed.get(), "AnointsView close");
    }

    // CalibrateView
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let (view, ref mut cx) = app.add_window_view(|_, _| CalibrateView::default());
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, CalibrateEvent::Cancel) {
                    flag.set(true);
                }
            })
        });
        view.update_in(cx, |view, _, cx| {
            view.set_image(
                Image::new(320, 240, vec![0; 320 * 240 * 4]).unwrap(),
                &CalibrationTarget {
                    id: "vendor".into(),
                    name: "상인".into(),
                },
                cx,
            );
        });
        cx.simulate_resize(size(px(320.), px(240.)));
        cx.run_until_parked_with_frame();
        click(cx, "calibrate-close");
        assert!(closed.get(), "CalibrateView close");
    }

    // CheatSheetView
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let (view, mut cx) =
            app.add_window_view(|_, _| CheatSheetView::new(Game::Poe1, SheetTab::Betrayal));
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, CheatSheetEvent::Close) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(760.), px(540.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "cheat-sheet-close");
        assert!(closed.get(), "CheatSheetView close");
    }

    // GemLinksView
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let pack = datapack();
        let target = LinkTarget::Uncut(GemKind::Skill);
        let sets = vec![LinkSet {
            set_index: 0,
            set_title: Arc::from("세트 1"),
            groups: vec![LinkGroup {
                label: "".into(),
                gems: vec![LinkGem {
                    gem: Some(GemId::from("Metadata/Items/Gems/SkillGemFlameDash")),
                    name_spec: "Flame Dash".into(),
                    target: true,
                }],
            }],
        }];
        let (view, mut cx) =
            app.add_window_view(|_, _| GemLinksView::new(&pack, &target, sets).with_width(360));
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, GemLinksEvent::Close) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(360.), px(300.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "gem-links-close");
        assert!(closed.get(), "GemLinksView close");
    }

    // GuideSelect
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let model = session_model(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let (view, mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model, cx));
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, GuideSelectEvent::Close) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(360.), px(360.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "guide-close");
        assert!(closed.get(), "GuideSelect close");
    }

    // ItemMenuWindow
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let (view, mut cx) = app.add_window_view(|_, _| ItemMenuWindow::new(vec!["위키".into()]));
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, ItemMenuEvent::Close) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(280.), px(200.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "item-menu-close");
        assert!(closed.get(), "ItemMenuWindow close");
    }

    // MapInfoView
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let report = MapReport {
            title: "견본 지도".into(),
            item_rarity: None,
            tier: Some(16),
            quantity: Some(50),
            rarity: Some(20),
            pack_size: Some(15),
            waystone: None,
            atlas_loot: None,
            unidentified: false,
            corrupted: false,
            explicit_lines: 0,
            mods: Vec::new(),
            unknown_mods: Vec::new(),
        };
        let (view, mut cx) = app.add_window_view(|_, _| MapInfoView::new(report, false));
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, MapInfoEvent::Close) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(400.), px(420.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "map-info-close");
        assert!(closed.get(), "MapInfoView close");
    }

    // MapTrackerView
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let snapshot = MapTrackerSnapshot {
            current: None,
            stats: MapSessionStats::default(),
            recent_runs: Vec::new(),
            history: MapHistoryStats::default(),
            notes_revision: 0,
            notes: Vec::new(),
        };
        let (view, mut cx) = app.add_window_view(|_, _| MapTrackerView::new(snapshot));
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, MapTrackerEvent::Close) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(432.), px(460.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "map-tracker-close");
        assert!(closed.get(), "MapTrackerView close");
    }

    // AlarmView
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let qol = app.new(|_| QolModel::default());
        let (view, mut cx) = app.add_window_view(|_, cx| AlarmView::new(qol, cx));
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, AlarmEvent::Close) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(420.), px(420.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "alarm-close");
        assert!(closed.get(), "AlarmView close");
    }

    // PobNotesView (expanded)
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let model = session_model(&mut app);
        let (view, ref mut cx) = app.add_window_view(|_, cx| PobNotesView::new(model, cx));
        cx.simulate_resize(size(px(500.), px(400.)));
        cx.run_until_parked_with_frame();
        click(cx, "pob-notes-toggle");
        assert!(view.read_with(cx, |v, _| v.expanded()));
        click(cx, "pob-notes-toggle");
        assert!(
            !view.read_with(cx, |v, _| v.expanded()),
            "PobNotesView close"
        );
    }

    // SearchMenu
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let closed = Rc::new(Cell::new(false));
        let flag = Rc::clone(&closed);
        let (view, mut cx) = app.add_window_view(|_, cx| {
            let mut view = SearchMenu::default();
            view.set_context(
                SearchContext {
                    title: "상인".into(),
                    hotkey: None,
                    wheel_hint: false,
                },
                cx,
            );
            view.set_rows(
                vec![MenuRow::Item {
                    list_id: "vendor".into(),
                    entry_index: 0,
                    category: "상인".into(),
                    name: "이동 속도".into(),
                }],
                cx,
            );
            view
        });
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, SearchMenuEvent::Close { .. }) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(360.), px(280.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "search-menu-close");
        assert!(closed.get(), "SearchMenu close");
    }

    // StartupWindow
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let (tx, rx) = async_channel::unbounded();
        let (_, mut cx) = app.add_window_view(|_, _| {
            StartupWindow::new(
                Game::Poe1,
                StartupState::Working {
                    text: "준비 중".into(),
                    progress: Some(0.5),
                    can_cancel: true,
                },
                tx,
            )
        });
        cx.simulate_resize(size(px(480.), px(200.)));
        cx.run_until_parked_with_frame();
        click(&mut cx, "startup-close");
        assert_eq!(rx.try_recv().ok(), Some(StartupInput::Close));
    }
}

#[test]
fn cheatsheet_header_keeps_fixed_height_and_centers_user_tabs_with_edge_to_edge_footer_and_error() {
    let temp = tempfile::tempdir().unwrap();
    for name in ["알파.png", "베타 시트 아주 긴 이름 테스트.png"] {
        image::RgbImage::from_pixel(24, 16, image::Rgb([18, 36, 72]))
            .save(temp.path().join(name))
            .unwrap();
    }
    let sheets: Vec<UserSheetEntry> = scan_user_sheets(temp.path());

    // 1. Header height must not change when user sheets are present vs absent.
    let mut app_empty = TestAppContext::single();
    install_theme(&mut app_empty);
    let (_, mut cx_empty) = app_empty.add_window_view(|_, _| {
        CheatSheetView::new(Game::Poe1, SheetTab::Betrayal).with_user_dir(temp.path().join("empty"))
    });
    cx_empty.simulate_scale_factor_change(1.);
    cx_empty.simulate_resize(size(px(760.), px(540.)));
    cx_empty.run_until_parked_with_frame();
    let empty_close = cx_empty.debug_bounds("cheat-sheet-close").unwrap();
    let empty_filter = cx_empty.debug_bounds("cheatsheet-filter-high").unwrap();

    let mut app_loaded = TestAppContext::single();
    install_theme(&mut app_loaded);
    let (_, mut cx_loaded) = app_loaded.add_window_view(|_, _| {
        CheatSheetView::new(Game::Poe1, SheetTab::Betrayal)
            .with_user_dir(temp.path().to_path_buf())
            .with_user_sheets(sheets)
            .with_clipboard(|| Ok(None))
    });
    cx_loaded.simulate_scale_factor_change(1.);
    cx_loaded.simulate_resize(size(px(760.), px(540.)));
    cx_loaded.run_until_parked_with_frame();
    let loaded_close = cx_loaded.debug_bounds("cheat-sheet-close").unwrap();
    let loaded_builtin_tab = cx_loaded.debug_bounds("cheat-sheet-tab-배신").unwrap();
    let loaded_user_tab = cx_loaded.debug_bounds("cheat-sheet-user-tab-0").unwrap();
    let loaded_filter = cx_loaded.debug_bounds("cheatsheet-filter-high").unwrap();

    // Header height did not jump (close button y and body filter top stay identical).
    assert_eq!(
        loaded_close.center().y,
        empty_close.center().y,
        "header jumped when user sheets loaded: empty={empty_close:?} loaded={loaded_close:?}"
    );
    assert_eq!(
        loaded_filter.top(),
        empty_filter.top(),
        "body shifted down when user sheets loaded: empty={empty_filter:?} loaded={loaded_filter:?}"
    );
    // User tab height and vertical alignment match built-in tab (no .block() bug).
    assert_eq!(
        loaded_user_tab.size.height, loaded_builtin_tab.size.height,
        "user tab height mismatch: user={loaded_user_tab:?} builtin={loaded_builtin_tab:?}"
    );
    assert!(
        (loaded_user_tab.center().y - loaded_builtin_tab.center().y)
            .as_f32()
            .abs()
            <= 0.5,
        "user tab vertical center mismatch: user={loaded_user_tab:?} builtin={loaded_builtin_tab:?}"
    );

    // 2. Footer spans edge-to-edge (not inset inside padded body).
    let legend = cx_loaded.debug_bounds("cheatsheet-legend").unwrap();
    assert!(
        legend.left() <= px(2.) && legend.right() >= px(758.),
        "cheatsheet footer must span full inner width (edge-to-edge), got {legend:?}"
    );

    // 3. paste_error renders with the error icon.
    click(&mut cx_loaded, "cheat-sheet-paste");
    assert!(cx_loaded.debug_bounds("overlay-message").is_some());
    assert!(
        cx_loaded.debug_bounds("notice-icon:error").is_some(),
        "paste_error must render as an error"
    );
}

#[test]
fn last_body_row_scrolls_fully_above_footer_in_scrollable_overlays() {
    // CheatSheetView (Betrayal tab at compact height)
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let (_, mut cx) =
            app.add_window_view(|_, _| CheatSheetView::new(Game::Poe1, SheetTab::Betrayal));
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(760.), px(360.)));
        cx.run_until_parked_with_frame();
        scroll_to_bottom(&mut cx, "cheatsheet-scrollbar");
        let last = cx.debug_bounds("cheat-sheet-row-힐록").unwrap();
        let footer = cx.debug_bounds("cheatsheet-legend").unwrap();
        assert!(
            last.bottom() <= footer.top(),
            "cheatsheet last row {last:?} overlapped footer {footer:?}"
        );
    }

    // MapInfoView
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let mods: Vec<MatchedMod> = (0..18)
            .map(|i| MatchedMod {
                id: Box::leak(format!("mod-{i}").into_boxed_str()),
                label: Box::leak(format!("위험 모드 {i}").into_boxed_str()),
                category: ModCategory::Monsters,
                danger: ModDanger::Warn,
                raw_line: format!("Raw line {i}"),
            })
            .collect();
        let report = MapReport {
            title: "견본 경로석".into(),
            item_rarity: Some(exile_core::item_text::Rarity::Rare),
            tier: Some(15),
            quantity: Some(72),
            rarity: Some(41),
            pack_size: Some(16),
            waystone: None,
            atlas_loot: Some(15),
            unidentified: false,
            corrupted: false,
            explicit_lines: 6,
            mods,
            unknown_mods: Vec::new(),
        };
        let (_, mut cx) = app.add_window_view(|_, _| MapInfoView::new(report, true));
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(520.), px(430.)));
        cx.run_until_parked_with_frame();
        scroll_to_bottom(&mut cx, "map-info-scrollbar");
        let last = cx.debug_bounds("map-info-mod-Warn-mod-17").unwrap();
        let footer = cx.debug_bounds("map-info-copy").unwrap();
        let list = cx.debug_bounds("map-info-mods").unwrap();
        assert!(
            last.bottom() <= list.bottom() && list.bottom() < footer.top(),
            "map-info last row {last:?} list {list:?} footer {footer:?}"
        );
    }

    // MapTrackerView (Recent tab & Maps tab)
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let (_, ref mut cx) = app.add_window_view(|_, _| MapTrackerView::new(tracker_snapshot(20)));
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(432.), px(460.)));
        cx.run_until_parked_with_frame();

        scroll_to_bottom(cx, "map-tracker-scrollbar");
        let last_run = cx.debug_bounds("map-tracker-run-19").unwrap();
        let footer = cx.debug_bounds("map-tracker-actions").unwrap();
        let list = cx.debug_bounds("map-tracker-runs").unwrap();
        assert!(
            last_run.bottom() <= list.bottom() && last_run.bottom() <= footer.top(),
            "map-tracker recent last row {last_run:?} list {list:?} footer {footer:?}"
        );

        click(cx, "map-tracker-tab-maps");
        scroll_to_bottom(cx, "map-tracker-scrollbar");
        let last_map = cx.debug_bounds("map-tracker-map-19:area-19").unwrap();
        let footer = cx.debug_bounds("map-tracker-actions").unwrap();
        let list = cx.debug_bounds("map-tracker-runs").unwrap();
        assert!(
            last_map.bottom() <= list.bottom() && last_map.bottom() <= footer.top(),
            "map-tracker maps last row {last_map:?} list {list:?} footer {footer:?}"
        );
    }

    // SearchMenu
    {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let (_, mut cx) = app.add_window_view(|_, cx| {
            let mut view = SearchMenu::default();
            view.set_context(
                SearchContext {
                    title: "상인".into(),
                    hotkey: None,
                    wheel_hint: true,
                },
                cx,
            );
            view.set_rows(
                (0..20)
                    .map(|i| MenuRow::Item {
                        list_id: "vendor".into(),
                        entry_index: i,
                        category: "상인".into(),
                        name: format!("항목 {i}"),
                    })
                    .collect(),
                cx,
            );
            view
        });
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(360.), px(260.)));
        cx.run_until_parked_with_frame();
        scroll_to_bottom(&mut cx, "search-menu-scrollbar");
        let last = cx.debug_bounds("search-row-19").unwrap();
        let list = cx.debug_bounds("search-menu-rows").unwrap();
        assert!(
            last.bottom() <= list.bottom() && list.bottom() < px(260.),
            "search-menu last row {last:?} list {list:?}"
        );
    }
}

#[gpui::test]
fn calibrate_controls_header_divider_spans_full_panel_width(app: &mut TestAppContext) {
    let _leaks = crate::leak_check::LeakCheck::new(app);
    install_theme(app);
    let (view, mut cx) = app.add_window_view(|_, _| CalibrateView::default());
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(640.), px(480.)));
    view.update_in(&mut cx, |view, _, cx| {
        view.set_image(
            Image::new(640, 480, vec![0; 640 * 480 * 4]).unwrap(),
            &CalibrationTarget {
                id: "vendor".into(),
                name: "상인".into(),
            },
            cx,
        );
    });
    cx.run_until_parked_with_frame();

    let controls = cx.debug_bounds("calibrate-controls").unwrap();
    let header = cx
        .debug_bounds("overlay-header")
        .expect("calibrate-controls must use overlay_panel header");
    assert!(
        (header.left() - (controls.left() + px(theme::BORDER_WIDTH)))
            .as_f32()
            .abs()
            <= 0.5,
        "header left inset: header={header:?} controls={controls:?}"
    );
    assert!(
        (header.right() - (controls.right() - px(theme::BORDER_WIDTH)))
            .as_f32()
            .abs()
            <= 0.5,
        "header right inset: header={header:?} controls={controls:?}"
    );
}

#[test]
fn essence_table_scrollbar_gutter_does_not_crowd_table_or_border() {
    let mut app = TestAppContext::single();
    install_theme(&mut app);
    let table = poe1_table_for("Shrieking Essence of Zeal").unwrap();
    let (_, mut cx) = app.add_window_view(|_, _| {
        EssenceTableView::new(table).with_max_size(PhysicalSize {
            width: 320,
            height: 150,
        })
    });
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(640.), px(400.)));
    cx.run_until_parked_with_frame();

    let panel = cx.debug_bounds("essence-table").unwrap();
    let value = cx.debug_bounds("essence-value-0").unwrap();
    let track = cx.debug_bounds("essence-table-scrollbar").unwrap();
    assert!(
        value.right() + px(2.) <= track.left(),
        "essence table content crowds scrollbar: value={value:?} track={track:?}"
    );
    assert!(
        track.right() + px(2.) <= panel.right(),
        "essence table scrollbar crowds panel edge: track={track:?} panel={panel:?}"
    );
}

/// `rows`를 재고 `show`로 메시지를 띄운 뒤, 줄이 그대로 있고 메시지가 바닥줄 안에 있는지 본다.
fn assert_message_stays_in_the_footer(
    cx: &mut VisualTestContext,
    rows: &[&'static str],
    footer: &'static str,
    show: impl FnOnce(&mut VisualTestContext),
) {
    let bounds = |cx: &mut VisualTestContext| {
        rows.iter()
            .chain([&footer])
            .map(|&row| (row, cx.debug_bounds(row).unwrap_or_else(|| panic!("{row}"))))
            .collect::<Vec<_>>()
    };
    let before = bounds(cx);
    assert!(cx.debug_bounds("overlay-message").is_none());
    show(cx);
    cx.run_until_parked_with_frame();
    let message = cx.debug_bounds("overlay-message").expect("message");
    assert_eq!(bounds(cx), before, "메시지가 줄을 밀었다");
    let (_, footer) = before.last().unwrap();
    assert!(
        message.top() >= footer.top() && message.bottom() <= footer.bottom(),
        "메시지 {message:?}가 바닥줄 {footer:?} 밖에 있다"
    );
}

// 젬 세공은 공개되지 않아 `ui/gem_cut.rs`의 테스트가 같은 것을 본다.
#[test]
fn a_message_never_pushes_the_content_of_an_overlay() {
    // 치트시트: 내장 탭과 이미지 탭
    let temp = tempfile::tempdir().unwrap();
    image::RgbImage::from_pixel(24, 16, image::Rgb([18, 36, 72]))
        .save(temp.path().join("알파.png"))
        .unwrap();
    let mut app = TestAppContext::single();
    install_theme(&mut app);
    let sheets = scan_user_sheets(temp.path());
    let (_, ref mut cx) = app.add_window_view(|_, _| {
        CheatSheetView::new(Game::Poe1, SheetTab::Betrayal)
            .with_user_dir(temp.path().to_path_buf())
            .with_user_sheets(sheets)
            .with_clipboard(|| Ok(None))
    });
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked_with_frame();
    assert_message_stays_in_the_footer(
        cx,
        &[
            "cheatsheet-filter-high",
            "cheatsheet-matrix-header",
            "cheat-sheet-row-힐록",
        ],
        "cheatsheet-legend",
        |cx| click(cx, "cheat-sheet-paste"),
    );
    click(cx, "cheat-sheet-user-tab-0");
    assert_message_stays_in_the_footer(
        cx,
        &["cheatsheet-user-file:알파.png", "cheatsheet-user-image"],
        "cheatsheet-user-footer",
        |cx| click(cx, "cheat-sheet-paste"),
    );

    // 성유 조합: 폴더를 파일 자리에 두면 재고를 쓸 수 없다.
    let mut app = TestAppContext::single();
    install_theme(&mut app);
    let (view, mut cx) = app.add_window_view(|_, _| {
        let db = AnointDatabase::parse(
            Game::Poe1,
            r#"{"amulets":[{"name":"Ward","oils":[2,1,1],"stats":["생명력"]}],"rings":[]}"#,
        )
        .unwrap();
        AnointsView::new(Game::Poe1, (Arc::new(db), LoadStatus::Loaded(1)), vec![]).with_inventory(
            Arc::new(datapack()),
            temp.path().to_path_buf(),
            StockLoadStatus::Missing,
        )
    });
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(600.), px(700.)));
    cx.run_until_parked_with_frame();
    assert_message_stays_in_the_footer(
        &mut cx,
        &[
            "anoints-stock-only",
            "anoints-search",
            "anoints-recipe-Ward",
        ],
        "anoints-footer",
        |cx| {
            view.update(cx, |view, cx| {
                view.set_save_failed(true);
                cx.notify();
            })
        },
    );

    // 맵 기록
    let mut app = TestAppContext::single();
    install_theme(&mut app);
    let (view, ref mut cx) = app.add_window_view(|_, _| MapTrackerView::new(tracker_snapshot(2)));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(432.), px(460.)));
    cx.run_until_parked_with_frame();
    assert_message_stays_in_the_footer(
        cx,
        &[
            "map-tracker-panel",
            "map-tracker-current-name",
            "map-tracker-run-0",
            "map-tracker-reset",
            "map-tracker-copy",
        ],
        "map-tracker-actions",
        |cx| view.update(cx, |view, cx| view.set_status(Some(LOG_PAUSED), cx)),
    );
    // 넓은 창에서와 너비가 같으면 잘리지 않은 것이다.
    for status in [LOG_PAUSED, LOG_STALE, LOG_UNREADABLE] {
        view.update(cx, |view, cx| view.set_status(Some(status), cx));
        let [narrow, wide] = [432., 900.].map(|width| {
            cx.simulate_resize(size(px(width), px(460.)));
            cx.run_until_parked_with_frame();
            cx.debug_bounds("overlay-message-text").unwrap().size.width
        });
        assert_eq!(narrow, wide, "{status}");
    }
}

#[test]
fn the_cheat_sheet_footer_keeps_its_height_with_and_without_the_restore_button() {
    let heights = [None, Some(Default::default())].map(|ranks| {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let (_, mut cx) = app.add_window_view(|_, _| {
            CheatSheetView::new(Game::Poe1, SheetTab::Betrayal).with_betrayal_ranks(ranks.clone())
        });
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(760.), px(540.)));
        cx.run_until_parked_with_frame();
        assert_eq!(
            cx.debug_bounds("cheatsheet-rank-reset").is_some(),
            ranks.is_some()
        );
        cx.debug_bounds("cheatsheet-legend").unwrap().size.height
    });
    assert_eq!(heights[0], heights[1]);
}

#[test]
fn align_map_history_scroll_is_clipped_above_interactive_footer() {
    for (height, scale) in [(440., 1.), (445., 1.), (430., 1.25), (410., 1.)] {
        let mut app = TestAppContext::single();
        install_theme(&mut app);
        let (view, ref mut cx) =
            app.add_window_view(|_, _| MapTrackerView::new(tracker_snapshot(20)));
        let copies = Rc::new(Cell::new(0));
        let received = copies.clone();
        let _subscription = cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event: &MapTrackerEvent, _| {
                if matches!(event, MapTrackerEvent::CopySession(_)) {
                    received.set(received.get() + 1);
                }
            })
        });
        cx.simulate_scale_factor_change(scale);
        cx.simulate_resize(size(px(432. / scale), px(height / scale)));
        cx.run_until_parked_with_frame();
        let panel = cx.debug_bounds("map-tracker-panel").unwrap();
        for (tab, last) in [
            ("map-tracker-tab-recent", "map-tracker-run-19"),
            ("map-tracker-tab-maps", "map-tracker-map-19:area-19"),
        ] {
            click(cx, tab);
            let list = cx.debug_bounds("map-tracker-runs").unwrap();
            let footer = cx.debug_bounds("map-tracker-actions").unwrap();
            assert!(
                (list.bottom() - footer.top()).abs() <= px(0.5),
                "{height} {tab} {list:?} {footer:?}"
            );
            if height == 440. && tab == "map-tracker-tab-recent" {
                let sixth = cx.debug_bounds("map-tracker-run-5").unwrap();
                assert!(
                    sixth.top() < list.bottom() && sixth.bottom() > list.bottom(),
                    "{sixth:?} {list:?}"
                );
            }
            scroll_to_bottom(cx, "map-tracker-scrollbar");
            let last = cx.debug_bounds(last).unwrap();
            assert!(
                last.top() >= list.top() && last.bottom() <= footer.top() + px(0.5),
                "{height} {tab} {last:?}"
            );
            click(cx, "map-tracker-copy");
        }
        assert_eq!(copies.get(), 2);
        assert_eq!(cx.debug_bounds("map-tracker-panel").unwrap(), panel);
    }
}

fn tracker_snapshot(count: usize) -> MapTrackerSnapshot {
    let runs: Vec<MapRunRecord> = (0..count)
        .map(|i| MapRunRecord {
            started_at: "2000-01-01T00:02:00Z".into(),
            area_id: format!("area-{i}"),
            name: format!("견본 지도 {i}"),
            level: 82,
            elapsed_secs: 180 + i as u64,
            deaths: 0,
            portals: 1,
            mechanics: Vec::new(),
            note: String::new(),
        })
        .collect();
    MapTrackerSnapshot {
        current: Some(ActiveMapSnapshot {
            generation: 1,
            area_id: "area-0".into(),
            name: "견본 사원".into(),
            level: 83,
            elapsed_secs: 73,
            deaths: 0,
            portals: 2,
            mechanics: Vec::new(),
            active: true,
        }),
        stats: MapSessionStats {
            completed_runs: count as u32,
            total_secs: 3600,
            avg_secs: 180,
            total_deaths: 0,
            total_portals: 20,
        },
        history: MapHistoryStats::from_oldest_first(&runs),
        recent_runs: runs,
        notes_revision: 0,
        notes: Vec::new(),
    }
}
