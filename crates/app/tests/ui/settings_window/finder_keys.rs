use super::*;

#[test]
fn finder_arrows_open_the_selected_result_and_reset_on_a_new_query() {
    let (mut o, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("ui.overlay");
    o.cx.simulate_keystrokes("down down up down enter");
    assert!(o.shows("settings-window-add"));

    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("ui.overlay");
    o.cx.simulate_keystrokes("up alt-down");
    assert!(o.shows("settings-finder-index:1/2"));
    assert_key_consumed(&mut o, "down", false);
    assert!(o.shows("settings-finder-index:2/2"));
    o.cx.simulate_input("_opacity");
    assert!(o.shows("settings-finder-index:1/1"));
    o.cx.simulate_keystrokes("enter");
    assert!(o.shows("settings-home-tiles"));
    assert!(o.changes.borrow().is_empty());
}

#[test]
fn finder_enter_after_replacing_the_query_opens_the_new_first_result() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("ui.overlay");
    o.cx.simulate_keystrokes("down ctrl-a");
    assert!(o.shows("settings-finder-index:2/2"));
    let input = o
        .view
        .read_with(&o.cx, |view, _| view.rendered_text_input().unwrap().clone());
    o.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_text_in_range(None, "테마", window, cx);
        });
        window.dispatch_keystroke(key("enter"), cx);
    });
    o.cx.run_until_parked_with_frame();
    assert!(o.shows("settings-theme-carbon"));
    assert!(!o.shows("settings-finder-results"));
    assert!(o.changes.borrow().is_empty());
}

#[test]
fn finder_arrows_do_not_select_while_composing() {
    let (mut o, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    o.cx.simulate_keystrokes("ctrl-f");
    let input = o
        .view
        .read_with(&o.cx, |view, _| view.rendered_text_input().unwrap().clone());
    o.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "맵", None, window, cx);
        });
    });
    o.cx.run_until_parked_with_frame();
    let selected = "settings-finder-current";
    let original = o.cx.debug_bounds(selected).unwrap();
    o.cx.simulate_keystrokes("down");
    assert_eq!(o.cx.debug_bounds(selected), Some(original));
    o.cx.update(|window, cx| {
        input.update(cx, |input, cx| input.unmark_text(window, cx));
    });
    o.cx.simulate_keystrokes("down");
    assert!(o.cx.debug_bounds(selected).unwrap().top() > original.top());
}

