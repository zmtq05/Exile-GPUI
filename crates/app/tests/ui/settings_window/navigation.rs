use gpui::{Modifiers, ScrollDelta, ScrollEvent, VisualTestContext, point, px};

pub(crate) fn open_section(cx: &mut VisualTestContext, token: &str) {
    let selector = match token {
        "general" => "settings-section-general",
        "windows" => "settings-section-windows",
        "hotkeys" => "settings-section-hotkeys",
        "advanced" => "settings-section-advanced",
        "guide" => "settings-section-guide",
        "map-info" => "settings-section-map-info",
        "map-tracker" => "settings-section-map-tracker",
        "map-events" => "settings-section-map-events",
        "cheatsheets" => "settings-section-cheatsheets",
        "anoints" => "settings-section-anoints",
        "rune-ninja" => "settings-section-rune-ninja",
        "stash-ninja" => "settings-section-stash-ninja",
        "memo" => "settings-section-memo",
        "alarm" => "settings-section-alarm",
        "chat-macros" => "settings-section-chat-macros",
        "search-strings" => "settings-section-search-strings",
        _ => panic!("unknown settings section {token}"),
    };
    if !matches!(token, "general" | "hotkeys" | "advanced") {
        if cx.debug_bounds(selector).is_none() {
            let home = cx.debug_bounds("settings-section-general").unwrap();
            cx.simulate_click(home.center(), Modifiers::default());
            cx.run_until_parked_with_frame();
        }
        let tile = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not rendered"));
        let viewport = cx.debug_bounds("settings-content-scrollbar").unwrap();
        let y = tile.center().y;
        if y <= viewport.top() || y >= viewport.bottom() {
            let position = point(tile.center().x, viewport.center().y);
            cx.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), position.y - y)),
                ..Default::default()
            });
            cx.run_until_parked_with_frame();
            let y = cx.debug_bounds(selector).unwrap().center().y;
            assert!(
                viewport.top() < y && y < viewport.bottom(),
                "{selector} is outside {viewport:?}"
            );
        }
    }
    let target = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not rendered"));
    cx.simulate_click(target.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
}
