use super::*;

#[test]
fn hotkey_controls_share_a_minimum_width_and_right_edge() {
    let (opened, _dir, _) = open_pending_on(
        "[hotkeys]\nguide_next = '`'\ntoggle_guide = 'Ctrl+Shift+Q'\nguide_hint = ''\n",
        SettingsSection::Guide,
    );
    let cx = opened.cx;
    let min_width = cx.update(|window, cx| cx.global::<Theme>().px(120., window.scale_factor()));
    let unset = cx.debug_bounds("settings-guide_hint-value:(없음)").unwrap();
    assert_eq!(unset.size.width, min_width);
    for (button, caps) in [
        ("settings-guide_next-value:`", "settings-keycaps:`"),
        (
            "settings-toggle_guide-value:Ctrl+Shift+Q",
            "settings-keycaps:Ctrl+Shift+Q",
        ),
    ] {
        let control = cx.debug_bounds(button).unwrap();
        let keys = cx.debug_bounds(caps).unwrap();
        assert!(control.size.width >= min_width);
        assert_eq!(control.right(), unset.right());
        assert_eq!(control.size.height, unset.size.height);
        assert_eq!(control.center(), keys.center());
        assert!(control.left() < keys.left() && keys.right() < control.right());
        cx.simulate_mouse_move(keys.center(), None, Modifiers::default());
        assert_eq!(cx.debug_bounds(caps), Some(keys));
    }
}

#[test]
fn zone_layout_can_share_split_and_clear_without_changing_hint() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    record(&mut opened, "settings-zone_layout", "f3");
    assert!(opened.shows("settings-recording"));
    assert!(opened.shows("settings-recording-conflict:이전 단계"));
    assert!(opened.shows("settings-zone_layout-value:Tab"));
    opened.cx.simulate_keystrokes("f6");
    assert!(!opened.shows("settings-recording"));
    assert!(!opened.shows("settings-apply-band"));
    record(&mut opened, "settings-guide_hint", "f6");
    assert!(!opened.shows("settings-apply-band"));
    assert!(!opened.shows("settings-zone_layout-clear"));
    opened.click("settings-zone_layout");
    assert!(opened.shows("settings-recording"));
    opened.click("settings-zone_layout-clear");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-zone_layout-value:(없음)"));
    assert!(opened.shows("settings-guide_hint-value:F6"));
}

#[test]
fn clicking_a_key_field_records_the_next_key_and_saves_it() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-액트 가이드");
    record(&mut opened, "settings-guide_next", "f6");
    assert!(opened.shows("settings-guide_next-value:F6"));
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
    opened.click("settings-section-고급");
    opened.click("settings-section-액트 가이드");
    assert!(opened.shows("settings-guide_next-value:F6"));
}

#[test]
fn escape_cancels_recording_keeps_value() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-액트 가이드");
    opened.click("settings-guide_next");
    assert!(opened.shows("settings-recording"));
    assert_key_consumed(&mut opened, "escape", false);
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-guide_next-value:F4"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn game_passive_tree_records_escape() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-액트 가이드");
    record(&mut opened, "settings-game_passive_tree", "escape");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-game_passive_tree-value:Esc"));
}

#[test]
fn poe2_hides_the_unused_passive_tree_key() {
    let dir = tempfile::tempdir().unwrap();
    for game in [Game::Poe1, Game::Poe2] {
        let settings = SettingsStore::new(
            Settings::default(),
            dir.path().join("settings.toml"),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(settings, SettingsSection::Guide, game);
        assert!(opened.shows("settings-guide_hint"));
        assert_eq!(
            opened.shows("settings-game_passive_tree"),
            game == Game::Poe1
        );
    }
}

#[test]
fn clicking_outside_cancels_recording() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-액트 가이드");
    opened.click("settings-guide_next");
    assert!(opened.shows("settings-recording"));
    opened.click("settings-section-액트 가이드");
    assert!(!opened.shows("settings-recording"));
    opened.cx.simulate_keystrokes("f6");
    assert!(opened.shows("settings-guide_next-value:F4"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn recording_suppresses_settings_close_hotkey() {
    let (mut opened, _dir, _) = open_pending("[hotkeys]\ntoggle_settings = \"F10\"\n");
    opened.click("settings-section-액트 가이드");
    opened.click("settings-guide_next");
    assert!(opened.shows("settings-recording"));
    assert_key_consumed(&mut opened, "f10", true);
    assert!(opened.shows("settings-recording"));
    assert_key_consumed(&mut opened, "menu", false);
    assert!(opened.shows("settings-unsupported-key"));
    assert!(opened.shows("settings-recording"));
    assert_key_consumed(&mut opened, "f10", false);
    assert!(opened.events.borrow().is_empty());
    assert!(opened.shows("settings-recording-conflict:설정 창"));
    assert!(!opened.shows("settings-unsupported-key"));
    assert!(opened.shows("settings-guide_next-value:F4"));
}

#[test]
fn conflicting_key_stays_in_the_recording_modal() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-일반");
    record(&mut opened, "settings-omni", "q");
    assert!(opened.shows("settings-recording"));
    assert!(opened.shows("settings-recording-conflict:트리 도식의 Q"));
    assert!(!opened.shows("settings-omni-error:트리 도식의 Q과(와) 같은 키입니다"));
    assert!(!opened.shows("settings-apply-band"));
    opened.click("settings-record-cancel");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.events.borrow().is_empty());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        DEFAULT_SETTINGS_TOML
    );
}

