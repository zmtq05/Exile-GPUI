use exile_core::input::*;
use exile_core::settings::ParsedSettings;
use exile_core::*;
use std::path::Path;

fn fake(h: &Hotkey) -> Result<ResolvedKey, String> {
    let scan = match h.key {
        KeyName::F(2) => 0x3C,
        KeyName::F(3) => 0x3D,
        KeyName::F(4) => 0x3E,
        KeyName::F(5) => 0x3F,
        KeyName::F(6) => 0x40,
        KeyName::F(7) => 0x41,
        KeyName::F(8) => 0x42,
        KeyName::F(9) => 0x43,
        KeyName::F(10) => 0x44,
        KeyName::F(11) => 0x57,
        KeyName::F(12) => 0x58,
        KeyName::F(13) => 0x64,
        KeyName::CapsLock => 0x3A,
        KeyName::Esc => 0x01,
        KeyName::Tab => 0x0F,
        KeyName::Letter(b'Q') => 0x10,
        KeyName::Letter(b'P') => 0x19,
        KeyName::Letter(b'W') => 0x11,
        KeyName::Letter(b'C') => 0x2e,
        KeyName::Letter(b'V') => 0x2f,
        KeyName::Letter(b'F') => 0x21,
        KeyName::F(_)
        | KeyName::Letter(_)
        | KeyName::Digit(_)
        | KeyName::Space
        | KeyName::Enter
        | KeyName::Symbol(_)
        | KeyName::Numpad(_)
        | KeyName::Home
        | KeyName::End
        | KeyName::PageUp
        | KeyName::PageDown
        | KeyName::Insert
        | KeyName::Delete
        | KeyName::Up
        | KeyName::Down
        | KeyName::Left
        | KeyName::Right => return Err("no".into()),
    };
    Ok(ResolvedKey {
        vk: 0,
        scan,
        extended: false,
        modifiers: h.modifiers.0,
    })
}

#[test]
fn rune_ninja_alt_omni() {
    let mut s = Settings::default();
    s.rune_ninja.enabled = true;
    s.rune_ninja.troubleshoot = true;
    let slot = |s: &Settings| build_tables(s, fake).unwrap()[0].get(0x3a, Modifiers::ALT);
    assert_eq!(slot(&s).unwrap().action, ActionKey::Omni);
    assert!(!ActionKey::RuneNinjaDebug.enabled(&s));
    s.game = exile_core::game::Game::Poe2;
    assert!(ActionKey::RuneNinjaDebug.enabled(&s));
    assert_eq!(
        slot(&s),
        Some(Binding {
            action: ActionKey::RuneNinjaDebug,
            consume: true,
            kind: BindingKind::PressRelease
        })
    );
    s.rune_ninja.troubleshoot = false;
    assert_eq!(slot(&s).unwrap().action, ActionKey::Omni);
    s.rune_ninja.troubleshoot = true;
    s.hotkeys.universal = Some(Hotkey {
        modifiers: Modifiers(Modifiers::ALT),
        key: KeyName::CapsLock,
    });
    assert_eq!(slot(&s).unwrap().action, ActionKey::Universal);

    s.hotkeys.guide_hint = None;
    s.hotkeys.guide_next = s.hotkeys.omni;
    for (key, scan) in [(KeyName::Tab, 0x0F), (KeyName::F(4), 0x3E)] {
        s.hotkeys.omni.key = key;
        let [default, _, _] = build_tables(&s, fake).unwrap();
        assert_eq!(default.get(scan, 0).unwrap().action, ActionKey::Omni);
        assert_eq!(default.get(scan, Modifiers::ALT), None, "{key:?}");
    }
}

#[test]
fn omni_answers_while_shift_ctrl_or_alt_is_held() {
    for game in [game::Game::Poe1, game::Game::Poe2] {
        let settings = Settings {
            game,
            ..Settings::default()
        };
        for table in build_tables(&settings, fake).unwrap() {
            let omni = table.get(0x3a, 0);
            assert_eq!(omni.unwrap().action, ActionKey::Omni);
            for held in 1..Modifiers::WIN {
                assert_eq!(table.get(0x3a, held), omni, "{game:?} {held}");
            }
            assert_eq!(table.get(0x3a, Modifiers::WIN), None);
        }
    }
}

#[test]
fn implicit_omni_preserves_game_copy_paste_and_search() {
    for game in [game::Game::Poe1, game::Game::Poe2] {
        for letter in *b"VCF" {
            let mut settings = Settings {
                game,
                ..Settings::default()
            };
            settings.hotkeys.omni = Hotkey {
                modifiers: Modifiers(0),
                key: KeyName::Letter(letter),
            };
            let scan = fake(&settings.hotkeys.omni).unwrap().index();
            for table in build_tables(&settings, fake).unwrap() {
                assert_eq!(table.get(scan, Modifiers::CTRL), None, "{game:?} {letter}");
                assert_eq!(table.get(scan, 0).unwrap().action, ActionKey::Omni);
                assert_eq!(table.get(scan, Modifiers::SHIFT), table.get(scan, 0));
            }
            settings.hotkeys.omni.modifiers = Modifiers(Modifiers::CTRL);
            assert_eq!(
                build_tables(&settings, fake).unwrap()[0]
                    .get(scan, Modifiers::CTRL)
                    .unwrap()
                    .action,
                ActionKey::Omni
            );
        }
    }
}

