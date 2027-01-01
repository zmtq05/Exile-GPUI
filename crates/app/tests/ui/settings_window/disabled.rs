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
    opened.cx.run_until_parked_with_frame();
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
            MapEvents,
            "settings-map_events-enabled",
            "settings-infamous",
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
            "settings-history",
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
            MapEvents => {
                open_pending_on("[map_events]\nenabled = true\ngraftblood = true\n", section)
            }
            Guide | MapInfo | MapTracker | CheatSheets | ChatMacros | Anoints | Memo | Alarm
            | General | Hotkeys | Advanced | Windows | SearchStrings => {
                open_pending_on(DEFAULT_SETTINGS_TOML, section)
            }
        };
        o.cx.simulate_resize(size(px(1200.), px(1800.)));
        o.cx.run_until_parked_with_frame();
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
        "settings-chat-group-0-cmd-1:/guild",
        "settings-chat-group-0-cmd-2:/heist",
    );
    assert!(o.shows("settings-chat-group-0-cmd-1:/guild"));
    o.drag("settings-chat-group-1-heading", "settings-chat-group-0");
    assert!(o.shows("settings-chat-group-0-cmd-1:/guild"));
    o.click("settings-chat-group-0-cmd-1-delete");
    right_click(&mut o, "settings-chat-group-0-name");
    assert!(!o.shows("settings-menu"));
    assert!(o.shows("settings-chat-group-0-cmd-1:/guild"));
    assert!(!o.shows("settings-deleted:/guild"));
    assert_eq!(std::fs::read(&path).unwrap(), off);
}

#[test]
fn disabled_hotkey_group_does_not_record_and_page_still_scrolls() {
    let (mut o, _dir, _) = open_pending_on("[guide]\nenabled = false\n", SettingsSection::Hotkeys);
    o.cx.simulate_resize(size(px(850.), px(560.)));
    o.cx.run_until_parked_with_frame();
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
    assert!(!o.shows(event));
    o.open_section("map-events");
    o.click("settings-map_events-enabled");
    let bright = toggle_alpha(&mut o, event);
    o.open_section("map-tracker");
    o.click("settings-map_tracker-enabled");
    assert_eq!(toggle_alpha(&mut o, row), on * 0.55);
    o.open_section("map-events");
    assert_eq!(toggle_alpha(&mut o, event), bright);
    o.click(event);
    // 맵 기록, 알림 전체 스위치, 함께 고른 세 알림 중 다시 끈 용병을 뺀 둘.
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 4);
    o.open_section("guide");
    o.click("settings-guide-tab-general");
    o.click("settings-guide-enabled");
    o.click("settings-guide-tab-character");
    o.click("settings-guide-tab-general");
    assert!(o.shows("character-slot-1"));
    right_click(&mut o, "character-slot-1");
    o.click("settings-menu-rename");
    assert!(o.shows("character-rename-input"));
}

#[test]
fn feature_switch_shows_state_and_works_from_the_keyboard_and_label() {
    let (mut o, _dir, path) =
        open_pending_on("[map_info]\nenabled = false\n", SettingsSection::MapInfo);
    let off = std::fs::read(&path).unwrap();
    assert!(o.shows("settings-switch-state:끔"));
    assert!(o.shows("settings-enable-hint"));
    let switch = o.cx.debug_bounds("settings-map_info-enabled").unwrap();
    let label = o.cx.debug_bounds("settings-switch-state:끔").unwrap();
    assert!(switch.contains(&label.center()));
    tab_to(&mut o, "settings-map_info-enabled");
    o.cx.update(|window, cx| {
        let focus = gpui::Hsla::from(cx.global::<Theme>().colors.focus_border);
        assert!(window.painted_quads().iter().any(|quad| {
            quad.bounds == switch.scale(window.scale_factor()) && quad.border_color == focus
        }));
    });
    o.cx.simulate_keystrokes("enter");
    o.cx.run_until_parked_with_frame();
    assert!(!o.shows("settings-enable-hint"));
    assert!(o.shows("settings-switch-state:켬"));
    assert!(o.shows("settings-how-to-open:여는 방법: 지도 위에서 CapsLock"));
    assert_ne!(std::fs::read(&path).unwrap(), off);
    o.click("settings-switch-state:켬");
    assert!(o.shows("settings-enable-hint"));
    assert!(o.shows("settings-switch-state:끔"));
    assert_eq!(std::fs::read(&path).unwrap(), off);
}