#[test]
fn recording_modal_titles_the_action_and_offers_clear_only_with_a_key() {
    let (mut opened, _dir, _) = open_pending("[hotkeys]\nuniversal = \"F8\"\n");
    opened.click("settings-section-액트 가이드");
    opened.click("settings-toggle_guide_select");
    assert!(opened.shows("settings-recording-title:슬롯 선택"));
    assert!(!opened.shows("settings-toggle_guide_select-clear"));
    opened.click("settings-record-cancel");
    opened.click("settings-section-검색 목록");
    opened.click("settings-universal");
    assert!(opened.shows("settings-recording-title:범용 목록"));
    assert!(opened.shows("settings-universal-clear"));
}

#[test]
fn clear_sets_optional_hotkey_to_none() {
    let (mut opened, _dir, path) = open_pending("[hotkeys]\nuniversal = \"F8\"\n");
    opened.click("settings-section-검색 목록");
    assert!(opened.shows("settings-universal-value:F8"));
    assert!(!opened.shows("settings-universal-clear"));
    opened.click("settings-universal");
    opened.click("settings-record-cancel");
    assert!(opened.shows("settings-universal-value:F8"));
    opened.click("settings-universal");
    opened.click("settings-universal-clear");
    assert!(opened.shows("settings-universal-value:(없음)"));
    assert_eq!(saved_changes("[hotkeys]\nuniversal = \"F8\"\n", &path), 1);
    opened.click("settings-section-액트 가이드");
    assert!(opened.shows("settings-guide_next"));
    assert!(!opened.shows("settings-guide_next-clear"));
}

#[test]
fn timing_steps_by_ten_and_stops_at_range_end() {
    let (mut opened, _dir, path) = open_pending("[timing]\ncopy_wait_ms = 0\n");
    opened.click("settings-section-단축키");
    opened.click("settings-omni_long_press_ms-plus");
    opened.click("settings-guide_hint_hold_ms-plus");
    assert!(opened.shows("settings-guide_hint_hold_ms-value:210"));
    assert!(opened.shows("settings-omni_long_press_ms-value:210"));
    opened.click("settings-section-고급");
    assert!(opened.shows("settings-copy_wait_ms-minus-disabled"));
    opened.click("settings-copy_wait_ms-minus-disabled");
    assert!(opened.shows("settings-copy_wait_ms-value:0"));
    assert_eq!(saved_changes("[timing]\ncopy_wait_ms = 0\n", &path), 2);
}

#[test]
fn revert_drops_only_what_was_not_saved() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-일반");
    record(&mut opened, "settings-omni", "f8");
    assert!(opened.shows("settings-omni-value:F8"));
    opened.click("settings-section-고급");
    edit_path(&mut opened, SettingKey::DatapackDir, "other-pack");
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    opened.click("settings-close-keep");
    opened.click("settings-revert");
    assert!(!opened.shows("settings-close-warning"));
    assert!(!opened.shows("settings-apply-band"));
    opened.click("settings-section-일반");
    assert!(opened.shows("settings-omni-value:F8"));
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
}

