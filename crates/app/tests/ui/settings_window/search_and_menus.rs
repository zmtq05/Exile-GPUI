use super::*;

#[test]
fn align_narrow_selects_leave_room_for_their_labels_at_max_font_size() {
    let (mut opened, _dir, _) = open_rune_settings();
    opened.open_section("general");
    opened.cx.simulate_scale_factor_change(1.);
    opened.cx.update(|_, cx| {
        cx.global_mut::<Theme>().font_size = 48;
        cx.refresh_windows();
    });
    for width in [1024., 800.] {
        opened
            .cx
            .simulate_resize(gpui::size(gpui::px(width), gpui::px(768.)));
        opened.cx.run_until_parked_with_frame();
        let card = opened.cx.debug_bounds("settings-display-card").unwrap();
        for selector in ["settings-font-select", "settings-league"] {
            let button = opened.cx.debug_bounds(selector).unwrap();
            assert!(
                button.size.width > gpui::px(0.)
                    && button.left() >= card.left() + gpui::px(2. * 48.)
                    && button.right() <= card.right().min(gpui::px(width)),
                "{selector} {button:?} {card:?}"
            );
        }
    }
}

#[test]
fn align_font_menu_with_select_and_show_seven_rows() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    opened.cx.simulate_scale_factor_change(1.);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(960.), gpui::px(900.)));
    opened.cx.run_until_parked_with_frame();
    open_font_list(&mut opened);
    let button = opened.cx.debug_bounds("settings-font-select").unwrap();
    let panel = opened.cx.debug_bounds("settings-font-popup").unwrap();
    let input = opened.cx.debug_bounds("settings-font-input").unwrap();
    let list = opened.cx.debug_bounds("settings-font-list").unwrap();
    let row = opened.cx.debug_bounds("settings-font-row:Gulim").unwrap();
    assert_eq!(panel.size.width, gpui::px(250.));
    assert_eq!(panel.size.width, button.size.width);
    assert_eq!(panel.left(), button.left());
    assert_eq!(panel.top(), button.bottom() + gpui::px(4.));
    assert_eq!(input.size.height, gpui::px(30.));
    assert_eq!(row.size.height, gpui::px(30.));
    assert_eq!(list.size.height, row.size.height * 7.);
}

#[test]
fn align_league_menu_with_select() {
    let (mut opened, _dir, _) = open_rune_settings();
    opened.cx.simulate_scale_factor_change(1.);
    opened.open_section("general");
    opened.click("settings-league");
    let button = opened.cx.debug_bounds("settings-league").unwrap();
    let panel = opened.cx.debug_bounds("price-leagues-popup").unwrap();
    assert_eq!(panel.size.width, gpui::px(250.));
    assert_eq!(panel.size.width, button.size.width);
    assert_eq!(panel.left(), button.left());
    assert_eq!(panel.top(), button.bottom() + gpui::px(4.));
}

#[test]
fn scrolling_the_entry_editor_cancels_condition_deletion() {
    let group = "[[list.entry.when]]\nlevel = { min = 1, max = 21 }\n";
    let (mut opened, _dir, _) = open_search_with(&group.repeat(6));
    scroll_during_hold(
        &mut opened,
        "search-condition-5-delete",
        "search-condition-5-delete-fill",
        620.,
    );
    assert!(opened.shows("search-condition-5"));
}

#[test]
fn context_regression_delete_child_preserves_the_list_editor() {
    let (mut opened, _dir, _) = open_search_with(
        r#"
[[list.entry]]
name = "Survivor"
strings = ["keep"]
"#,
    );
    activate_window(&mut opened.cx);
    opened.click("search-list-0");
    edit_search(&mut opened, "search-list-name", "List draft");
    right_click(&mut opened, "search-entry-0");
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("search-entry-1"));
    assert!(opened.shows("search-list-name"));
    assert!(!opened.shows("search-entry-name"));
    search_input(&mut opened, "search-list-name").read_with(&opened.cx, |input, _| {
        assert_eq!(input.text(), "List draft")
    });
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
    search_input(&mut opened, "search-entry-name").read_with(&opened.cx, |input, _| {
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
            .read_with(&opened.cx, |input, _| assert_eq!(input.text(), expected));
    }
}

#[test]
fn context_regression_preset_draft_allows_a_menu_on_another_page() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    menu_click(&mut opened, "map", "default", "rename");
    assert!(opened.shows("settings-preset-map-name"));
    opened.open_section("chat-macros");
    right_click(&mut opened, "settings-chat-group-0-name");
    assert!(opened.shows("settings-menu-delete-hold"));
}

#[test]
fn context_regression_deactivation_closes_search_menu_after_composition() {
    let (mut opened, _dir, _) = open_search();
    activate_window(&mut opened.cx);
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
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-menu"));
    opened.cx.deactivate_window();
    opened.cx.run_until_parked_with_frame();
    activate_window(&mut opened.cx);
    advance(&mut opened, 100);
    advance(&mut opened, 100);
    assert!(!opened.shows("settings-menu"));
    right_click(&mut opened, "search-list-0");
    assert!(opened.shows("settings-menu"));
}

