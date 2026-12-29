use std::sync::Arc;

use exile_app::ui::{
    anoints::{AnointsEvent, AnointsView, StockStrip},
    theme::{self, Theme},
};
use exile_core::{
    anoints::{AnointDatabase, LoadStatus, RECIPES_FILE, StockLoadStatus},
    game::Game,
    input::Mode,
};
use exile_platform::hook::TextKey;
use futures::{FutureExt as _, StreamExt as _};
use gpui::{
    Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
    size,
};

const RECIPES: &str = r#"{
    "amulets":[
        {"name":"Ward","oils":[2,1,1],"stats":["최대 생명력 5% 증가","방어도 10% 증가"]},
        {"name":"Dash","oils":[1,1,1],"stats":["이동 속도 5% 증가"]}
    ],
    "rings":[{"oils":[1,2],"stats":["냉각의 탑의 피해 25% 증가"]}]
}"#;

fn theme_for(app: &mut TestAppContext) {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
}

fn open(
    app: &mut TestAppContext,
    game: Game,
    db: AnointDatabase,
    stock: Vec<u32>,
) -> VisualTestContext {
    theme_for(app);
    let status = match db.amulets.len() + db.rings.len() {
        0 => LoadStatus::Missing,
        n => LoadStatus::Loaded(n),
    };
    let (_, cx) = app.add_window_view(|_, _| AnointsView::new(game, (Arc::new(db), status), stock));
    cx.simulate_resize(size(px(780.), px(620.)));
    cx.run_until_parked_with_frame();
    cx
}

fn click(cx: &mut VisualTestContext, selector: &'static str, button: MouseButton) {
    let center = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
        .center();
    cx.simulate_mouse_down(center, button, Modifiers::default());
    cx.simulate_mouse_up(center, button, Modifiers::default());
    cx.run_until_parked_with_frame();
}

#[test]
fn anoints_chips_include_exclude_reset_and_follow_the_tab() {
    let mut app = TestAppContext::single();
    let cx = &mut open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![],
    );
    click(cx, "anoints-keyword-0-off", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-keyword-0-include").is_some());
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
    assert!(cx.debug_bounds("anoints-recipe-Dash").is_none());
    click(cx, "anoints-keyword-0-include", MouseButton::Right);
    assert!(cx.debug_bounds("anoints-keyword-0-exclude").is_some());
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
    assert!(cx.debug_bounds("anoints-recipe-Dash").is_some());
    click(cx, "anoints-reset", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
    click(cx, "anoints-rings", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Clear + Sepia").is_some());
    assert!(cx.debug_bounds("anoints-keyword-0-off").is_none());
    click(cx, "anoints-amulets", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
}

#[test]
fn layout_shift_anoint_filter_keeps_neighbor_in_place_when_excluded() {
    let mut app = TestAppContext::single();
    let mut cx = open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![],
    );
    let chip = cx.debug_bounds("anoints-keyword-0-off").unwrap();
    let reset = cx.debug_bounds("anoints-reset").unwrap();
    cx.simulate_mouse_move(chip.center(), None, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds("anoints-reset").unwrap(), reset);
    for (from, button, to) in [
        (
            "anoints-keyword-0-off",
            MouseButton::Left,
            "anoints-keyword-0-include",
        ),
        (
            "anoints-keyword-0-include",
            MouseButton::Right,
            "anoints-keyword-0-exclude",
        ),
        ("anoints-reset", MouseButton::Left, "anoints-keyword-0-off"),
    ] {
        click(&mut cx, from, button);
        assert_eq!(cx.debug_bounds("anoints-reset").unwrap(), reset, "{to}");
        assert_eq!(cx.debug_bounds(to).unwrap(), chip, "{to}");
    }
}

#[test]
fn excluded_anoint_chip_keeps_its_red_under_the_pointer() {
    let mut app = TestAppContext::single();
    let cx = &mut open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![],
    );
    let chip = "anoints-keyword-0-exclude";
    click(cx, "anoints-keyword-0-off", MouseButton::Right);
    let bounds = cx.debug_bounds(chip).unwrap();
    let paint = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let bounds = bounds.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds == bounds)
                .expect("the excluded chip paints its fill")
                .background
        })
    };
    let red = |cx: &mut VisualTestContext, amount| {
        cx.update(|_, cx| {
            let theme = cx
                .global::<Theme>()
                .for_overlay(exile_core::settings::OverlayKind::Anoints);
            gpui::Background::from(theme.tint(theme.colors.danger, amount))
        })
    };
    let (rest, hover) = (red(cx, 0.18), red(cx, 0.26));

    let outside = point(px(1.), px(1.));
    for _ in 0..2 {
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.run_frame();
        assert_eq!(paint(cx), hover);
        cx.simulate_mouse_move(outside, None, Modifiers::default());
        cx.run_frame();
        assert_eq!(paint(cx), rest);
    }
}