#[test]
fn restoring_hotkeys_cancels_recording_and_saves_the_defaults() {
    let source = format!(
        "[hotkeys]\nguide_prev = 'F4'\nguide_hint = ''\ntoggle_settings = 'F10'\nfast_travel = 'F7'\n{CUSTOM_TIMING_AND_MACROS}"
    );
    let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::Guide);
    assert!(opened.shows("settings-apply-band"));
    assert!(opened.shows("settings-guide_prev-value:F4"));
    assert!(opened.shows("settings-guide_hint-value:(없음)"));
    opened.click("settings-section-채팅 매크로");
    assert!(opened.shows("settings-fast_travel-value:F7"));
    opened.click("settings-section-일반");
    opened.click("settings-omni");
    assert!(opened.shows("settings-recording"));

    opened.click("settings-record-cancel");
    assert!(!opened.shows(HOTKEY_RESET));
    opened.click("settings-section-단축키");
    opened.click(HOTKEY_RESET);
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-hotkeys-reset-disabled"));
    opened.click("settings-section-일반");
    assert!(opened.shows("settings-toggle_settings-value:(없음)"));
    opened.click("settings-section-액트 가이드");
    assert!(opened.shows("settings-guide_prev-value:F3"));
    assert!(opened.shows("settings-guide_hint-value:Tab"));
    assert!(opened.shows("settings-zone_layout-value:Tab"));
    opened.click("settings-section-고급");
    assert!(opened.shows("settings-copy_wait_ms-value:170"));
    opened.click("settings-section-채팅 매크로");
    assert!(opened.shows("settings-fast_travel-value:(없음)"));
    assert!(opened.shows("settings-fast_travel-1:heist"));
    assert!(opened.shows("settings-custom-0:/afk test"));
    assert!(!opened.shows("settings-apply-band"));

    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        Settings::parse(&path, &saved).unwrap().hotkeys,
        Hotkeys::default()
    );
    assert!(saved.ends_with(CUSTOM_TIMING_AND_MACROS));
    assert_eq!(opened.outcomes.borrow().as_slice(), [ApplyResult::Applied]);
}

#[test]
fn adding_and_reordering_an_executable_keeps_its_comma_when_saved() {
    let source = "[paths]\ngame_exe_names = ['first.exe']\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    assert!(opened.shows(EXE_ADD_DISABLED));
    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("  ");
    assert!(opened.shows(EXE_ADD_DISABLED));
    assert!(!opened.shows("settings-apply-band"));
    opened.cx.simulate_input("게임,테스트.exe  ");
    opened.click(EXE_ADD);
    assert!(opened.shows(EXE_ADD_DISABLED));
    assert!(opened.shows("settings-game_exe_names-1"));
    opened.drag(
        "settings-game_exe_names-1-handle",
        "settings-game_exe_names-0",
    );

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.game_exe_names, ["게임,테스트.exe", "first.exe"]);
    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        [ApplyResult::Applied, ApplyResult::Applied]
    );
}

#[test]
fn enter_in_the_executable_input_adds_it_like_the_add_button() {
    let source = "[paths]\ngame_exe_names = ['first.exe']\n";
    let (mut opened, _dir, _path) = open_pending_on(source, SettingsSection::Advanced);
    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("  ");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-game_exe_names-1"));
    opened.cx.simulate_input("second.exe");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-game_exe_names-1"));
    assert!(opened.shows(EXE_ADD_DISABLED));
}

#[test]
fn deleting_the_last_executable_is_not_saved_and_revert_clears_the_add_input() {
    let source = "[paths]\ngame_exe_names = ['first.exe']\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    list_row_menu_click(&mut opened, "settings-game_exe_names-0", "delete");
    assert!(!opened.shows("settings-game_exe_names-0"));
    assert!(opened.shows("settings-game_exe_names-error:실행 파일 이름이 하나 이상 있어야 합니다"));
    assert!(opened.shows("settings-apply-band"));
    assert!(opened.outcomes.borrow().is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("unsubmitted.exe");
    assert!(opened.shows(EXE_ADD));
    opened.click("settings-revert");
    assert!(opened.shows("settings-game_exe_names-0"));
    assert!(opened.shows(EXE_ADD_DISABLED));
    assert!(!opened.shows("settings-apply-band"));
    let input = settings_edit_input(&mut opened, SettingKey::GameExeNames);
    assert!(input.read_with(opened.cx, |input, _| input.text().is_empty()));
}

#[test]
fn executable_list_opens_menu_and_allows_drag_during_composition() {
    let source = "[paths]\ngame_exe_names = ['first.exe', 'second.exe']\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("draft.exe");
    let input = settings_edit_input(&mut opened, SettingKey::GameExeNames);

    assert_settings_button_guards(&mut opened, EXE_ADD, &input, |opened| {
        assert!(!opened.shows("settings-apply-band"));
    });
    opened.cx.update(|window, cx| {
        window.focus(&input.read(cx).focus_handle(cx), cx);
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(Some(9..9), "명", None, window, cx);
        });
    });
    opened.cx.run_until_parked();
    assert!(input.read_with(opened.cx, |input, _| input.is_composing()));
    right_click(&mut opened, "settings-game_exe_names-0");
    assert!(opened.shows("settings-menu"));
    assert!(!input.read_with(opened.cx, |input, _| input.is_composing()));
    close_menu(&mut opened);
    input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "칭", None, window, cx);
    });
    opened.drag(
        "settings-game_exe_names-1-handle",
        "settings-game_exe_names-0",
    );
    input.read_with(opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "draft.exe명칭");
    });
    assert!(!opened.shows("settings-apply-band"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.game_exe_names, ["second.exe", "first.exe"]);
    assert_eq!(opened.outcomes.borrow().as_slice(), [ApplyResult::Applied]);
}