#[test]
fn held_modifiers_never_take_another_shortcut_or_a_windows_one_for_omni() {
    let mut settings = Settings::default();
    settings.hotkeys.universal = Some(Hotkey {
        modifiers: Modifiers(Modifiers::SHIFT),
        key: KeyName::CapsLock,
    });
    let action = |settings: &Settings, scan, held| {
        build_tables(settings, fake).unwrap()[0]
            .get(scan, held)
            .map(|binding| binding.action)
    };
    assert_eq!(
        action(&settings, 0x3a, Modifiers::SHIFT),
        Some(ActionKey::Universal)
    );
    assert_eq!(
        action(&settings, 0x3a, Modifiers::CTRL),
        Some(ActionKey::Omni)
    );

    // Alt+F4와 Alt+Tab은 Windows가 쓴다.
    settings.hotkeys.guide_next = settings.hotkeys.omni;
    settings.hotkeys.omni = Hotkey {
        modifiers: Modifiers(0),
        key: KeyName::F(4),
    };
    assert_eq!(action(&settings, 0x3e, 0), Some(ActionKey::Omni));
    assert_eq!(action(&settings, 0x3e, Modifiers::ALT), None);
}

#[test]
fn held_modifiers_leave_the_games_own_keys_to_the_game() {
    let caps = |modifiers| Hotkey {
        modifiers: Modifiers(modifiers),
        key: KeyName::CapsLock,
    };
    for game in [game::Game::Poe1, game::Game::Poe2] {
        let mut settings = Settings {
            game,
            ..Settings::default()
        };
        settings.hotkeys.game_passive_tree = caps(Modifiers::CTRL);
        settings.hotkeys.portal_reminder = Some(caps(Modifiers::ALT));
        for table in build_tables(&settings, fake).unwrap() {
            for held in [Modifiers::CTRL, Modifiers::ALT] {
                let taken = table.get(0x3a, held).is_some_and(|binding| binding.consume);
                assert!(!taken, "{game:?} {held}");
            }
            let omni = table.get(0x3a, Modifiers::SHIFT).unwrap();
            assert_eq!(omni.action, ActionKey::Omni);
        }
    }
}

#[test]
fn held_modifiers_leave_keys_read_from_the_game_even_when_the_app_does_not_use_them() {
    let ctrl_caps = Hotkey {
        modifiers: Modifiers(Modifiers::CTRL),
        key: KeyName::CapsLock,
    };
    let keys = game_config::GameKeys {
        portal: Some(ctrl_caps),
        passive_tree: None,
    };
    // 포털 알림 키를 따로 정하면 게임에서 읽은 포털 키는 앱이 쓰지 않는다.
    let mut own_portal = Settings::default();
    own_portal.hotkeys.portal_reminder = Some(Hotkey::parse("F13").unwrap());
    // 퀵메뉴 키와 겹친 게임 키는 빠지고, 퀵메뉴 키는 기본 모드에만 있다.
    let mut clash = Settings::default();
    clash.hotkeys.menu_widget = Some(ctrl_caps);
    for (settings, used) in [
        (own_portal, keys),
        (clash, game_config::GameKeys::default()),
    ] {
        let (found, tables) =
            build_tables_with_game_key_fallback(&settings, keys, fake, |_| {}).unwrap();
        assert_eq!(found, used);
        for table in tables {
            let action = |held| table.get(0x3a, held).map(|binding| binding.action);
            assert_ne!(action(Modifiers::CTRL), Some(ActionKey::Omni), "{used:?}");
            assert_eq!(action(Modifiers::SHIFT), Some(ActionKey::Omni));
        }
    }
}

#[test]
fn a_win_omni_answers_only_to_the_set_combination() {
    let mut settings = Settings::default();
    settings.hotkeys.omni.modifiers = Modifiers(Modifiers::WIN);
    for table in build_tables(&settings, fake).unwrap() {
        let omni = table.get(0x3a, Modifiers::WIN).unwrap();
        assert_eq!(omni.action, ActionKey::Omni);
        assert_eq!(table.get(0x3a, Modifiers::WIN | Modifiers::SHIFT), None);
    }
}

#[test]
fn default_table_has_f3_f4() {
    let t = build_tables(&Settings::default(), fake).unwrap();
    let b = t[Mode::Default as usize].get(0x3E, 0).unwrap();
    assert_eq!(
        (b.action, b.consume, b.kind),
        (ActionKey::GuideNext, true, BindingKind::ShortLong)
    );
    assert_eq!(
        t[Mode::Default as usize].get(0x3D, 0).unwrap().action,
        ActionKey::GuidePrev
    );
}

#[test]
fn modifiers_must_match_exactly() {
    let t = build_tables(&Settings::default(), fake).unwrap();
    assert_eq!(t[0].get(0x3E, Modifiers::CTRL), None);
}