#[test]
fn finder_arrows_keep_the_selected_row_visible_in_a_short_window() {
    let (mut o, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    let scale = o.cx.update(|window, _| window.scale_factor());
    let size = gpui::size(gpui::px(390. / scale), gpui::px(300. / scale));
    o.cx.simulate_resize(size);
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("단축키");
    let first = "settings-finder-section:hotkeys";
    let original = o.cx.debug_bounds(first).unwrap();
    for _ in 0..9 {
        assert_key_consumed(&mut o, "down", true);
    }
    let marker = o.cx.debug_bounds("settings-finder-current").unwrap();
    assert!(marker.center().y + original.size.height / 2. <= size.height);
    assert!(
        o.cx.debug_bounds(first)
            .is_none_or(|b| b.top() < original.top())
    );
    for _ in 0..9 {
        assert_key_consumed(&mut o, "up", true);
    }
    let marker = o.cx.debug_bounds("settings-finder-current").unwrap();
    let row = o.cx.debug_bounds(first).unwrap();
    assert_eq!(marker.center().y, row.center().y);
    assert!(row.top() >= o.cx.debug_bounds("settings-finder-input").unwrap().bottom());
}

#[test]
fn finder_paste_before_redraw_replaces_the_queued_arrow_scroll() {
    let (mut o, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    let scale = o.cx.update(|window, _| window.scale_factor());
    o.cx.simulate_resize(gpui::size(gpui::px(390. / scale), gpui::px(300. / scale)));
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("hotkeys");
    o.cx.simulate_keystrokes("ctrl-a");
    let input = o
        .view
        .read_with(&o.cx, |view, _| view.rendered_text_input().unwrap().clone());
    // 키 이벤트를 한 번 더 보내면 GPUI가 먼저 그린다. 비동기 붙여넣기가 끝난
    // 시점처럼 마지막 방향키 직후에 바로 선택한 글을 바꾼다.
    o.cx.update(|window, cx| {
        for _ in 0..9 {
            window.dispatch_keystroke(key("down"), cx);
        }
        input.update(cx, |input, cx| {
            input.replace_text_in_range(None, "단축키", window, cx);
        });
    });
    o.cx.run_until_parked_with_frame();

    let first =
        o.cx.debug_bounds("settings-finder-section:hotkeys")
            .unwrap();
    let selected = o.cx.debug_bounds("settings-finder-current").unwrap();
    let viewport = o.cx.debug_bounds("settings-finder-scrollbar").unwrap();
    assert_eq!(selected.center().y, first.center().y);
    assert!(
        first.top() >= viewport.top() && first.bottom() <= viewport.bottom(),
        "{first:?} {viewport:?}"
    );
}

#[test]
fn finder_hints_exclude_the_users_close_key() {
    for (binding, stroke, arrows, open) in [
        ("Up", "up", "keycap:↓:↓", "keycap:Enter:Enter"),
        ("Down", "down", "keycap:↑:↑", "keycap:Enter:Enter"),
        ("Enter", "enter", "keycap:↑↓:↑↓", "hint-mouse-Left"),
        (
            "Shift+Down",
            "shift-down",
            "keycap:↑↓:↑↓",
            "keycap:Enter:Enter",
        ),
    ] {
        let (mut o, _dir, _) = open_pending(&format!("[hotkeys]\ntoggle_settings = '{binding}'\n"));
        activate(&mut o);
        o.cx.simulate_keystrokes("ctrl-f");
        o.cx.simulate_input("단축키");
        assert!(o.shows(arrows), "{binding}");
        assert!(o.shows(open), "{binding}");
        assert_eq!(o.shows("keycap:↑↓:↑↓"), arrows == "keycap:↑↓:↑↓");
        assert_eq!(o.shows("keycap:Enter:Enter"), binding != "Enter");
        assert_key_consumed(&mut o, stroke, false);
        assert_eq!(
            o.events.borrow().as_slice(),
            [SettingsEvent::Close],
            "{binding}"
        );
    }
}

#[test]
fn finder_held_close_arrow_does_not_move_the_selection_after_a_warning() {
    for (binding, stroke, held) in [
        ("Down", "down", "down"),
        ("Up", "up", "up"),
        ("Ctrl+Down", "ctrl-down", "down"),
    ] {
        let source = format!("[hotkeys]\ntoggle_settings = '{binding}'\n");
        let (mut o, _dir, _) = open_pending_on(&source, SettingsSection::Advanced);
        activate(&mut o);
        edit_path(&mut o, SettingKey::DatapackDir, "other-pack");
        o.cx.simulate_keystrokes("ctrl-f");
        o.cx.simulate_input("ui.overlay");
        let selected = if held == "up" {
            o.cx.simulate_keystrokes("down");
            "settings-finder-index:2/2"
        } else {
            "settings-finder-index:1/2"
        };
        assert!(o.shows(selected));
        assert_key_consumed(&mut o, stroke, false);
        assert!(o.shows("settings-close-warning"));
        assert_key_consumed(&mut o, held, true);
        assert!(o.shows(selected), "{binding}");
        assert!(o.events.borrow().is_empty());
        o.cx.simulate_event(gpui::KeyUpEvent {
            keystroke: key(held),
        });
        if binding == "Ctrl+Down" {
            o.cx.simulate_keystrokes("down");
            assert!(o.shows("settings-finder-index:2/2"));
        }
    }
}

#[test]
fn finder_ctrl_f_records_a_hotkey_and_respects_the_users_close_key() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    assert!(o.shows("settings-finder-shortcut"));
    record(&mut o, "settings-guide_next", "ctrl-f");
    assert!(!o.shows("settings-recording"));
    assert!(o.shows("settings-guide_next-value:Ctrl+F"));

    let (mut o, _dir, _) = open_pending("[hotkeys]\ntoggle_settings = 'Ctrl+F'\n");
    activate(&mut o);
    assert!(!o.shows("settings-finder-shortcut"));
    assert_key_consumed(&mut o, "ctrl-f", false);
    assert_eq!(o.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn finder_escape_clears_the_query_before_the_users_escape_hotkey() {
    let (mut o, _dir, _) = open_pending("[hotkeys]\ntoggle_settings = 'Esc'\n");
    activate(&mut o);
    assert!(o.shows("settings-finder-input"));
    assert_key_consumed(&mut o, "ctrl-f", false);
    o.cx.simulate_input("알람");
    assert!(o.shows("settings-finder-results"));
    assert_key_consumed(&mut o, "escape", false);
    assert!(!o.shows("settings-finder-results"));
    assert_key_consumed(&mut o, "escape", true);
    assert!(o.events.borrow().is_empty());
    assert_key_consumed(&mut o, "escape", false);
    assert_eq!(o.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn finder_leaves_modified_escape_to_the_users_close_key() {
    let (mut o, _dir, _) = open_pending("[hotkeys]\ntoggle_settings = 'Shift+Esc'\n");
    activate(&mut o);
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("알람");
    assert!(o.shows("settings-finder-results"));
    assert_key_consumed(&mut o, "shift-escape", false);
    assert_eq!(o.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn finder_enter_opens_the_first_result_only_after_composition() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    o.cx.simulate_keystrokes("ctrl-f");
    let input = o
        .view
        .read_with(&o.cx, |view, _| view.rendered_text_input().unwrap().clone());
    o.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "테마", None, window, cx);
        });
    });
    o.cx.simulate_keystrokes("enter");
    assert!(o.shows("settings-finder-home:Theme"));
    o.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_text_in_range(None, "테마", window, cx)
        });
    });
    o.cx.simulate_keystrokes("enter");
    assert!(!o.shows("settings-finder-results"));
    assert!(o.shows("settings-theme-carbon"));
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("없는설정이름");
    o.cx.simulate_keystrokes("enter");
    assert!(o.shows("settings-finder-results"));
}

