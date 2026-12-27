use super::*;

#[test]
fn last_queued_value_is_saved_and_a_failed_save_keeps_the_applied_value() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    let opened = open_with(LiveSettings::default(), path.clone(), None);
    let Opened { settings, cx, .. } = opened;
    settings.update(cx, |settings, cx| {
        for size in [15, 16, 17] {
            settings.apply_live(live("Batang", size), cx);
        }
    });
    cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.live_settings(), live("Batang", 17));
    assert_eq!(cx.read(|cx| cx.global::<Theme>().font_size), 17);
    assert!(settings.read_with(cx, |s, _| s.save_error().is_none()));

    let broken = "[ui\nfont_size = 14\n";
    std::fs::write(&path, broken).unwrap();
    settings.update(cx, |settings, cx| {
        settings.apply_live(live("Gulim", 20), cx)
    });
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    assert!(settings.read_with(cx, |s, _| s.save_error().is_some()));
    assert_eq!(
        settings.read_with(cx, |s, _| s.live().clone()),
        live("Gulim", 20)
    );
    let theme = cx.read(|cx| {
        let theme = cx.global::<Theme>();
        (theme.font_family.to_string(), theme.font_size)
    });
    assert_eq!(theme, ("Gulim".to_owned(), 20));
    assert!(cx.debug_bounds("settings-save-error").is_some());

    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    settings.update(cx, |settings, cx| {
        settings.apply_live(live("Gulim", 21), cx)
    });
    cx.run_until_parked();
    assert!(settings.read_with(cx, |s, _| s.save_error().is_none()));
    assert!(cx.debug_bounds("settings-save-error").is_none());
}

#[test]
fn page_messages_retry_live_save_without_another_edit() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    let row = opened
        .cx
        .debug_bounds("settings-overlay-opacity-slider")
        .unwrap();
    std::fs::write(&path, "[broken").unwrap();
    opened.settings.update(opened.cx, |store, cx| {
        let mut live = store.live().clone();
        live.ui.overlay_opacity = 70;
        store.apply_live(live, cx);
    });
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-save-error"));
    assert_eq!(
        opened
            .cx
            .debug_bounds("settings-overlay-opacity-slider")
            .unwrap(),
        row
    );
    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    opened.click("settings-save-retry");
    assert!(!opened.shows("settings-save-error"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.ui.overlay_opacity, 70);
}

#[test]
fn active_settings_closes_on_its_own_hotkey() {
    let hotkey = |text| Some(Hotkey::parse(text).unwrap());
    let f2 = hotkey("Ctrl+F2");
    assert!(closes(&f2, true, down(&key("ctrl-f2"))));
    assert!(!closes(&None, true, down(&key("ctrl-f2"))));
    assert!(!closes(&f2, true, down(&key("ctrl-f3"))));
    assert!(!closes(&f2, true, down(&key("f2"))));
    assert!(!closes(&f2, true, down(&key("ctrl-shift-f2"))));
    assert!(!closes(&f2, false, down(&key("ctrl-f2"))));
    assert!(!closes(
        &f2,
        true,
        LocalKey::Down {
            keystroke: &key("ctrl-f2"),
            is_held: true,
            numpad: false,
        }
    ));
    assert!(closes(&hotkey("S"), true, down(&key("s"))));
    assert!(closes(&hotkey("`"), true, down(&key("`"))));
    assert!(closes(&hotkey("Shift+`"), true, down(&key("~"))));
    assert!(closes(&hotkey("Shift+1"), true, down(&key("!"))));
    assert!(!closes(&hotkey("Shift+1"), true, down(&key("1"))));
    assert!(closes(&hotkey("Esc"), true, down(&key("escape"))));

    let caps = hotkey("CapsLock");
    let none = Modifiers::none();
    assert!(closes(&caps, true, capslock(false, &flip(true, none))));
    assert!(closes(&caps, true, capslock(true, &flip(false, none))));
    assert!(!closes(&caps, false, capslock(false, &flip(true, none))));
    assert!(!closes(&caps, true, capslock(true, &flip(true, none))));
    let ctrl = Modifiers::control();
    assert!(!closes(&caps, true, capslock(false, &flip(true, ctrl))));
    assert!(!closes(&f2, true, capslock(false, &flip(true, ctrl))));
}

#[test]
fn inactive_window_ignores_the_hotkey_and_the_close_box_closes() {
    let dir = tempfile::tempdir().unwrap();
    let mut opened = open_with(
        live("Gulim", 14),
        dir.path().join("settings.toml"),
        Some(Hotkey::parse("F2").unwrap()),
    );
    opened.cx.simulate_keystrokes("f2");
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close");
    assert!(matches!(
        opened.events.borrow().as_slice(),
        [SettingsEvent::Close]
    ));
}

