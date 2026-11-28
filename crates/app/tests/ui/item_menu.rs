use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    item_menu::{ItemMenuEvent, ItemMenuWindow},
    theme::Theme,
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

#[test]
fn item_menu_width_scales_up_to_the_client_width() {
    assert_eq!(ItemMenuWindow::width(14, 1000), 240);
    assert_eq!(ItemMenuWindow::width(15, 1000), 258);
    assert_eq!(ItemMenuWindow::width(28, 1000), 480);
    assert_eq!(ItemMenuWindow::width(28, 400), 400);
}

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
fn long_label_fits_its_fixed_height_row() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
        })
    });
    let long = Box::leak("아주 긴 아이템 링크 메뉴 라벨 ".repeat(40).into_boxed_str()) as &str;
    let (_, cx) = app.add_window_view(|_, _| ItemMenuWindow::new(vec![long.into(), "위키".into()]));
    cx.simulate_resize(size(px(160.), px(100.)));
    cx.run_until_parked();
    let row = cx.debug_bounds(long).unwrap();
    let label = cx.debug_bounds("item-link-label-0").unwrap();
    let short = cx.debug_bounds("item-link-label-1").unwrap();
    assert!(label.top() >= row.top() && label.bottom() <= row.bottom());
    assert!(label.left() >= row.left() && label.right() <= row.right());
    assert_eq!(label.size.height, short.size.height);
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