#[gpui::test]
fn search_editor_remains_visible_at_max_font_size(app: &mut TestAppContext) {
    let (mut opened, _dir, _path) = open_search_in(app, "");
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
    opened.cx.run_until_parked_with_frame();
    let content = opened.cx.debug_bounds("search-editor").unwrap();
    let editor = opened.cx.debug_bounds("search-entry-editor").unwrap();
    assert!(
        editor.size.width >= content.size.width * 0.5,
        "{content:?} {editor:?}"
    );
    // 편집 칸의 스크롤바는 화면 여백에 놓인다.
    assert!(editor.left() >= content.left() && editor.right() <= gpui::px(width as f32 / scale));
    assert!(editor.size.height > gpui::px(0.));
}

#[gpui::test]
fn search_lists_stay_reachable_at_max_font_size_on_a_small_screen(app: &mut TestAppContext) {
    let (mut opened, _dir, _path) = open_search_in(app, "");
    let size = cramp(&mut opened);
    let copy = opened.cx.debug_bounds("search-copy-expression-0").unwrap();
    let editor = opened.cx.debug_bounds("search-entry-editor").unwrap();
    assert!(copy.right() <= editor.right(), "{copy:?} {editor:?}");
    let entries = opened.cx.debug_bounds("search-entries").unwrap();
    assert!(entries.size.height >= copy.size.height, "{entries:?}");

    scroll_page(&mut opened, size);
    let footer = opened.cx.debug_bounds("search-save").unwrap();
    for selector in ["search-list-0-add", "search-list-0-add-number"] {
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
    name.read_with(&opened.cx, |input, _| assert_eq!(input.text(), "External"));
}

#[test]
fn dirty_search_reload_keeps_edits_until_held() {
    let (mut opened, _dir, _path) = open_search();
    activate(&mut opened);
    opened.click("search-list-0");
    let name = search_input(&mut opened, "search-list-name");
    edit_search(&mut opened, "search-list-name", "Draft");
    opened.click("search-reload");
    opened.click("search-reload");
    name.read_with(&opened.cx, |input, _| assert_eq!(input.text(), "Draft"));
    hold_open_menu(&mut opened, "search-reload", 500);
    name.read_with(&opened.cx, |input, _| assert_eq!(input.text(), "Original"));
}

#[test]
fn invalid_search_number_needs_a_hold_to_reload_even_with_a_clean_draft() {
    let (mut opened, _dir, _path) = open_search();
    let start = search_input(&mut opened, "search-n-start");
    edit_search(&mut opened, "search-n-start", "-");
    assert!(!opened.shows("search-dirty"));
    activate(&mut opened);
    opened.click("search-reload");
    start.read_with(&opened.cx, |input, _| assert_eq!(input.text(), "-"));
    hold_open_menu(&mut opened, "search-reload", 500);
    start.read_with(&opened.cx, |input, _| assert_eq!(input.text(), "2"));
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
    assert!(!opened.shows("settings-close-warning"));
    close_menu(&mut opened);
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());

    opened.open_section("general");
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
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Memo);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1000.)));
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
    opened.click("qol-add-tab");
    opened.click("qol-body");
    opened.cx.simulate_input("Active text");
    opened.cx.run_until_parked_with_frame();

    right_click(&mut opened, "qol-tab-0");
    opened.click("settings-menu-pin");
    assert!(opened.shows("qol-tab-0-pinned"));
    assert!(opened.shows("qol-body-value:Active text"));

    right_click(&mut opened, "qol-tab-0");
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("qol-tab-1"));
    assert!(!opened.shows("qol-tab-0-pinned"));
    assert!(opened.shows("qol-body-value:Active text"));
}

#[test]
fn vendor_wheel_hint_follows_the_current_level() {
    let game = Game::Poe2;
    let dir = tempfile::tempdir().unwrap();
    let search = dir.path().join("search_strings.toml");
    std::fs::write(&search, exile_core::search_strings::default_toml(game)).unwrap();
    let store = SettingsStore::new(
        Settings {
            game,
            ..Default::default()
        },
        dir.path().join("settings.toml"),
        search,
        |_| Ok(()),
    );
    let mut opened = open_configured_for_game(store, SettingsSection::SearchStrings, game);
    let level_up = |opened: &mut Opened, level| {
        let event = exile_core::log::LogEvent::LevelUp {
            character: "Fixture".into(),
            level,
        };
        opened.session.update(&mut opened.cx, |model, cx| {
            model.session.apply_log(&event, 0);
            cx.notify();
        });
        opened.cx.run_until_parked_with_frame();
    };

    level_up(&mut opened, 10);
    assert!(opened.shows("search-string-input-0"));
    assert!(!opened.shows("search-wheel-hint"));
    opened.click("search-entry-1");
    edit_search(&mut opened, "search-level-0-min", "10");
    assert!(opened.shows("search-wheel-hint"));

    opened.click("search-entry-2");
    assert!(!opened.shows("search-wheel-hint"));
    opened.click("search-add-string");
    edit_search(&mut opened, "search-string-input-1", "extra");
    assert!(opened.shows("search-order:#1 → #2"));
    assert!(!opened.shows("search-wheel-hint"));
    level_up(&mut opened, 46);
    assert!(opened.shows("search-wheel-hint"));

    opened.click("search-list-0");
    opened.click("search-list-enabled");
    opened.click("search-entry-2");
    assert!(opened.shows("search-order:#1 → #2"));
    assert!(!opened.shows("search-wheel-hint"));
}