#[test]
fn clean_platform_close_emits_close_and_leaves_removal_to_the_coordinator() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    assert!(!opened.cx.simulate_close());
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
    assert!(!opened.shows("settings-close-warning"));
}

#[test]
fn settings_window_preserves_its_anchor_unless_it_would_cross_the_work_area() {
    let rect = |x, y, width, height| PhysicalRect {
        x,
        y,
        width,
        height,
    };
    let work = rect(-1600, 24, 1600, 960);
    assert_eq!(
        settings_rect(work, (500, 300), None),
        rect(-1050, 144, 500, 300)
    );
    assert_eq!(settings_rect(work, (1700, 1000), None), work);

    let moved = rect(-700, 500, 380, 250);
    assert_eq!(
        settings_rect(work, (600, 400), Some(moved)),
        rect(-700, 500, 600, 400)
    );
    assert_eq!(
        settings_rect(work, (800, 600), Some(moved)),
        rect(-800, 384, 800, 600)
    );
    let offscreen = rect(-1650, 0, 380, 250);
    assert_eq!(
        settings_rect(work, (500, 300), Some(offscreen)),
        rect(-1600, 24, 500, 300)
    );
}

#[test]
fn applying_the_current_value_again_emits_nothing() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    opened.type_name("gulim");
    opened.cx.simulate_keystrokes("enter");
    open_font_list(&mut opened);
    opened.click("settings-font-row:Gulim");
    assert!(!opened.shows("settings-font-input"));
    assert!(opened.changes().is_empty());
}

#[test]
fn an_edit_writes_only_its_key_and_applies_without_restart() {
    let source = "# 설정 보존\n[timing]\ncopy_wait_ms = 100 # 대기\npaste_delay_ms = 100\n";
    let (mut opened, _dir, path) = open_pending(source);
    opened.open_section("advanced");
    opened.click("settings-copy_wait_ms-plus");
    assert!(opened.events.borrow().is_empty());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "# 설정 보존\n[timing]\ncopy_wait_ms = 110 # 대기\npaste_delay_ms = 100\n"
    );
    assert_eq!(opened.outcomes.borrow().as_slice(), [ApplyResult::Applied]);
}

#[test]
fn unrelated_save_keeps_the_command_draft_of_an_unchanged_group() {
    let (mut opened, _dir, path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened.click("settings-chat-group-0-cmd-input");
    opened.cx.simulate_input("/oos");
    std::fs::write(&path, CHAT_MACRO_SETTINGS.replace("사용자", "외부 변경")).unwrap();
    opened.open_section("advanced");
    opened.click("settings-copy_wait_ms-plus");
    assert_eq!(opened.outcomes.take(), [ApplyResult::Applied]);

    opened.open_section("chat-macros");
    assert!(opened.shows("settings-chat-group-1-name-value:외부 변경"));
    assert!(opened.shows("settings-chat-group-0-cmd-value:/oos"));
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
}

#[test]
fn command_drafts_follow_only_unique_groups_after_an_external_reorder() {
    let groups = |names: &str| {
        let rows = names
            .chars()
            .map(|name| format!("{{name='{name}'}}"))
            .collect::<Vec<_>>();
        format!("[chat_macros]\ngroups = [{}]\n", rows.join(", "))
    };
    for (source, changed) in [("AB", "BAB"), ("ABB", "BA")] {
        let (mut opened, _dir, path) =
            open_pending_on(&groups(source), SettingsSection::ChatMacros);
        opened.click("settings-chat-group-0-cmd-input");
        opened.cx.simulate_input("/oos");
        opened.click(CMD_INPUT);
        opened.cx.simulate_input("/exit");
        std::fs::write(&path, groups(changed)).unwrap();
        opened.open_section("advanced");
        opened.click("settings-copy_wait_ms-plus");
        opened.open_section("chat-macros");
        assert!(opened.shows("settings-chat-group-0-cmd-value:"));
        assert!(opened.shows("settings-chat-group-1-cmd-value:/oos"));
        if changed == "BAB" {
            assert!(opened.shows("settings-chat-group-2-cmd-value:"));
        }
        opened.click(CMD_INPUT);
        opened.cx.simulate_keystrokes("enter");
        let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.chat_macros.groups[1].name, "A");
        assert_eq!(saved.chat_macros.groups[1].commands, ["/oos"]);
        assert!(opened.shows("settings-unassigned-command:/exit"));
        assert!(!opened.cx.simulate_close());
        opened.cx.run_until_parked();
        assert!(opened.shows("settings-close-warning"));
        opened.click("settings-close-keep");
        opened.click("settings-unassigned-command:/exit");
        opened.cx.simulate_keystrokes("ctrl-a backspace");
        assert!(!opened.shows("settings-unassigned-command:/exit"));
        assert!(!opened.shows("settings-unassigned-command:"));
    }
}

