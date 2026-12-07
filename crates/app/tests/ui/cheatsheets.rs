use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    cheatsheets::{CheatSheetEvent, CheatSheetView},
    theme::{self, Theme},
};
use exile_core::{cheatsheets::SheetTab, game::Game};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};

fn open(
    app: &mut TestAppContext,
    game: Game,
    initial_tab: SheetTab,
) -> (Entity<CheatSheetView>, &mut VisualTestContext) {
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
        })
    });
    let (view, cx) = app.add_window_view(|_, _| CheatSheetView::new(game, initial_tab));
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked();
    (view, cx)
}

#[test]
fn clicks_all_four_tabs_and_displays_the_selected_sheet() {
    let mut app = TestAppContext::single();
    let (view, cx) = open(&mut app, Game::Poe1, SheetTab::HeistExpedition);
    let mut previous = "cheat-sheet-row-투젠";
    assert_eq!(
        cx.read(|cx| view.read(cx).active_tab()),
        SheetTab::HeistExpedition
    );
    assert!(cx.debug_bounds(previous).is_some());

    for (tab, button, row) in [
        (
            SheetTab::Betrayal,
            "cheat-sheet-tab-배신",
            "cheat-sheet-row-그라비시우스",
        ),
        (
            SheetTab::Incursion,
            "cheat-sheet-tab-침공",
            "cheat-sheet-row-타락의 현장",
        ),
        (
            SheetTab::VendorRecipes,
            "cheat-sheet-tab-상인 레시피",
            "cheat-sheet-row-카오스 세트",
        ),
        (
            SheetTab::HeistExpedition,
            "cheat-sheet-tab-강탈 · 탐험",
            "cheat-sheet-row-투젠",
        ),
    ] {
        let center = cx.debug_bounds(button).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| view.read(cx).active_tab()), tab);
        assert!(cx.debug_bounds(previous).is_none(), "{previous}");
        let bounds = cx.debug_bounds(row).unwrap();
        assert!(bounds.size.height > px(0.) && bounds.bottom() <= px(540.));
        previous = row;
    }
}

#[test]
fn scrollbar_track_clicks_scroll_and_switching_tabs_resets_to_top() {
    let mut app = TestAppContext::single();
    let (_, cx) = open(&mut app, Game::Poe1, SheetTab::VendorRecipes);
    cx.simulate_resize(size(px(760.), px(320.)));
    cx.run_until_parked();
    let click = |cx: &mut VisualTestContext, selector| {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked();
    };
    let first_recipe = "cheat-sheet-row-카오스 세트";
    let recipe_top = cx.debug_bounds(first_recipe).unwrap().origin.y;
    click(cx, "cheat-sheet-tab-배신");

    let first_member = "cheat-sheet-row-그라비시우스";
    let member_top = cx.debug_bounds(first_member).unwrap().origin.y;
    let track = cx.debug_bounds("cheatsheet-scrollbar").unwrap();
    let down = point(track.center().x, track.bottom() - px(1.));
    let up = point(track.center().x, track.top() + px(1.));
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(down, MouseButton::Right, modifiers);
    cx.simulate_mouse_up(down, MouseButton::Right, modifiers);
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds(first_member).unwrap().origin.y, member_top);

    cx.simulate_click(down, modifiers);
    cx.run_until_parked();
    assert!(cx.debug_bounds(first_member).unwrap().origin.y < member_top);
    cx.simulate_click(up, modifiers);
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds(first_member).unwrap().origin.y, member_top);

    cx.simulate_click(down, modifiers);
    cx.run_until_parked();
    assert!(cx.debug_bounds(first_member).unwrap().origin.y < member_top);
    click(cx, "cheat-sheet-tab-상인 레시피");
    assert_eq!(cx.debug_bounds(first_recipe).unwrap().origin.y, recipe_top);
}