const OFF_LISTS: &str = r#"
[[list.entry]]
name = "Second"
strings = ["one", "two"]
[[list]]
id = "universal"
name = "범용"
enabled = false
[[list.entry]]
name = "빈 항목"
strings = [""]
"#;

#[test]
fn regex_switch_turns_the_whole_page_off_but_keeps_the_footer() {
    let (mut o, _dir, path) = open_search_with(OFF_LISTS);
    let settings = path.with_file_name("settings.toml");
    let source = std::fs::read_to_string(&path).unwrap();
    record(&mut o, "settings-universal", "f8");
    o.settle();
    o.click("search-entry-1");
    o.click("search-string-1");
    let color = |o: &mut Opened| {
        let key = o.cx.debug_bounds("keycap:F8:F8").unwrap();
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
    let dimmed_list = color(&mut o);

    o.click("settings-search_strings-enabled");
    let saved = Settings::parse(&settings, &std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert!(!saved.search_strings.enabled);
    // 꺼 둔 목록도 화면과 함께 한 번만 흐려진다.
    assert_eq!(color(&mut o), dimmed_list);
    for control in [
        "search-list-0",
        "search-universal-add",
        "search-add-list",
        "search-add-string",
        "search-string-0-delete",
        "settings-universal",
    ] {
        o.click(control);
    }
    right_click(&mut o, "search-list-0");
    assert!(!o.shows("settings-menu"));
    assert!(!o.shows("settings-recording"));
    assert!(!o.shows("search-new-id"));
    for keys in ["alt-up", "enter", "x"] {
        o.cx.simulate_keystrokes(keys);
    }
    o.settle();
    assert!(!o.shows("search-dirty"));
    assert!(!o.shows("search-string-input-2"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    o.open_section("general");
    assert!(o.shows("settings-section-search-strings-off"));
    o.open_section("search-strings");
    // 파일을 다시 읽는 일은 스위치와 상관없다.
    std::fs::write(&path, source.replace("Second", "External")).unwrap();
    o.click("search-reload");
    o.click("settings-search_strings-enabled");
    o.click("search-entry-1");
    search_input(&mut o, "search-entry-name")
        .read_with(&o.cx, |input, _| assert_eq!(input.text(), "External"));
}

#[test]
fn universal_key_records_over_its_row_and_reports_refusals_in_the_band() {
    let source = "[hotkeys]\nuniversal = 'Ctrl+Alt+Shift+F12'\n";
    let (mut o, _dir, path) = open_pending_on(source, SettingsSection::SearchStrings);
    let bounds = |o: &mut Opened, selector| {
        o.cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector}"))
    };
    let resting = bounds(&mut o, "settings-universal");
    let below = bounds(&mut o, "search-universal-add");
    let tree = bounds(&mut o, "search-entries");
    // 긴 키도 목록 칸 안에 머문다.
    assert!(resting.right() <= tree.right(), "{resting:?} {tree:?}");

    o.click("settings-universal");
    let recording = bounds(&mut o, "settings-universal");
    assert!(recording.left() < resting.left() && recording.right() == resting.right());
    assert!(!o.shows("search-universal"));
    assert!(!o.shows("settings-message-band"));
    for (stroke, message) in [
        ("f3", "settings-recording-conflict:이전 단계"),
        ("menu", "settings-unsupported-key"),
    ] {
        assert_key_consumed(&mut o, stroke, false);
        let band = bounds(&mut o, "settings-message-band");
        let message = bounds(&mut o, message);
        assert!(band.contains(&message.center()), "{band:?} {message:?}");
        assert_eq!(bounds(&mut o, "settings-universal"), recording);
        assert_eq!(bounds(&mut o, "search-universal-add"), below);
    }
    o.cx.simulate_keystrokes("escape");
    o.cx.run_until_parked_with_frame();
    assert!(!o.shows("settings-message-band"));
    assert_eq!(bounds(&mut o, "settings-universal"), resting);
    assert_eq!(saved_changes(source, &path), 0);

    record(&mut o, "settings-universal", "f8");
    o.settle();
    assert!(o.shows("settings-universal-value:F8"));
    assert_eq!(saved_changes(source, &path), 1);
}

#[test]
fn universal_key_that_clashes_in_the_file_is_named_in_the_band() {
    let source = "[hotkeys]\nuniversal = 'F3'\n";
    let (mut o, _dir, _) = open_pending_on(source, SettingsSection::SearchStrings);
    let shown = o.shows("settings-apply-band");
    o.open_section("hotkeys");
    let error = o.shows("settings-universal-error:이전 단계와 같은 키입니다");
    assert_eq!((shown, error), (true, true));
    o.open_section("search-strings");
    assert!(o.shows("settings-universal-error:이전 단계와 같은 키입니다"));
}