#[test]
fn the_stock_strip_changes_craftable_results() {
    let mut app = TestAppContext::single();
    let cx = &mut open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![4],
    );
    click(cx, "anoints-stock-only", MouseButton::Left);
    click(cx, "anoints-upgrade", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Dash").is_some());
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
    let anoints = cx.update(|window, _| window.root::<AnointsView>().flatten().unwrap());
    let (_, ref mut strip) = app.add_window_view(|_, cx| StockStrip::new(anoints, cx));
    strip.simulate_resize(size(px(616.), px(62.)));
    strip.run_until_parked_with_frame();
    click(strip, "anoints-stock-0:4", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
    click(strip, "anoints-stock-0:5", MouseButton::Right);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
    let position = strip.debug_bounds("anoints-stock-0:4").unwrap().center();
    for (lines, count) in [(1., "anoints-stock-0:5"), (-1., "anoints-stock-0:4")] {
        strip.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., lines)),
            ..Default::default()
        });
        strip.run_until_parked_with_frame();
        assert!(strip.debug_bounds(count).is_some(), "휠 {lines}");
    }
}

#[test]
fn right_click_hides_a_recipe_until_restored() {
    let mut app = TestAppContext::single();
    let cx = &mut open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![],
    );
    click(cx, "anoints-recipe-Ward", MouseButton::Right);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
    assert!(cx.debug_bounds("anoints-recipe-Dash").is_some());
    click(cx, "anoints-unhide", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
}

#[test]
fn empty_poe2_anoints_show_the_data_notice_without_ring_tabs() {
    let mut app = TestAppContext::single();
    let mut cx = open(&mut app, Game::Poe2, AnointDatabase::default(), vec![]);
    assert!(
        cx.debug_bounds("anoints-result-status:데이터 팩에 조합 자료가 없습니다")
            .is_some()
    );
    assert!(cx.debug_bounds("anoints-rings").is_none());
    assert!(cx.debug_bounds("anoints-amulets").is_none());
}

#[test]
fn invalid_recipes_show_a_read_error_instead_of_missing_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(RECIPES_FILE);
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    std::fs::write(path, "{").unwrap();
    let (db, status) = AnointDatabase::load(Game::Poe2, dir.path());
    let mut app = TestAppContext::single();
    theme_for(&mut app);
    let (_, mut cx) =
        app.add_window_view(|_, _| AnointsView::new(Game::Poe2, (Arc::new(db), status), vec![]));
    cx.simulate_resize(size(px(780.), px(620.)));
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("anoints-result-status:조합 자료를 읽을 수 없습니다")
            .is_some()
    );
    assert!(
        cx.debug_bounds("anoints-result-status:데이터 팩에 조합 자료가 없습니다")
            .is_none()
    );
}

