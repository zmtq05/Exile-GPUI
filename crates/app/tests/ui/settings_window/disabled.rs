use super::*;
use gpui::{ScrollDelta, ScrollEvent, point, px, size};

fn wheel(opened: &mut Opened, selector: &'static str) {
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    opened
        .cx
        .simulate_mouse_move(position, None, Modifiers::default());
    opened.cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0., -1.)),
        ..Default::default()
    });
    opened.cx.run_until_parked();
}

#[test]
fn main_switch_blocks_input_but_still_turns_back_on() {
    use SettingsSection::*;
    let mut leaks = Vec::new();
    for (section, switch, control) in [
        (Guide, "settings-guide-enabled", "settings-campaign-timer"),
        (
            MapInfo,
            "settings-map_info-enabled",
            "settings-preset-map-new",
        ),
        (
            MapTracker,
            "settings-map_tracker-enabled",
            "settings-toggle_map_tracker",
        ),
        (
            CheatSheets,
            "settings-cheatsheets-enabled",
            "settings-preset-betrayal-new",
        ),
        (
            ChatMacros,
            "settings-chat_macros-enabled",
            "settings-chat-group-add",
        ),
        (
            Anoints,
            "settings-anoints-enabled",
            "settings-toggle_anoints",
        ),
        (
            SearchStrings,
            "settings-search_strings-enabled",
            "settings-universal",
        ),
        (Memo, "settings-notepad_enabled", "settings-toggle_notepad"),
        (Alarm, "settings-alarm_enabled", "settings-toggle_alarm"),
        (
            StashNinja,
            "settings-stash_ninja-enabled",
            "settings-controller_mode",
        ),
        (
            RuneNinja,
            "settings-rune_ninja-enabled",
            "settings-hold_ctrl",
        ),
    ] {
        let (mut o, _dir, path) = match section {
            RuneNinja => open_rune_settings(),
            StashNinja => open_pending_on("[stash_ninja]\nenabled = true\n", section),
            Guide | MapInfo | MapTracker | CheatSheets | ChatMacros | Anoints | Memo | Alarm
            | General | Hotkeys | Advanced | SearchStrings => {
                open_pending_on(DEFAULT_SETTINGS_TOML, section)
            }
        };
        o.cx.simulate_resize(size(px(1200.), px(1800.)));
        o.cx.run_until_parked();
        o.click(switch);
        let off = std::fs::read(&path).unwrap();
        o.events.borrow_mut().clear();
        o.outcomes.borrow_mut().clear();
        o.changes.borrow_mut().clear();
        wheel(&mut o, control);
        o.click(control);
        let activated = o.shows("settings-recording")
            || o.shows("settings-preset-map-name")
            || o.shows("settings-preset-betrayal-name");
        o.cx.simulate_keystrokes("enter");
        o.cx.simulate_event(gpui::KeyUpEvent {
            keystroke: key("enter"),
        });
        o.settle();
        if activated
            || !o.events.borrow().is_empty()
            || !o.changes.borrow().is_empty()
            || !o.outcomes.borrow().is_empty()
            || std::fs::read(&path).unwrap() != off
        {
            leaks.push(control);
            continue;
        }
        o.click(switch);
        assert_ne!(std::fs::read(&path).unwrap(), off, "{switch}");
    }
    assert!(leaks.is_empty(), "{leaks:?}");
}

#[test]
fn disabled_keycap_uses_only_the_row_dimming() {
    let (mut o, _dir, _) =
        open_pending_on("[hotkeys]\nguide_next = 'F4'\n", SettingsSection::Guide);
    let color = |o: &mut Opened| {
        let key = o.cx.debug_bounds("settings-guide_next-value:F4").unwrap();
        o.cx.update(|window, _| {
            window
                .painted_quads()
                .iter()
                .find(|quad| quad.bounds == key.scale(window.scale_factor()))
                .unwrap()
                .background
                .as_solid()
                .unwrap()
        })
    };
    let on = color(&mut o);
    o.click("settings-guide-enabled");
    assert_eq!(color(&mut o), on.opacity(0.55));
}