#[test]
fn guide_hint_consumes_tab_and_conflicts_with_other_shortcuts() {
    let mut settings = Settings::default();
    let tables = build_tables(&settings, fake).unwrap();
    assert_eq!(
        tables[0].get(0x0F, 0),
        Some(Binding {
            action: ActionKey::GuideHint,
            consume: true,
            kind: BindingKind::HoldTap,
        })
    );
    settings.hotkeys.toggle_guide = settings.hotkeys.guide_hint;
    assert!(matches!(
        build_tables(&settings, fake),
        Err(BindingError::Conflict {
            first: "guide_hint",
            second: "toggle_guide",
        })
    ));
}

#[test]
fn hold_key_stays_bound_without_the_guide_while_any_held_window_is_on() {
    let tab = |settings: &Settings| {
        build_tables(settings, fake).unwrap()[0]
            .get(0x0F, 0)
            .map(|binding| binding.action)
    };
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    assert_eq!(tab(&settings), Some(ActionKey::GuideHint));

    settings.hold_view.notepad = false;
    settings.hold_view.map_info = false;
    settings.hold_view.map_tracker = false;
    assert_eq!(tab(&settings), Some(ActionKey::GuideHint));
    settings.qol.alarm_enabled = false;
    assert_eq!(tab(&settings), None, "끈 기능의 창은 키를 잡지 않습니다");

    settings.guide.enabled = true;
    assert_eq!(tab(&settings), Some(ActionKey::GuideHint));
    settings.hold_view.guide_hint = false;
    settings.hold_view.zone_layout = false;
    settings.hold_view.faded_guide = false;
    assert_eq!(
        tab(&settings),
        None,
        "퀵뷰 창을 모두 끄면 키를 잡지 않습니다"
    );
}

#[test]
fn omitted_hint_shortcut_preserves_the_existing_tab_binding() {
    let path = Path::new("settings.toml");
    let old = "[hotkeys]\ntoggle_guide = 'tab'\n";
    let ParsedSettings {
        settings,
        hint_warning: warning,
        ..
    } = Settings::parse_reporting(path, old).unwrap();
    assert_eq!(
        warning,
        Some("기존 Tab 단축키를 유지하기 위해 퀵뷰 키를 배정하지 않았습니다")
    );
    assert_eq!(settings.hotkeys.guide_hint, None);
    assert_eq!(settings.hotkeys.zone_layout, None);

    let layout_kept = format!("{old}zone_layout = 'F2'\n");
    let ParsedSettings {
        settings: kept,
        hint_warning: warning,
        ..
    } = Settings::parse_reporting(path, &layout_kept).unwrap();
    assert_eq!(
        warning,
        Some("기존 Tab 단축키를 유지하기 위해 퀵뷰 키를 배정하지 않았습니다")
    );
    assert_eq!(kept.hotkeys.guide_hint, None);
    assert_eq!(
        build_tables(&kept, fake).unwrap()[0]
            .get(0x3C, 0)
            .unwrap()
            .action,
        ActionKey::ZoneLayout
    );
    let tables = build_tables(&settings, fake).unwrap();
    assert_eq!(
        tables[0].get(0x0F, 0).unwrap().action,
        ActionKey::ToggleGuide
    );

    let explicit = format!("{old}guide_hint = 'Tab'\n");
    let ParsedSettings {
        settings,
        hint_warning: warning,
        ..
    } = Settings::parse_reporting(path, &explicit).unwrap();
    assert!(warning.is_none());
    assert!(matches!(
        build_tables(&settings, fake),
        Err(BindingError::Conflict {
            first: "guide_hint",
            second: "toggle_guide",
        })
    ));

    let disabled = "[hotkeys]\nguide_hint = ''\n";
    let ParsedSettings {
        settings,
        hint_warning: warning,
        ..
    } = Settings::parse_reporting(path, disabled).unwrap();
    assert!(warning.is_none());
    assert!(
        build_tables(&settings, fake).unwrap()[0]
            .get(0x0F, 0)
            .is_none()
    );
}

#[test]
fn legacy_disabled_guide_keeps_shortcuts_after_hold_view_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "[hotkeys]\nguide_hint = 'Tab'\nzone_layout = 'Tab'\ntoggle_settings = 'Tab'\n\
                  [guide]\nenabled = false\n";
    std::fs::write(&path, source).unwrap();
    let check = |settings: &Settings| {
        let (_, tables) = build_tables_with_game_key_fallback(
            settings,
            game_config::GameKeys::default(),
            fake,
            |_| {},
        )
        .unwrap();
        assert_eq!(
            tables[0].get(0x0f, 0).unwrap().action,
            ActionKey::ToggleSettings
        );
        assert_eq!(tables[0].get(0x3a, 0).unwrap().action, ActionKey::Omni);
    };
    let parsed = Settings::parse_reporting(&path, source).unwrap();
    check(&parsed.settings);
    assert!(parsed.hint_warning.is_some());
    assert_eq!(parsed.settings.hotkeys.zone_layout, None);
    assert!(parsed.settings.hold_view.zone_layout);

    let live = parsed.settings.live_settings();
    let mut next = live.clone();
    next.ui.font_size += 1;
    save_live_settings(&path, &live, &next).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().starts_with(source));

    let mut pending = parsed.settings.clone();
    pending.hold_view.notepad = false;
    save_settings(&path, &parsed.settings, &pending, fake).unwrap();
    let saved = Settings::parse_reporting(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    check(&saved.settings);
    pending.ui = next.ui;
    assert_eq!(saved.settings, pending);
    assert!(saved.hint_warning.is_none());

    let modern =
        Settings::parse(&path, &format!("{source}[hold_view]\nnotepad = false\n")).unwrap();
    assert!(matches!(
        build_tables(&modern, fake),
        Err(BindingError::Conflict {
            first: "guide_hint",
            second: "toggle_settings",
        })
    ));
}

