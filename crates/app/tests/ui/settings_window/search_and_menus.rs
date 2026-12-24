use super::*;

#[test]
fn context_regression_delete_child_preserves_the_list_editor() {
    let (mut opened, _dir, _) = open_search_with(
        r#"
[[list.entry]]
name = "Survivor"
strings = ["keep"]
"#,
    );
    #[allow(clippy::disallowed_methods, reason = "시험 창을 활성 상태로 만든다")]
    opened.cx.update(|window, _| window.activate_window());
    opened.click("search-list-0");
    edit_search(&mut opened, "search-list-name", "List draft");
    right_click(&mut opened, "search-entry-0");
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("search-entry-1"));
    assert!(opened.shows("search-list-name"));
    assert!(!opened.shows("search-entry-name"));
    search_input(&mut opened, "search-list-name")
        .read_with(opened.cx, |input, _| assert_eq!(input.text(), "List draft"));
}

#[test]
fn context_regression_duplicate_inactive_list_preserves_the_active_entry() {
    let (mut opened, _dir, _) = open_search_with(
        r#"
[[list]]
id = "second"
name = "Second"

[[list.entry]]
name = "Active entry"
strings = ["first string", "active string"]
"#,
    );
    opened.click("search-list-1");
    opened.click("search-entry-0");
    opened.click("search-string-1");
    let active_string = search_input(&mut opened, "search-string-input-1");
    let active_bounds = opened.cx.debug_bounds("search-value").unwrap();
    edit_search(&mut opened, "search-entry-name", "Active draft");
    right_click(&mut opened, "search-list-0");
    opened.click("settings-menu-duplicate");
    opened.click("search-add-list-submit");
    assert!(opened.shows("search-list-2"));
    assert!(opened.shows("search-entry-editor"));
    search_input(&mut opened, "search-entry-name").read_with(opened.cx, |input, _| {
        assert_eq!(input.text(), "Active draft")
    });
    assert_eq!(
        search_input(&mut opened, "search-string-input-1"),
        active_string
    );
    assert_eq!(opened.cx.debug_bounds("search-value"), Some(active_bounds));
    right_click(&mut opened, "search-list-1");
    assert!(opened.shows("settings-menu-title:Original 사본"));
}

#[test]
fn context_regression_add_list_draft_disables_duplicate() {
    let (mut opened, _dir, _) = open_search();
    opened.click("search-add-list");
    edit_search(&mut opened, "search-new-id", "custom");
    edit_search(&mut opened, "search-new-name", "Custom draft");
    right_click(&mut opened, "search-list-0");
    assert!(opened.shows("settings-menu-duplicate-disabled"));
    opened.click("settings-menu-duplicate-disabled");
    for (field, expected) in [
        ("search-new-id", "custom"),
        ("search-new-name", "Custom draft"),
    ] {
        search_input(&mut opened, field)
            .read_with(opened.cx, |input, _| assert_eq!(input.text(), expected));
    }
}

#[test]
fn context_regression_preset_draft_allows_chat_macro_menu() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    menu_click(&mut opened, "map", "default", "rename");
    assert!(opened.shows("settings-preset-map-name"));
    opened.click("settings-section-채팅 매크로");
    right_click(&mut opened, "settings-fast_travel-0:kingsmarch");
    assert!(opened.shows("settings-menu-delete"));
}

#[test]
fn context_regression_deactivation_closes_search_menu_after_composition() {
    let (mut opened, _dir, _) = open_search();
    #[allow(clippy::disallowed_methods, reason = "시험 창을 활성 상태로 만든다")]
    opened.cx.update(|window, _| window.activate_window());
    opened.click("search-list-0");
    opened.click("search-list-name");
    let input = search_input(&mut opened, "search-list-name");
    let position = opened.cx.debug_bounds("search-list-0").unwrap().center();
    opened.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "draft", None, window, cx);
            assert!(input.is_composing());
        });
        window.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position,
                button: MouseButton::Right,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        assert!(!input.read(cx).is_composing());
        assert!(input.read(cx).text().contains("draft"));
    });
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-menu"));
    opened.cx.deactivate_window();
    #[allow(clippy::disallowed_methods, reason = "시험 창을 활성 상태로 만든다")]
    opened.cx.update(|window, _| window.activate_window());
    advance(&mut opened, 100);
    advance(&mut opened, 100);
    assert!(!opened.shows("settings-menu"));
    right_click(&mut opened, "search-list-0");
    assert!(opened.shows("settings-menu"));
}

