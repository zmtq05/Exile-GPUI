use super::*;

#[test]
fn align_hotkey_rows_show_individual_keycaps() {
    let (opened, _dir, _) = open_pending_on(
        "[hotkeys]\nguide_next = '`'\ntoggle_guide = 'Ctrl+Shift+Q'\nguide_hint = ''\n",
        SettingsSection::Guide,
    );
    let mut cx = opened.cx;
    let [height, gap] = cx
        .update(|window, cx| [20., 4.].map(|n| cx.global::<Theme>().px(n, window.scale_factor())));
    let combo = cx.debug_bounds("settings-keycaps:Ctrl+Shift+Q").unwrap();
    let single = cx.debug_bounds("settings-keycaps:`").unwrap();
    assert_eq!(combo.size.height, height);
    assert_eq!(single.size.height, height);
    assert_eq!(combo.right(), single.right());
    let [ctrl, shift, q] = [
        "keycap:Ctrl+Shift+Q:Ctrl",
        "keycap:Ctrl+Shift+Q:Shift",
        "keycap:Ctrl+Shift+Q:Q",
    ]
    .map(|id| cx.debug_bounds(id).expect("조합의 각 키를 키캡으로 표시"));
    assert_eq!(ctrl.left(), combo.left());
    assert_eq!(shift.left() - ctrl.right(), gap);
    assert_eq!(q.left() - shift.right(), gap);
    assert_eq!(q.right(), combo.right());
    let unset = cx.debug_bounds("settings-key-hint:단축키 지정").unwrap();
    assert_eq!(unset.right(), single.right());
    cx.simulate_mouse_move(q.center(), None, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_eq!(
        cx.debug_bounds("settings-keycaps:Ctrl+Shift+Q"),
        Some(combo)
    );
}

#[test]
fn align_long_shortcut_in_the_list_header_shows_all_keys_on_hover() {
    let (mut opened, _dir, _) = open_pending_on(
        "[hotkeys]\nuniversal = 'Ctrl+Alt+Shift+F12'\n",
        SettingsSection::SearchStrings,
    );
    let field = opened.cx.debug_bounds("settings-universal").unwrap();
    opened
        .cx
        .simulate_mouse_move(field.center(), None, Modifiers::default());
    advance(&mut opened, 600);
    let full = opened.cx.debug_bounds("settings-key-tooltip").unwrap();
    for id in [
        "keycap:Ctrl+Shift+Alt+F12:Ctrl",
        "keycap:Ctrl+Shift+Alt+F12:F12",
    ] {
        assert!(full.contains(&opened.cx.debug_bounds(id).unwrap().center()));
    }
}

#[test]
fn layout_shift_universal_conflict_keeps_list_rows_in_place() {
    let source = "[hotkeys]\nguide_prev = 'Ctrl+Shift+Alt+Win+CapsLock'\nuniversal = 'Ctrl+F8'\n";
    let (mut opened, _dir, _) = open_pending_on(source, SettingsSection::SearchStrings);
    activate(&mut opened);
    let below = |o: &mut Opened| o.cx.debug_bounds("search-universal-add").unwrap();
    let first = below(&mut opened);
    opened.click("settings-universal");
    assert_eq!(below(&mut opened), first, "기록 시작");
    record_modified_capslock(&mut opened);
    assert_eq!(below(&mut opened), first, "긴 조합 충돌");
    opened.cx.simulate_keystrokes("escape");
    assert_eq!(below(&mut opened), first, "취소");
    opened.click("settings-universal-clear");
    assert_eq!(below(&mut opened), first, "지우기");
}

#[test]
fn layout_shift_home_recording_and_conflict_keep_the_hold_card_in_place() {
    let (mut opened, _dir, _) =
        open_pending("[hotkeys]\nguide_prev = 'Ctrl+Shift+Alt+Win+CapsLock'\n");
    let scale = opened.cx.update(|window, _| window.scale_factor());
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780. / scale), gpui::px(680. / scale)));
    activate(&mut opened);
    let below = |o: &mut Opened| o.cx.debug_bounds("settings-hold-view-card").unwrap();
    let first = below(&mut opened);
    opened.click("settings-toggle_settings");
    assert_eq!(below(&mut opened), first, "기록 시작");
    record_modified_capslock(&mut opened);
    assert_eq!(below(&mut opened), first, "긴 조합 충돌");
    opened.cx.simulate_keystrokes("menu");
    assert!(opened.shows("settings-unsupported-key"));
    assert_eq!(below(&mut opened), first, "지원하지 않는 키");
    opened.cx.simulate_keystrokes("escape");
    assert_eq!(below(&mut opened), first, "취소");
}

#[test]
fn layout_shift_clearing_long_shortcut_keeps_the_hold_card_in_place() {
    let (mut opened, _dir, _) =
        open_pending("[hotkeys]\ntoggle_settings = 'Ctrl+Shift+Alt+Win+CapsLock'\n");
    let scale = opened.cx.update(|window, _| window.scale_factor());
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780. / scale), gpui::px(680. / scale)));
    activate(&mut opened);
    let below = |o: &mut Opened| o.cx.debug_bounds("settings-hold-view-card").unwrap();
    let first = below(&mut opened);
    let keys = opened
        .cx
        .debug_bounds("settings-keycaps:Ctrl+Shift+Alt+Win+CapsLock")
        .unwrap();
    opened
        .cx
        .simulate_mouse_move(keys.center(), None, Modifiers::default());
    advance(&mut opened, 600);
    let tooltip = opened.cx.debug_bounds("settings-key-tooltip").unwrap();
    check_modified_capslock(&mut opened, tooltip);
    opened.click("settings-toggle_settings-clear");
    assert!(opened.shows("settings-toggle_settings-value:(없음)"));
    assert_eq!(below(&mut opened), first);
}

#[test]
fn layout_shift_recording_keeps_the_chat_name_field_in_place() {
    let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    let name = |o: &mut Opened| o.cx.debug_bounds("settings-chat-group-1-name").unwrap();
    let before = name(&mut opened);
    opened.click("settings-chat-group-1-key");
    assert!(opened.shows("settings-recording"));
    assert_eq!(name(&mut opened), before, "기록 시작");
    opened.cx.simulate_keystrokes("f3");
    assert!(opened.shows("settings-recording-conflict:이전 단계"));
    assert_eq!(name(&mut opened), before, "중복 키");
    opened.cx.simulate_keystrokes("f8");
    assert!(opened.shows("settings-chat-group-1-key-value:F8"));
    assert_eq!(name(&mut opened), before, "지정");
    opened.click("settings-chat-group-1-clear");
    assert_eq!(name(&mut opened), before, "지우기");
}

#[test]
fn layout_shift_recording_keeps_map_recall_mode_in_place() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    record(&mut opened, "settings-map_info_recall", "f2");
    let mode = |o: &mut Opened| o.cx.debug_bounds("settings-recall-hold:true").unwrap();
    let before = mode(&mut opened);
    opened.click("settings-map_info_recall");
    assert!(opened.shows("settings-recording"));
    assert_eq!(mode(&mut opened), before, "기록 시작");
    opened.cx.simulate_keystrokes("f3");
    assert!(opened.shows("settings-recording-conflict:이전 단계"));
    assert_eq!(mode(&mut opened), before, "중복 키");
    opened.cx.simulate_keystrokes("escape");
    assert_eq!(mode(&mut opened), before, "취소");
}

#[test]
fn layout_shift_narrow_map_recall_keeps_the_controls_and_recording_text_visible() {
    for (width, font_size) in [(420., 14), (1366., 48)] {
        let (mut opened, _dir, _) = open_pending_on(
            "[hotkeys]\nmap_info_recall = 'F2'\n",
            SettingsSection::MapInfo,
        );
        resize_shortcut_page(&mut opened, width, font_size);
        let row = opened.cx.debug_bounds("settings-map_info_recall").unwrap();
        let mode = opened
            .cx
            .debug_bounds("settings-recall-toggle:false")
            .unwrap();
        let key = opened.cx.debug_bounds("keycap:F2:F2").unwrap();
        assert!(
            mode.right() <= key.left() && key.right() <= row.right(),
            "{mode:?} {key:?} {row:?}"
        );
        opened.click("keycap:F2:F2");
        assert_eq!(
            opened.cx.debug_bounds("settings-map_info_recall"),
            Some(row)
        );
        check_recording_text(&mut opened, mode);
        assert_eq!(
            opened.cx.debug_bounds("settings-recall-toggle:false"),
            Some(mode)
        );
        assert_eq!(
            opened.cx.debug_bounds("settings-map_info_recall"),
            Some(row)
        );
    }
}

