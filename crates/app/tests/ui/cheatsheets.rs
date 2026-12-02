use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    cheatsheets::{CheatSheetEvent, CheatSheetView},
    theme::{self, Theme},
};
use exile_core::cheatsheets::SheetTab;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

fn open(
    app: &mut TestAppContext,
    initial_tab: SheetTab,
) -> (Entity<CheatSheetView>, &mut VisualTestContext) {
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
        })
    });
    let (view, cx) = app.add_window_view(|_, _| CheatSheetView::new(initial_tab));
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked();
    (view, cx)
}

#[test]
fn clicks_all_four_tabs_and_displays_the_selected_sheet() {
    let mut app = TestAppContext::single();
    let (view, cx) = open(&mut app, SheetTab::HeistExpedition);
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
fn close_button_emits_close() {
    let mut app = TestAppContext::single();
    let (view, cx) = open(&mut app, SheetTab::VendorRecipes);
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, &event, _| received.borrow_mut().push(event))
    });
    let center = cx.debug_bounds("cheat-sheet-close").unwrap().center();
    cx.simulate_click(center, Modifiers::default());
    assert_eq!(*events.borrow(), [CheatSheetEvent::Close]);
}