#[test]
fn disabled_macros_block_drag_and_delete() {
    let (mut o, _dir, path) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    o.click("settings-chat_macros-enabled");
    let off = std::fs::read(&path).unwrap();
    o.drag(
        "settings-chat-cmd-0-1-handle",
        "settings-chat-group-0-cmd-2:/heist",
    );
    assert!(o.shows("settings-chat-group-0-cmd-1:/guild"));
    o.drag("settings-chat-group-1-handle", "settings-chat-group-0");
    assert!(o.shows("settings-chat-group-0-cmd-1:/guild"));
    o.click("settings-chat-group-0-cmd-1-delete");
    o.click("settings-chat-group-0-delete");
    assert!(o.shows("settings-chat-group-0-cmd-1:/guild"));
    assert!(!o.shows("settings-chat-group-0-deleted"));
    assert_eq!(std::fs::read(&path).unwrap(), off);
}

#[test]
fn disabled_map_list_ignores_scrollbar_presses() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    o.cx.simulate_resize(size(px(850.), px(740.)));
    o.cx.run_until_parked();
    let switch = "settings-map_info-enabled";
    let bar = "settings-map-mods-scrollbar";
    o.click(switch);
    for disabled in [true, false] {
        let before = o.cx.debug_bounds(MAP_MOD_PHYS).unwrap().top();
        let track = o.cx.debug_bounds(bar).unwrap();
        let position = point(track.center().x, track.bottom() - px(10.));
        o.cx.simulate_click(position, Modifiers::default());
        o.view.update(o.cx, |_, cx| cx.notify());
        o.cx.run_until_parked();
        let after = o.cx.debug_bounds(MAP_MOD_PHYS).unwrap().top();
        assert_eq!(before == after, disabled, "{before:?} -> {after:?}");
        o.click(switch);
    }
}

#[test]
fn disabled_hotkey_group_does_not_record_and_page_still_scrolls() {
    let (mut o, _dir, _) = open_pending_on("[guide]\nenabled = false\n", SettingsSection::Hotkeys);
    o.cx.simulate_resize(size(px(850.), px(560.)));
    o.cx.run_until_parked();
    let key = "settings-guide_next";
    let before = o.cx.debug_bounds(key).unwrap().top();
    o.click(key);
    assert!(!o.shows("settings-recording"));
    wheel(&mut o, key);
    assert!(o.cx.debug_bounds(key).unwrap().top() < before);
}

fn toggle_alpha(o: &mut Opened, selector: &'static str) -> f32 {
    let bounds = o.cx.debug_bounds(selector).unwrap();
    o.cx.update(|window, _| {
        window
            .painted_quads()
            .iter()
            .filter(|quad| {
                bounds
                    .scale(window.scale_factor())
                    .contains(&quad.bounds.center())
                    && quad.background.as_solid().is_some_and(|fill| fill.a > 0.)
            })
            .min_by_key(|quad| quad.bounds.size.width)
            .and_then(|quad| quad.background.as_solid())
            .unwrap_or_else(|| panic!("{selector}"))
            .a
    })
}

#[test]
fn read_only_character_rows_dim_once() {
    let mut writable = bonuses_window(true);
    let mut locked = bonuses_window(false);
    let bonus = "character-bonus-beira";
    assert_eq!(
        toggle_alpha(&mut locked, bonus),
        toggle_alpha(&mut writable, bonus) * 0.55
    );
    for o in [&mut writable, &mut locked] {
        o.cx.simulate_keystrokes("escape");
    }
    let condition = "character-condition-league-start";
    assert_eq!(
        toggle_alpha(&mut locked, condition),
        toggle_alpha(&mut writable, condition) * 0.55
    );
}

#[test]
fn disabled_rows_dim_once_and_independent_controls_stay_live() {
    let (mut o, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let row = "settings-hide_when_paused";
    let event = "settings-infamous";
    let on = toggle_alpha(&mut o, row);
    let bright = toggle_alpha(&mut o, event);
    o.click("settings-map_tracker-enabled");
    assert_eq!(toggle_alpha(&mut o, row), on * 0.55);
    assert_eq!(toggle_alpha(&mut o, event), bright);
    o.click(event);
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 2);
    o.click("settings-section-액트 가이드");
    o.click("settings-guide-enabled");
    o.click("settings-guide-tab-character");
    o.click("settings-guide-tab-general");
    assert!(o.shows("character-slot-1"));
    right_click(&mut o, "character-slot-1");
    o.click("settings-menu-rename");
    assert!(o.shows("character-rename-input"));
}