#[test]
fn layout_shift_narrow_chat_keeps_the_name_and_recording_text_visible() {
    for (width, font_size) in [(420., 14), (1366., 48)] {
        let (mut opened, _dir, _) =
            open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
        resize_shortcut_page(&mut opened, width, font_size);
        let name = opened
            .cx
            .debug_bounds("settings-chat-group-0-name")
            .unwrap();
        opened.click("settings-chat-group-0-key");
        check_recording_text(&mut opened, name);
        assert_eq!(
            opened.cx.debug_bounds("settings-chat-group-0-name"),
            Some(name)
        );
    }
}

#[test]
fn layout_shift_narrow_conflict_band_keeps_the_name_and_all_five_keys_visible() {
    for (width, font_size, section, id) in [
        (420., 14, SettingsSection::Hotkeys, "settings-omni"),
        (1366., 48, SettingsSection::Hotkeys, "settings-omni"),
        (
            420.,
            14,
            SettingsSection::SearchStrings,
            "settings-universal",
        ),
        (
            1366.,
            48,
            SettingsSection::SearchStrings,
            "settings-universal",
        ),
    ] {
        let (mut opened, _dir, _) = open_pending_on(
            "[hotkeys]\nguide_prev = 'Ctrl+Shift+Alt+Win+CapsLock'\n",
            section,
        );
        resize_shortcut_page(&mut opened, width, font_size);
        opened.click(id);
        record_modified_capslock(&mut opened);
        let band = opened.cx.debug_bounds("settings-message-band").unwrap();
        check_modified_capslock(&mut opened, band);
        check_key_text(
            &mut opened,
            "settings-recording-conflict:이전 단계",
            "이전 단계와 같은 키",
        );
    }
}

fn resize_shortcut_page(opened: &mut Opened, width: f32, font_size: u8) {
    opened.cx.simulate_scale_factor_change(1.);
    opened.cx.update(|_, cx| {
        cx.global_mut::<Theme>().font_size = font_size;
        cx.refresh_windows();
    });
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(width), gpui::px(1080.)));
    activate(opened);
}

fn check_recording_text(opened: &mut Opened, sibling: gpui::Bounds<gpui::Pixels>) {
    assert!(opened.shows("settings-recording"));
    let hint = opened
        .cx
        .debug_bounds("settings-recording-hint:ESC 취소")
        .unwrap();
    let key = check_key_text(opened, "keycap:ESC:ESC", "ESC");
    let cancel = check_key_text(opened, "settings-key-action:취소", "취소");
    assert!(
        hint.left() <= key.left() && key.right() < cancel.left() && cancel.right() <= hint.right()
    );
    let press = check_key_text(opened, "settings-key-hint:키를 누르세요", "키를 누르세요");
    assert!(
        !hint.intersects(&sibling) && !press.intersects(&sibling) && !press.intersects(&hint),
        "{sibling:?} {hint:?} {press:?}"
    );
    opened.cx.simulate_keystrokes("f3");
    let clash = check_key_text(
        opened,
        "settings-recording-conflict:이전 단계",
        "이전 단계와 같은 키",
    );
    assert!(!clash.intersects(&sibling), "{sibling:?} {clash:?}");
}

fn check_key_text(
    opened: &mut Opened,
    id: &'static str,
    text: &'static str,
) -> gpui::Bounds<gpui::Pixels> {
    let bounds = opened.cx.debug_bounds(id).expect(id);
    opened.cx.update(|window, cx| {
        let theme = cx.global::<Theme>();
        let mut style = window.text_style();
        style.font_family = theme.font_family.clone();
        let width = window
            .text_system()
            .shape_line(
                text.into(),
                theme.px(exile_app::ui::theme::TEXT_SUB, window.scale_factor()),
                &[style.to_run(text.len())],
                None,
            )
            .width;
        assert!(
            bounds.size.width + gpui::px(1.) >= width
                && bounds.right() <= window.viewport_size().width,
            "{text} {bounds:?} width={width:?}"
        );
    });
    bounds
}

#[test]
fn align_universal_conflict_reveals_the_attempted_combo_and_keeps_recording() {
    let source = "[hotkeys]\nguide_prev = 'Ctrl+Shift+Alt+Win+CapsLock'\nuniversal = 'Ctrl+F8'\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::SearchStrings);
    activate(&mut opened);
    opened.click("settings-universal");
    record_modified_capslock(&mut opened);
    let field = opened.cx.debug_bounds("settings-universal").unwrap();
    let band = opened.cx.debug_bounds("settings-message-band").unwrap();
    check_modified_capslock(&mut opened, band);
    let below = opened.cx.debug_bounds("search-universal-add").unwrap();
    assert!(field.right() <= below.left(), "{field:?} {below:?}");
    assert!(opened.shows("settings-recording"));
    opened.cx.simulate_keystrokes("escape");
    assert!(opened.shows("settings-universal-value:Ctrl+F8"));
    assert_eq!(saved_changes(source, &path), 0);
}

#[test]
fn align_home_conflict_keeps_each_keycap_visible_in_the_error_band() {
    let (mut opened, _dir, _) =
        open_pending("[hotkeys]\nguide_prev = 'Ctrl+Shift+Alt+Win+CapsLock'\n");
    let scale = opened.cx.update(|window, _| window.scale_factor());
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780. / scale), gpui::px(680. / scale)));
    activate(&mut opened);
    opened.click("settings-toggle_settings");
    record_modified_capslock(&mut opened);
    let band = opened.cx.debug_bounds("settings-message-band").unwrap();
    check_modified_capslock(&mut opened, band);
}

fn record_modified_capslock(opened: &mut Opened) {
    assert!(opened.shows("settings-recording"));
    opened.cx.simulate_event(flip(
        true,
        Modifiers {
            control: true,
            shift: true,
            alt: true,
            platform: true,
            ..Default::default()
        },
    ));
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-recording-conflict:이전 단계"));
}

fn check_modified_capslock(opened: &mut Opened, area: gpui::Bounds<gpui::Pixels>) {
    for id in [
        "keycap:Ctrl+Shift+Alt+Win+CapsLock:Ctrl",
        "keycap:Ctrl+Shift+Alt+Win+CapsLock:Shift",
        "keycap:Ctrl+Shift+Alt+Win+CapsLock:Alt",
        "keycap:Ctrl+Shift+Alt+Win+CapsLock:Win",
        "keycap:Ctrl+Shift+Alt+Win+CapsLock:CapsLock",
    ] {
        let cap = opened.cx.debug_bounds(id).expect(id);
        assert!(
            area.left() <= cap.left()
                && cap.right() <= area.right()
                && area.top() <= cap.top()
                && cap.bottom() <= area.bottom(),
            "{id} {cap:?} {area:?}"
        );
    }
}

#[test]
fn align_clicking_the_shortcut_label_starts_recording() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    let app = opened.cx.debug_bounds("settings-hotkeys-app").unwrap();
    let mut label = opened.cx.debug_bounds("settings-omni").unwrap().center();
    label.x = app.left() + gpui::px(28.);
    opened.cx.simulate_click(label, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-recording"));
    opened.cx.simulate_keystrokes("f8");
    assert!(opened.shows("settings-omni-value:F8"));
}

#[test]
fn align_hold_view_hint_sits_by_the_label_above_the_chips() {
    let (opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::General);
    let mut cx = opened.cx;
    let card = cx.debug_bounds("settings-hold-view-card").unwrap();
    let hint = cx
        .debug_bounds("settings-key-hint:누르는 동안 표시")
        .unwrap();
    let caps = cx.debug_bounds("settings-keycaps:Tab").unwrap();
    let chips = cx.debug_bounds("settings-hold-view-chips").unwrap();
    let [side, bottom] = cx
        .update(|window, cx| [14., 12.].map(|n| cx.global::<Theme>().px(n, window.scale_factor())));
    assert!(hint.right() < card.center().x && hint.bottom() <= chips.top());
    assert!((hint.center().y - caps.center().y).abs() <= gpui::px(1.));
    assert_eq!(chips.left() - card.left(), side);
    assert_eq!(card.right() - chips.right(), side);
    assert_eq!(card.bottom() - chips.bottom(), bottom);
}

#[test]
fn zone_layout_takes_its_own_key_and_refuses_the_hold_key() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    record(&mut opened, "settings-zone_layout", "f3");
    assert!(opened.shows("settings-recording"));
    assert!(opened.shows("settings-recording-conflict:이전 단계"));
    assert!(opened.shows("settings-zone_layout-value:(없음)"));
    opened.cx.simulate_keystrokes("f6");
    assert!(!opened.shows("settings-recording"));
    assert!(!opened.shows("settings-apply-band"));
    record(&mut opened, "settings-guide_hint", "f6");
    assert!(opened.shows("settings-recording-conflict:지역 배치도"));
    opened.cx.simulate_keystrokes("escape");
    opened.click("settings-zone_layout-clear");
    assert!(opened.shows("settings-zone_layout-value:(없음)"));
    assert!(opened.shows("settings-guide_hint-value:Tab"));
}