#[test]
fn disabling_a_chat_group_does_not_reassign_its_key_to_the_legacy_hint() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "[hotkeys]\nguide_hint = 'F5'\n[guide]\nenabled = false\n\
                  [chat_macros]\ngroups = [{ name = '이동', key = 'F5', commands = ['/hideout'] }]\n";
    std::fs::write(&path, source).unwrap();
    let base = Settings::parse(&path, source).unwrap();
    assert!(base.hotkeys.guide_hint.is_none());
    let mut pending = base.clone();
    pending.chat_macros.enabled = false;
    let saved = save_settings(&path, &base, &pending, fake).unwrap();
    assert!(
        build_tables(&saved, fake).unwrap()[0]
            .get(0x3f, 0)
            .is_none()
    );
}

#[test]
fn legacy_hint_yields_to_wheel_exit_but_keeps_free_keys() {
    for (key, scan, modifiers, action) in [
        ("Esc", 0x01, 0, ActionKey::WheelExit),
        ("Ctrl+Esc", 0x01, Modifiers::CTRL, ActionKey::GuideHint),
        ("F5", 0x3f, 0, ActionKey::GuideHint),
    ] {
        let tables = configured_tables(&format!(
            "[hotkeys]\nguide_hint = '{key}'\n[guide]\nenabled = false\n"
        ))
        .unwrap();
        let wheel = &tables[Mode::Wheel as usize];
        assert_eq!(wheel.get(scan, modifiers).unwrap().action, action);
    }
}

#[test]
fn same_combo_twice_is_conflict() {
    let mut s = Settings::default();
    s.hotkeys.guide_prev = Hotkey::parse("F4").unwrap();
    assert!(matches!(
        build_tables(&s, fake),
        Err(BindingError::Conflict {
            first: "guide_prev",
            second: "guide_next"
        })
    ));
}

#[test]
fn extended_index() {
    assert_eq!(
        ResolvedKey {
            vk: 0,
            scan: 0x1D,
            extended: true,
            modifiers: 0
        }
        .index(),
        0x11D
    );
}

#[test]
fn omni_bound_press_release_in_all_tables() {
    let tables = build_tables(&Settings::default(), fake).unwrap();
    for table in &tables {
        assert_eq!(
            table.get(0x3A, 0),
            Some(Binding {
                action: ActionKey::Omni,
                consume: true,
                kind: BindingKind::PressRelease
            })
        );
    }
}

#[test]
fn universal_bound_only_when_set() {
    let mut settings = Settings::default();
    for table in &build_tables(&settings, fake).unwrap() {
        assert_eq!(table.get(0x3C, 0), None);
    }
    settings.hotkeys.universal = Some(Hotkey::parse("Ctrl+F2").unwrap());
    for table in &build_tables(&settings, fake).unwrap() {
        assert_eq!(
            table.get(0x3C, Modifiers::CTRL),
            Some(Binding {
                action: ActionKey::Universal,
                consume: true,
                kind: BindingKind::PressRelease
            })
        );
        assert_eq!(table.get(0x3C, 0), None);
    }
}

#[test]
fn wheel_table_adds_esc_exit() {
    let tables = build_tables(&Settings::default(), fake).unwrap();
    assert_eq!(tables[Mode::Default as usize].get(0x01, 0), None);
    assert_eq!(
        tables[Mode::Wheel as usize].get(0x01, 0),
        Some(Binding {
            action: ActionKey::WheelExit,
            consume: true,
            kind: BindingKind::PressRelease
        })
    );
    assert_eq!(
        tables[Mode::Wheel as usize].get(0x01, Modifiers::CTRL),
        None
    );
}

#[test]
fn tree_table_adds_tree_keys_only_in_tree_mode() {
    let [default, tree, wheel] = build_tables(&Settings::default(), fake).unwrap();
    for (scan, action) in [
        (0x10, ActionKey::TreePrev),
        (0x12, ActionKey::TreeNext),
        (0x11, ActionKey::TreeOverview),
        (0x02, ActionKey::TreeAscendancy(1)),
        (0x03, ActionKey::TreeAscendancy(2)),
        (0x04, ActionKey::TreeAscendancy(3)),
        (0x05, ActionKey::TreeAscendancy(4)),
    ] {
        assert_eq!(default.get(scan, 0), None);
        assert_eq!(
            tree.get(scan, 0),
            Some(Binding {
                action,
                consume: true,
                kind: BindingKind::PressRelease,
            })
        );
        assert_eq!(wheel.get(scan, 0), None);
    }
}

