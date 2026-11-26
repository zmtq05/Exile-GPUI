use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    item_menu::{ItemMenuEvent, ItemMenuWindow},
    theme::Theme,
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

fn open(app: &mut TestAppContext) -> (Entity<ItemMenuWindow>, &mut VisualTestContext) {
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
        })
    });
    let (view, cx) = app.add_window_view(|_, _| {
        ItemMenuWindow::new(vec![
            "wiki: 장비".into(),
            "poe.db: 속성 부여".into(),
            "craft of exile".into(),
        ])
    });
    cx.run_until_parked();
    (view, cx)
}

#[test]
fn renders_entries_in_order() {
    let mut app = TestAppContext::single();
    let (_, cx) = open(&mut app);
    let wiki = cx.debug_bounds("wiki: 장비").unwrap();
    let mods = cx.debug_bounds("poe.db: 속성 부여").unwrap();
    let craft = cx.debug_bounds("craft of exile").unwrap();
    assert!(wiki.bottom() <= mods.top() && mods.bottom() <= craft.top());
}

#[test]
fn click_emits_picked_index() {
    let mut app = TestAppContext::single();
    let (view, cx) = open(&mut app);
    let picks = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&picks);
    let _sub = cx.update(|_, app| {
        app.subscribe(&view, move |_, &ItemMenuEvent::Picked(index), _| {
            received.borrow_mut().push(index)
        })
    });
    for label in ["craft of exile", "wiki: 장비", "poe.db: 속성 부여"] {
        let center = cx.debug_bounds(label).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
    }
    assert_eq!(*picks.borrow(), [2, 0, 1]);
}