#[test]
fn clicking_a_key_field_records_the_next_key_and_saves_it() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    record(&mut opened, "settings-guide_next", "f6");
    assert!(opened.shows("settings-guide_next-value:F6"));
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
    opened.open_section("advanced");
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    assert!(opened.shows("settings-guide_next-value:F6"));
}

#[test]
fn escape_cancels_recording_keeps_value() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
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
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    record(&mut opened, "settings-game_passive_tree", "escape");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-game_passive_tree-value:ESC"));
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
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    opened.click("settings-guide_next");
    assert!(opened.shows("settings-recording"));
    opened.click("settings-section-general");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-guide_next"));
    opened.cx.simulate_keystrokes("f6");
    assert!(opened.shows("settings-guide_next-value:F4"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn recording_suppresses_settings_close_hotkey() {
    let (mut opened, _dir, _) = open_pending("[hotkeys]\ntoggle_settings = \"F10\"\n");
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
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
fn conflicting_key_keeps_recording() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.open_section("hotkeys");
    record(&mut opened, "settings-omni", "q");
    assert!(opened.shows("settings-recording"));
    assert!(opened.shows("settings-recording-conflict:트리 도식의 Q"));
    assert!(!opened.shows("settings-omni-error:트리 도식의 Q과(와) 같은 키입니다"));
    assert!(!opened.shows("settings-apply-band"));
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.events.borrow().is_empty());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        DEFAULT_SETTINGS_TOML
    );
}

#[test]
fn only_a_set_key_that_may_be_empty_offers_to_clear() {
    let (mut opened, _dir, _) = open_pending("[hotkeys]\nuniversal = \"F8\"\n");
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    assert!(!opened.shows("settings-toggle_guide_select-clear"));
    assert!(!opened.shows("settings-guide_next-clear"));
    opened.open_section("search-strings");
    assert!(opened.shows("settings-universal-clear"));
    opened.click("settings-universal");
    assert!(!opened.shows("settings-universal-clear"));
}

#[test]
fn clear_sets_optional_hotkey_to_none() {
    let (mut opened, _dir, path) = open_pending("[hotkeys]\nuniversal = \"F8\"\n");
    opened.open_section("search-strings");
    assert!(opened.shows("settings-universal-value:F8"));
    opened.click("settings-universal-clear");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-universal-value:(없음)"));
    assert_eq!(saved_changes("[hotkeys]\nuniversal = \"F8\"\n", &path), 1);
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    assert!(opened.shows("settings-guide_next"));
    assert!(!opened.shows("settings-guide_next-clear"));
}

#[test]
fn timing_steps_by_ten_and_stops_at_range_end() {
    let (mut opened, _dir, path) = open_pending("[timing]\ncopy_wait_ms = 0\n");
    opened.open_section("hotkeys");
    opened.click("settings-omni_long_press_ms-plus");
    opened.click("settings-guide_hint_hold_ms-plus");
    assert!(opened.shows("settings-guide_hint_hold_ms-value:210"));
    assert!(opened.shows("settings-omni_long_press_ms-value:210"));
    opened.open_section("advanced");
    assert!(opened.shows("settings-copy_wait_ms-minus-disabled"));
    opened.click("settings-copy_wait_ms-minus-disabled");
    assert!(opened.shows("settings-copy_wait_ms-value:0"));
    assert_eq!(saved_changes("[timing]\ncopy_wait_ms = 0\n", &path), 2);
}

#[test]
fn revert_drops_only_what_was_not_saved() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.open_section("hotkeys");
    record(&mut opened, "settings-omni", "f8");
    assert!(opened.shows("settings-omni-value:F8"));
    opened.open_section("advanced");
    edit_path(&mut opened, SettingKey::DatapackDir, "other-pack");
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    opened.click("settings-close-keep");
    opened.click("settings-revert");
    assert!(!opened.shows("settings-close-warning"));
    assert!(!opened.shows("settings-apply-band"));
    opened.open_section("hotkeys");
    assert!(opened.shows("settings-omni-value:F8"));
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
}

#[test]
fn scrolling_away_and_back_cancels_the_hotkey_reset_hold() {
    let source = "[hotkeys]\nomni = 'F8'\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::Hotkeys);
    assert!(opened.shows("settings-omni-value:F8"));
    scroll_during_hold(
        &mut opened,
        HOTKEY_RESET,
        "settings-hotkeys-reset-fill",
        540.,
    );
    assert!(opened.shows("settings-omni-value:F8"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

#[test]
fn restoring_hotkeys_cancels_recording_and_saves_the_defaults() {
    let source = format!(
        "[hotkeys]\nguide_prev = 'F4'\nguide_hint = ''\ntoggle_settings = 'F10'\n{}",
        CUSTOM_TIMING_AND_MACROS
            .replace("name = '빠른 이동', ", "name = '빠른 이동', key = 'F7', ")
    );
    let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::Guide);
    assert!(opened.shows("settings-apply-band"));
    assert!(opened.shows("settings-guide_prev-value:F4"));
    assert!(opened.shows("settings-guide_hint-value:(없음)"));
    opened.open_section("chat-macros");
    assert!(opened.shows("settings-chat-group-0-key-value:F7"));
    opened.open_section("hotkeys");
    opened.click("settings-omni");
    assert!(opened.shows("settings-recording"));

    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-recording"));
    activate(&mut opened);
    hold_open_menu(&mut opened, HOTKEY_RESET, 500);
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-hotkeys-reset-disabled"));
    assert!(opened.shows("settings-toggle_settings-value:(없음)"));
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    assert!(opened.shows("settings-guide_prev-value:F3"));
    assert!(opened.shows("settings-guide_hint-value:Tab"));
    assert!(opened.shows("settings-zone_layout-value:(없음)"));
    opened.open_section("advanced");
    assert!(opened.shows("settings-copy_wait_ms-value:170"));
    opened.open_section("chat-macros");
    assert!(opened.shows("settings-chat-group-0-key-value:F5"));
    assert!(opened.shows("settings-chat-group-0-cmd-2:/heist"));
    assert!(opened.shows("settings-chat-group-1-cmd-0:/afk test"));
    assert!(!opened.shows("settings-apply-band"));

    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        Settings::parse(&path, &saved).unwrap().hotkeys,
        Hotkeys::default()
    );
    assert!(saved.starts_with("[hotkeys]"));
    assert!(saved.contains("copy_wait_ms = 170 # custom timing"));
    assert_eq!(opened.outcomes.borrow().as_slice(), [ApplyResult::Applied]);
}

#[test]
fn executable_rows_are_indented_and_hover_only_on_the_drag_area() {
    let (opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    let mut cx = opened.cx;
    let group = cx
        .debug_bounds("settings-finder-target:GameExeNames")
        .unwrap();
    let name = cx.debug_bounds("settings-game_exe_names-0").unwrap();
    let input = cx.debug_bounds("settings-game_exe_names").unwrap();
    let delete = cx.debug_bounds("settings-game_exe_names-0-delete").unwrap();
    assert!(name.left() > group.left());
    assert_eq!(input.left(), name.left());
    for (target, highlighted) in [(name, true), (delete, false), (input, false)] {
        cx.simulate_mouse_move(target.center(), None, Modifiers::default());
        cx.run_until_parked_with_frame();
        cx.update(|window, cx| {
            let hover = gpui::Background::from(cx.global::<Theme>().colors.settings_control_hover);
            let center = name.center().scale(window.scale_factor());
            assert_eq!(
                window
                    .painted_quads()
                    .iter()
                    .any(|quad| { quad.background == hover && quad.bounds.contains(&center) }),
                highlighted
            );
        });
    }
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
    opened.drag("settings-game_exe_names-1", "settings-game_exe_names-0");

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
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("settings-game_exe_names-1"));
    opened.cx.simulate_input("second.exe");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-game_exe_names-1"));
    assert!(opened.shows(EXE_ADD_DISABLED));
}

#[test]
fn deleting_the_last_executable_is_not_saved_and_revert_clears_the_add_input() {
    let source = "[paths]\ngame_exe_names = ['first.exe']\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    opened.click("settings-game_exe_names-0-delete");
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
    assert!(input.read_with(&opened.cx, |input, _| input.text().is_empty()));
}

#[test]
fn executable_list_deletes_and_allows_drag_during_composition() {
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
    opened.cx.run_until_parked_with_frame();
    assert!(input.read_with(&opened.cx, |input, _| input.is_composing()));
    opened.click("settings-game_exe_names-0-delete");
    assert!(!input.read_with(&opened.cx, |input, _| input.is_composing()));
    opened.click("settings-undo");
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "칭", None, window, cx);
    });
    opened.drag("settings-game_exe_names-1", "settings-game_exe_names-0");
    input.read_with(&opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "draft.exe명칭");
    });
    assert!(!opened.shows("settings-apply-band"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.game_exe_names, ["second.exe", "first.exe"]);
    // 지우기, 되돌리기, 옮기기를 저마다 저장한다.
    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        vec![ApplyResult::Applied; 3]
    );
}