#[test]
fn restart_waits_for_unsubmitted_list_entries() {
    let (mut opened, _dir, path) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::Advanced);
    edit_path(&mut opened, SettingKey::DatapackDir, "restart-pack");
    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("  ");
    assert!(opened.shows("settings-apply"));
    opened.cx.simulate_input("fixture.exe");
    assert!(opened.shows("settings-apply-disabled"));
    opened.click(EXE_ADD);
    assert!(opened.shows("settings-apply"));

    opened.open_section("chat-macros");
    opened.click(CMD_INPUT);
    opened.cx.simulate_input("  /oos  ");
    opened.open_section("advanced");
    assert!(opened.shows("settings-apply-disabled"));
    assert!(opened.shows("settings-apply-list-dirty"));
    opened.click("settings-apply-disabled");
    opened.cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.datapack_dir, "");
    opened.open_section("chat-macros");
    assert!(opened.shows("settings-chat-group-1-cmd-value:  /oos  "));
    opened.click(CMD_ADD);
    assert!(opened.shows("settings-apply"));
}

#[test]
fn a_failed_save_shows_its_error_and_can_be_retried() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.open_section("advanced");
    std::fs::write(&path, "[broken").unwrap();
    let row = opened
        .cx
        .debug_bounds("settings-paste_delay_ms-plus")
        .unwrap();
    opened.click("settings-copy_wait_ms-plus");
    assert!(opened.shows("settings-apply-band"));
    let band = opened.cx.debug_bounds("settings-message-band").unwrap();
    opened.cx.update(|window, _| {
        let band = band.scale(window.scale_factor());
        let mut count = 0;
        for quad in window.painted_quads() {
            // GPUI는 단색 안쪽과 둥근 가장자리를 따로 그린다.
            if quad.bounds == band && quad.content_mask.bounds.bottom() >= band.bottom() {
                let radii = quad.corner_radii;
                assert!(radii.bottom_right.0 > 0.);
                assert_eq!(radii.bottom_left, radii.bottom_right);
                count += 1;
            }
        }
        assert!(count > 0);
    });
    assert_eq!(
        opened
            .cx
            .debug_bounds("settings-paste_delay_ms-plus")
            .unwrap(),
        row
    );
    assert!(opened.shows("notice-icon:error"));
    assert!(opened.shows("settings-apply-error"));
    assert!(!opened.shows("settings-close-warning"));
    assert!(opened.view.read_with(opened.cx, |view, cx| {
        view.apply_save_error(cx)
            .unwrap()
            .starts_with("settings.toml 1행 ")
    }));
    assert!(opened.events.borrow().is_empty());
    assert!(matches!(
        opened.outcomes.borrow().as_slice(),
        [ApplyResult::SaveFailed(_)]
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[broken");
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());

    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    assert!(!opened.shows("settings-save-retry"));
    opened.click("settings-close-keep");
    opened.click("settings-save-retry");
    assert!(!opened.shows("settings-apply-band"));
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
}

#[test]
fn a_failed_restart_keeps_saving_edits_and_can_be_retried() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "[timing]\ncopy_wait_ms = 100 # kept\npaste_delay_ms = 100\n";
    std::fs::write(&path, source).unwrap();
    static ATTEMPTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    // 실행 중인 값과 파일의 데이터 팩 폴더가 달라 재시작에 성공할 때까지 재시작이 필요하다.
    let mut running = Settings::default();
    running.paths.datapack_dir = "running-pack".into();
    let mut opened = open_configured(
        SettingsStore::new(
            running,
            path.clone(),
            dir.path().join("search_strings.toml"),
            |_| {
                if ATTEMPTS.fetch_add(1, Ordering::Relaxed) == 0 {
                    Err(std::io::Error::other("spawn failed"))
                } else {
                    Ok(())
                }
            },
        ),
        SettingsSection::Advanced,
    );
    // 기다리는 재시작과 상관없는 값은 재시작 없이 저장된다.
    opened.click("settings-copy_wait_ms-plus");
    assert_eq!(opened.outcomes.take(), [ApplyResult::Applied]);
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[timing]\ncopy_wait_ms = 110 # kept\npaste_delay_ms = 100\n"
    );
    assert!(opened.shows("settings-apply-error"));
    opened.view.read_with(opened.cx, |view, cx| {
        assert_eq!(view.apply_save_error(cx), Some("저장됨 | 직접 재시작 필요"));
    });
    opened.click("settings-close");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
    assert!(!opened.shows("settings-close-warning"));
    opened.click("settings-paste_delay_ms-plus");
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "[timing]\ncopy_wait_ms = 110 # kept\npaste_delay_ms = 110\n"
    );
    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        [
            ApplyResult::RestartFailed,
            ApplyResult::Applied,
            ApplyResult::RestartStarted(SettingsSection::Advanced)
        ]
    );
}