#[test]
fn toggling_filters_resets_scroll_to_top() {
    let mut app = TestAppContext::single();
    let (_, cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    cx.simulate_resize(size(px(760.), px(320.)));
    cx.run_until_parked();
    let click = |cx: &mut VisualTestContext, selector| {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked();
    };
    let first_member = "cheat-sheet-row-그라비시우스";
    let top = cx.debug_bounds(first_member).unwrap().origin.y;

    // 추천만 and 수송 both keep the Betrayal list scrollable on their own.
    for filter in [
        "cheatsheet-filter-high",
        "cheatsheet-filter-high",
        "cheatsheet-filter-0",
        "cheatsheet-filter-all",
    ] {
        let track = cx.debug_bounds("cheatsheet-scrollbar").unwrap();
        cx.simulate_click(
            point(track.center().x, track.bottom() - px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert!(
            cx.debug_bounds(first_member).unwrap().origin.y < top,
            "{filter}"
        );
        click(cx, filter);
        assert_eq!(
            cx.debug_bounds(first_member).unwrap().origin.y,
            top,
            "{filter}"
        );
    }
}

#[test]
fn close_button_emits_close() {
    let mut app = TestAppContext::single();
    let (view, cx) = open(&mut app, Game::Poe1, SheetTab::VendorRecipes);
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, &event, _| received.borrow_mut().push(event))
    });
    let center = cx.debug_bounds("cheat-sheet-close").unwrap().center();
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
    assert!(events.borrow().is_empty());
    cx.simulate_click(center, modifiers);
    assert_eq!(*events.borrow(), [CheatSheetEvent::Close]);
}

#[test]
fn recommendation_and_quick_filter_chips_filter_rows() {
    let mut app = TestAppContext::single();
    let (_, cx) = open(&mut app, Game::Poe1, SheetTab::HeistExpedition);
    let click = |cx: &mut VisualTestContext, selector| {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked();
    };
    let recommended_expedition = "cheat-sheet-row-투젠";
    let regular_expedition = "cheat-sheet-row-그위넨";
    let recommended_heist = "cheat-sheet-row-카르스트";
    assert!(cx.debug_bounds(regular_expedition).is_some());

    click(cx, "cheatsheet-filter-high");
    assert!(cx.debug_bounds(regular_expedition).is_none());
    assert!(cx.debug_bounds(recommended_expedition).is_some());
    assert!(cx.debug_bounds(recommended_heist).is_some());

    click(cx, "cheatsheet-filter-1");
    assert!(cx.debug_bounds(recommended_expedition).is_none());
    assert!(cx.debug_bounds(recommended_heist).is_some());

    click(cx, "cheatsheet-filter-all");
    assert!(cx.debug_bounds(recommended_expedition).is_some());
    assert!(cx.debug_bounds(regular_expedition).is_none());

    click(cx, "cheatsheet-filter-high");
    assert!(cx.debug_bounds(regular_expedition).is_some());
    click(cx, "cheatsheet-filter-1");
    click(cx, "cheat-sheet-tab-배신");
    assert!(cx.debug_bounds("cheat-sheet-row-그라비시우스").is_some());
}

#[test]
fn game_switch_falls_back_and_poe2_slot_filters_hide_unrelated_rows() {
    let mut app = TestAppContext::single();
    let (view, cx) = open(&mut app, Game::Poe2, SheetTab::HeistExpedition);
    assert_eq!(
        cx.read(|cx| view.read(cx).active_tab()),
        SheetTab::SocketAugments
    );
    assert!(cx.debug_bounds("cheat-sheet-tab-강탈 · 탐험").is_none());
    let boots = cx.debug_bounds("cheatsheet-filter-5").unwrap().center();
    cx.simulate_click(boots, Modifiers::default());
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("cheat-sheet-row-에스타준티의 회복 영혼 핵")
            .is_some()
    );
    assert!(cx.debug_bounds("cheat-sheet-row-멧돼지 우상").is_none());

    for (selector, tab) in [
        ("cheat-sheet-tab-전직 시련", SheetTab::AscendancyTrials),
        (
            "cheat-sheet-tab-캠페인 선택 보상",
            SheetTab::CampaignRewards,
        ),
    ] {
        let tab_button = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(tab_button, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| view.read(cx).active_tab()), tab);
    }
}

#[test]
fn betrayal_columns_align_and_legend_stays_below_the_table() {
    let mut app = TestAppContext::single();
    let (_, cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    let header = cx.debug_bounds("cheatsheet-matrix-header").unwrap();
    let legend = cx.debug_bounds("cheatsheet-legend").unwrap();
    let mut left = header.left();
    for selector in [
        "cheatsheet-column-수송",
        "cheatsheet-column-방어",
        "cheatsheet-column-연구",
        "cheatsheet-column-개입",
    ] {
        let bounds = cx.debug_bounds(selector).unwrap();
        assert!(bounds.left() > left);
        left = bounds.left();
    }
    assert!(legend.top() > header.bottom());
    assert!(cx.debug_bounds("cheatsheet-data-3.30").is_some());
}
