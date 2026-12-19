use std::sync::Arc;

use exile_app::ui::{
    anoints::AnointsView,
    theme::{self, Theme},
};
use exile_core::{anoints::AnointDatabase, game::Game};
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size};

const RECIPES: &str = r#"{
    "amulets":{
        "Ward":{"recipe":"2,1,1","stats":["Life","Armour"]},
        "Dash":{"recipe":"1,1,1","stats":["Movement Speed"]}
    },
    "rings":[{"recipe":"1, 2","stats":["Tower Damage"]}]
}"#;

fn open(
    app: &mut TestAppContext,
    game: Game,
    db: AnointDatabase,
    stock: Vec<u32>,
) -> &mut VisualTestContext {
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
        })
    });
    let (_, cx) = app.add_window_view(|_, _| AnointsView::new(game, Arc::new(db), stock));
    cx.simulate_resize(size(px(780.), px(620.)));
    cx.run_until_parked();
    cx
}

fn click(cx: &mut VisualTestContext, selector: &'static str, button: MouseButton) {
    let center = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
        .center();
    cx.simulate_mouse_down(center, button, Modifiers::default());
    cx.simulate_mouse_up(center, button, Modifiers::default());
    cx.run_until_parked();
}

#[test]
fn anoints_chips_include_exclude_reset_and_follow_the_tab() {
    let mut app = TestAppContext::single();
    let cx = open(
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
fn anoints_inventory_buttons_and_upgrade_change_craftable_results() {
    let mut app = TestAppContext::single();
    let cx = open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![4],
    );
    click(cx, "anoints-stock-only", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Dash").is_some());
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
    click(cx, "anoints-upgrade", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
    click(cx, "anoints-0-+", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
    click(cx, "anoints-0--", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
}

#[test]
fn empty_poe2_anoints_show_the_data_notice_without_ring_tabs() {
    let mut app = TestAppContext::single();
    let cx = open(&mut app, Game::Poe2, AnointDatabase::default(), vec![]);
    assert!(
        cx.debug_bounds("anoints-result-status:데이터 팩에 성유 / 감정 자료가 없습니다")
            .is_some()
    );
    assert!(cx.debug_bounds("anoints-rings").is_none());
    assert!(cx.debug_bounds("anoints-amulets").is_none());
}

#[test]
fn anoints_set_stock_overwrites_tier_and_updates_craftable_results() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
        })
    });
    let (view, cx) = app.add_window_view(|_, _| {
        AnointsView::new(
            Game::Poe1,
            Arc::new(AnointDatabase::parse(Game::Poe1, RECIPES).unwrap()),
            vec![2, 0],
        )
    });
    cx.simulate_resize(size(px(780.), px(620.)));
    cx.run_until_parked();
    click(cx, "anoints-stock-only", MouseButton::Left);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
    let updated = view.update(cx, |view, cx| {
        let stock = view.set_stock(1, 1).unwrap();
        cx.notify();
        stock
    });
    cx.run_until_parked();
    assert_eq!(updated[1], 1);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
    let overwritten = view.update(cx, |view, cx| {
        let stock = view.set_stock(1, 0).unwrap();
        cx.notify();
        stock
    });
    cx.run_until_parked();
    assert_eq!(overwritten[1], 0);
    assert!(cx.debug_bounds("anoints-recipe-Ward").is_none());
}

#[test]
fn anoints_scrollbar_click_moves_content() {
    let mut app = TestAppContext::single();
    let cx = open(
        &mut app,
        Game::Poe1,
        AnointDatabase::parse(Game::Poe1, RECIPES).unwrap(),
        vec![],
    );
    cx.simulate_resize(size(px(390.), px(140.)));

    cx.run_until_parked();
    for (bar, row) in [
        ("anoints-scrollbar", "anoints-stock-0"),
        ("anoints-results-scrollbar", "anoints-recipe-Dash"),
    ] {
        let top = cx.debug_bounds(row).unwrap().top();
        let track = cx.debug_bounds(bar).unwrap();
        cx.simulate_click(
            gpui::point(track.center().x, track.bottom() - px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert!(
            cx.debug_bounds(row).unwrap().top() < top,
            "{bar} {track:?} {top:?}"
        );
    }
}