#[test]
fn tree_close_keys_are_observed() {
    let close = Some(Binding {
        action: ActionKey::TreeClose,
        consume: false,
        kind: BindingKind::Observe,
    });
    let [_, tree, _] = build_tables(&Settings::default(), fake).unwrap();
    assert_eq!(tree.get(0x01, 0), close);
    assert_eq!(tree.get(0x19, 0), close);

    let [_, tree, _] = configured_tables("[hotkeys]\ngame_passive_tree = 'Ctrl+F2'\n").unwrap();
    assert_eq!(tree.get(0x01, 0), close);
    assert_eq!(tree.get(0x3C, Modifiers::CTRL), close);
    assert_eq!(tree.get(0x19, 0), None);

    let [_, tree, _] = configured_tables("[hotkeys]\ngame_passive_tree = 'Esc'\n").unwrap();
    assert_eq!(tree.get(0x01, 0), close);
}

#[test]
fn tree_overview_yields_w_to_settings_that_already_use_it() {
    for (text, scan, action) in [
        ("[hotkeys]\nomni = 'W'\n", 0x11, ActionKey::Omni),
        (
            "[hotkeys]\ngame_passive_tree = 'W'\n",
            0x11,
            ActionKey::TreeClose,
        ),
    ] {
        let [_, tree, _] = configured_tables(text).unwrap();
        assert_eq!(tree.get(scan, 0).map(|b| b.action), Some(action), "{text}");
    }
}

#[test]
fn alt_is_observed_tree_hide() {
    let [default, tree, wheel] = build_tables(&Settings::default(), fake).unwrap();
    for scan in [0x38, 0x138] {
        assert_eq!(default.get(scan, 0), None);
        assert_eq!(
            tree.get(scan, 0),
            Some(Binding {
                action: ActionKey::TreeHide,
                consume: false,
                kind: BindingKind::Observe,
            })
        );
        assert_eq!(wheel.get(scan, 0), None);
    }
}

#[test]
fn hotkey_on_tree_key_conflicts() {
    assert_eq!(
        configured_tables("[hotkeys]\ntoggle_debug = 'Q'\n").err(),
        Some(BindingError::Conflict {
            first: "toggle_debug",
            second: "tree_q",
        })
    );
}

#[test]
fn poe1_tree_key_only_overrides_the_shared_shortcut_in_tree_mode() {
    let mut settings = Settings::default();
    settings.hotkeys.omni = Hotkey::parse("Q").unwrap();
    let keys = game_config::GameKeys {
        passive_tree: Some(Hotkey::parse("F2").unwrap()),
        portal: None,
    };
    let [default, tree, wheel] = build_tables_with_game_keys(&settings, keys, fake).unwrap();
    assert_eq!(default.get(0x10, 0).unwrap().action, ActionKey::Omni);
    assert_eq!(wheel.get(0x10, 0), default.get(0x10, 0));
    assert_eq!(tree.get(0x10, 0).unwrap().action, ActionKey::TreePrev);
    assert_eq!(tree.get(0x3C, 0).unwrap().action, ActionKey::TreeClose);
    assert_eq!(default.get(0x3D, 0).unwrap().action, ActionKey::GuidePrev);
    assert_eq!(default.get(0x3E, 0).unwrap().action, ActionKey::GuideNext);

    settings.hotkeys.universal = Some(settings.hotkeys.omni);
    assert_eq!(
        build_tables_with_game_keys(&settings, keys, fake).err(),
        Some(BindingError::Conflict {
            first: "omni",
            second: "universal",
        })
    );
}

#[test]
fn shared_passive_tree_key_keeps_poe1_shortcuts_working() {
    let mut settings = Settings::default();
    settings.hotkeys.omni = Hotkey::parse("P").unwrap();
    assert!(matches!(
        build_tables(&settings, fake),
        Err(BindingError::Conflict {
            first: "omni",
            second: "game_passive_tree",
        })
    ));
    for passive_tree in [
        Some(settings.hotkeys.omni),
        None,
        Some(settings.hotkeys.guide_prev),
    ] {
        let keys = game_config::GameKeys {
            passive_tree,
            portal: None,
        };
        let (_, [default, tree, wheel]) =
            build_tables_with_game_key_fallback(&settings, keys, fake, |_| {}).unwrap();
        assert_eq!(default.get(0x19, 0).unwrap().action, ActionKey::Omni);
        assert_eq!(wheel.get(0x19, 0), default.get(0x19, 0));
        assert_eq!(
            tree.get(0x19, 0),
            Some(Binding {
                action: ActionKey::TreeClose,
                consume: false,
                kind: BindingKind::Observe,
            })
        );
        assert_eq!(default.get(0x3D, 0).unwrap().action, ActionKey::GuidePrev);
        assert_eq!(default.get(0x3E, 0).unwrap().action, ActionKey::GuideNext);
    }
}

#[test]
fn menu_widget_key_is_bound_only_in_the_default_mode() {
    let [default, tree, wheel] = configured_tables("[hotkeys]\nmenu_widget = 'Q'\n").unwrap();
    assert_eq!(
        default.get(0x10, 0),
        Some(Binding {
            action: ActionKey::MenuWidget,
            consume: true,
            kind: BindingKind::PressRelease,
        })
    );
    assert_eq!(
        tree.get(0x10, 0).map(|b| b.action),
        Some(ActionKey::TreePrev)
    );
    assert_eq!(wheel.get(0x10, 0), None);
    assert_eq!(
        configured_tables("[hotkeys]\nmenu_widget = 'F4'\n").err(),
        Some(BindingError::Conflict {
            first: "guide_next",
            second: "menu_widget",
        })
    );
}