#[test]
fn hotkey_restore_ignores_non_left_clicks_during_composition() {
    let source = format!("[hotkeys]\nguide_prev = 'F4'\n{CUSTOM_TIMING_AND_MACROS}");
    let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::Advanced);
    opened.click("settings-copy_wait_ms-plus");
    opened.open_section("hotkeys");
    let input = chat_command_input(&mut opened, 1);
    assert_settings_button_guards(&mut opened, HOTKEY_RESET, &input, |opened| {
        assert!(opened.shows(HOTKEY_RESET));
    });
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    assert!(opened.shows("settings-guide_prev-value:F4"));
    opened.open_section("advanced");
    assert!(opened.shows("settings-copy_wait_ms-value:180"));
    opened.open_section("chat-macros");
    assert!(opened.shows("settings-chat-group-1-cmd-0:/afk test"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    opened.open_section("hotkeys");
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "명", None, window, cx);
    });
    activate(&mut opened);
    opened.click(HOTKEY_RESET);
    assert!(
        opened.shows(HOTKEY_RESET),
        "한 번 누르는 것으로는 바꾸지 않는다"
    );
    hold_open_menu(&mut opened, HOTKEY_RESET, 500);
    assert!(opened.shows("settings-hotkeys-reset-disabled"));
    input.read_with(&opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "명");
    });
}

#[test]
fn chat_macro_rows_label_the_short_press_and_the_menu_entries() {
    let (mut opened, _dir, _) =
        open_pending_on(CUSTOM_TIMING_AND_MACROS, SettingsSection::ChatMacros);
    assert!(opened.shows("settings-chat-group-0-cmd-0-role:짧게 누름"));
    assert!(opened.shows("settings-chat-group-0-cmd-1-role:메뉴"));
    assert!(opened.shows("settings-chat-group-0-cmd-2-role:메뉴"));
    assert!(opened.shows("settings-chat-group-1-cmd-0-role:짧게 누름"));
    assert!(opened.shows("settings-chat-group-1-cmd-1-role:메뉴"));
}

#[test]
fn right_release_during_left_drag_keeps_chat_command_order() {
    let (mut opened, _dir, path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    let cx = &mut opened.cx;
    let start = cx
        .debug_bounds("settings-chat-group-0-cmd-1:/guild")
        .unwrap()
        .center();
    let end = cx
        .debug_bounds("settings-chat-group-0-cmd-0:/hideout")
        .unwrap()
        .center();
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
    cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
    cx.update(|_, cx| assert!(cx.has_active_drag()));
    cx.simulate_mouse_down(end, MouseButton::Right, modifiers);
    cx.simulate_mouse_up(end, MouseButton::Right, modifiers);
    cx.simulate_mouse_up(gpui::Point::default(), MouseButton::Left, modifiers);
    cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-chat-group-0-cmd-0:/hideout"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        saved.chat_macros.groups[0].commands,
        ["/hideout", "/guild", "/heist"]
    );
}

#[test]
fn chat_commands_are_nested_and_drag_regions_highlight_independently() {
    let (opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    let mut cx = opened.cx;
    let name = cx.debug_bounds("settings-chat-group-0-name").unwrap();
    let heading = cx.debug_bounds("settings-chat-group-0-heading").unwrap();
    let command = cx
        .debug_bounds("settings-chat-group-0-cmd-1:/guild")
        .unwrap();
    let input = cx.debug_bounds("settings-chat-group-0-cmd-input").unwrap();
    assert!(command.left() > name.left() && input.left() > name.left());
    for target in [heading, command, name, input] {
        cx.simulate_mouse_move(target.center(), None, Modifiers::default());
        cx.run_until_parked_with_frame();
        cx.update(|window, cx| {
            let hover = gpui::Background::from(cx.global::<Theme>().colors.settings_control_hover);
            for region in [heading, command] {
                let center = region.center().scale(window.scale_factor());
                assert_eq!(
                    window
                        .painted_quads()
                        .iter()
                        .any(|q| q.background == hover && q.bounds.contains(&center)),
                    target == region
                );
            }
        });
    }
}

#[test]
fn moving_a_command_or_a_group_saves_the_new_order() {
    let (mut opened, _dir, path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1400.)));
    opened.cx.run_until_parked_with_frame();
    opened.drag(
        "settings-chat-group-0-cmd-1:/guild",
        "settings-chat-group-0-cmd-2:/heist",
    );
    assert!(opened.shows("settings-chat-group-0-cmd-1:/heist"));
    assert!(opened.shows("settings-chat-group-0-cmd-2:/guild"));
    opened.drag("settings-chat-group-1-name", "settings-chat-group-0-name");
    assert!(opened.shows("settings-chat-group-1-name-value:사용자"));
    opened.drag(
        "settings-chat-group-1-heading",
        "settings-chat-group-0-name",
    );
    assert!(opened.shows("settings-chat-group-0-name-value:사용자"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.chat_macros.groups[0].name, "사용자");
    assert_eq!(
        saved.chat_macros.groups[1].commands,
        ["/hideout", "/heist", "/guild"]
    );
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn a_chat_group_can_be_added_named_keyed_filled_and_deleted() {
    let (mut opened, _dir, path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    let saved = || Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    let before = saved().chat_macros.groups;
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1400.)));
    opened.cx.run_until_parked_with_frame();
    let add = opened.cx.debug_bounds("settings-chat-group-add").unwrap();
    let card = opened.cx.debug_bounds("settings-chat-group-1").unwrap();
    assert_eq!((add.left(), add.right()), (card.left(), card.right()));
    assert!(add.top() >= card.bottom());
    opened.click("settings-chat-group-add");
    assert!(opened.shows("placeholder:묶음 이름"));
    opened.click("settings-chat-group-2-name");
    opened.cx.simulate_input("인사");
    opened.settle();
    assert!(opened.shows("settings-chat-group-2-name-value:인사"));
    // 적은 글 위에 안내 글이 겹치지 않는다.
    assert!(!opened.shows("placeholder:묶음 이름"));
    record(&mut opened, "settings-chat-group-2-key", "f8");
    opened.click("settings-chat-group-2-cmd-input");
    opened.cx.simulate_input("/hi");
    opened.click("settings-chat-group-2-cmd-add");
    opened.settle();
    let group = saved().chat_macros.groups[2].clone();
    assert_eq!(group.name, "인사");
    assert_eq!(group.key, Hotkey::parse("F8").ok());
    assert_eq!(group.commands, ["/hi"]);

    activate(&mut opened);
    delete_group(&mut opened, "settings-chat-group-2-name");
    assert_eq!(saved().chat_macros.groups, before);
}

fn delete_group(opened: &mut Opened, name: &'static str) {
    right_click(opened, name);
    opened.click("settings-menu-delete-hold");
    assert!(
        opened.shows("settings-menu"),
        "한 번 누르는 것으로는 지우지 않는다"
    );
    hold_open_menu(opened, "settings-menu-delete-hold", 500);
}

#[test]
fn adding_matching_duplicates_in_the_file_and_window_is_a_conflict() {
    let source = "[chat_macros]\ngroups = [{ owner = 'original' }]\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::ChatMacros);
    let outside = source.replace("[{", "[{ owner = 'external' }, {");
    std::fs::write(&path, &outside).unwrap();
    opened.click("settings-chat-group-add");
    opened.settle();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    assert!(opened.shows("settings-use-file-list"));
}

#[test]
fn deleting_different_duplicates_in_the_file_and_window_is_a_conflict() {
    let source = "[chat_macros]\ngroups = [{ name = 'A', owner = 1 }, { name = 'A', owner = 2 }, { name = 'A', owner = 3 }]\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::ChatMacros);
    activate(&mut opened);
    let outside = source.replace(", { name = 'A', owner = 3 }", "");
    std::fs::write(&path, &outside).unwrap();
    delete_group(&mut opened, "settings-chat-group-0-name");
    opened.settle();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    assert!(opened.shows("settings-use-file-list"));
}