#[test]
fn closing_discards_only_the_unsaved_restart_value() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    record(&mut opened, "settings-guide_next", "f6");
    edit_path(&mut opened, SettingKey::DatapackDir, "other-pack");
    assert!(!opened.cx.simulate_close());
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());

    edit_path(&mut opened, SettingKey::GuideDir, "other-guide");
    assert!(!opened.shows("settings-close-warning"));
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    assert!(!opened.cx.simulate_close());
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close-discard");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
    opened.cx.update(|window, _| window.remove_window());
    let mut reopened = reopen_pending(&path, SettingsSection::Guide);
    assert!(reopened.shows("settings-guide_next-value:F6"));
    assert!(!reopened.shows("settings-apply-band"));
}

#[test]
fn close_ignores_mixed_buttons_and_arms_once_during_composition() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    edit_path(&mut opened, SettingKey::DatapackDir, "other-pack");
    let close = "settings-close";
    opened.click(close);
    assert!(opened.shows("settings-close-warning"));
    let input = settings_edit_input(&mut opened, SettingKey::PasteDelayMs);
    assert_settings_button_guards(&mut opened, close, &input, |opened| {
        assert!(opened.events.borrow().is_empty());
    });

    input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(Some(0..3), "명", None, window, cx);
    });
    opened.cx.run_until_parked();
    opened.click(close);
    input.read_with(opened.cx, |input, _| {
        assert_eq!(input.text(), "명");
        assert!(!input.is_composing());
    });
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
}

#[test]
fn restart_apply_accepts_a_press_before_composition_redraw() {
    use exile_core::settings::SettingKey;

    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    edit_path(&mut opened, SettingKey::DatapackDir, "other-pack");
    opened.click("settings-copy_wait_ms");
    let input = opened.view.read_with(opened.cx, |view, _| {
        view.edit_input(SettingKey::CopyWaitMs).unwrap().clone()
    });
    let position = opened.cx.debug_bounds("settings-apply").unwrap().center();
    opened.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(Some(0..3), "170", None, window, cx);
        });
        let down = MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        let result = window.dispatch_event(PlatformInput::MouseDown(down), cx);
        assert!(result.propagate);
        assert!(!input.read(cx).is_composing());
    });
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-apply"));
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());

    opened.cx.run_until_parked();
    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)]
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.timing.copy_wait_ms, 170);
}

#[test]
fn client_path_input_accepts_composition() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.open_section("advanced");
    edit_path(&mut opened, SettingKey::DatapackDir, "other-pack");
    assert!(!opened.shows("settings-apply-disabled"));
    opened.click("settings-log_file");
    let input = opened.view.read_with(opened.cx, |view, _| {
        view.edit_input(exile_core::settings::SettingKey::LogFile)
            .unwrap()
            .clone()
    });
    input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
    });
    opened.cx.run_until_parked();
    assert!(input.read_with(opened.cx, |input, _| input.is_composing()));
    assert!(opened.shows("settings-apply"));
    assert!(!opened.shows("settings-log_file-warning"));
    assert!(opened.events.borrow().is_empty());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        DEFAULT_SETTINGS_TOML
    );

    input.update_in(opened.cx, |input, window, cx| {
        input.replace_text_in_range(None, "게임.log", window, cx);
    });
    advance(&mut opened, 300);
    assert_eq!(
        input.read_with(opened.cx, |input, _| input.text().to_owned()),
        "게임.log"
    );
    assert!(opened.shows("settings-log_file-warning"));
    assert!(!opened.shows("settings-apply-disabled"));
    opened.click("settings-log_file");
    opened.cx.simulate_keystrokes("end");
    input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "끝", None, window, cx);
    });
    opened.open_section("general");
    assert!(!opened.shows("settings-log_file"));
    assert!(!input.read_with(opened.cx, |input, _| input.is_composing()));
    assert!(!opened.shows("settings-apply-disabled"));
    opened.open_section("advanced");
    input.read_with(opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "게임.log끝");
    });
}

#[test]
fn external_empty_executables_prevent_write() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    let external = "[paths]\ngame_exe_names = []\n";
    std::fs::write(&path, external).unwrap();
    opened.click("settings-copy_wait_ms-plus");
    assert_eq!(std::fs::read_to_string(path).unwrap(), external);
    assert!(opened.shows("settings-apply-error"));
    assert!(opened.events.borrow().is_empty());
    assert!(
        matches!(opened.outcomes.borrow().as_slice(), [ApplyResult::SaveFailed(error)] if error == "실행 파일 이름이 하나 이상 있어야 합니다")
    );
}