#[test]
fn modified_tree_keys_are_not_bound() {
    for text in ["", "[hotkeys]\ntoggle_debug = 'Ctrl+Q'\n"] {
        let [default, tree, _] = configured_tables(text).unwrap();
        assert_eq!(
            tree.get(0x10, Modifiers::CTRL),
            default.get(0x10, Modifiers::CTRL)
        );
    }
}

#[test]
fn universal_conflict_with_guide_next_reported() {
    let mut settings = Settings::default();
    settings.hotkeys.universal = Some(Hotkey::parse("F4").unwrap());
    assert!(matches!(
        build_tables(&settings, fake),
        Err(BindingError::Conflict {
            first: "guide_next",
            second: "universal"
        })
    ));
}

#[test]
fn esc_as_universal_conflicts_in_wheel_table() {
    let mut settings = Settings::default();
    settings.hotkeys.universal = Some(Hotkey::parse("Esc").unwrap());
    assert!(matches!(
        build_tables(&settings, fake),
        Err(BindingError::Conflict {
            first: "universal",
            second: "wheel_exit"
        })
    ));
}

#[test]
fn omni_conflict_with_guide_prev_reported() {
    let mut settings = Settings::default();
    settings.hotkeys.omni = Hotkey::parse("F3").unwrap();
    assert!(matches!(
        build_tables(&settings, fake),
        Err(BindingError::Conflict {
            first: "guide_prev",
            second: "omni"
        })
    ));
}

fn configured_tables(text: &str) -> Result<[Bindings; 3], BindingError> {
    let settings = Settings::parse(Path::new("settings.toml"), text).unwrap();
    build_tables(&settings, fake)
}

#[test]
fn window_toggles_bind_with_exact_modifiers_in_every_mode() {
    let tables = configured_tables(
        r#"[hotkeys]
universal = "F2"
toggle_guide = "Ctrl+F2"
toggle_guide_select = "Shift+F3"
toggle_settings = "Alt+F4"
toggle_debug = "Win+CapsLock"
toggle_cheatsheet = "Alt+F2"
toggle_map_tracker = "Win+F2"
"#,
    )
    .unwrap();
    for table in &tables {
        for (scan, modifiers, action) in [
            (0x3C, Modifiers::CTRL, ActionKey::ToggleGuide),
            (0x3D, Modifiers::SHIFT, ActionKey::ToggleGuideSelect),
            (0x3E, Modifiers::ALT, ActionKey::ToggleSettings),
            (0x3A, Modifiers::WIN, ActionKey::ToggleDebug),
            (0x3C, Modifiers::ALT, ActionKey::ToggleCheatSheet),
            (0x3C, Modifiers::WIN, ActionKey::ToggleMapTracker),
        ] {
            assert_eq!(
                table.get(scan, modifiers),
                Some(Binding {
                    action,
                    consume: true,
                    kind: BindingKind::PressRelease,
                })
            );
            assert_eq!(
                table.get(scan, modifiers | Modifiers::CTRL | Modifiers::SHIFT),
                None
            );
        }
    }
}

#[test]
fn missing_and_blank_window_toggles_do_not_bind() {
    for text in [
        "",
        "[hotkeys]\ntoggle_guide = ''\ntoggle_guide_select = ''\ntoggle_settings = ''\ntoggle_debug = ''\ntoggle_cheatsheet = ''\ntoggle_map_tracker = ''\n",
    ] {
        for table in &configured_tables(text).unwrap() {
            for scan in 0..512 {
                for modifiers in 0..16 {
                    assert!(
                        !matches!(
                            table.get(scan, modifiers).map(|binding| binding.action),
                            Some(
                                ActionKey::ToggleGuide
                                    | ActionKey::ToggleGuideSelect
                                    | ActionKey::ToggleSettings
                                    | ActionKey::ToggleDebug
                                    | ActionKey::ToggleCheatSheet
                                    | ActionKey::ToggleMapTracker
                            )
                        ),
                        "scan={scan} modifiers={modifiers}"
                    );
                }
            }
        }
    }
}

#[test]
fn window_toggle_conflicts_report_both_settings() {
    for (text, first, second) in [
        (
            "[hotkeys]\ntoggle_guide = 'F3'\n",
            "guide_prev",
            "toggle_guide",
        ),
        (
            "[hotkeys]\ntoggle_guide_select = 'Ctrl+F2'\ntoggle_settings = 'ctrl+f2'\n",
            "toggle_guide_select",
            "toggle_settings",
        ),
        (
            "[hotkeys]\ntoggle_debug = 'Esc'\n",
            "toggle_debug",
            "wheel_exit",
        ),
        (
            "[hotkeys]\ntoggle_cheatsheet = 'F4'\n",
            "guide_next",
            "toggle_cheatsheet",
        ),
        (
            "[hotkeys]\ntoggle_cheatsheet = 'Alt+F2'\ntoggle_map_tracker = 'alt+f2'\n",
            "toggle_cheatsheet",
            "toggle_map_tracker",
        ),
    ] {
        assert_eq!(
            configured_tables(text).err(),
            Some(BindingError::Conflict { first, second })
        );
    }
}