#[test]
fn externally_reordered_duplicate_chat_groups_show_the_list_conflict() {
    let source = r#"[chat_macros]
groups = [
  { name = "Travel", owner = 1 }, # first
  { name = "Travel", owner = 2 }, # middle
  { name = "Travel", owner = 3 }, # last
]
"#;
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::ChatMacros);
    let mut lines: Vec<_> = source.split('\n').collect();
    lines.swap(3, 4);
    let outside = lines.join("\n");
    activate(&mut opened);
    std::fs::write(&path, &outside).unwrap();
    delete_group(&mut opened, "settings-chat-group-1-name");
    opened.settle();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    assert!(opened.shows("settings-use-file-list"));
    std::fs::write(&path, source).unwrap();
    opened.click("settings-use-file-list");
    opened.settle();
    assert!(opened.shows("settings-save-retry"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
}

#[test]
fn deleting_a_duplicate_chat_group_keeps_the_other_entry() {
    let source = r#"[chat_macros]
groups = [
  { name = "Travel", key = "", commands = ["/hideout"], owner = "first" }, # first
  { name = "Travel", key = "", commands = ["/hideout"], owner = "second" }, # second
]
"#;
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::ChatMacros);
    activate(&mut opened);
    delete_group(&mut opened, "settings-chat-group-0-name");
    opened.settle();
    let saved = std::fs::read_to_string(path).unwrap();
    assert!(saved.contains(r#"owner = "second" }, # second"#), "{saved}");
    assert!(!saved.contains("first"), "{saved}");
}

#[test]
fn a_deleted_command_follows_its_place_and_its_group() {
    let (mut opened, _dir, path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    let commands = |group: usize| {
        let text = std::fs::read_to_string(&path).unwrap();
        let settings = Settings::parse(&path, &text).unwrap();
        settings.chat_macros.groups[group].commands.clone()
    };
    let below = "settings-chat-group-0-cmd-2:/heist";
    let place = opened.cx.debug_bounds(below).unwrap();
    opened.click("settings-chat-group-0-cmd-1-delete");
    assert!(opened.shows("settings-deleted:/guild"));
    assert_eq!(commands(0), ["/hideout", "/heist"]);
    let moved = "settings-chat-group-0-cmd-1:/heist";
    assert_eq!(opened.cx.debug_bounds(moved).unwrap(), place);

    // 이름을 고치거나 줄과 묶음을 옮겨도 되돌리기 줄은 이웃한 줄 사이에 남는다.
    opened.click("settings-chat-group-0-name");
    opened.cx.simulate_input("!");
    opened.settle();
    opened.drag(moved, "settings-chat-group-0-cmd-0:/hideout");
    right_click(&mut opened, "settings-chat-group-0-name");
    opened.click("settings-menu-move-down");
    assert!(opened.shows("settings-deleted:/guild"));
    opened.click("settings-undo");
    assert!(!opened.shows("settings-deleted:/guild"));
    assert_eq!(commands(1), ["/heist", "/hideout", "/guild"]);
    assert_eq!(commands(0), ["/exit", "/dnd"]);

    opened.click("settings-chat-group-0-cmd-1-delete");
    opened.click("settings-chat-group-1-cmd-0-delete");
    assert!(!opened.shows("settings-deleted:/dnd"));
    assert!(opened.shows("settings-deleted:/heist"));
    activate(&mut opened);
    delete_group(&mut opened, "settings-chat-group-0-name");
    assert!(!opened.shows("settings-deleted:/heist"));
}

#[test]
fn chat_group_add_stops_at_nine_groups() {
    let (mut opened, _dir, path) =
        open_pending_on("[chat_macros]\ngroups = []\n", SettingsSection::ChatMacros);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(2400.)));
    opened.cx.run_until_parked_with_frame();
    for _ in 0..9 {
        opened.click("settings-chat-group-add");
    }
    assert!(opened.shows("settings-chat-group-8"));
    assert!(opened.shows("settings-chat-group-add-disabled"));
    opened.click("settings-chat-group-add-disabled");
    assert!(!opened.shows("settings-chat-group-9"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.chat_macros.groups.len(), 9);
}

#[test]
fn travel_commands_keep_their_pack_icons() {
    let pack = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(pack.path().join("icons")).unwrap();
    for name in ["hideout", "guild"] {
        image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 255, 255, 255]))
            .save(pack.path().join(format!("icons/travel_{name}.png")))
            .unwrap();
    }
    let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    let icons = exile_app::ui::icon_set::IconSet::load(pack.path());
    opened.cx.update(|window, cx| {
        cx.set_global(icons);
        window.refresh();
    });
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-chat-group-0-cmd-0-icon"));
    assert!(opened.shows("settings-chat-group-0-cmd-1-icon"));
    assert!(!opened.shows("settings-chat-group-1-cmd-0-icon"));
}