#[test]
fn initial_missing_path_warns_without_an_edit() {
    let (mut opened, _dir, _) = open_pending_on(
        "[paths]\nlog_file = '?:/missing.log'\n",
        SettingsSection::Advanced,
    );
    assert!(opened.shows("settings-log_file-warning"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn custom_poe1_guide_is_checked_before_restart_and_can_be_retried() {
    let source = format!("# keep the working settings\n{NO_RUNNING_GAME}");
    let (mut opened, dir, path) = open_pending_on(&source, SettingsSection::Advanced);
    write_guide_pack_fixture(&dir.path().join("datapack"));
    let folder = dir.path().join("custom-guide");
    std::fs::create_dir(&folder).unwrap();
    let folder_text = folder.to_str().unwrap();
    let act = folder.join("act-1.toml");
    edit_path(&mut opened, SettingKey::GuideDir, folder_text);

    for (contents, expected) in [
        (None, "가이드 파일이 없습니다"),
        (Some("[meta]\nact = [\n"), "act-1.toml:2: 가이드 TOML"),
        (
            Some(include_str!(
                "../../../../core/tests/fixtures/guide/unknown_id.toml"
            )),
            "알 수 없는 지역 Id",
        ),
    ] {
        if let Some(contents) = contents {
            std::fs::write(&act, contents).unwrap();
        }
        opened.click("settings-apply");
        opened.cx.run_until_parked();
        let outcomes = opened.outcomes.take();
        assert!(
            matches!(&outcomes[..], [ApplyResult::SaveFailed(message)] if message.contains(expected)),
            "expected guide rejection before restart, got {outcomes:?}, saved guide_dir: {:?}",
            Settings::parse(&path, &std::fs::read_to_string(&path).unwrap())
                .unwrap()
                .paths
                .guide_dir,
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        assert!(opened.shows("settings-apply-error"));
        assert_eq!(
            settings_edit_input(&mut opened, SettingKey::GuideDir)
                .read_with(opened.cx, |input, _| input.text().to_owned()),
            folder_text,
        );
    }

    std::fs::write(
        &act,
        include_str!("../../../../core/tests/fixtures/guide/valid/act-1.toml"),
    )
    .unwrap();
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        opened.outcomes.take(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)],
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.guide_dir, folder_text);
}

#[test]
fn a_guide_folder_inside_the_managed_pack_is_rejected() {
    let disabled = format!("{NO_RUNNING_GAME}[guide]\nenabled = false\n");
    let poe2 = format!("{NO_RUNNING_GAME}game_dir = 'Path of Exile 2'\n");
    for (source, folder) in [
        (NO_RUNNING_GAME, "datapack/guide"),
        (disabled.as_str(), "datapack/guide"),
        (disabled.as_str(), "datapack/guide/new"),
        (poe2.as_str(), "datapack-poe2/guide"),
    ] {
        let (mut opened, dir, path) = open_pending_on(source, SettingsSection::Advanced);
        write_guide_pack_fixture(&dir.path().join("datapack"));
        let folder = dir.path().join(folder);
        edit_path(&mut opened, SettingKey::GuideDir, folder.to_str().unwrap());
        opened.click("settings-apply");

        assert!(
            matches!(&opened.outcomes.take()[..], [ApplyResult::SaveFailed(message)] if message.contains("데이터 팩 밖"))
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

        edit_path(&mut opened, SettingKey::GuideDir, "");
        assert!(!opened.shows("settings-apply-error"));
        assert!(!opened.shows("settings-apply-band"));
    }
}

#[test]
fn inherited_tree_shortcut_does_not_block_applying_a_folder() {
    let source = format!("{NO_RUNNING_GAME}[hotkeys]\nomni = 'P'\n");
    let (mut opened, dir, path) = open_pending_on(&source, SettingsSection::Advanced);
    assert!(!opened.shows("settings-apply-band"));
    let folder = dir.path().to_str().unwrap();
    edit_path(&mut opened, SettingKey::DatapackDir, folder);
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        opened.outcomes.take(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)]
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.datapack_dir, folder);
    assert_eq!(saved.hotkeys.omni, Hotkey::parse("P").unwrap());
}

#[test]
fn custom_guide_folder_is_optional_until_the_poe1_guide_is_enabled() {
    for game in [Game::Poe1, Game::Poe2] {
        let source = if game == Game::Poe1 {
            format!("{NO_RUNNING_GAME}[guide]\nenabled = false\n")
        } else {
            NO_RUNNING_GAME.to_owned()
        };
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("last-game.txt"), game.token()).unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, &source).unwrap();
        let store = SettingsStore::new(
            Settings::parse(&path, &source).unwrap(),
            path.clone(),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(store, SettingsSection::Advanced, game);
        std::fs::create_dir_all(dir.path().join("datapack-poe2/guide")).unwrap();
        for target in [
            "datapack-poe2/guide",
            "datapack/guide",
            "datapack-poe2.prev/guide",
            "datapack.staged/datapack/guide",
        ] {
            let guide = dir.path().join(target);
            edit_path(&mut opened, SettingKey::GuideDir, guide.to_str().unwrap());
            opened.click("settings-apply");
            opened.cx.run_until_parked();
            assert!(
                matches!(&opened.outcomes.take()[..], [ApplyResult::SaveFailed(message)] if message.contains("데이터 팩 밖")),
                "{game:?} {target}"
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        }

        edit_path(
            &mut opened,
            SettingKey::GuideDir,
            dir.path().to_str().unwrap(),
        );
        opened.click("settings-apply");
        opened.cx.run_until_parked();
        assert_eq!(
            opened.outcomes.take(),
            [ApplyResult::RestartStarted(SettingsSection::Advanced)]
        );

        if game == Game::Poe1 {
            let saved = std::fs::read_to_string(&path).unwrap();
            let mut opened = reopen_pending(&path, SettingsSection::Guide);
            opened.click("settings-guide-enabled");
            opened.cx.run_until_parked();
            assert!(
                matches!(&opened.outcomes.take()[..], [ApplyResult::SaveFailed(message)] if message.contains("가이드 파일이 없습니다"))
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);

            opened.open_section("advanced");
            edit_path(&mut opened, SettingKey::GuideDir, "");
            opened.click("settings-apply");
            opened.cx.run_until_parked();
            assert_eq!(
                opened.outcomes.take(),
                [ApplyResult::RestartStarted(SettingsSection::Advanced)]
            );
        }
    }
}

#[test]
fn switching_to_poe2_allows_an_empty_guide_folder() {
    let (mut opened, dir, path) = open_pending_on(NO_RUNNING_GAME, SettingsSection::Advanced);
    let game_dir = dir.path().join("Path of Exile 2");
    let guide_dir = dir.path().join("empty-guide");
    for folder in [&game_dir, &guide_dir] {
        std::fs::create_dir(folder).unwrap();
    }
    edit_path(&mut opened, SettingKey::GameDir, game_dir.to_str().unwrap());
    edit_path(
        &mut opened,
        SettingKey::GuideDir,
        guide_dir.to_str().unwrap(),
    );
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        opened.outcomes.take(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)],
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.game_dir, game_dir.to_str().unwrap());
    assert_eq!(saved.paths.guide_dir, guide_dir.to_str().unwrap());
}