#[test]
fn exact_modifier_masks_preserve_guide_machine_kinds() {
    for mask in 0..16 {
        let mut settings = Settings::default();
        settings.hotkeys.guide_next.modifiers.0 = mask;
        settings.hotkeys.guide_hint.as_mut().unwrap().modifiers.0 = mask ^ 15;
        let tables = build_tables(&settings, fake).unwrap();
        let table = &tables[Mode::Default as usize];
        for (scan, expected, action, kind) in [
            (0x3e, mask, ActionKey::GuideNext, BindingKind::ShortLong),
            (0x0f, mask ^ 15, ActionKey::GuideHint, BindingKind::HoldTap),
        ] {
            for observed in 0..16 {
                assert_eq!(
                    table.get(scan, observed),
                    (observed == expected).then_some(Binding {
                        action,
                        kind,
                        consume: true
                    }),
                    "step={mask} scan={scan:#x} modifiers={observed:#x}"
                );
            }
        }
    }
}

#[test]
fn map_info_recall_binds_for_both_games_with_map_info_enabled() {
    let mut settings = Settings::default();
    settings.hotkeys.map_info_recall = Some(Hotkey::parse("F2").unwrap());
    let recall = |settings: &Settings| {
        build_tables(settings, fake).unwrap()[Mode::Default as usize]
            .get(0x3C, 0)
            .map(|binding| (binding.action, binding.kind))
    };
    assert_eq!(
        recall(&settings),
        Some((ActionKey::MapInfoRecall, BindingKind::PressRelease))
    );
    settings.game = exile_core::game::Game::Poe2;
    assert_eq!(
        recall(&settings),
        Some((ActionKey::MapInfoRecall, BindingKind::PressRelease)),
        "PoE2 경로석도 지도 보고서를 만든다"
    );
    settings.map_info.enabled = false;
    assert_eq!(recall(&settings), None);
}

/// 훅이 이미 보낸 입력은 그룹을 고친 뒤에 도착할 수 있다.
#[test]
fn a_late_chat_key_never_runs_another_groups_command() {
    use exile_core::chat_macros::ChatGroup;

    let group = |name: &str, key: &str, command: &str| ChatGroup {
        name: name.into(),
        key: Some(Hotkey::parse(key).unwrap()),
        commands: vec![command.into()],
        ..Default::default()
    };
    let mut settings = Settings::default();
    settings.chat_macros.groups = vec![group("a", "F5", "/hideout"), group("b", "F6", "/exit")];
    let pressed = ActionKey::ChatMacro(settings.chat_macros.id(0).unwrap());
    assert!(pressed.enabled(&settings));

    let mut swapped = settings.clone();
    swapped.chat_macros.groups.swap(0, 1);
    assert!(!pressed.enabled(&swapped));
    let mut removed = settings.clone();
    removed.chat_macros.groups.remove(0);
    assert!(!pressed.enabled(&removed));
    let mut edited = settings.clone();
    edited.chat_macros.groups[0].commands = vec!["/exit".into()];
    assert!(!pressed.enabled(&edited));

    // 되돌리면 누를 때와 같은 명령이다.
    swapped.chat_macros.groups.swap(0, 1);
    assert!(pressed.enabled(&swapped));
}

#[test]
fn rejected_tree_key_still_suppresses_chat_macro() {
    let mut settings = Settings::default();
    let passive_tree = Some(Hotkey::parse("Q").unwrap());
    settings.chat_macros.groups[0].key = passive_tree;
    for portal in [None, Some(Hotkey::parse("F6").unwrap())] {
        let keys = game_config::GameKeys {
            passive_tree,
            portal,
        };
        let (used, [default, tree, wheel]) =
            build_tables_with_game_key_fallback(&settings, keys, fake, |_| {}).unwrap();
        assert_eq!(used.passive_tree, None);
        assert_eq!(used.portal, portal);
        assert_eq!(default.get(0x10, 0), None);
        assert_eq!(wheel.get(0x10, 0), None);
        assert_eq!(tree.get(0x10, 0).unwrap().action, ActionKey::TreePrev);
        assert_eq!(tree.get(0x19, 0).unwrap().action, ActionKey::TreeClose);
    }
}

#[test]
fn chat_groups_without_available_commands_leave_keys_unbound() {
    use exile_core::game::Game::{Poe1, Poe2};

    let keys = game_config::GameKeys::default();
    let mut settings = Settings::default();
    settings.chat_macros.groups[0].key = Some(Hotkey::parse("F6").unwrap());
    for (game, commands, bound) in [
        (Poe1, vec![], false),
        (Poe2, vec![], false),
        (Poe1, vec!["/heist".into()], true),
        (Poe2, vec!["/heist".into()], false),
        (Poe2, vec!["/heist".into(), "/guild".into()], true),
    ] {
        settings.game = game;
        settings.chat_macros.groups[0].commands = commands;
        let expected = bound.then(|| Binding {
            action: ActionKey::ChatMacro(settings.chat_macros.id(0).unwrap()),
            consume: true,
            kind: BindingKind::ShortLong,
        });
        for table in build_tables_with_game_keys(&settings, keys, fake).unwrap() {
            assert_eq!(table.get(0x40, 0), expected, "{game:?}");
        }
    }
}