#[test]
fn hotkey_restore_ignores_non_left_clicks_during_composition() {
    let source = format!("[hotkeys]\nguide_prev = 'F4'\n{CUSTOM_TIMING_AND_MACROS}");
    let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::Advanced);
    opened.click("settings-copy_wait_ms-plus");
    opened.click("settings-section-단축키");
    let input = settings_edit_input(&mut opened, SettingKey::CustomMacroCommands);
    assert_settings_button_guards(&mut opened, HOTKEY_RESET, &input, |opened| {
        assert!(opened.shows(HOTKEY_RESET));
    });
    opened.click("settings-section-액트 가이드");
    assert!(opened.shows("settings-guide_prev-value:F4"));
    opened.click("settings-section-고급");
    assert!(opened.shows("settings-copy_wait_ms-value:180"));
    opened.click("settings-section-채팅 매크로");
    assert!(opened.shows("settings-custom-0:/afk test"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    opened.click("settings-section-단축키");
    input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "명", None, window, cx);
    });
    opened.click(HOTKEY_RESET);
    assert!(opened.shows("settings-hotkeys-reset-disabled"));
    input.read_with(opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "명");
    });
}

#[test]
fn chat_macro_rows_label_the_short_press_and_the_menu_entries() {
    let (mut opened, _dir, _) =
        open_pending_on(CUSTOM_TIMING_AND_MACROS, SettingsSection::ChatMacros);
    assert!(opened.shows("settings-fast_travel-hideout-role:짧게 누름"));
    assert!(opened.shows("settings-fast_travel-0-role:메뉴"));
    assert!(opened.shows("settings-fast_travel-1-role:메뉴"));
    assert!(opened.shows("settings-custom-0-role:짧게 누름"));
    assert!(opened.shows("settings-custom-1-role:메뉴"));
}