#[test]
fn held_close_key_does_not_toggle_the_focused_feature_after_a_warning() {
    for (name, stroke, held, other) in [
        ("Enter", "enter", "enter", "space"),
        ("Space", "space", "space", "enter"),
        ("Ctrl+Enter", "ctrl-enter", "enter", "space"),
    ] {
        let source = format!("[hotkeys]\ntoggle_settings = '{name}'\n[map_info]\nenabled = true\n");
        let (mut o, _dir, path) = open_pending_on(&source, SettingsSection::MapInfo);
        activate_window(&mut o.cx);
        let input = settings_edit_input(&mut o, SettingKey::MapInfoMinQuantity);
        input.update(&mut o.cx, |input, cx| input.set_text("1000", cx));
        o.cx.run_until_parked_with_frame();
        tab_to(&mut o, "settings-map_info-enabled");
        assert_key_consumed(&mut o, stroke, false);
        assert!(o.shows("settings-close-warning"), "{name}");
        assert_key_consumed(&mut o, stroke, true);
        // 닫기 키는 그대로 누른 채 수정키를 놓고 다른 키를 눌렀다 뗀다.
        o.cx.simulate_keystrokes("a");
        o.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: key(held),
            is_held: true,
            prefer_character_input: false,
        });
        o.cx.simulate_event(gpui::KeyUpEvent {
            keystroke: key(held),
        });
        o.cx.run_until_parked_with_frame();
        assert!(o.shows("settings-switch-state:켬"), "{name}");
        assert!(o.shows("settings-close-warning"), "{name}");
        assert!(o.events.borrow().is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

        o.cx.simulate_keystrokes(other);
        o.cx.run_until_parked_with_frame();
        assert!(o.shows("settings-switch-state:끔"), "{other}");
    }
}

#[test]
fn held_close_key_only_blocks_repeats_of_that_press() {
    let (mut o, _dir, _) = open_pending_on(
        "[hotkeys]\ntoggle_settings = 'Ctrl+Enter'\n[map_info]\nenabled = true\n",
        SettingsSection::MapInfo,
    );
    let input = settings_edit_input(&mut o, SettingKey::MapInfoMinQuantity);
    input.update(&mut o.cx, |input, cx| input.set_text("1000", cx));
    o.cx.run_until_parked_with_frame();
    assert!(key_propagates(&mut o, "ctrl-enter", false));
    assert!(key_propagates(&mut o, "ctrl-enter", true));
    assert!(!o.shows("settings-close-warning"));

    activate_window(&mut o.cx);
    assert!(key_propagates(&mut o, "f3", false));
    assert_key_consumed(&mut o, "ctrl-enter", false);
    assert!(o.shows("settings-close-warning"));
    assert!(key_propagates(&mut o, "f3", true));
    assert_key_consumed(&mut o, "enter", true);
    // 일반 Enter와 숫자패드 Enter는 같은 키 이름으로 전달된다.
    // 한쪽을 놓아도 다른 쪽에서 계속 오는 반복은 닫기 동작의 일부다.
    o.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: key("enter"),
    });
    assert_key_consumed(&mut o, "enter", true);
    // 같은 키를 새로 누르면 그 입력과 반복은 정상 처리한다.
    assert!(key_propagates(&mut o, "enter", false));
    assert!(key_propagates(&mut o, "enter", true));
}

#[test]
fn tab_reveals_an_offscreen_feature_switch() {
    let (mut o, _dir, _) =
        open_pending_on("[map_info]\nenabled = false\n", SettingsSection::MapInfo);
    o.cx.simulate_resize(size(px(780.), px(320.)));
    o.cx.run_until_parked_with_frame();
    let id = "settings-map_info-enabled";
    let before = o.cx.debug_bounds(id).unwrap();
    o.cx.simulate_event(ScrollEvent {
        position: gpui::point(px(160.), px(180.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-260.))),
        ..Default::default()
    });
    o.cx.run_until_parked_with_frame();
    assert!(
        o.cx.debug_bounds(id)
            .is_none_or(|bounds| bounds.bottom() < before.top())
    );
    tab_to(&mut o, id);
    assert_eq!(o.cx.debug_bounds(id), Some(before));
}

fn assert_control_focus(o: &mut Opened, id: &'static str) {
    o.cx.run_until_parked_with_frame();
    let switch = o.cx.debug_bounds(id).expect(id);
    o.cx.update(|window, cx| {
        let focus = gpui::Hsla::from(cx.global::<Theme>().colors.focus_border);
        assert!(
            switch.top() >= px(0.) && switch.bottom() <= window.viewport_size().height,
            "{id}"
        );
        assert!(
            window.painted_quads().iter().any(|quad| {
                quad.bounds == switch.scale(window.scale_factor()) && quad.border_color == focus
            }),
            "{id}에 초점 표시가 없습니다"
        );
    });
}

fn press_space(o: &mut Opened) {
    o.cx.simulate_keystrokes("space");
    o.cx.run_until_parked_with_frame();
}