#[gpui::test]
fn anoints_set_stock_overwrites_tier_and_updates_craftable_results(app: &mut TestAppContext) {
    let _leaks = crate::leak_check::LeakCheck::new(app);
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let (view, ref mut cx) = app.add_window_view(|_, _| {
        AnointsView::new(
            Game::Poe1,
            (
                Arc::new(AnointDatabase::parse(Game::Poe1, RECIPES).unwrap()),
                LoadStatus::Loaded(3),
            ),
            vec![2, 0],
        )
    });
    cx.simulate_resize(size(px(780.), px(620.)));
    cx.run_until_parked_with_frame();
    click(cx, "anoints-stock-only", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
    let updated = view.update(cx, |view, cx| {
        let stock = view.set_stock(1, 1).unwrap();
        cx.notify();
        stock
    });
    cx.run_until_parked_with_frame();
    assert_eq!(updated[1], 1);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
    let overwritten = view.update(cx, |view, cx| {
        let stock = view.set_stock(1, 0).unwrap();
        cx.notify();
        stock
    });
    cx.run_until_parked_with_frame();
    assert_eq!(overwritten[1], 0);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
}

#[test]
fn anoints_scrollbar_click_moves_content() {
    let mut app = TestAppContext::single();
    let mut cx = open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![],
    );
    cx.simulate_resize(size(px(390.), px(90.)));

    cx.run_until_parked_with_frame();
    for (bar, row) in [
        ("anoints-scrollbar", "anoints-result-status:조합 2개"),
        ("anoints-results-scrollbar", "anoints-recipe-Dash"),
    ] {
        let top = cx.debug_bounds(row).unwrap().top();
        let track = cx.debug_bounds(bar).unwrap();
        cx.simulate_click(
            gpui::point(track.center().x, track.bottom() - px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked_with_frame();
        assert!(
            cx.debug_bounds(row).unwrap().top() < top,
            "{bar} {track:?} {top:?}"
        );
    }
}

#[test]
fn anoints_search_only_accepts_keys_in_default_mode() {
    let mut app = TestAppContext::single();
    theme_for(&mut app);
    let db = Arc::new(AnointDatabase::parse(Game::Poe1, RECIPES).unwrap());
    let (view, ref mut cx) = app
        .add_window_view(|_, _| AnointsView::new(Game::Poe1, (db, LoadStatus::Loaded(3)), vec![]));
    let mut events = cx.events(&view);
    cx.simulate_resize(size(px(780.), px(620.)));
    for (mode, note) in [
        (Some(Mode::Tree), false),
        (Some(Mode::Wheel), false),
        (None, false),
        (Some(Mode::Default), true),
    ] {
        view.update(cx, |view, cx| view.set_search_input(mode, note, cx));
        cx.run_until_parked_with_frame();
        click(cx, "anoints-search", MouseButton::Left);
        assert!(events.next().now_or_never().is_none());
        assert!(cx.debug_bounds("anoints-search-caret").is_none());
        assert!(cx.debug_bounds("anoints-search-hint").is_none());
        assert!(cx.debug_bounds("anoints-search-unavailable").is_some());

        view.update(cx, |view, cx| {
            view.set_search_input(Some(Mode::Default), false, cx)
        });
        cx.run_until_parked_with_frame();
        click(cx, "anoints-search", MouseButton::Left);
        assert!(matches!(
            events.next().now_or_never().flatten(),
            Some(AnointsEvent::TextKeys(Some(_)))
        ));
        assert!(cx.debug_bounds("anoints-search-caret").is_some());
        assert!(cx.debug_bounds("anoints-search-hint").is_some());
        assert!(cx.debug_bounds("anoints-search-unavailable").is_none());

        view.update(cx, |view, cx| view.set_search_input(mode, note, cx));
        cx.run_until_parked_with_frame();
        assert!(matches!(
            events.next().now_or_never().flatten(),
            Some(AnointsEvent::TextKeys(None))
        ));
        assert!(cx.debug_bounds("anoints-search-caret").is_none());
        assert!(cx.debug_bounds("anoints-search-hint").is_none());
    }
}

#[test]
fn typed_search_narrows_by_name_or_effect() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let mut pack =
        exile_core::datapack::DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap();
    for (en, ko) in [("Ward", "수호의 벽"), ("Dash", "질주")] {
        pack.passive_names.insert(en.into(), ko.into());
    }
    let mut app = TestAppContext::single();
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let db = Arc::new(AnointDatabase::parse(Game::Poe1, RECIPES).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let (view, ref mut cx) = app.add_window_view(|_, _| {
        AnointsView::new(Game::Poe1, (db, LoadStatus::Loaded(3)), vec![]).with_inventory(
            Arc::new(pack),
            dir.path().join("stock.json"),
            exile_core::anoints::StockLoadStatus::Missing,
        )
    });
    cx.simulate_resize(size(px(780.), px(620.)));
    cx.run_until_parked_with_frame();
    let shown = |cx: &mut VisualTestContext| {
        ["anoints-recipe-Ward", "anoints-recipe-Dash"].map(|row| cx.debug_bounds(row).is_some())
    };
    assert_eq!(shown(cx), [true, true]);

    click(cx, "anoints-search", MouseButton::Left);
    let id = view.update(cx, |view, cx| view.start_typing(cx)).unwrap();
    let type_keys = |cx: &mut VisualTestContext, id: u64, keys: &str| {
        view.update(cx, |view, cx| {
            keys.chars()
                .for_each(|key| view.type_key(id, TextKey::Char(key), cx))
        });
        cx.run_until_parked_with_frame();
    };
    type_keys(cx, id, "tngx");
    assert!(cx.debug_bounds("anoints-search-text:숳ㅌ").is_some());
    assert_eq!(shown(cx), [false, false]);
    view.update(cx, |view, cx| view.type_key(id, TextKey::Backspace, cx));
    cx.run_until_parked_with_frame();
    assert_eq!(
        shown(cx),
        [true, false],
        "조합 중인 `숳`도 수호의 벽을 찾는다"
    );
    click(cx, "anoints-search-clear", MouseButton::Left);
    assert_eq!(shown(cx), [true, true]);

    type_keys(cx, id, "dlehd");
    assert_eq!(shown(cx), [false, true], "효과의 이동을 찾는다");
    click(cx, "anoints-search-clear", MouseButton::Left);
    type_keys(cx, id, "ward");
    assert!(cx.debug_bounds("anoints-search-text:ward").is_some());
    assert_eq!(shown(cx), [true, false]);

    view.update(cx, |view, cx| view.type_key(id, TextKey::Enter, cx));
    type_keys(cx, id, "x");
    assert!(
        cx.debug_bounds("anoints-search-text:ward").is_some(),
        "입력을 끝낸 뒤 온 글쇠는 버린다"
    );
}

fn painted_fill(cx: &mut VisualTestContext, selector: &'static str) -> f32 {
    let bounds = cx.debug_bounds(selector).unwrap();
    cx.update(|window, _| {
        let scaled = bounds.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds == scaled)
            .map(|quad| quad.background.as_solid().map_or(0., |color| color.a))
            .fold(0f32, f32::max)
    })
}

#[test]
fn a_stock_cell_fills_under_the_pointer() {
    let mut app = TestAppContext::single();
    let mut cx = open(&mut app, Game::Poe1, AnointDatabase::default(), vec![]);
    let anoints = cx.update(|window, _| window.root::<AnointsView>().flatten().unwrap());
    let (_, ref mut strip) = app.add_window_view(|_, cx| StockStrip::new(anoints, cx));
    strip.simulate_resize(size(px(616.), px(62.)));
    strip.run_until_parked_with_frame();
    let cell = "anoints-stock-0:0";
    assert_eq!(painted_fill(strip, cell), 0.);
    let center = strip.debug_bounds(cell).unwrap().center();
    strip.simulate_mouse_move(center, None, Modifiers::default());
    strip.run_until_parked_with_frame();
    assert!(painted_fill(strip, cell) > 0.);
}

#[test]
fn sort_and_clear_buttons_are_as_high_as_the_chips() {
    let mut app = TestAppContext::single();
    let mut cx = open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![],
    );
    let chip = cx.debug_bounds("anoints-upgrade").unwrap().size.height;
    for button in ["anoints-cost", "anoints-reset"] {
        assert_eq!(
            cx.debug_bounds(button).unwrap().size.height,
            chip,
            "{button}"
        );
    }
}