#[test]
fn adding_a_custom_macro_trims_the_draft_clears_it_and_saves() {
    let (mut opened, _dir, path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened.click(CMD_INPUT);
    opened.cx.simulate_input("  /oos  ");
    assert!(!opened.shows("settings-apply-band"));
    opened.click(CMD_ADD);
    assert!(opened.shows("settings-chat-group-1-cmd-2:/oos"));
    assert!(opened.shows("settings-chat-group-1-cmd-value:"));

    assert_eq!(opened.outcomes.borrow().as_slice(), [ApplyResult::Applied]);
    opened.cx.update(|window, _| window.remove_window());
    let mut reopened = reopen_pending(&path, SettingsSection::ChatMacros);
    assert!(reopened.shows("settings-chat-group-1-cmd-2:/oos"));
    assert!(!reopened.shows("settings-apply-band"));
}

/// F5가 `/exit` 같은 다른 명령에 붙으면 안 된다.
#[test]
fn restoring_shortcuts_gives_f5_only_to_a_travel_group() {
    let source = "[chat_macros]\ngroups = [\n  { name = '나가기', key = 'F7', commands = ['/exit'] },\n  { name = '이동', key = 'F8', commands = ['/hideout', '/heist'] },\n]\n";
    let (mut opened, _dir, _) = open_pending_on(source, SettingsSection::Hotkeys);
    activate(&mut opened);
    hold_open_menu(&mut opened, HOTKEY_RESET, 500);
    opened.open_section("chat-macros");
    assert!(opened.shows("settings-chat-group-0-key-value:(없음)"));
    assert!(opened.shows("settings-chat-group-1-key-value:F5"));
}

#[test]
fn enter_in_the_custom_macro_input_adds_the_command() {
    let (mut opened, _dir, _path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened.click(CMD_INPUT);
    opened.cx.simulate_input("  /oos  ");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-chat-group-1-cmd-2:/oos"));
    assert!(opened.shows("settings-chat-group-1-cmd-value:"));
}

#[test]
fn custom_macro_add_is_disabled_for_blank_drafts_and_at_nine_commands() {
    let source = concat!(
        "[chat_macros]\ngroups = [{ name = 'a' }, { name = 'b', commands = ",
        "['/one', '/two', '/three', '/four', '/five', '/six', '/seven', '/eight'] }]\n",
    );
    let (mut opened, _dir, _) = open_pending_on(source, SettingsSection::ChatMacros);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1400.)));
    opened.cx.run_until_parked_with_frame();
    const ADD_DISABLED: &str = "settings-chat-group-1-cmd-add-disabled";
    const BAD_CHARACTER: &str = "input-note:쓸 수 없는 문자가 있습니다";
    assert!(opened.shows(ADD_DISABLED));
    assert!(!opened.shows(BAD_CHARACTER));
    let rows_below = opened.cx.debug_bounds("settings-chat-group-add");
    assert!(rows_below.is_some());
    opened.click(CMD_INPUT);
    opened.cx.simulate_input("/a\u{2028}b");
    assert!(opened.shows(BAD_CHARACTER));
    assert_eq!(
        opened.cx.debug_bounds("settings-chat-group-add"),
        rows_below
    );
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    opened.cx.simulate_input("   ");
    assert!(opened.shows(ADD_DISABLED));
    assert!(!opened.shows(BAD_CHARACTER));

    opened.cx.simulate_input("/nine");
    opened.click(CMD_ADD);
    assert!(opened.shows("settings-chat-group-1-cmd-8:/nine"));
    // 가득 차면 칸을 잠그고 까닭을 칸 안에 적는다.
    const FULL: &str = "read-only:명령 9개를 모두 채웠습니다";
    assert!(opened.shows(FULL));
    opened.click(CMD_INPUT);
    opened.cx.simulate_input("/ten");
    assert!(opened.shows(ADD_DISABLED));
    opened.click(ADD_DISABLED);
    assert!(!opened.shows("settings-chat-group-1-cmd-9:/ten"));
    opened.click("settings-chat-group-1-cmd-8-delete");
    assert!(!opened.shows(FULL));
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
fn poe2_keeps_poe1_destinations_in_the_group_and_says_they_are_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut opened = open_configured_for_game(
        SettingsStore::new(
            Settings::default(),
            path.clone(),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        ),
        SettingsSection::ChatMacros,
        Game::Poe2,
    );
    assert!(opened.shows("settings-chat-group-0-poe2-note"));
    assert!(opened.shows("settings-chat-group-0-cmd-1:/kingsmarch"));
    assert!(opened.shows("settings-chat-group-0-cmd-7:/guild"));
    opened.click("settings-chat-group-0-cmd-7-delete");
    opened.click("settings-undo");
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.chat_macros, Settings::default().chat_macros);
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
        ("advanced", "settings-paste_delay_ms-minus", None),
        ("advanced", "settings-paste_delay_ms-plus", None),
        (
            "search-strings",
            "settings-universal",
            Some("settings-universal-value:F8"),
        ),
        (
            "guide",
            "settings-guide_next",
            Some("settings-guide_next-value:F4"),
        ),
    ] {
        opened.open_section(section);
        if section == "guide" {
            opened.click("settings-guide-tab-general");
        }
        assert_settings_button_guards(&mut opened, selector, &input, |opened| {
            input.read_with(&opened.cx, |input, _| {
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
fn debug_shortcut_and_switch_share_one_card_inset() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    let cx = &mut opened.cx;
    let key = cx.debug_bounds("settings-toggle_debug").unwrap();
    let switch = cx
        .debug_bounds("settings-finder-target:ForceRedraw")
        .unwrap();
    let side = cx.update(|window, cx| cx.global::<Theme>().px(14., window.scale_factor()));
    assert_eq!(key.right() - switch.right(), side);
}

#[test]
fn mixed_shortcut_card_insets_labels_and_switches_but_keeps_full_key_hit_area() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    let cx = &mut opened.cx;
    let card = cx.debug_bounds("settings-hotkeys-app").unwrap();
    let [side, track] = cx
        .update(|window, cx| [14., 36.].map(|n| cx.global::<Theme>().px(n, window.scale_factor())));
    for (row, switch) in [
        ("settings-finder-target:StashWheel", "settings-stash_wheel"),
        (
            "settings-finder-target:StashWheelReverse",
            "settings-stash_wheel_reverse",
        ),
    ] {
        let bounds = cx.debug_bounds(row).unwrap();
        assert_eq!(bounds.left() - card.left(), side, "{row}");
        assert_eq!(card.right() - bounds.right(), side, "{row}");
        let center = cx.debug_bounds(switch).unwrap().center();
        assert_eq!(center.x + track / 2., bounds.right(), "{switch}");
    }
    let mut edge = cx.debug_bounds("settings-omni").unwrap().center();
    edge.x = card.left() + gpui::px(2.);
    cx.simulate_click(edge, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-recording"));
}

#[test]
fn stash_wheel_toggle_saves_immediately_on_the_hotkeys_page() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    let saved = || {
        Settings::parse(&path, &std::fs::read_to_string(&path).unwrap())
            .unwrap()
            .qol
    };
    opened.click("settings-stash_wheel");
    assert!(saved().stash_wheel);
    assert!(!saved().stash_wheel_reverse);
    opened.click("settings-stash_wheel_reverse");
    assert!(saved().stash_wheel_reverse);
    opened.click("settings-stash_wheel");
    assert!(!saved().stash_wheel);
    assert!(saved().stash_wheel_reverse);
}

#[test]
fn a_key_changed_on_the_hotkeys_page_is_the_same_value_on_its_feature_page() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    record(&mut opened, "settings-guide_hint", "f8");
    assert!(opened.shows("settings-guide_hint-value:F8"));
    opened.open_section("general");
    assert!(opened.shows("settings-guide_hint-value:F8"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.hotkeys.guide_hint, Some(Hotkey::parse("F8").unwrap()));
}

#[test]
fn the_hotkeys_page_shows_a_clash_in_place_without_a_jump_link() {
    let source = "[hotkeys]\nomni = 'F3'\nguide_prev = 'F3'\n";
    let (mut opened, _dir, _) = open_pending_on(source, SettingsSection::Advanced);
    opened.click("settings-copy_wait_ms-plus");
    assert!(
        opened.shows("settings-error-jump-guide") || opened.shows("settings-error-jump-general")
    );
    opened.open_section("hotkeys");
    assert!(opened.shows("settings-guide_prev-error:스마트키와 같은 키입니다"));
    assert!(opened.shows("settings-omni-error:이전 단계와 같은 키입니다"));
    assert!(!opened.shows("settings-error-jump-guide"));
    assert!(!opened.shows("settings-error-jump-general"));
}

#[test]
fn app_keys_come_first_on_the_hotkeys_page_and_are_on_home() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    let app = opened.cx.debug_bounds("settings-hotkeys-app").unwrap();
    for key in [
        "settings-omni",
        "settings-menu_widget",
        "settings-guide_hint",
        "settings-toggle_settings",
    ] {
        assert!(
            app.contains(&opened.cx.debug_bounds(key).unwrap().center()),
            "{key}"
        );
    }
    assert!(
        app.bottom()
            < opened
                .cx
                .debug_bounds("settings-hotkeys-guide")
                .unwrap()
                .top()
    );

    opened.open_section("general");
    for key in [
        "settings-omni",
        "settings-menu_widget",
        "settings-toggle_settings",
    ] {
        assert!(opened.shows(key), "{key}");
    }
    assert!(opened.shows("settings-guide_hint"));
}

#[test]
fn debug_keys_come_after_every_feature_and_hold_times_on_the_hotkeys_page() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    let mut top = |selector: &'static str| opened.cx.debug_bounds(selector).unwrap().top();
    let order = [
        "settings-hotkeys-app",
        "settings-hotkeys-guide",
        "settings-hotkeys-map-info",
        "settings-hotkeys-search-strings",
        "settings-omni_long_press_ms-plus",
        "settings-hotkeys-advanced",
        "settings-hotkeys-reset-disabled",
    ]
    .map(&mut top);
    assert!(order.is_sorted_by(|a, b| a < b), "{order:?}");
}

#[test]
fn omni_guide_header_stays_in_place_when_toggled() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    let closed = "settings-omni-guide:false";
    let expanded = "settings-omni-guide:true";
    let initial = opened.cx.debug_bounds(closed).unwrap();
    for (from, to) in [(closed, expanded), (expanded, closed)] {
        opened.click(from);
        assert_eq!(opened.cx.debug_bounds(to).unwrap(), initial);
    }
}

#[test]
fn omni_key_list_unfolds_and_leads_to_the_feature_that_is_off() {
    let (mut opened, _dir, _) =
        open_pending_on("[stash_ninja]\nenabled = false\n", SettingsSection::Hotkeys);
    assert!(opened.shows("settings-omni-guide:false"));
    assert!(!opened.shows("settings-omni-guide-list"));

    opened.click("settings-omni-guide:false");
    assert!(opened.shows("settings-omni-guide-list"));
    assert!(opened.shows("settings-omni-guide-short-map"));
    assert!(opened.shows("settings-omni-guide-long-stash:꺼짐"));
    assert!(!opened.shows("settings-omni-guide-title:누르는 동안"));
    assert!(!opened.shows("settings-omni-guide-held-rune"));

    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1800.)));
    opened.cx.run_until_parked_with_frame();
    opened.click("settings-omni-guide-long-stash");
    assert!(opened.shows("settings-stash_ninja-enabled"));

    opened.open_section("hotkeys");
    opened.click("settings-omni-guide:true");
    assert!(!opened.shows("settings-omni-guide-list"));
}

fn expand_omni_guide(opened: &mut Opened) {
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1800.)));
    opened.cx.run_until_parked_with_frame();
    opened.click("settings-omni-guide:false");
}

#[test]
fn omni_key_list_reads_the_saved_tree_and_betrayal_calibration() {
    use exile_app::{calibration_store::Template, omni::TemplateCache};
    use exile_core::{
        detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
        search_strings::{PASSIVE_TREE_ID, SearchStrings},
    };

    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    expand_omni_guide(&mut opened);
    let tree = "settings-omni-guide-short-tree:보정 필요";
    let betrayal = "settings-omni-guide-short-betrayal:보정 필요";
    assert!(!opened.shows(tree), "상태를 받기 전에는 말하지 않는다");

    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.,
    };
    let templates = TemplateCache(
        [(
            PASSIVE_TREE_ID.to_owned(),
            vec![Ok(Template {
                entry: CalibrationEntry {
                    id: PASSIVE_TREE_ID.into(),
                    rect: PhysicalRect {
                        x: 0,
                        y: 0,
                        width: 8,
                        height: 8,
                    }
                    .into(),
                    saved_at: String::new(),
                    context: context.clone(),
                },
                image: Image::new(8, 8, vec![0; 8 * 8 * 4]).unwrap().into(),
            })],
        )]
        .into(),
    );
    let saved = SearchStrings::parse(&path.with_file_name("search_strings.toml"), "").unwrap();
    let view = opened.view.clone();
    view.update(&mut opened.cx, |view, cx| {
        view.update_search_calibration(&saved, &templates, true, true, Some(&context), cx)
    });
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows(tree));
    assert!(opened.shows(betrayal));
    assert!(opened.shows("settings-omni-guide-short-regex:대상 없음"));
    assert!(opened.shows("settings-omni-guide-calibrate-in-menu"));

    opened.click("settings-omni-guide-short-betrayal");
    assert!(opened.shows("settings-omni-guide-list"), "갈 화면이 없다");
    opened.click("settings-omni-guide-short-tree");
    assert!(opened.shows("settings-guide-enabled"));
}