#[test]
fn moving_a_fast_travel_destination_saves_the_new_order() {
    let (mut opened, _dir, path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    assert!(opened.shows("settings-fast_travel-0:guild"));
    assert!(opened.shows("settings-fast_travel-1:heist"));
    opened.drag(
        "settings-fast_travel-0-handle",
        "settings-fast_travel-1:heist",
    );
    assert!(opened.shows("settings-fast_travel-0:heist"));
    assert!(opened.shows("settings-fast_travel-1:guild"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.chat_macros.fast_travel, ["heist", "guild"]);
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn removing_a_fast_travel_destination_exposes_a_chip_that_appends_it() {
    let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    assert!(!opened.shows("settings-fast_travel-add-guild"));
    list_row_menu_click(&mut opened, "settings-fast_travel-0:guild", "delete");
    assert!(!opened.shows("settings-fast_travel-0:guild"));
    assert!(opened.shows("settings-fast_travel-0:heist"));

    opened.click("settings-fast_travel-add-guild");
    assert!(opened.shows("settings-fast_travel-0:heist"));
    assert!(opened.shows("settings-fast_travel-1:guild"));
    assert!(!opened.shows("settings-fast_travel-add-guild"));
}

#[test]
fn adding_a_custom_macro_trims_the_draft_clears_it_and_saves() {
    let (mut opened, _dir, path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened.click("settings-custom");
    opened.cx.simulate_input("  /oos  ");
    assert!(!opened.shows("settings-apply-band"));
    opened.click("settings-custom-add");
    assert!(opened.shows("settings-custom-2:/oos"));
    assert!(opened.shows("settings-custom-value:"));

    assert_eq!(opened.outcomes.borrow().as_slice(), [ApplyResult::Applied]);
    opened.cx.update(|window, _| window.remove_window());
    let mut reopened = reopen_pending(&path, SettingsSection::ChatMacros);
    assert!(reopened.shows("settings-custom-2:/oos"));
    assert!(!reopened.shows("settings-apply-band"));
}

#[test]
fn enter_in_the_custom_macro_input_adds_the_command() {
    let (mut opened, _dir, _path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened.click("settings-custom");
    opened.cx.simulate_input("  /oos  ");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-custom-2:/oos"));
    assert!(opened.shows("settings-custom-value:"));
}

#[test]
fn custom_macro_add_is_disabled_for_blank_drafts_and_at_nine_commands() {
    let source = concat!(
        "[chat_macros]\nfast_travel = []\n",
        "custom = ['/one', '/two', '/three', '/four', '/five', '/six', '/seven', '/eight']\n",
    );
    let (mut opened, _dir, _) = open_pending_on(source, SettingsSection::ChatMacros);
    assert!(opened.shows("settings-custom-add-disabled"));
    assert!(!opened.shows("settings-custom-add-error"));
    let custom_key = opened.cx.debug_bounds("settings-custom_macros").unwrap();
    opened.click("settings-custom");
    opened.cx.simulate_input("/a\u{2028}b");
    assert!(opened.shows("settings-custom-add-error"));
    assert_eq!(
        opened.cx.debug_bounds("settings-custom_macros").unwrap(),
        custom_key
    );
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    opened.cx.simulate_input("   ");
    assert!(opened.shows("settings-custom-add-disabled"));
    assert!(!opened.shows("settings-custom-add-error"));
    assert_eq!(
        opened.cx.debug_bounds("settings-custom_macros").unwrap(),
        custom_key
    );

    opened.cx.simulate_input("/nine");
    opened.click("settings-custom-add");
    assert!(opened.shows("settings-custom-8:/nine"));
    opened.click("settings-custom");
    opened.cx.simulate_input("/ten");
    assert!(opened.shows("settings-custom-add-disabled"));
    assert!(opened.shows("settings-custom-add-error"));
    opened.click("settings-custom-add-disabled");
    assert!(!opened.shows("settings-custom-9:/ten"));
    assert!(opened.shows("settings-custom-value:/ten"));
}

#[test]
fn custom_macro_add_acts_once_during_composition() {
    assert_composing_macro_click_adds_once(false);
}

#[test]
fn custom_macro_add_acts_once_before_composition_redraw() {
    assert_composing_macro_click_adds_once(true);
}

#[test]
fn poe2_fast_travel_shows_only_hideout_and_guild_and_preserves_poe1_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let open = |settings| {
        open_configured_for_game(
            SettingsStore::new(
                settings,
                dir.path().join("settings.toml"),
                dir.path().join("search_strings.toml"),
                |_| Ok(()),
            ),
            SettingsSection::ChatMacros,
            Game::Poe2,
        )
    };
    let mut opened = open(Settings::default());
    assert!(opened.shows("settings-fast_travel-poe2-note"));
    assert!(opened.shows("settings-fast_travel-6:guild"));
    assert!(opened.shows("settings-fast_travel-6-role:메뉴"));
    assert!(opened.shows("settings-fast_travel-hideout-role:짧게 누름"));
    assert!(!opened.shows("settings-fast_travel-0:kingsmarch"));
    assert!(!opened.shows("settings-fast_travel-1:monastery"));
    assert!(!opened.shows("settings-fast_travel-2:menagerie"));
    assert!(!opened.shows("settings-fast_travel-3:heist"));
    assert!(!opened.shows("settings-fast_travel-4:sanctum"));
    assert!(!opened.shows("settings-fast_travel-5:delve"));
    assert!(!opened.shows("settings-fast_travel-6-handle"));
    right_click(&mut opened, "settings-fast_travel-6:guild");
    assert!(opened.shows("settings-menu-delete"));
    for selector in [
        "settings-menu-move-up",
        "settings-menu-move-down",
        "settings-menu-move-up-disabled",
        "settings-menu-move-down-disabled",
    ] {
        assert!(!opened.shows(selector));
    }
    opened.click("settings-menu-delete");
    assert!(opened.shows("settings-fast_travel-deleted"));
    assert!(opened.shows("settings-fast_travel-add-guild"));
    assert!(!opened.shows("settings-fast_travel-add-kingsmarch"));
    assert!(!opened.shows("settings-fast_travel-add-monastery"));
    assert!(!opened.shows("settings-fast_travel-add-menagerie"));
    assert!(!opened.shows("settings-fast_travel-add-heist"));
    assert!(!opened.shows("settings-fast_travel-add-sanctum"));
    assert!(!opened.shows("settings-fast_travel-add-delve"));
    opened.click("settings-fast_travel-undo");
    assert!(opened.shows("settings-fast_travel-6:guild"));
    right_click(&mut opened, "settings-fast_travel-6:guild");
    opened.click("settings-menu-delete");

    let path = dir.path().join("settings.toml");
    let saved = || Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    let defaults = Settings::default().chat_macros.fast_travel;
    let deleted = saved();
    assert_eq!(deleted.chat_macros.fast_travel, &defaults[..6]);
    let mut opened = open(deleted);
    opened.click("settings-fast_travel-add-guild");
    assert_eq!(saved().chat_macros.fast_travel, defaults);
}

#[test]
fn recorded_alt_f4_consumes_repeats_until_fresh_press() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-guide_next");
    assert_key_consumed(&mut opened, "alt-f4", false);
    assert!(opened.shows("settings-guide_next-value:Alt+F4"));
    assert_key_consumed(&mut opened, "alt-f4", true);
    assert!(opened.events.borrow().is_empty());
    assert!(opened.cx.update(|window, cx| {
        window
            .dispatch_event(
                gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke: key("alt-f4"),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            )
            .propagate
    }));
}

#[test]
fn hotkey_controls_and_numeric_steppers_require_a_left_click_during_composition() {
    let (mut opened, _dir, _) =
        open_pending_on("[hotkeys]\nuniversal = 'F8'\n", SettingsSection::General);
    let input = settings_edit_input(&mut opened, SettingKey::PasteDelayMs);
    for (section, selector, value) in [
        (
            "settings-section-고급",
            "settings-paste_delay_ms-minus",
            None,
        ),
        (
            "settings-section-고급",
            "settings-paste_delay_ms-plus",
            None,
        ),
        (
            "settings-section-검색 목록",
            "settings-universal",
            Some("settings-universal-value:F8"),
        ),
        (
            "settings-section-액트 가이드",
            "settings-guide_next",
            Some("settings-guide_next-value:F4"),
        ),
    ] {
        opened.click(section);
        assert_settings_button_guards(&mut opened, selector, &input, |opened| {
            input.read_with(opened.cx, |input, _| {
                assert!(!input.is_composing());
                assert_eq!(input.text(), "100");
            });
            if let Some(value) = value {
                assert!(opened.shows(value));
            }
            assert!(!opened.shows("settings-recording"));
            assert!(!opened.shows("settings-apply-band"));
            assert!(opened.events.borrow().is_empty());
        });
    }
}

#[test]
fn the_hotkeys_page_lists_every_key_of_the_running_game() {
    for game in Game::ALL {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
        let base = Settings::parse(&path, DEFAULT_SETTINGS_TOML).unwrap();
        let store = SettingsStore::new(
            base,
            path.clone(),
            path.with_file_name("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(store, SettingsSection::Hotkeys, game);
        for key in SettingKey::ALL {
            if key.section() != "hotkeys" {
                continue;
            }
            let selector: &'static str = format!("settings-{}", key.name()).leak();
            let expected = game == Game::Poe1 || key != SettingKey::GamePassiveTree;
            assert_eq!(opened.shows(selector), expected, "{game:?} {selector}");
        }
    }
}

#[test]
fn a_key_changed_on_the_hotkeys_page_is_the_same_value_on_its_feature_page() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    record(&mut opened, "settings-omni", "f8");
    assert!(opened.shows("settings-omni-value:F8"));
    opened.click("settings-section-일반");
    assert!(opened.shows("settings-omni-value:F8"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.hotkeys.omni, Hotkey::parse("F8").unwrap());
}

#[test]
fn the_hotkeys_page_shows_a_clash_in_place_without_a_jump_link() {
    let source = "[hotkeys]\nomni = 'F3'\nguide_prev = 'F3'\n";
    let (mut opened, _dir, _) = open_pending_on(source, SettingsSection::Advanced);
    opened.click("settings-copy_wait_ms-plus");
    assert!(
        opened.shows("settings-error-jump-guide") || opened.shows("settings-error-jump-general")
    );
    opened.click("settings-section-단축키");
    assert!(opened.shows("settings-guide_prev-error:Omni 키와 같은 키입니다"));
    assert!(opened.shows("settings-omni-error:이전 단계와 같은 키입니다"));
    assert!(!opened.shows("settings-error-jump-guide"));
    assert!(!opened.shows("settings-error-jump-general"));
}