#[test]
fn recipes_are_divided_and_the_footer_says_what_right_click_does() {
    let mut app = TestAppContext::single();
    let mut cx = open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![],
    );
    assert!(cx.debug_bounds("anoints-divider-0").is_none());
    assert!(cx.debug_bounds("anoints-divider-1").is_some());
    assert!(cx.debug_bounds("anoints-hint").is_some());
}

#[test]
fn stock_strip_only_locks_for_unwritable_inventory() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(exile_core::datapack::DataPack::load(&root, Game::Poe1).unwrap());
    for status in [
        StockLoadStatus::ReadError("권한 없음".into()),
        StockLoadStatus::Corrupt {
            backup_saved: false,
            error: String::new(),
        },
        StockLoadStatus::Corrupt {
            backup_saved: true,
            error: String::new(),
        },
        StockLoadStatus::Missing,
    ] {
        let writable = status.writable();
        let mut app = TestAppContext::single();
        theme_for(&mut app);
        let (view, _) = app.add_window_view(|_, _| {
            AnointsView::new(
                Game::Poe1,
                (Default::default(), LoadStatus::Missing),
                vec![],
            )
            .with_inventory(pack.clone(), "stock.json".into(), status)
        });
        let (_, ref mut strip) = app.add_window_view(|_, cx| StockStrip::new(view, cx));
        strip.simulate_resize(size(px(616.), px(62.)));
        strip.run_until_parked_with_frame();
        let cell = "anoints-stock-0:0";
        let center = strip.debug_bounds(cell).unwrap().center();
        strip.simulate_mouse_move(center, None, Modifiers::default());
        strip.run_until_parked_with_frame();
        assert_eq!(painted_fill(strip, cell) > 0., writable);
        assert_eq!(
            strip.debug_bounds("anoints-stock-locked").is_some(),
            !writable
        );
        click(strip, cell, MouseButton::Left);
        assert_eq!(strip.debug_bounds("anoints-stock-0:1").is_some(), writable);
    }
}