#[test]
fn finder_does_not_steal_focus_from_a_popup_or_composing_field() {
    let (mut o, _dir) = open(live("Gulim", 14));
    open_font_list(&mut o);
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("Gulim");
    assert_eq!(o.input_text(), "Gulim");
    assert!(!o.shows("settings-finder-results"));
    o.cx.simulate_keystrokes("escape");
    o.open_section("advanced");
    o.click("settings-datapack_dir");
    let input = settings_edit_input(&mut o, SettingKey::DatapackDir);
    o.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
        });
    });
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.update(|window, cx| {
        assert!(input.read(cx).focus_handle(cx).is_focused(window));
        assert!(input.read(cx).is_composing());
    });
}

#[test]
fn finder_cancel_restores_character_draft_then_escape_blurs_and_goes_home() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    o.cx.simulate_resize(gpui::size(gpui::px(1060.), gpui::px(820.)));
    o.cx.run_until_parked_with_frame();
    o.click("settings-guide-tab-character");
    o.click("character-condition-알리라");
    assert!(o.shows("character-conditions-cancel"));
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("알람");
    assert!(o.shows("settings-finder-results"));
    assert!(!o.shows("character-conditions-cancel"));
    o.cx.simulate_keystrokes("escape");
    assert!(o.shows("character-conditions-cancel"));
    o.cx.simulate_keystrokes("escape");
    assert!(o.shows("character-conditions-cancel"));
    assert!(
        o.view
            .read_with(&o.cx, |view, _| view.rendered_text_input().is_none())
    );
    o.cx.simulate_keystrokes("escape");
    assert!(o.shows("settings-font-select"));
}

#[test]
fn finder_same_section_keeps_slot_conditions_until_leaving_the_guide() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    o.cx.simulate_resize(gpui::size(gpui::px(1060.), gpui::px(820.)));
    o.cx.run_until_parked_with_frame();
    o.click("settings-guide-tab-character");
    o.click("character-condition-알리라");
    assert!(o.shows("character-conditions-cancel"));
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("레벨업하면 슬롯 전환");
    o.click("settings-finder-live:SlotSwitch");
    assert!(o.shows("character-slot-switch"));
    assert!(o.shows("character-conditions-cancel"));

    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("guide.campaign_timer");
    o.cx.simulate_keystrokes("enter");
    assert!(o.shows("settings-campaign-timer"));
    o.click("settings-guide-tab-character");
    assert!(o.shows("character-conditions-cancel"));

    o.open_section("advanced");
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("guide.slot_switch");
    o.cx.simulate_keystrokes("enter");
    assert!(o.shows("character-slot-switch"));
    assert!(!o.shows("character-conditions-cancel"));
}