#[test]
fn chat_macro_groups_bind_zero_one_and_nine_detect_duplicates_and_yield_to_game_keys() {
    use exile_core::chat_macros::ChatGroup;
    use exile_core::game_config::GameKeys;

    let mut settings = Settings::default();
    settings.chat_macros.groups.clear();
    let tables = build_tables(&settings, fake).unwrap();
    assert!(
        !tables[0]
            .assigned()
            .any(|b| matches!(b.action, ActionKey::ChatMacro(_)))
    );

    let one = Settings::default();
    let tables = build_tables(&one, fake).unwrap();
    assert_eq!(
        tables[0].get(0x3F, 0),
        Some(Binding {
            action: ActionKey::ChatMacro(one.chat_macros.id(0).unwrap()),
            consume: true,
            kind: BindingKind::ShortLong,
        })
    );

    let keys = ["F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13"];
    let mut nine = Settings::default();
    nine.chat_macros.groups = keys
        .iter()
        .enumerate()
        .map(|(i, k)| ChatGroup {
            name: format!("그룹 {i}"),
            key: Some(Hotkey::parse(k).unwrap()),
            commands: vec![format!("/cmd{i}")],
            ..Default::default()
        })
        .collect();
    let tables = build_tables(&nine, fake).unwrap();
    for (i, k) in keys.iter().enumerate() {
        let resolved = fake(&Hotkey::parse(k).unwrap()).unwrap();
        assert_eq!(
            tables[0].get(resolved.index(), 0),
            Some(Binding {
                action: ActionKey::ChatMacro(nine.chat_macros.id(i).unwrap()),
                consume: true,
                kind: BindingKind::ShortLong,
            })
        );
    }

    let mut dup = nine.clone();
    dup.chat_macros.groups[1].key = dup.chat_macros.groups[0].key;
    assert_eq!(
        build_tables(&dup, fake).err(),
        Some(BindingError::Conflict {
            first: "chat_group_0",
            second: "chat_group_1",
        })
    );
    let errors = validate(&dup, None, fake);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key, Some(SettingKey::ChatMacroGroups));
    assert!(errors[0].message.contains("그룹 0"));
    assert!(errors[0].message.contains("그룹 1"));
    dup.chat_macros.groups[1].commands.clear();
    assert_eq!(validate(&dup, None, fake), errors);

    let game_keys = GameKeys {
        portal: Some(Hotkey::parse("F5").unwrap()),
        passive_tree: Some(Hotkey::parse("F9").unwrap()),
    };
    let tables = build_tables_with_game_keys(&nine, game_keys, fake).unwrap();
    let f5 = fake(&Hotkey::parse("F5").unwrap()).unwrap();
    let f6 = fake(&Hotkey::parse("F6").unwrap()).unwrap();
    let f9 = fake(&Hotkey::parse("F9").unwrap()).unwrap();
    assert_eq!(
        tables[Mode::Default as usize]
            .get(f5.index(), 0)
            .map(|b| b.action),
        Some(ActionKey::PortalReminder)
    );
    assert_eq!(
        tables[Mode::Default as usize]
            .get(f6.index(), 0)
            .map(|b| b.action),
        Some(ActionKey::ChatMacro(nine.chat_macros.id(1).unwrap()))
    );
    assert_eq!(tables[Mode::Default as usize].get(f9.index(), 0), None);
    assert_eq!(
        tables[Mode::Tree as usize]
            .get(f9.index(), 0)
            .map(|b| b.action),
        Some(ActionKey::TreeClose)
    );
}

#[test]
fn portal_reminder_observes_the_game_portal_key_only_outside_tree_and_wheel() {
    let mut settings = Settings::default();
    settings.hotkeys.portal_reminder = Some(Hotkey::parse("Q").unwrap());
    let observed = Some(Binding {
        action: ActionKey::PortalReminder,
        consume: false,
        kind: BindingKind::Observe,
    });
    for game in [exile_core::game::Game::Poe2, exile_core::game::Game::Poe1] {
        settings.game = game;
        let tables =
            build_tables(&settings, fake).unwrap_or_else(|error| panic!("{game:?}: {error:?}"));
        assert_eq!(tables[Mode::Default as usize].get(0x10, 0), observed);
        assert_eq!(tables[Mode::Wheel as usize].get(0x10, 0), None);
    }
    let tables = build_tables(&settings, fake).unwrap();
    assert_eq!(
        tables[Mode::Tree as usize]
            .get(0x10, 0)
            .map(|binding| binding.action),
        Some(ActionKey::TreePrev),
        "PoE2에서 저장한 Q를 PoE1이 읽어도 트리의 Q는 그대로다"
    );
    settings.map_tracker.enabled = false;
    let tables = build_tables(&settings, fake).unwrap();
    assert_eq!(tables[Mode::Default as usize].get(0x10, 0), None);
}