#[test]
fn changing_only_the_datapack_rechecks_the_enabled_custom_guide() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("custom-guide");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(
        folder.join("act-1.toml"),
        include_str!("../../../../core/tests/fixtures/guide/datapack_too_old.toml"),
    )
    .unwrap();
    let current = dir.path().join("current");
    let next = dir.path().join("next");
    write_guide_pack_fixture(&current);
    write_guide_pack_fixture(&next);
    let current_meta = current.join("meta.json");
    let older = std::fs::read_to_string(&current_meta).unwrap();
    let compatible = older.replace("3.29.3.4", "3.30.0.0");
    std::fs::write(current_meta, &compatible).unwrap();

    for (enabled, meta, restart) in [
        (true, &older, false),
        (true, &compatible, true),
        (false, &older, true),
    ] {
        std::fs::write(next.join("meta.json"), meta).unwrap();
        let source = format!(
            "{NO_RUNNING_GAME}guide_dir = {folder:?}\ndatapack_dir = {current:?}\n\
             [guide]\nenabled = {enabled}\n"
        );
        let (mut opened, _home, path) = open_pending_on(&source, SettingsSection::Advanced);
        edit_path(&mut opened, SettingKey::DatapackDir, next.to_str().unwrap());
        opened.click("settings-apply");
        opened.cx.run_until_parked();

        let outcomes = opened.outcomes.take();
        let saved = std::fs::read_to_string(&path).unwrap();
        if restart {
            assert_eq!(
                outcomes,
                [ApplyResult::RestartStarted(SettingsSection::Advanced)]
            );
            assert_eq!(
                Settings::parse(&path, &saved).unwrap().paths.datapack_dir,
                next.to_str().unwrap()
            );
        } else {
            assert!(matches!(
                &outcomes[..],
                [ApplyResult::SaveFailed(message)]
                    if message.contains("3.30") && message.contains("3.29.3.4")
            ));
            assert!(opened.shows("settings-apply-error"));
            assert_eq!(saved, source);
        }
    }
}