#[gpui::test]
fn search_editor_remains_visible_at_max_font_size() {
    let (opened, _dir, _path) = open_search();
    let scale = opened.cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 48;
        cx.refresh_windows();
        window.scale_factor()
    });
    let (width, height) = SettingsWindow::content_size(48);
    opened.cx.simulate_resize(gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    ));
    opened.cx.run_until_parked();
    let content = opened.cx.debug_bounds("search-editor").unwrap();
    let editor = opened.cx.debug_bounds("search-entry-editor").unwrap();
    assert!(
        editor.size.width >= content.size.width * 0.5,
        "{content:?} {editor:?}"
    );
    assert!(editor.left() >= content.left() && editor.right() <= content.right());
    assert!(editor.size.height > gpui::px(0.));
}

#[gpui::test]
fn search_lists_stay_reachable_at_max_font_size_on_a_small_screen() {
    let (mut opened, _dir, _path) = open_search();
    let size = cramp(&mut opened);
    let copy = opened.cx.debug_bounds("search-copy-expression").unwrap();
    let editor = opened.cx.debug_bounds("search-entry-editor").unwrap();
    assert!(copy.right() <= editor.right(), "{copy:?} {editor:?}");
    let entries = opened.cx.debug_bounds("search-entries").unwrap();
    assert!(entries.size.height >= copy.size.height, "{entries:?}");

    scroll_page(&mut opened, size);
    let footer = opened.cx.debug_bounds("search-save").unwrap();
    for selector in ["search-add-strings", "search-add-template"] {
        let button = opened.cx.debug_bounds(selector).unwrap();
        assert!(button.bottom() <= footer.top(), "{selector} {button:?}");
        assert!(button.right() <= editor.left(), "{selector} {button:?}");
    }
}

#[test]
fn clean_search_reload_reads_external_changes_on_the_first_click() {
    let (mut opened, _dir, path) = open_search();
    let name = search_input(&mut opened, "search-list-name");
    let source = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, source.replace("Original", "External")).unwrap();
    opened.click("search-reload");
    opened.cx.run_until_parked();
    assert!(!opened.shows("search-reload-warning"));
    name.read_with(opened.cx, |input, _| assert_eq!(input.text(), "External"));
}

#[test]
fn dirty_search_reload_keeps_edits_until_confirmed_and_other_actions_disarm_it() {
    let (mut opened, _dir, _path) = open_search();
    opened.click("search-list-0");
    let name = search_input(&mut opened, "search-list-name");
    edit_search(&mut opened, "search-list-name", "Draft");
    opened.click("search-reload");
    assert!(opened.shows("search-reload-warning"));
    name.read_with(opened.cx, |input, _| assert_eq!(input.text(), "Draft"));

    right_click(&mut opened, "search-list-0");
    opened.cx.run_until_parked();
    assert!(!opened.shows("search-reload-warning"));
    assert!(opened.shows("settings-menu-delete-hold"));
    close_menu(&mut opened);
    opened.click("search-reload");
    assert!(opened.shows("search-reload-warning"));

    edit_search(&mut opened, "search-list-name", "New draft");
    assert!(!opened.shows("search-reload-warning"));
    opened.click("search-reload");
    assert!(opened.shows("search-reload-warning"));
    name.read_with(opened.cx, |input, _| assert_eq!(input.text(), "New draft"));
    opened.click("search-reload");
    opened.cx.run_until_parked();
    assert!(!opened.shows("search-reload-warning"));
    name.read_with(opened.cx, |input, _| assert_eq!(input.text(), "Original"));
}