#[test]
fn settings_switch_home_tab_reveals_and_toggles_without_opening_the_page() {
    let (mut o, _dir, path) = open_pending("[map_info]\nenabled = false\n");
    o.cx.simulate_resize(size(px(440.), px(320.)));
    o.cx.run_until_parked_with_frame();
    tab_to(&mut o, "settings-section-guide");
    for id in [
        "settings-guide-enabled",
        "settings-section-map-info",
        "settings-map_info-enabled",
    ] {
        o.cx.simulate_keystrokes("tab");
        assert_control_focus(&mut o, id);
    }
    press_space(&mut o);
    assert!(o.shows("settings-home-tiles"));
    assert!(!o.shows("settings-section-map-info-off"));
    assert!(
        Settings::parse(&path, &std::fs::read_to_string(&path).unwrap())
            .unwrap()
            .map_info
            .enabled
    );
    o.cx.simulate_keystrokes("shift-tab");
    assert_control_focus(&mut o, "settings-section-map-info");
    o.cx.simulate_keystrokes("shift-tab");
    assert_control_focus(&mut o, "settings-guide-enabled");
}

#[test]
fn tab_reveals_both_home_controls_above_the_apply_band() {
    for (id, next) in [
        ("settings-section-guide", "settings-section-map-events"),
        ("settings-guide-enabled", "settings-map_events-enabled"),
    ] {
        let (mut o, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
        edit_path(&mut o, SettingKey::DatapackDir, "restart-pack");
        o.cx.simulate_resize(size(px(440.), px(800.)));
        o.cx.run_until_parked_with_frame();
        let height = o.cx.debug_bounds(id).unwrap().bottom();
        o.cx.simulate_resize(size(px(440.), height));
        o.cx.run_until_parked_with_frame();
        let band = o.cx.debug_bounds("settings-message-band").unwrap();
        assert!(
            o.cx.debug_bounds(id)
                .is_none_or(|bounds| bounds.bottom() > band.top())
        );

        tab_to(&mut o, id);
        assert_control_focus(&mut o, id);
        let control = o.cx.debug_bounds(id).unwrap();
        assert!(control.bottom() <= band.top(), "{id} {control:?} {band:?}");

        edit_path(&mut o, SettingKey::DatapackDir, "");
        assert!(!o.shows("settings-message-band"));
        o.cx.simulate_keystrokes("tab tab tab tab tab tab");
        assert_control_focus(&mut o, next);
        assert!(o.cx.debug_bounds(next).unwrap().bottom() > band.top());
    }
}

#[test]
fn settings_switch_detail_space_saves_and_tab_skips_disabled_children() {
    let (mut o, _dir, path) = open_pending_on(
        "[map_events]\nenabled = true\nhideout = true\ninfamous = true\n",
        SettingsSection::MapEvents,
    );
    tab_to(&mut o, "settings-hideout");
    assert_control_focus(&mut o, "settings-hideout");
    press_space(&mut o);
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!saved.map_events.hideout);
    assert!(saved.map_events.enabled);
    o.cx.simulate_keystrokes("tab");
    assert_control_focus(&mut o, "settings-infamous");
    o.cx.simulate_keystrokes("shift-tab");
    assert_control_focus(&mut o, "settings-hideout");
}

#[test]
fn settings_switch_off_page_only_exposes_the_main_switch() {
    let (mut o, _dir, _) = open_pending_on(
        "[map_events]\nenabled = false\nhideout = true\n",
        SettingsSection::MapEvents,
    );
    tab_to(&mut o, "settings-map_events-enabled");
    for _ in 0..8 {
        o.cx.simulate_keystrokes("tab");
        o.cx.run_until_parked_with_frame();
        assert!(!focused(&mut o, "settings-hideout"));
    }
    tab_to(&mut o, "settings-map_events-enabled");
    press_space(&mut o);
    assert!(o.shows("settings-switch-state:켬"));
    o.cx.simulate_keystrokes("tab");
    assert_control_focus(&mut o, "settings-hideout");
}

#[test]
fn tab_reaches_list_buttons_and_skips_them_while_the_page_is_off() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Alarm);
    for id in ["qol-delete-timer-secs-60", "qol-add-timer"] {
        tab_to(&mut o, id);
        assert_control_focus(&mut o, id);
    }
    tab_to(&mut o, "qol-delete-timer-secs-60");
    press_space(&mut o);
    assert!(o.shows("settings-deleted:1분"));
    tab_to(&mut o, "settings-alarm_enabled");
    press_space(&mut o);
    for _ in 0..20 {
        o.cx.simulate_keystrokes("tab");
        o.cx.run_until_parked_with_frame();
        assert!(!focused(&mut o, "qol-add-timer"));
    }
}

#[test]
fn tab_reaches_the_slot_switch_and_guide_conditions() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    o.click("settings-guide-tab-character");
    for id in ["character-slot-switch", "character-condition-league-start"] {
        tab_to(&mut o, id);
        assert_control_focus(&mut o, id);
    }
}

#[test]
fn escape_leaves_the_page_right_after_a_button_click() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Alarm);
    o.click("qol-delete-timer-secs-60");
    o.click("settings-undo");
    o.cx.simulate_keystrokes("escape");
    o.cx.run_until_parked_with_frame();
    assert!(o.shows("settings-home-tiles"));
}