#[test]
fn custom_guide_uses_the_poe1_pack_that_will_be_active_after_restart() {
    use exile_core::datapack::DataPack;

    let (mut opened, dir, path) = open_pending_on(NO_RUNNING_GAME, SettingsSection::Advanced);
    let home = dir.path();
    let live = home.join("datapack");
    let staged = home.join("datapack.staged/datapack");
    for pack in [&live, &staged] {
        write_guide_pack_fixture(pack);
    }
    let staged_meta = staged.join("meta.json");
    let live_meta = std::fs::read_to_string(live.join("meta.json")).unwrap();
    let folder = home.join("custom-guide");
    std::fs::create_dir(&folder).unwrap();
    edit_path(&mut opened, SettingKey::GuideDir, folder.to_str().unwrap());

    let guide = include_str!("../../../../core/tests/fixtures/guide/datapack_too_old.toml");
    for (patch, expected, restart) in [
        ("3.28.0.0", "3.29.3.4", false),
        ("3.29.3.5", "3.29.3.5", false),
        ("3.30.0.0", "3.30.0.0", true),
    ] {
        let meta = live_meta.replace("3.29.3.4", patch);
        std::fs::write(&staged_meta, &meta).unwrap();
        std::fs::write(folder.join("act-1.toml"), guide).unwrap();
        assert_eq!(
            DataPack::load(&staged, Game::Poe1).unwrap().meta.patch,
            patch
        );

        opened.click("settings-apply");
        opened.cx.run_until_parked();
        let outcomes = opened.outcomes.take();
        let saved = std::fs::read_to_string(&path).unwrap();
        if restart {
            assert_eq!(
                outcomes,
                [ApplyResult::RestartStarted(SettingsSection::Advanced)]
            );
            assert_eq!(
                Settings::parse(&path, &saved).unwrap().paths.guide_dir,
                folder.to_str().unwrap()
            );
        } else {
            assert!(
                matches!(&outcomes[..], [ApplyResult::SaveFailed(message)] if message.contains(expected)),
                "expected rejection against {expected}, got {outcomes:?}",
            );
            assert_eq!(saved, NO_RUNNING_GAME);
        }
        assert_eq!(std::fs::read_to_string(&staged_meta).unwrap(), meta);
        assert_eq!(
            std::fs::read_to_string(live.join("meta.json")).unwrap(),
            live_meta
        );
        assert!(!home.join("datapack.prev").exists());
    }
}

#[test]
fn custom_guide_is_checked_against_live_pack_when_staged_pack_is_damaged() {
    use exile_core::datapack::DataPack;

    let source = format!("# keep existing settings\n{NO_RUNNING_GAME}");
    let (mut opened, dir, path) = open_pending_on(&source, SettingsSection::Advanced);
    let home = dir.path();
    let live = home.join("datapack");
    let staged = home.join("datapack.staged/datapack");
    let previous = home.join("datapack.prev");
    for pack in [&live, &staged, &previous] {
        write_guide_pack_fixture(pack);
    }
    let damaged = staged.join("game/gems.json");
    std::fs::write(&damaged, "{").unwrap();
    let live_patch = DataPack::load(&live, Game::Poe1).unwrap().meta.patch;
    assert!(DataPack::load(&staged, Game::Poe1).is_err());
    let before = [
        live.join("meta.json"),
        staged.join("meta.json"),
        damaged,
        previous.join("meta.json"),
    ]
    .map(|file| {
        let bytes = std::fs::read(&file).unwrap();
        (file, bytes)
    });
    let folder = home.join("custom-guide");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(
        folder.join("act-1.toml"),
        include_str!("../../../../core/tests/fixtures/guide/datapack_too_old.toml"),
    )
    .unwrap();
    edit_path(&mut opened, SettingKey::GuideDir, folder.to_str().unwrap());
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    let outcomes = opened.outcomes.take();
    assert!(
        matches!(&outcomes[..], [ApplyResult::SaveFailed(message)] if message.contains(&live_patch)),
        "expected guide rejection against the live pack, got {outcomes:?}",
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    assert!(opened.shows("settings-apply-error"));
    for (file, bytes) in before {
        assert_eq!(std::fs::read(file).unwrap(), bytes);
    }
}

#[test]
fn path_probe_waits_for_the_latest_edit_in_each_field() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    edit_path(&mut opened, SettingKey::LogFile, "?:/first.log");
    advance(&mut opened, 100);
    edit_path(&mut opened, SettingKey::GameDir, "?:/game");
    advance(&mut opened, 199);
    assert!(!opened.shows("settings-log_file-warning"));
    assert!(!opened.shows("settings-game_dir-warning"));

    edit_path(&mut opened, SettingKey::LogFile, "?:/latest.log");
    advance(&mut opened, 1);
    assert!(!opened.shows("settings-log_file-warning"));
    advance(&mut opened, 100);
    assert!(opened.shows("settings-game_dir-warning"));
    assert!(!opened.shows("settings-log_file-warning"));
    advance(&mut opened, 198);
    assert!(!opened.shows("settings-log_file-warning"));
    advance(&mut opened, 1);
    assert!(opened.shows("settings-log_file-warning"));
    assert!(opened.shows("settings-game_dir-warning"));
}