#[test]
fn omni_regex_warns_only_when_an_enabled_list_needs_calibration() {
    use exile_app::omni::TemplateCache;
    use exile_core::search_strings::SearchStrings;

    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    expand_omni_guide(&mut opened);
    let empty = "settings-omni-guide-short-regex:대상 없음";
    let warning = "settings-omni-guide-short-regex:보정 필요";
    assert!(opened.shows("settings-omni-guide-short-regex"));
    assert!(!opened.shows(empty));
    assert!(!opened.shows(warning));

    let path = path.with_file_name("search_strings.toml");
    let source = "[[list]]\nid = 'universal'\nname = '범용'\n[[list]]\nid = 'vendor'\nname = '상점'\nenabled = false\n";
    std::fs::write(&path, source).unwrap();
    let mut saved = SearchStrings::parse(&path, source).unwrap();
    let templates = TemplateCache::default();
    let refresh = |opened: &mut Opened, saved: &SearchStrings| {
        opened.view.update(&mut opened.cx, |view, cx| {
            view.update_search_calibration(saved, &templates, true, true, None, cx)
        });
        opened.cx.run_until_parked_with_frame();
    };
    refresh(&mut opened, &saved);
    assert!(opened.shows(empty));
    assert!(!opened.shows(warning));
    opened.click("settings-omni-guide-short-regex");
    assert!(opened.shows("settings-search_strings-enabled"));
    assert!(
        opened.shows("settings-how-to-open:여는 방법: 빈 곳에서 CapsLock (고를 정규식이 있을 때)")
    );

    opened.open_section("hotkeys");
    saved.lists[1].enabled = true;
    refresh(&mut opened, &saved);
    assert!(!opened.shows(empty));
    assert!(opened.shows(warning));
}

#[test]
fn rune_prices_are_shown_while_held_outside_the_timed_group() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings {
        game: Game::Poe2,
        ..Settings::default()
    };
    settings.timing.omni_long_press_ms = 5000;
    settings.rune_ninja.enabled = true;
    let store = SettingsStore::new(
        settings,
        dir.path().join("settings.toml"),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened = open_configured_for_game(store, SettingsSection::Hotkeys, Game::Poe2);
    expand_omni_guide(&mut opened);
    assert!(!opened.shows("settings-omni-guide-long-rune"));
    let mut top = |selector: &'static str| opened.cx.debug_bounds(selector).unwrap().top();
    let long = top("settings-omni-guide-title:길게 (5000ms)");
    let held = top("settings-omni-guide-title:누르는 동안");
    for row in [
        "settings-omni-guide-long-gem-links",
        "settings-omni-guide-long-stash",
    ] {
        let y = top(row);
        assert!(long < y && y < held, "{row}");
    }
    assert!(held < top("settings-omni-guide-held-rune"));
    opened.click("settings-omni-guide-held-rune");
    assert!(opened.shows("key-hold:while:CapsLock"));
    assert!(!opened.shows("key-hold:long:CapsLock"));
    assert!(opened.shows("keycap:CapsLock:CapsLock"));
    assert!(
        opened.shows("settings-how-to-open:여는 방법: 보정한 룬형성 화면에서 CapsLock 누르는 동안")
    );
}

#[test]
fn opening_hint_distinguishes_a_backtick_from_text_and_a_hold_from_a_key() {
    let (mut opened, _dir, _) = open_pending_on(
        "[hotkeys]\nomni = '`'\n[map_info]\nenabled = false\n",
        SettingsSection::MapInfo,
    );
    let hint = opened
        .cx
        .debug_bounds("settings-how-to-open:여는 방법: 지도 위에서 `")
        .unwrap();
    let key = opened.cx.debug_bounds("keycap:`:`").expect("백틱 키캡");
    assert!(hint.contains(&key.center()));
    assert!(key.size.width >= key.size.height);
    assert!(!opened.shows("key-hold:long:`"));
    assert!(!opened.shows("keycap:CapsLock:CapsLock"));

    opened.open_section("alarm");
    let menu = opened
        .cx
        .debug_bounds("settings-how-to-open:여는 방법: 퀵메뉴 ESC 길게")
        .unwrap();
    assert!(menu.contains(&opened.cx.debug_bounds("keycap:ESC:ESC").unwrap().center()));
    assert!(!opened.shows("keycap:ESC 길게:ESC 길게"));
    assert!(opened.shows("key-hold:menu:ESC"));
}

#[test]
fn opening_hint_wraps_the_chord_and_its_hold_steps_inside_a_narrow_window() {
    let (mut opened, _dir, _) = open_pending_on(
        "[hotkeys]\nomni = 'Ctrl+Shift+`'\n[stash_ninja]\nenabled = false\n",
        SettingsSection::StashNinja,
    );
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(390.), gpui::px(580.)));
    opened.cx.run_until_parked_with_frame();
    let hint = opened.cx.debug_bounds(
        "settings-how-to-open:여는 방법: 보관함 고정 칸의 아이템 위에서 Ctrl+Shift+` 누른 뒤 Ctrl+Shift만 바로 떼고 ` 길게"
    ).unwrap();
    assert!(hint.right() <= gpui::px(390.));
    let key = opened.cx.debug_bounds("keycap:`:`").unwrap();
    let edge = opened
        .cx
        .debug_bounds("key-hold:long:`")
        .expect("계속 누르는 키");
    assert!(key.contains(&edge.center()) && edge.size.width > gpui::px(0.));
    assert!(!opened.shows("key-hold:long:Ctrl"));
    assert!(!opened.shows("key-hold:long:Shift"));
    for id in [
        "keycap:Ctrl+Shift+`:Ctrl",
        "keycap:Ctrl+Shift+`:Shift",
        "keycap:Ctrl+Shift+`:`",
        "keycap:Ctrl+Shift:Ctrl",
        "keycap:Ctrl+Shift:Shift",
        "keycap:`:`",
    ] {
        let key = opened.cx.debug_bounds(id).expect(id);
        assert!(
            hint.contains(&key.origin)
                && key.right() <= hint.right()
                && key.bottom() <= hint.bottom(),
            "{id}: {key:?} outside {hint:?}"
        );
    }
}

#[test]
fn feature_pages_say_how_to_open_with_the_current_keys() {
    let (mut opened, _dir, _) = open_pending_on(
        "[hotkeys]\nomni = 'F6'\nmenu_widget = 'F7'\n[anoints]\nenabled = false\n",
        SettingsSection::Anoints,
    );
    assert!(opened.shows("settings-how-to-open:여는 방법: 성유 위에서 F6 | 퀵메뉴 F7"));
    assert!(opened.shows("keycap:F6:F6"));
    assert!(opened.shows("keycap:F7:F7"));
    assert!(!opened.shows("keycap:ESC:ESC"));
    opened.open_section("stash-ninja");
    assert!(opened.shows("settings-how-to-open:여는 방법: 보관함 고정 칸의 아이템 위에서 F6 길게"));
}

#[test]
fn stash_prices_explain_which_key_to_keep_holding() {
    let (mut opened, _dir, _) = open_pending_on(
        "[hotkeys]\nomni = 'Ctrl+F8'\n[timing]\nomni_long_press_ms = 1000\n[stash_ninja]\nenabled = true\n",
        SettingsSection::StashNinja,
    );
    assert!(opened.shows(
        "settings-how-to-open:여는 방법: 보관함 고정 칸의 아이템 위에서 Ctrl+F8 누른 뒤 Ctrl만 바로 떼고 F8 길게"
    ));
    opened.open_section("hotkeys");
    expand_omni_guide(&mut opened);
    let title = opened
        .cx
        .debug_bounds("settings-omni-guide-title:Ctrl+F8 누른 뒤 Ctrl만 바로 떼고 F8 길게 (1000ms)")
        .unwrap();
    for id in ["keycap:Ctrl:Ctrl", "keycap:F8:F8"] {
        let key = opened.cx.debug_bounds(id).expect(id);
        assert!(title.contains(&key.center()), "{id} {key:?} {title:?}");
    }
}

#[test]
fn a_click_outside_a_recording_key_box_only_cancels() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-guide_next");
    opened.open_section("advanced");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-guide_next"), "화면은 그대로다");
    opened.open_section("advanced");
    assert!(!opened.shows("settings-guide_next"));
}

#[test]
fn recording_in_place_moves_no_other_row() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    let rows = |opened: &mut Opened| {
        opened.cx.run_until_parked_with_frame();
        [
            "settings-guide_prev",
            "settings-toggle_guide",
            "settings-zone_layout",
            "settings-picture-card",
        ]
        .map(|row| opened.cx.debug_bounds(row).unwrap())
    };
    let before = rows(&mut opened);
    opened.click("settings-guide_next");
    assert!(opened.shows("settings-recording-hint:ESC 취소"));
    assert_eq!(rows(&mut opened), before);
    opened.cx.simulate_keystrokes("f3");
    assert!(opened.shows("settings-recording-conflict:이전 단계"));
    assert!(!opened.shows("settings-recording-hint:ESC 취소"));
    assert_eq!(rows(&mut opened), before);
    opened.cx.simulate_keystrokes("menu");
    assert!(opened.shows("settings-unsupported-key"));
    assert_eq!(rows(&mut opened), before);
    opened.cx.simulate_keystrokes("escape");
    opened.click("settings-game_passive_tree");
    assert!(opened.shows("settings-recording-hint:바깥을 클릭하면 취소"));
    assert_eq!(rows(&mut opened), before);
}