#[test]
fn invalid_search_number_requires_reload_confirmation_even_with_a_clean_draft() {
    let (mut opened, _dir, _path) = open_search();
    let start = search_input(&mut opened, "search-n-start");
    edit_search(&mut opened, "search-n-start", "-");
    assert!(!opened.shows("search-dirty"));
    opened.click("search-reload");
    assert!(opened.shows("search-reload-warning"));
    start.read_with(opened.cx, |input, _| assert_eq!(input.text(), "-"));
    opened.click("search-reload");
    opened.cx.run_until_parked();
    assert!(!opened.shows("search-reload-warning"));
    start.read_with(opened.cx, |input, _| assert_eq!(input.text(), "2"));
}

#[test]
fn closing_with_search_edits_warns_on_each_tab_and_search_actions_disarm_close() {
    let (mut opened, _dir, _path) = open_search();
    opened.click("search-list-0");
    edit_search(&mut opened, "search-list-name", "Draft");
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());

    right_click(&mut opened, "search-list-0");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-close-warning"));
    close_menu(&mut opened);
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());

    opened.click("settings-section-일반");
    assert!(!opened.shows("settings-close-warning"));
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close-discard");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn inactive_notepad_tab_menu_keeps_the_active_editor() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Qol);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1000.)));
    #[allow(clippy::disallowed_methods, reason = "시험 창을 활성 상태로 만든다")]
    opened.cx.update(|window, _| window.activate_window());
    opened.click("qol-add-tab");
    opened.click("qol-body");
    opened.cx.simulate_input("Active text");
    opened.cx.run_until_parked();

    right_click(&mut opened, "qol-tab-0");
    opened.cx.run_until_parked();
    opened.click("settings-menu-pin");
    assert!(opened.shows("qol-tab-0-pinned"));
    assert!(opened.shows("qol-body-value:Active text"));

    right_click(&mut opened, "qol-tab-0");
    opened.cx.run_until_parked();
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("qol-tab-1"));
    assert!(!opened.shows("qol-tab-0-pinned"));
    assert!(opened.shows("qol-body-value:Active text"));
}

#[test]
fn list_row_menus_move_and_delete_items() {
    let source = "[paths]\ngame_exe_names = ['first.exe', 'second.exe']\n";
    let (mut exe, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    right_click(&mut exe, "settings-game_exe_names-0");
    exe.cx.run_until_parked();
    assert!(exe.shows("settings-menu-title:first.exe"));
    assert!(exe.shows("settings-menu-move-up-disabled"));
    exe.click("settings-menu-move-down");
    right_click(&mut exe, "settings-game_exe_names-1");
    exe.cx.run_until_parked();
    assert!(exe.shows("settings-menu-title:first.exe"));
    assert!(exe.shows("settings-menu-move-down-disabled"));
    exe.click("settings-menu-move-up");
    right_click(&mut exe, "settings-game_exe_names-1");
    exe.cx.run_until_parked();
    exe.click("settings-menu-delete");
    let applied = std::fs::read_to_string(path).unwrap();
    assert!(applied.contains("first.exe"));
    assert!(!applied.contains("second.exe"));

    let (mut macros, _dir, _) =
        open_pending_on(CUSTOM_TIMING_AND_MACROS, SettingsSection::ChatMacros);
    right_click(&mut macros, "settings-fast_travel-1:heist");
    macros.cx.run_until_parked();
    macros.click("settings-menu-move-up");
    assert!(macros.shows("settings-fast_travel-0:heist"));
    right_click(&mut macros, "settings-custom-0:/afk test");
    macros.cx.run_until_parked();
    macros.click("settings-menu-move-down");
    assert!(macros.shows("settings-custom-1:/afk test"));
    right_click(&mut macros, "settings-custom-1:/afk test");
    macros.cx.run_until_parked();
    macros.click("settings-menu-delete");
    assert!(!macros.shows("settings-custom-1:/afk test"));
    macros.click("settings-custom-undo");
    assert!(macros.shows("settings-custom-1:/afk test"));
}