#[test]
fn finder_same_section_keeps_the_slot_rename_editor() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    o.click("settings-guide-tab-character");
    right_click(&mut o, "character-slot-1");
    o.click("settings-menu-rename");
    o.cx.simulate_keystrokes("ctrl-a");
    o.cx.simulate_input("새 가이드");
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("guide.slot_switch");
    o.cx.simulate_keystrokes("enter");
    assert!(o.shows("character-slot-switch"));
    assert!(o.shows("character-rename-input"));
    o.click("character-rename-input");
    o.view.read_with(&o.cx, |view, cx| {
        assert_eq!(
            view.rendered_text_input().unwrap().read(cx).text(),
            "새 가이드"
        );
    });
}

#[test]
fn finder_same_section_keeps_the_new_window_row_and_delete_undo() {
    let mut settings = LiveSettings::default();
    settings
        .ui
        .overlay_opacities
        .set(exile_core::settings::OverlayKind::Guide, Some(80));
    let (mut o, _dir) = open(settings);
    o.open_section("windows");
    o.click("settings-window-remove-guide");
    o.click("settings-window-add");
    o.click("settings-menu-add-window-anoints");
    assert!(o.shows("settings-undo"));
    assert!(o.shows("settings-window-anoints"));
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("창별 설정");
    o.cx.simulate_keystrokes("enter");
    assert!(o.shows("settings-window-add"));
    assert!(o.shows("settings-window-anoints"));
    o.click("settings-undo");
    assert!(o.shows("settings-window-guide"));
}

#[test]
fn finder_same_section_keeps_timer_undo() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Alarm);
    o.cx.simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1000.)));
    o.cx.run_until_parked_with_frame();
    o.click("qol-delete-timer-secs-300");
    assert!(o.shows("settings-deleted:5분"));
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("알람");
    o.click("settings-finder-section:alarm");
    assert!(o.shows("settings-deleted:5분"));
    o.click("settings-undo");
    assert!(o.shows("qol-delete-timer-secs-300"));
}

#[test]
fn finder_results_leave_the_page_scroll_untouched() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    o.cx.simulate_resize(gpui::size(gpui::px(780.), gpui::px(680.)));
    o.cx.run_until_parked_with_frame();
    let original = o.cx.debug_bounds(MAP_MOD_PHYS).unwrap();
    o.cx.simulate_event(gpui::ScrollEvent {
        position: original.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-60.))),
        ..Default::default()
    });
    o.cx.run_until_parked_with_frame();
    let scrolled = o.cx.debug_bounds(MAP_MOD_PHYS).unwrap();
    assert!(scrolled.top() < original.top());
    o.cx.simulate_keystrokes("ctrl-f");
    o.cx.simulate_input("알람");
    assert!(o.shows("settings-finder-results"));
    o.cx.simulate_keystrokes("escape");
    assert_eq!(o.cx.debug_bounds(MAP_MOD_PHYS), Some(scrolled));
}

#[test]
fn finder_blocks_regex_keys_while_focused_or_showing_results() {
    let (mut o, _dir, path) =
        open_search_with("[[list.entry]]\nname = 'Second'\nstrings = ['one', 'two']\n");
    let source = std::fs::read_to_string(&path).unwrap();
    o.click("search-list-0-entry-1");
    o.click("search-string-1");
    o.cx.simulate_keystrokes("ctrl-f alt-up enter");
    assert!(o.shows("search-save"));
    assert!(!o.shows("search-dirty"));
    o.cx.simulate_input("알람");
    assert!(o.shows("settings-finder-results"));
    assert!(!o.shows("search-save"));
    o.cx.update(|window, cx| window.blur(cx));
    o.cx.run_until_parked_with_frame();
    assert!(
        o.view
            .read_with(&o.cx, |view, _| view.rendered_text_input().is_none())
    );
    o.cx.simulate_keystrokes("alt-up enter escape");
    assert!(o.shows("search-save"));
    assert!(!o.shows("search-dirty"));
    assert!(!o.shows("search-string-input-2"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    o.cx.simulate_keystrokes("alt-up");
    assert!(o.shows("search-dirty"));
}