#[test]
fn settings_esc_hint_separates_the_quick_menu_hold_from_the_key() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    let hint = opened
        .cx
        .debug_bounds("settings-key-hint:ESC 길게")
        .unwrap();
    let key = opened.cx.debug_bounds("keycap:ESC:ESC").expect("ESC 키캡");
    assert!(hint.contains(&key.center()) && key.right() < hint.right());
    assert!(opened.shows("key-hold:menu:ESC"));
    opened.click("keycap:ESC:ESC");
    assert!(opened.shows("settings-recording"));
    opened.cx.simulate_keystrokes("f9");
    assert!(opened.shows("settings-menu_widget-value:F9"));
    assert!(!opened.shows("settings-key-hint:ESC 길게"));
    assert!(!opened.shows("key-hold:menu:ESC"));
}

#[test]
fn settings_esc_hint_only_shows_a_cancel_key_when_escape_cancels() {
    let guide = "[hotkeys]\nmenu_widget = 'F9'\n";
    for (source, section, field) in [
        (guide, SettingsSection::Guide, "settings-guide_next"),
        (
            CHAT_MACRO_SETTINGS,
            SettingsSection::ChatMacros,
            "settings-chat-group-0-key",
        ),
    ] {
        let (mut opened, _dir, _) = open_pending_on(source, section);
        let row = opened.cx.debug_bounds(field).unwrap();
        opened.click(field);
        let hint = opened
            .cx
            .debug_bounds("settings-recording-hint:ESC 취소")
            .unwrap();
        let key = opened.cx.debug_bounds("keycap:ESC:ESC").expect("ESC 키캡");
        assert!(hint.contains(&key.center()) && key.right() < hint.right());
        assert_eq!(
            opened.cx.debug_bounds(field).unwrap().size.height,
            row.size.height
        );
        opened.cx.simulate_keystrokes("escape");
        assert!(!opened.shows("settings-recording"));
    }
    let (mut opened, _dir, _) = open_pending_on(guide, SettingsSection::Guide);
    opened.click("settings-game_passive_tree");
    assert!(opened.shows("settings-recording-hint:바깥을 클릭하면 취소"));
    assert!(!opened.shows("keycap:ESC:ESC"));
    opened.cx.simulate_keystrokes("escape");
    assert!(opened.shows("settings-game_passive_tree-value:ESC"));
}

#[test]
fn the_quick_menu_box_shows_the_esc_hold_until_a_key_replaces_it() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Hotkeys);
    let saved = |path: &std::path::Path| {
        Settings::parse(path, &std::fs::read_to_string(path).unwrap())
            .unwrap()
            .hotkeys
            .menu_widget
    };
    assert!(opened.shows("settings-key-hint:ESC 길게"));
    assert!(!opened.shows("settings-keycaps:ESC 길게"));
    assert!(!opened.shows("settings-menu_widget-clear"));
    record(&mut opened, "settings-menu_widget", "f9");
    assert!(opened.shows("settings-keycaps:F9"));
    assert!(!opened.shows("settings-key-hint:ESC 길게"));
    assert!(!opened.shows("key-hold:menu:ESC"));
    assert_eq!(saved(&path), Some(Hotkey::parse("F9").unwrap()));
    opened.click("settings-menu_widget-clear");
    assert!(opened.shows("settings-key-hint:ESC 길게"));
    assert_eq!(saved(&path), None);
}

#[test]
fn a_chat_group_records_and_clears_its_key_in_place() {
    for section in [SettingsSection::ChatMacros, SettingsSection::Hotkeys] {
        let (mut opened, _dir, path) = open_pending_on(CHAT_MACRO_SETTINGS, section);
        let saved = || Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut expected = saved().chat_macros.groups;
        record(&mut opened, "settings-chat-group-1-key", "f3");
        assert!(opened.shows("settings-recording-conflict:이전 단계"));
        assert_eq!(saved().chat_macros.groups, expected);
        opened.cx.simulate_keystrokes("f8");
        opened.cx.run_until_parked_with_frame();
        assert!(!opened.shows("settings-recording"));
        assert!(opened.shows("settings-chat-group-1-key-value:F8"));
        expected[1].key = Some(Hotkey::parse("F8").unwrap());
        assert_eq!(saved().chat_macros.groups, expected);
        opened.click("settings-chat-group-1-clear");
        assert!(!opened.shows("settings-recording"));
        assert!(opened.shows("settings-chat-group-1-key-value:(없음)"));
        expected[1].key = None;
        assert_eq!(saved().chat_macros.groups, expected);
    }
}

#[test]
fn external_group_reorder_cancels_pending_hotkey_recording() {
    let a = "{ name = 'A', key = 'F6', commands = ['/hideout'] }";
    let b = "{ name = 'B', key = 'F7', commands = ['/dnd'] }";
    let source = format!("[chat_macros]\ngroups = [{a}, {b}]\n");
    let reordered = format!("[chat_macros]\ngroups = [{b}, {a}]\n");
    for release_after_save in [false, true] {
        let click_during_save = |opened: &mut Opened| {
            let key = "settings-chat-group-0-key";
            let position = opened.cx.debug_bounds(key).unwrap().center();
            opened
                .cx
                .simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
            if release_after_save {
                opened.settle();
                assert_eq!(opened.cx.debug_bounds(key).unwrap().center(), position);
            }
            opened
                .cx
                .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
            opened.cx.run_until_parked_with_frame();
            if !release_after_save {
                assert!(opened.shows("settings-recording"));
                opened.settle();
            }
        };
        let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::Hotkeys);
        opened
            .cx
            .simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1800.)));
        std::fs::write(&path, &reordered).unwrap();
        edit_path(&mut opened, SettingKey::GuideHintHoldMs, "201");
        assert!(opened.shows("settings-chat-group-0-key-value:F6"));
        click_during_save(&mut opened);
        assert!(opened.shows("settings-chat-group-0-key-value:F7"));
        assert!(!opened.shows("settings-recording"));
        opened.cx.simulate_keystrokes("f9");
        let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
        let expected = Settings::parse(&path, &reordered).unwrap();
        assert_eq!(saved.timing.guide_hint_hold_ms, 201);
        assert_eq!(saved.chat_macros.groups, expected.chat_macros.groups);

        std::fs::write(&path, format!("[chat_macros]\ngroups = [{b}]\n")).unwrap();
        edit_path(&mut opened, SettingKey::GuideHintHoldMs, "202");
        click_during_save(&mut opened);
        assert!(!opened.shows("settings-chat-group-1-key"));
        assert!(opened.shows("settings-recording"));
    }
}

#[test]
fn the_keyboard_reaches_a_key_box_and_its_clear_button() {
    let (mut opened, _dir, _) = open_pending_on(
        "[hotkeys]\ntoggle_settings = 'F10'\n",
        SettingsSection::Hotkeys,
    );
    let press = |opened: &mut Opened, stroke: &'static str| {
        opened.cx.simulate_keystrokes(stroke);
        opened.cx.run_until_parked_with_frame();
    };
    let clear_focused = |opened: &mut Opened| {
        let clear = opened
            .cx
            .debug_bounds("settings-toggle_settings-clear")
            .unwrap();
        opened.cx.update(|window, cx| {
            let focus = gpui::Hsla::from(cx.global::<Theme>().colors.focus_border);
            window.painted_quads().iter().any(|quad| {
                quad.bounds == clear.scale(window.scale_factor()) && quad.border_color == focus
            })
        })
    };
    // 설정 찾기, 스마트키, 퀵메뉴, 퀵뷰와 지우기, 설정 창과 지우기 차례다.
    press(&mut opened, "tab");
    press(&mut opened, "tab");
    press(&mut opened, "enter");
    assert!(opened.shows("settings-recording"));
    assert!(opened.shows("settings-recording-hint:ESC 취소"));
    press(&mut opened, "escape");
    for _ in 0..5 {
        press(&mut opened, "tab");
    }
    assert!(!clear_focused(&mut opened));
    press(&mut opened, "tab");
    assert!(clear_focused(&mut opened));
    press(&mut opened, "shift-tab");
    assert!(!clear_focused(&mut opened));
    press(&mut opened, "tab");
    assert!(clear_focused(&mut opened));
    assert!(opened.shows("settings-toggle_settings-value:F10"));
    press(&mut opened, "enter");
    assert!(opened.shows("settings-toggle_settings-value:(없음)"));
    assert!(!opened.shows("settings-toggle_settings-clear"));
    assert!(!opened.shows("settings-recording"));
}