#[test]
fn a_stock_load_error_is_a_warning() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(exile_core::datapack::DataPack::load(&root, Game::Poe1).unwrap());
    let mut app = TestAppContext::single();
    theme_for(&mut app);
    let (_, mut cx) = app.add_window_view(|_, _| {
        AnointsView::new(
            Game::Poe1,
            (Arc::new(AnointDatabase::default()), LoadStatus::Missing),
            vec![],
        )
        .with_inventory(
            pack,
            "stock.json".into(),
            StockLoadStatus::Corrupt {
                backup_saved: true,
                error: String::new(),
            },
        )
    });
    cx.simulate_resize(size(px(600.), px(900.)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("notice-icon:warning").is_some());
}

#[test]
fn stock_tooltip_reveals_only_clipped_names_and_their_quantity() {
    let mut app = TestAppContext::single();
    let mut cx = open(&mut app, Game::Poe1, AnointDatabase::default(), vec![3; 14]);
    let anoints = cx.update(|window, _| window.root::<AnointsView>().flatten().unwrap());
    let (_, mut strip) = app.add_window_view(|_, cx| StockStrip::new(anoints.clone(), cx));
    strip.simulate_resize(size(px(616.), px(62.)));
    strip.run_until_parked_with_frame();
    let opalescent = strip.debug_bounds("anoints-stock-10:3").unwrap();
    let teal = strip.debug_bounds("anoints-stock-4:3").unwrap();
    assert!(opalescent.size.width > teal.size.width);
    for (target, hint, clipped) in [
        ("anoints-stock-10:3", "Opalescent 3개", true),
        ("anoints-stock-4:3", "Teal 3개", false),
    ] {
        let center = strip.debug_bounds(target).unwrap().center();
        strip.simulate_mouse_move(center, None, Modifiers::default());
        strip.advance_clock(std::time::Duration::from_secs(1));
        strip.run_until_parked_with_frame();
        assert_eq!(strip.debug_bounds(hint).is_some(), clipped, "{hint}");
        if clipped {
            anoints.update(&mut strip, |view, cx| {
                view.set_stock(10, 4).unwrap();
                cx.notify();
            });
            strip.run_until_parked_with_frame();
            assert!(strip.debug_bounds("anoints-stock-10:4").is_some());
            assert!(strip.debug_bounds("Opalescent 4개").is_some());
            assert!(strip.debug_bounds(hint).is_none());
        }
    }
}

#[test]
fn unreadable_stock_does_not_report_zero_in_a_tooltip() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(exile_core::datapack::DataPack::load(&root, Game::Poe1).unwrap());
    let mut app = TestAppContext::single();
    theme_for(&mut app);
    let (view, _) = app.add_window_view(|_, _| {
        AnointsView::new(
            Game::Poe1,
            (Arc::new(AnointDatabase::default()), LoadStatus::Missing),
            vec![0; 14],
        )
        .with_inventory(
            pack,
            "stock.json".into(),
            StockLoadStatus::ReadError(String::new()),
        )
    });
    let (_, mut strip) = app.add_window_view(|_, cx| StockStrip::new(view, cx));
    strip.simulate_resize(size(px(420.), px(62.)));
    strip.run_until_parked_with_frame();
    let center = strip.debug_bounds("anoints-stock-10:0").unwrap().center();
    strip.simulate_mouse_move(center, None, Modifiers::default());
    strip.advance_clock(std::time::Duration::from_secs(1));
    strip.run_until_parked_with_frame();
    assert!(strip.debug_bounds("anoints-stock-hint-locked").is_some());
}

#[test]
fn stock_tooltip_fits_the_strip_at_maximum_font_size() {
    let mut app = TestAppContext::single();
    let mut cx = open(&mut app, Game::Poe1, AnointDatabase::default(), vec![3; 14]);
    let anoints = cx.update(|window, _| window.root::<AnointsView>().flatten().unwrap());
    app.update(|cx| {
        cx.set_global(Theme::new(
            theme::FONT_FAMILY.into(),
            &exile_core::settings::DisplaySettings {
                font_size: 48,
                ..Default::default()
            },
        ))
    });
    let (_, mut strip) = app.add_window_view(|_, cx| StockStrip::new(anoints, cx));
    strip.simulate_resize(size(px(411.), px(41.)));
    strip.run_until_parked_with_frame();
    let center = strip.debug_bounds("anoints-stock-10:3").unwrap().center();
    strip.simulate_mouse_move(center, None, Modifiers::default());
    strip.advance_clock(std::time::Duration::from_secs(1));
    strip.run_until_parked_with_frame();
    let hint = strip.debug_bounds("Opalescent 3개").unwrap();
    assert!(hint.top() >= px(0.) && hint.bottom() <= px(41.), "{hint:?}");
}