#[test]
fn clearing_and_reverting_paths_cancel_waiting_probes() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    edit_path(&mut opened, SettingKey::LogFile, "?:/cleared.log");
    edit_path(&mut opened, SettingKey::GuideDir, "?:/reverted");
    advance(&mut opened, 299);
    edit_path(&mut opened, SettingKey::LogFile, "");
    opened.click("settings-revert");
    advance(&mut opened, 300);
    assert!(!opened.shows("settings-log_file-warning"));
    assert!(!opened.shows("settings-guide_dir-warning"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn composition_transfers_focus_before_a_platform_frame() {
    assert_press_focuses_target_immediately(false);
}

#[test]
fn composition_transfers_focus_even_when_drawn_before_a_platform_frame() {
    assert_press_focuses_target_immediately(true);
}

#[test]
fn invalid_number_withdraws_unsaved_prefix_without_losing_other_edits() {
    for other in [false, true] {
        let (mut opened, _dir, path) =
            open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
        if other {
            edit_path(&mut opened, SettingKey::PasteDelayMs, "80");
        }
        edit_path(&mut opened, SettingKey::CopyWaitMs, "250");
        advance(&mut opened, 100);
        edit_path(&mut opened, SettingKey::CopyWaitMs, "2500");
        advance(&mut opened, 500);
        let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            saved.timing.copy_wait_ms,
            Settings::default().timing.copy_wait_ms
        );
        if other {
            assert_eq!(saved.timing.paste_delay_ms, 80);
        }
        let input = settings_edit_input(&mut opened, SettingKey::CopyWaitMs);
        assert_eq!(
            input.read_with(opened.cx, |input, _| input.text().to_owned()),
            "2500"
        );
        assert!(opened.shows("settings-apply-band"));
        opened.click("settings-revert");
        assert_eq!(
            input.read_with(opened.cx, |input, _| input.text().to_owned()),
            saved.timing.copy_wait_ms.to_string()
        );
    }
}

#[test]
fn typed_values_are_saved_after_a_pause_in_typing() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    edit_path(&mut opened, SettingKey::CopyWaitMs, "12");
    advance(&mut opened, 499);
    edit_path(&mut opened, SettingKey::CopyWaitMs, "120");
    advance(&mut opened, 499);
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 0);
    advance(&mut opened, 1);
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.timing.copy_wait_ms, 120);
    assert_eq!(opened.outcomes.borrow().as_slice(), [ApplyResult::Applied]);
}

#[test]
fn an_invalid_field_and_a_restart_value_do_not_hold_back_other_edits() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    edit_path(&mut opened, SettingKey::DatapackDir, "other-pack");
    edit_path(&mut opened, SettingKey::CopyWaitMs, "9999");
    opened.click("settings-paste_delay_ms-plus");
    opened.settle();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
    assert_ne!(
        saved.timing.paste_delay_ms,
        Settings::default().timing.paste_delay_ms
    );
    assert!(
        opened.shows(
            "settings-apply-summary:오류가 있는 설정은 저장하지 않았습니다. 고치면 저장됩니다"
        )
    );
}

#[test]
fn a_value_changed_outside_the_window_is_not_overwritten() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    let mut external = Settings::default();
    external.timing.paste_delay_ms = 170;
    exile_core::settings::save_settings(&path, &Settings::default(), &external, |key| {
        exile_platform::keys::resolve(key)
    })
    .unwrap();
    opened.click("settings-copy_wait_ms-plus");
    opened.click("settings-copy_wait_ms-plus");
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.timing.paste_delay_ms, 170);
    assert_eq!(
        saved.timing.copy_wait_ms,
        Settings::default().timing.copy_wait_ms + 20
    );
    assert!(opened.shows("settings-paste_delay_ms-value:170"));
}

#[test]
fn composition_updates_valid_numbers_but_hides_errors_without_saving_invalid_text() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    opened.click("settings-copy_wait_ms");
    let input = settings_edit_input(&mut opened, SettingKey::CopyWaitMs);
    input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(Some(0..3), "120", None, window, cx);
    });
    opened.settle();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        Settings::parse(&path, &saved).unwrap().timing.copy_wait_ms,
        120
    );
    input.update_in(opened.cx, |input, window, cx| {
        assert!(input.is_composing());
        input.replace_and_mark_text_in_range(None, "한", None, window, cx);
    });
    opened.settle();
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    input.update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
    opened.settle();
    assert!(opened.shows("settings-apply-band"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), saved);
}

#[test]
fn external_command_append_preserves_the_draft_and_close_warning() {
    let (mut o, _dir, path) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    o.click(CMD_INPUT);
    o.cx.simulate_input("/oos");
    std::fs::write(
        &path,
        CHAT_MACRO_SETTINGS.replace("'/dnd'", "'/dnd', '/afk'"),
    )
    .unwrap();
    o.open_section("advanced");
    o.click("settings-copy_wait_ms-plus");
    o.open_section("chat-macros");
    assert!(o.shows("settings-chat-group-1-cmd-value:/oos"));
    assert!(!o.cx.simulate_close());
    o.cx.run_until_parked();
    assert!(o.shows("settings-close-warning"));
}
