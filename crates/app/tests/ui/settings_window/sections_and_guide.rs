use super::*;
use gpui::{ClipboardKind, Platform as _};

#[test]
fn bonuses_modal_tracks_rewards_and_generation_until_slot_changes() {
    use exile_app::ui::character_settings::CharacterEvent;
    use exile_core::{ids::AreaId, log::LogEvent, permanent_bonuses::RewardKind};
    let mut o = bonuses_window(true);
    assert!(o.shows("character-bonuses-count:0/29"));
    assert!(o.shows("character-bonus-group-ancient-vows"));
    assert!(o.shows("character-bonus-group-venom-draught"));
    let session = o.session.downgrade();
    let _sub = o.cx.update(|_, cx| {
        cx.subscribe(&o.character, move |_, event: &CharacterEvent, cx| {
            assert!(matches!(
                event,
                CharacterEvent::PermanentBonus("beira", true)
            ));
            session
                .update(cx, |model, cx| {
                    model.session.apply_log(
                        &LogEvent::AreaGenerated {
                            level: 2,
                            area: AreaId("G1_2".into()),
                            seed: None,
                        },
                        1,
                    );
                    model.session.apply_log(
                        &LogEvent::PermanentReward {
                            character: None,
                            kind: RewardKind::ColdResistance,
                            delta: 10,
                            gained: true,
                        },
                        2,
                    );
                    cx.notify();
                })
                .unwrap();
        })
    });
    o.click("character-bonus-beira");
    assert!(o.session.read_with(&o.cx, |m, _| {
        m.session.active_state().permanent_bonuses.contains("beira")
    }));
    assert!(o.shows("character-bonuses-count:1/29"));
    o.session.update(&mut o.cx, |m, cx| {
        let generation = m.session.view_generation();
        m.session.reset_progress(m.session.active_slot()).unwrap();
        assert_ne!(generation, m.session.view_generation());
        cx.notify();
    });
    o.cx.run_until_parked_with_frame();
    assert!(o.shows("character-bonuses-count:0/29"));
    o.session.update(&mut o.cx, |m, cx| {
        m.session.add_slot().unwrap();
        cx.notify();
    });
    o.cx.run_until_parked_with_frame();
    assert!(!o.shows("character-bonuses-modal"));
}

#[test]
fn bonuses_modal_survives_blur_and_closes_independently() {
    let mut o = bonuses_window(true);
    activate_window(&mut o.cx);
    o.cx.run_until_parked_with_frame();
    o.cx.deactivate_window();
    o.cx.run_until_parked_with_frame();
    assert!(o.shows("character-bonuses-modal"));
    activate_window(&mut o.cx);
    o.cx.run_until_parked_with_frame();
    o.cx.simulate_keystrokes("escape");
    assert!(!o.shows("character-bonuses-modal"));
    assert!(o.events.borrow().is_empty());
    o.click("character-open-bonuses");
    let first = o.cx.debug_bounds("character-bonus-beira").unwrap();
    let footer = o.cx.debug_bounds("character-modal-close").unwrap();
    let track =
        o.cx.debug_bounds("character-bonuses-scroll-scrollbar")
            .unwrap();
    let mut bottom = track.center();
    bottom.y = track.bottom() - gpui::px(4.);
    o.cx.simulate_click(bottom, Modifiers::default());
    o.cx.run_until_parked_with_frame();
    assert!(
        o.cx.debug_bounds("character-bonus-doryani")
            .unwrap()
            .bottom()
            <= footer.top()
    );
    assert!(o.cx.debug_bounds("character-bonus-beira").unwrap().top() < first.top());
    assert_eq!(o.cx.debug_bounds("character-modal-close").unwrap(), footer);
    o.click("character-modal-close");
    assert!(!o.shows("character-bonuses-modal"));
    o.click("character-open-bonuses");
    assert_eq!(o.cx.debug_bounds("character-bonus-beira").unwrap(), first);
    let origin =
        o.cx.debug_bounds("character-modal-backdrop")
            .unwrap()
            .origin;
    o.cx.simulate_click(
        origin + gpui::point(gpui::px(5.), gpui::px(5.)),
        Modifiers::default(),
    );
    o.cx.run_until_parked_with_frame();
    assert!(!o.shows("character-bonuses-modal"));
}

#[test]
fn bonuses_modal_read_only_rows_emit_nothing() {
    let mut o = bonuses_window(false);
    assert!(o.shows("character-bonuses-readonly"));
    let _sub = o.cx.update(|_, cx| {
        cx.subscribe(
            &o.character,
            |_, event: &exile_app::ui::character_settings::CharacterEvent, _| {
                panic!("unexpected edit {event:?}");
            },
        )
    });
    o.click("character-bonus-beira");
    assert!(o.shows("character-bonuses-count:0/29"));
}

#[test]
fn zone_layouts_checkbox_starts_on_and_toggles_only_itself() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    opened.click("settings-zone-layouts");
    assert_eq!(
        opened.changes(),
        [LiveSettings {
            guide: LiveGuideSettings {
                zone_layouts: false,
                ..Default::default()
            },
            ..live("Gulim", 14)
        }]
    );
}

#[test]
fn lab_layout_checkbox_starts_off_and_toggles_only_itself() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    opened.click("settings-lab-layout");
    opened.click("settings-lab-layout");
    assert_eq!(
        opened.changes(),
        [
            LiveSettings {
                guide: LiveGuideSettings {
                    lab_layout: true,
                    ..Default::default()
                },
                ..live("Gulim", 14)
            },
            live("Gulim", 14),
        ]
    );
}

#[test]
fn guide_fade_zero_disables_and_plus_reenables() {
    let initial = LiveSettings {
        guide: LiveGuideSettings {
            guide_fade_seconds: 1,
            ..Default::default()
        },
        ..live("Gulim", 14)
    };
    let (mut opened, _dir) = open(initial.clone());
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    assert!(!opened.shows("settings-guide-fade"));
    opened.click("settings-guide-fade-minus");
    assert!(opened.shows("settings-guide-fade-value:끔"));
    opened.click("settings-guide-fade-plus");
    assert!(opened.shows("settings-guide-fade-value:1초"));
    assert_eq!(
        opened.changes(),
        [
            LiveSettings {
                guide: LiveGuideSettings {
                    guide_fade_seconds: 0,
                    ..Default::default()
                },
                ..initial.clone()
            },
            initial
        ]
    );
}

#[gpui::test]
fn disabling_guide_restores_and_saves_the_last_valid_lookahead(app: &mut TestAppContext) {
    let (mut opened, _dir, path) = open_pending_in(
        app,
        "[progress]\nlookahead_steps = 3\n",
        SettingsSection::Guide,
    );
    let input = settings_edit_input(&mut opened, SettingKey::LookaheadSteps);
    for (valid, invalid) in [("20", "21"), ("0", "")] {
        for value in [valid, invalid] {
            input.update(&mut opened.cx, |input, cx| input.set_text(value, cx));
            opened.cx.run_until_parked_with_frame();
        }
        assert!(opened.shows("settings-apply-band"));
        opened.click("settings-guide-enabled");
        assert!(!opened.shows("settings-apply-band"));
        let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(!saved.guide.enabled);
        assert_eq!(saved.progress.lookahead_steps.to_string(), valid);
        opened.click("settings-guide-enabled");
        assert_eq!(
            input.read_with(&opened.cx, |input, _| input.text().to_owned()),
            valid
        );
    }
}

#[test]
fn guide_toggles_require_a_matched_left_click_during_composition() {
    type ToggleCase = (&'static str, fn(&mut LiveSettings));
    let toggles: [ToggleCase; 4] = [
        ("settings-campaign-timer", |live| {
            live.guide.campaign_timer = !live.guide.campaign_timer
        }),
        ("settings-guide-xp-penalty", |live| {
            live.guide.guide_xp_penalty = !live.guide.guide_xp_penalty
        }),
        ("settings-zone-layouts", |live| {
            live.guide.zone_layouts = !live.guide.zone_layouts
        }),
        ("settings-lab-layout", |live| {
            live.guide.lab_layout = !live.guide.lab_layout
        }),
    ];
    for (selector, toggle) in toggles {
        let initial = live("Gulim", 14);
        let (mut opened, _dir) = open(initial.clone());
        opened.open_section("guide");
        opened.click("settings-guide-tab-general");
        let input = settings_edit_input(&mut opened, SettingKey::LookaheadSteps);
        assert_settings_button_guards(&mut opened, selector, &input, |opened| {
            assert!(opened.changes().is_empty(), "{selector}");
        });
        let mut expected = initial;
        toggle(&mut expected);
        input.update_in(&mut opened.cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(None, "명", None, window, cx);
        });
        opened.click(selector);
        assert!(!input.read_with(&opened.cx, |input, _| input.is_composing()));
        assert_eq!(opened.changes(), [expected], "{selector}");
    }
}

#[test]
fn datapack_auto_restart_is_live_in_advanced_without_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    let initial = Settings::parse(&path, DEFAULT_SETTINGS_TOML)
        .unwrap()
        .live_settings();
    let mut opened = open_with(initial.clone(), path.clone(), None);
    opened.open_section("advanced");
    assert!(!opened.shows("settings-datapack-update-status"));
    assert!(
        opened
            .settings
            .read_with(&opened.cx, |s, _| s.live().app.datapack_auto_restart)
    );
    for enabled in [false, true] {
        opened.click("settings-datapack-auto-restart");
        let expected = LiveSettings {
            app: AppSettings {
                datapack_auto_restart: enabled,
                ..Default::default()
            },
            ..initial.clone()
        };
        assert_eq!(
            opened
                .settings
                .read_with(&opened.cx, |s, _| s.live().clone()),
            expected
        );
        assert_eq!(
            Settings::parse(&path, &std::fs::read_to_string(&path).unwrap())
                .unwrap()
                .live_settings(),
            expected
        );
        assert!(!opened.shows("settings-apply-band"));
    }
}

#[test]
fn advanced_keeps_record_folders_available_when_map_tracking_is_off() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    assert!(opened.shows("settings-open-map-runs"));
    opened.click("settings-map_tracker-enabled");
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!saved.map_tracker.enabled);
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    assert!(!opened.shows("settings-open-campaign-runs"));
    assert!(!opened.shows("settings-open-guide-folder"));
    opened.open_section("advanced");
    assert!(opened.shows("settings-open-campaign-runs"));
    let button = opened
        .cx
        .debug_bounds("settings-open-advanced-map-runs")
        .unwrap();
    opened
        .cx
        .simulate_mouse_move(button.center(), None, Modifiers::default());
    advance(&mut opened, 600);
    assert!(opened.shows("settings-hint"));
}

#[test]
fn cheatsheet_settings_scan_on_entry_and_refresh_on_click() {
    let (mut opened, dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    let sheets = dir.path().join("cheatsheets");
    std::fs::create_dir(&sheets).unwrap();
    std::fs::write(sheets.join("first.PNG"), []).unwrap();
    opened.open_section("cheatsheets");
    assert!(opened.shows("settings-user-sheets"));
    assert!(opened.shows("settings-open-user-sheets"));
    assert!(opened.shows("settings-user-sheet-first.PNG"));
    let open = opened.cx.debug_bounds("settings-open-user-sheets").unwrap();
    let paste = opened.cx.debug_bounds("settings-paste-user-sheet").unwrap();
    let file = opened
        .cx
        .debug_bounds("settings-user-sheet-first.PNG")
        .unwrap();
    assert_eq!(open.top(), paste.top());
    let gap = paste.left() - open.right();
    assert!(
        (file.top() - open.bottom() - gap).abs() <= gpui::px(1.),
        "{open:?} {file:?} {gap:?}"
    );

    std::fs::write(sheets.join("second.jpeg"), []).unwrap();
    assert!(!opened.shows("settings-user-sheet-second.jpeg"));
    opened.click("settings-refresh-user-sheets");
    assert!(opened.shows("settings-user-sheet-first.PNG"));
    assert!(opened.shows("settings-user-sheet-second.jpeg"));

    let mut opened = reopen_pending(&path, SettingsSection::CheatSheets);
    assert!(opened.shows("settings-user-sheet-second.jpeg"));
}

#[test]
fn disabled_cheatsheets_block_user_sheet_folder_and_refresh() {
    let (mut opened, dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::CheatSheets);
    let sheets = dir.path().join("cheatsheets");
    opened.click("settings-cheatsheets-enabled");
    opened.click("settings-open-user-sheets");
    assert!(!sheets.exists());

    std::fs::create_dir(&sheets).unwrap();
    std::fs::write(sheets.join("new.png"), []).unwrap();
    opened.click("settings-refresh-user-sheets");
    assert!(!opened.shows("settings-user-sheet-new.png"));

    opened.click("settings-cheatsheets-enabled");
    assert!(!opened.shows("settings-user-sheet-new.png"));
    opened.click("settings-refresh-user-sheets");
    assert!(opened.shows("settings-user-sheet-new.png"));
}

#[test]
fn vendor_alert_controls_are_poe2_only_and_save_root_values() {
    use exile_core::settings::VendorAlert;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "vendor_alert = 'off' # mode\nvendor_alert_max_level = 99\n";
    std::fs::write(&path, source).unwrap();
    let open = |game| {
        let settings = SettingsStore::new(
            Settings::parse(&path, source).unwrap(),
            path.clone(),
            path.with_file_name("search_strings.toml"),
            |_| Ok(()),
        );
        open_configured_for_game(settings, SettingsSection::Guide, game)
    };
    assert!(!open(Game::Poe1).shows("settings-vendor-alert-town"));
    let mut opened = open(Game::Poe2);
    assert!(!opened.shows("settings-guide-tab-gems"));
    let alert = opened
        .cx
        .debug_bounds("settings-help-상인 알림 시점")
        .unwrap();
    let limit = opened
        .cx
        .debug_bounds("settings-help-상인 알림 레벨 상한")
        .unwrap();
    assert!(limit.left() > alert.left());
    opened.click("settings-vendor-alert-level-plus");
    assert!(opened.shows("settings-vendor-alert-level:99"));
    opened.click("settings-vendor-alert-level-up");
    opened.click("settings-vendor-alert-level-plus");
    opened.click("settings-vendor-alert-level-plus");
    assert!(opened.shows("settings-vendor-alert-level:100"));

    let text = std::fs::read_to_string(&path).unwrap();
    let saved = Settings::parse(&path, &text).unwrap();
    assert_eq!(saved.vendor_alert, VendorAlert::LevelUp);
    assert_eq!(saved.vendor_alert_max_level, 100);
    assert!(text.starts_with("vendor_alert = \"level_up\" # mode\n"));
}

#[test]
fn guide_help_underlines_are_clear_of_their_controls() {
    for (game, font_size) in [(Game::Poe1, 14), (Game::Poe2, 14), (Game::Poe2, 20)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let settings = SettingsStore::new(
            Settings::parse(&path, "").unwrap(),
            path.clone(),
            path.with_file_name("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(settings, SettingsSection::Guide, game);
        opened.cx.update(|_, cx| {
            cx.global_mut::<Theme>().font_size = font_size;
            cx.refresh_windows();
        });
        opened.cx.run_until_parked_with_frame();
        let mut rows = vec![(
            "settings-help-자동 진행 확인 범위",
            "settings-lookahead_steps-minus",
        )];
        if game == Game::Poe2 {
            rows.extend([
                ("settings-help-상인 알림 시점", "settings-vendor-alert-off"),
                (
                    "settings-help-상인 알림 레벨 상한",
                    "settings-vendor-alert-level-minus",
                ),
            ]);
        }
        let hotkeys = opened.cx.debug_bounds("settings-guide_hint").unwrap();
        for (label, control) in rows {
            let underline = opened.cx.debug_bounds(label).unwrap();
            let control = opened.cx.debug_bounds(control).unwrap();
            assert!(underline.right() < control.left(), "{label}");
            assert!(underline.left() < hotkeys.right(), "{label}");
        }
    }
}

#[test]
fn stacked_help_label_underline_is_only_as_wide_as_its_text() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let mut bounds = |selector| opened.cx.debug_bounds(selector).unwrap();
    let label = bounds("settings-help-감지할 콘텐츠");
    let chip = bounds("settings-mechanic-harvest:true");
    assert!(label.size.width < chip.size.width * 3.);
}

#[test]
fn open_help_tooltip_box_holds_every_wrapped_line() {
    use exile_app::ui::{keep_all::keep_all, theme};

    for (section, label, help, wraps) in [
        (
            SettingsSection::Guide,
            "settings-help-자동 진행 확인 범위",
            exile_app::ui::settings_window::LOOKAHEAD_HELP,
            true,
        ),
        (
            SettingsSection::General,
            "settings-help-글자 크기",
            "오버레이 전체에 적용",
            false,
        ),
    ] {
        let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, section);
        let target = opened.cx.debug_bounds(label).unwrap().center();
        opened
            .cx
            .simulate_mouse_move(target, None, Modifiers::default());
        opened.cx.run_until_parked_with_frame();
        assert!(!opened.shows("settings-hint"));
        advance(&mut opened, 600);
        let hint = opened.cx.debug_bounds("settings-hint").unwrap();

        let needed = opened.cx.update(|window, cx| {
            let (theme, scale) = (cx.global::<Theme>(), window.scale_factor());
            let inset = theme.px(theme::PADDING, scale) + theme::px(theme::BORDER_WIDTH, scale);
            let text = keep_all(help);
            let mut style = window.text_style();
            style.font_family = theme.font_family.clone();
            let lines: usize = window
                .text_system()
                .shape_text(
                    text.clone(),
                    theme.px(theme::FONT_SIZE, scale),
                    &[style.to_run(text.len())],
                    Some(hint.size.width - inset * 2.),
                    None,
                )
                .unwrap()
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum();
            assert_eq!(lines > 1, wraps, "{help}");
            theme.px(theme::FONT_SIZE * 1.35, scale) * lines as f32 + inset * 2.
        });
        assert!(hint.size.height >= needed, "{hint:?} < {needed:?}");
    }
}

#[test]
fn unavailable_guide_folder_shows_an_error_until_section_change() {
    let (mut opened, dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    assert!(!dir.path().join("guide").exists());
    let row = opened.cx.debug_bounds("settings-copy_wait_ms").unwrap();
    opened.click("settings-open-guide-folder");
    assert!(opened.shows("settings-shortcut-error"));
    assert_eq!(
        opened.cx.debug_bounds("settings-copy_wait_ms").unwrap(),
        row
    );
    opened.open_section("general");
    assert!(!opened.shows("settings-shortcut-error"));
}

#[test]
fn module_switches_save_the_disabled_state_and_keep_rows_visible() {
    let source = "[chat_macros]\ngroups = [{ name = '빠른 이동', key = 'F8' }]\n";
    let (mut opened, _dir, path) = open_pending(source);
    for (section, badge, switch, row) in [
        (
            "guide",
            "settings-section-guide-off",
            "settings-guide-enabled",
            "character-active-guide",
        ),
        (
            "map-tracker",
            "settings-section-map-tracker-off",
            "settings-map_tracker-enabled",
            "settings-toggle_map_tracker",
        ),
        (
            "cheatsheets",
            "settings-section-cheatsheets-off",
            "settings-cheatsheets-enabled",
            "settings-toggle_cheatsheet",
        ),
        (
            "chat-macros",
            "settings-section-chat-macros-off",
            "settings-chat_macros-enabled",
            "settings-chat-group-0",
        ),
    ] {
        assert!(!opened.shows(badge));
        opened.open_section(section);
        opened.click(switch);
        assert!(opened.shows(row));
        opened.open_section("general");
        assert!(opened.shows(badge));
    }
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!saved.guide.enabled);
    assert!(!saved.map_tracker.enabled);
    assert!(!saved.cheatsheets.enabled);
    assert!(!saved.chat_macros.enabled);
    assert_eq!(saved.chat_macros.groups[0].key, Hotkey::parse("F8").ok());
}

#[test]
fn enabling_modules_exposes_conflicts_on_their_hotkey_rows() {
    for (section, source, switch, error) in [
        (
            SettingsSection::Guide,
            "[guide]\nenabled = false\n[hotkeys]\nomni = 'F8'\ntoggle_guide = 'F8'\n",
            "settings-guide-enabled",
            "settings-toggle_guide-error:스마트키와 같은 키입니다",
        ),
        (
            SettingsSection::MapTracker,
            "[map_tracker]\nenabled = false\n[hotkeys]\nomni = 'F8'\ntoggle_map_tracker = 'F8'\n",
            "settings-map_tracker-enabled",
            "settings-toggle_map_tracker-error:스마트키와 같은 키입니다",
        ),
        (
            SettingsSection::CheatSheets,
            "[cheatsheets]\nenabled = false\n[hotkeys]\nomni = 'F8'\ntoggle_cheatsheet = 'F8'\n",
            "settings-cheatsheets-enabled",
            "settings-toggle_cheatsheet-error:스마트키와 같은 키입니다",
        ),
        (
            SettingsSection::ChatMacros,
            "[chat_macros]\nenabled = false\ngroups = [{ name = '인사', key = 'F8' }]\n[hotkeys]\nomni = 'F8'\n",
            "settings-chat_macros-enabled",
            "settings-groups-error:인사: 스마트키와 같은 키입니다",
        ),
    ] {
        let (mut opened, _dir, path) = open_pending_on(source, section);
        assert!(!opened.shows(error));
        opened.click(switch);
        if section == SettingsSection::Guide {
            // 끈 기능에서는 `가이드 설정` 탭을 누를 수 없어 `슬롯` 탭에 있다.
            opened.click("settings-guide-tab-general");
        }
        assert!(opened.shows(error), "{source}");

        assert!(opened.shows("settings-apply-band"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }
}

#[test]
fn settings_sections_have_ordered_labels_and_round_trip_tokens() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    let header = [
        "settings-section-general",
        "settings-section-hotkeys",
        "settings-section-advanced",
    ]
    .map(|selector| opened.cx.debug_bounds(selector).unwrap());
    let tiles = [
        "settings-section-guide",
        "settings-section-map-info",
        "settings-section-map-tracker",
        "settings-section-map-events",
        "settings-section-cheatsheets",
        "settings-section-anoints",
        "settings-section-rune-ninja",
        "settings-section-stash-ninja",
        "settings-section-memo",
        "settings-section-alarm",
        "settings-section-chat-macros",
        "settings-section-search-strings",
    ]
    .map(|selector| opened.cx.debug_bounds(selector).unwrap());
    assert!(
        header
            .iter()
            .all(|control| control.bottom() <= tiles[0].top())
    );
    assert!(
        tiles.windows(2).all(|pair| {
            pair[0].top() < pair[1].top()
                || (pair[0].top() == pair[1].top() && pair[0].left() < pair[1].left())
        }),
        "{tiles:?}"
    );
    for (section, token) in [
        (SettingsSection::General, "general"),
        (SettingsSection::Hotkeys, "hotkeys"),
        (SettingsSection::Advanced, "advanced"),
        (SettingsSection::Guide, "guide"),
        (SettingsSection::MapInfo, "map-info"),
        (SettingsSection::MapTracker, "map-tracker"),
        (SettingsSection::MapEvents, "map-events"),
        (SettingsSection::CheatSheets, "cheatsheets"),
        (SettingsSection::Anoints, "anoints"),
        (SettingsSection::RuneNinja, "rune-ninja"),
        (SettingsSection::StashNinja, "stash-ninja"),
        (SettingsSection::Memo, "memo"),
        (SettingsSection::Alarm, "alarm"),
        (SettingsSection::ChatMacros, "chat-macros"),
        (SettingsSection::SearchStrings, "search-strings"),
    ] {
        assert_eq!(section.token(), token);
        assert_eq!(SettingsSection::from_token(token), Some(section));
    }
    assert_eq!(SettingsSection::from_token("unknown"), None);
}

#[test]
fn mixed_button_navigation_preserves_the_character_condition_draft() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(820.)));
    opened.cx.run_until_parked_with_frame();
    opened.click("settings-guide-tab-character");
    let bandit = "character-condition-알리라";
    let nav = opened
        .cx
        .debug_bounds("settings-section-advanced")
        .unwrap()
        .center();
    let modifiers = Modifiers::default();
    let has_bandit_draft = |opened: &mut Opened| {
        let center = opened.cx.debug_bounds(bandit).unwrap().center();
        opened.cx.update(|window, _| {
            let center = center.scale(window.scale_factor());
            let selected = gpui::Background::from(
                exile_app::ui::theme::Palette::of(Default::default()).accent,
            );
            window
                .painted_quads()
                .iter()
                .any(|quad| quad.background == selected && quad.bounds.contains(&center))
        })
    };
    assert!(!has_bandit_draft(&mut opened));
    opened.click(bandit);
    opened.cx.simulate_mouse_move(nav, None, modifiers);
    opened.cx.run_until_parked_with_frame();
    assert!(has_bandit_draft(&mut opened));

    for (down, up) in [
        (MouseButton::Left, MouseButton::Right),
        (MouseButton::Right, MouseButton::Left),
    ] {
        opened.cx.simulate_mouse_down(nav, down, modifiers);
        opened.cx.simulate_mouse_up(nav, up, modifiers);
        opened.cx.run_until_parked_with_frame();
        assert!(has_bandit_draft(&mut opened));
        assert!(!opened.shows("settings-game_exe_names"));
    }
    opened.cx.simulate_click(nav, modifiers);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-game_exe_names"));
    opened.open_section("guide");
    opened.click("settings-guide-tab-general");
    assert!(!opened.shows(bandit));
    opened.click("settings-guide-tab-character");
    assert!(!has_bandit_draft(&mut opened));
}

#[test]
fn gems_modal_read_only_rows_emit_nothing() {
    let settings = SettingsStore::new(
        Settings::default(),
        "settings.toml".into(),
        "search_strings.toml".into(),
        |_| Ok(()),
    );
    let mut o = open_with_slots(
        &mut TestAppContext::single(),
        settings,
        SettingsSection::Guide,
        vec![],
        Game::Poe1,
        None,
        false,
    );
    o.cx.simulate_resize(gpui::size(gpui::px(850.), gpui::px(820.)));
    o.cx.run_until_parked_with_frame();
    o.click("settings-guide-tab-character");
    o.click("character-open-gems");
    assert!(o.shows("character-gems-readonly"));
    let _sub = o.cx.update(|_, cx| {
        cx.subscribe(
            &o.character,
            |_, event: &exile_app::ui::character_settings::CharacterEvent, _| panic!("{event:?}"),
        )
    });
    o.click("character-gem-acquired-Metadata/Items/Gems/SkillGemFlameWall");
    o.click("character-gem-choice-Metadata/Items/Gems/SkillGemFlameWall-제외");
    assert!(o.shows("character-gems-modal"));
}

#[test]
fn settings_hotkey_closes_after_saving_guide_name_with_enter() {
    let (mut opened, _dir, _) = open_pending_on(
        "[hotkeys]\ntoggle_settings = 'F2'\n",
        SettingsSection::Guide,
    );
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked();
    assert!(opened.cx.update(|window, _| window.is_window_active()));

    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    assert!(opened.shows("character-rename-input"));
    opened.cx.simulate_input("새 가이드");
    opened.cx.simulate_keystrokes("enter");
    assert!(!opened.shows("character-rename-input"));
    assert!(opened.events.borrow().is_empty());

    opened.cx.simulate_keystrokes("f2");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn leaving_a_guide_rename_ends_its_composition() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    let input = opened.view.read_with(&opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "가", None, window, cx);
    });
    opened.cx.run_until_parked();
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
    let advanced = opened
        .cx
        .debug_bounds("settings-section-advanced")
        .unwrap()
        .center();
    opened
        .cx
        .simulate_mouse_down(advanced, MouseButton::Left, Modifiers::default());
    opened.cx.update(|window, cx| window.blur(cx));
    opened.cx.run_until_parked_with_frame();

    assert!(!input.read_with(&opened.cx, |input, _| input.is_composing()));
    opened
        .cx
        .simulate_mouse_up(advanced, MouseButton::Left, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-log_file"));
    input.read_with(&opened.cx, |input, _| assert_eq!(input.text(), "가"));
    assert!(!opened.shows("character-rename-input"));
}

#[test]
fn guide_rename_saves_composition_once_before_done() {
    use exile_app::ui::character_settings::CharacterEvent;

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    let renamed = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&renamed);
    let _subscription = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, move |_, event: &CharacterEvent, _| {
            if let CharacterEvent::Rename { slot, name } = event {
                sink.borrow_mut().push((*slot, name.clone()));
            }
        })
    });
    opened.click("settings-menu-rename");
    let input = opened.view.read_with(&opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    input.update_in(&mut opened.cx, |input, window, cx| {
        assert!(input.focus_handle(cx).is_focused(window));
        input.replace_and_mark_text_in_range(None, "가이", None, window, cx);
    });
    opened.cx.run_until_parked();
    assert_eq!(*renamed.borrow(), [(1, "가이".to_owned())]);
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_text_in_range(None, "가이", window, cx);
    });
    opened.cx.deactivate_window();
    opened.cx.run_until_parked_with_frame();
    assert_eq!(*renamed.borrow(), [(1, "가이".to_owned())]);
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
    input.update_in(&mut opened.cx, |input, window, cx| {
        assert!(input.focus_handle(cx).is_focused(window));
        input.replace_and_mark_text_in_range(None, "ㄷ", None, window, cx);
    });
    opened.cx.run_until_parked();
    assert_eq!(renamed.borrow().last(), Some(&(1, "가이ㄷ".to_owned())));
    input.update_in(&mut opened.cx, |input, window, cx| {
        assert!(input.focus_handle(cx).is_focused(window));
        assert!(input.is_composing());
        input.replace_and_mark_text_in_range(None, "드", None, window, cx);
    });
    opened.cx.run_until_parked();
    assert_eq!(renamed.borrow().last(), Some(&(1, "가이드".to_owned())));
    let count = renamed.borrow().len();
    opened.click("character-rename-done");
    assert_eq!(renamed.borrow().len(), count);
    input.read_with(&opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "가이드");
    });
    assert!(!opened.shows("character-rename-input"));
}

#[test]
fn guide_rename_is_saved_as_typed_and_never_blocks_close() {
    use exile_app::ui::character_settings::CharacterEvent;

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    let renamed = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&renamed);
    let _subscription = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, move |_, event: &CharacterEvent, _| {
            if let CharacterEvent::Rename { slot, name } = event {
                sink.borrow_mut().push((*slot, name.clone()));
            }
        })
    });
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    opened.cx.simulate_input("Edited guide");
    assert_eq!(
        renamed.borrow().last(),
        Some(&(1, "Edited guide".to_owned()))
    );
    opened.click("settings-close");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn guide_rename_ends_when_another_slot_is_selected() {
    use exile_app::ui::character_settings::CharacterEvent;

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.session.update(&mut opened.cx, |model, cx| {
        model.session.rename_slot(1, "First guide").unwrap();
        assert_eq!(model.session.add_slot().unwrap(), 2);
        model.session.rename_slot(2, "Second guide").unwrap();
        model.session.select_slot(1).unwrap();
        cx.notify();
    });
    let session = opened.session.downgrade();
    let _subscription = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, move |_, event: &CharacterEvent, cx| {
            session
                .update(cx, |model, cx| {
                    match event {
                        CharacterEvent::Select(slot) => model.session.select_slot(*slot).unwrap(),
                        CharacterEvent::Rename { slot, name } => {
                            model.session.rename_slot(*slot, name).unwrap();
                        }
                        CharacterEvent::PermanentBonus(..)
                        | CharacterEvent::Add
                        | CharacterEvent::Duplicate(_)
                        | CharacterEvent::Delete(_)
                        | CharacterEvent::MoveSlot { .. }
                        | CharacterEvent::ResetProgress(_)
                        | CharacterEvent::Import(_)
                        | CharacterEvent::CopyPob { .. }
                        | CharacterEvent::ConfirmConditions(_)
                        | CharacterEvent::SkillSet(..)
                        | CharacterEvent::SkillSetsAll(_)
                        | CharacterEvent::Tree(..)
                        | CharacterEvent::TreesAll(_)
                        | CharacterEvent::Choice(..)
                        | CharacterEvent::Acquired(..) => return,
                    }
                    cx.notify();
                })
                .unwrap();
        })
    });
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    assert!(opened.shows("character-rename-done"));
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("Edited first guide");
    let input = opened.view.read_with(&opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "끝", None, window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    opened.click("character-slot-2");
    assert!(!input.read_with(&opened.cx, |input, _| input.is_composing()));
    assert!(opened.shows("character-slot-selected-2"));
    assert!(!opened.shows("character-rename-input"));
    opened.click("character-slot-1");
    assert!(opened.shows("character-slot-selected-1"));
    assert!(opened.shows("character-slot-name-1:1. Edited first guide끝"));

    right_click(&mut opened, "character-slot-2");
    opened.click("settings-menu-rename");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("Edited second guide");
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows("character-slot-selected-1"));
    assert!(opened.shows("character-slot-name-2:2. Edited second guide"));
}

#[test]
fn guide_rename_is_discarded_when_its_slot_number_is_reused() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.session.update(&mut opened.cx, |model, cx| {
        assert_eq!(model.session.add_slot().unwrap(), 2);
        cx.notify();
    });
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    opened.cx.simulate_input("Old draft");
    opened.open_section("advanced");

    opened.session.update(&mut opened.cx, |model, cx| {
        let epoch = model.session.slot_epoch(1);
        model.session.delete_slot(1).unwrap();
        assert_eq!(model.session.add_slot().unwrap(), 1);
        model.session.rename_slot(1, "Replacement guide").unwrap();
        model.session.select_slot(2).unwrap();
        assert_ne!(model.session.slot_epoch(1), epoch);
        cx.notify();
    });
    opened.open_section("guide");
    opened.click("settings-guide-tab-character");
    assert!(
        !opened.shows("character-rename"),
        "a replacement guide must not get the deleted guide's draft"
    );
    assert!(opened.shows("character-slot-name-1:2. Replacement guide"));
    opened.click("settings-close");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn guide_rename_survives_a_pob_import_into_the_same_slot() {
    use exile_app::slots::{ImportTarget, ImportedPob};
    use exile_core::guide::Bandit;

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack =
        exile_core::datapack::DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    let raw = include_str!("../../../../core/tests/fixtures/pob/fixed_build.xml");
    let mut imported = ImportedPob::parse(raw.into(), &pack).unwrap();
    imported.pob.bandit = Bandit::Alira;
    let token = opened.session.update(&mut opened.cx, |model, _| {
        assert_ne!(
            model.session.active_state().conditions.bandit,
            imported.pob.bandit
        );
        model.session.begin_import(ImportTarget::Current).unwrap()
    });
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    opened.cx.simulate_input("Edited guide");

    opened.session.update(&mut opened.cx, |model, cx| {
        let epoch = model.session.slot_epoch(1);
        assert!(
            model
                .session
                .finish_import(token, Ok(imported), "synthetic")
        );
        assert_eq!(model.session.slot_epoch(1), epoch);
        cx.notify();
    });
    opened.cx.run_until_parked_with_frame();
    assert!(
        opened.shows("character-rename-input"),
        "a PoB import into the same guide must keep the name field open"
    );
}

#[test]
fn deleting_the_middle_guide_renumbers_the_remaining_row_and_menu() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.session.update(&mut opened.cx, |model, cx| {
        let session = &mut model.session;
        session.add_slot().unwrap();
        session.add_slot().unwrap();
        session.rename_slot(3, "Third").unwrap();
        session.delete_slot(2).unwrap();
        cx.notify();
    });
    opened.click("settings-guide-tab-character");
    assert!(opened.shows("character-slot-name-3:2. Third"));
    right_click(&mut opened, "character-slot-3");
    assert!(opened.shows("settings-menu-title:2. Third"));
}

#[test]
fn guide_slot_menu_clears_last_occupied_slot_and_disables_clear_when_blank() {
    use exile_app::ui::character_settings::CharacterEvent;
    use exile_core::guide::Conditions;

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-guide-tab-character");
    activate_window(&mut opened.cx);
    let session = opened.session.downgrade();
    let _sub = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, move |_, event: &CharacterEvent, cx| {
            session
                .update(cx, |model, cx| {
                    if let CharacterEvent::Delete(slot) = event {
                        model.session.delete_slot(*slot).unwrap();
                    } else if let CharacterEvent::ConfirmConditions(conditions) = event {
                        model.session.set_conditions(*conditions).unwrap();
                    } else {
                        return;
                    }
                    cx.notify();
                })
                .unwrap();
        })
    });
    right_click(&mut opened, "character-slot-1");
    assert!(opened.shows("settings-menu-delete-disabled:비우기"));
    hold_open_menu(&mut opened, "settings-menu-delete-disabled", 500);
    assert!(opened.shows("settings-menu"));
    close_menu(&mut opened);

    opened.session.update(&mut opened.cx, |model, cx| {
        model.session.rename_slot(1, "Synthetic guide").unwrap();
        cx.notify();
    });
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(820.)));
    opened.cx.run_until_parked_with_frame();
    opened.click("character-condition-알리라");
    assert!(opened.shows("character-conditions-cancel"));
    right_click(&mut opened, "character-slot-1");
    assert!(opened.shows("settings-menu-delete-hold:비우기"));
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("settings-menu"));
    let cancel_after_clear = opened.shows("character-conditions-cancel");
    right_click(&mut opened, "character-slot-1");
    assert!(opened.shows("settings-menu-delete-disabled:비우기"));
    close_menu(&mut opened);

    opened.click("character-condition-library");
    hold_open_menu(&mut opened, "character-conditions-apply", 499);
    assert!(opened.shows("character-conditions-cancel"));
    hold_open_menu(&mut opened, "character-conditions-apply", 500);
    let conditions = opened.session.read_with(&opened.cx, |model, _| {
        model.session.active_state().conditions
    });
    assert_eq!(
        conditions,
        Conditions {
            library: true,
            ..Conditions::default()
        },
        "슬롯을 비운 뒤에는 새로 선택한 도서관만 적용되어야 한다"
    );
    assert!(
        !cancel_after_clear,
        "슬롯을 비우면 조건 취소 버튼도 사라져야 한다"
    );
}

#[test]
fn guide_slot_menu_cancels_clear_hold_when_background_import_changes_it_to_delete() {
    use exile_app::{
        slots::{ImportTarget, ImportedPob},
        ui::character_settings::CharacterEvent,
    };

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-guide-tab-character");
    activate_window(&mut opened.cx);
    let _sub = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, |_, event: &CharacterEvent, _| {
            assert!(!matches!(event, CharacterEvent::Delete(_)));
        })
    });
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack =
        exile_core::datapack::DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    let raw = include_str!("../../../../core/tests/fixtures/pob/fixed_build.xml");
    let imported = ImportedPob::parse(raw.into(), &pack).unwrap();
    let (token, generation) = opened.session.update(&mut opened.cx, |model, cx| {
        model.session.rename_slot(1, "Synthetic guide").unwrap();
        let token = model.session.begin_import(ImportTarget::New).unwrap();
        cx.notify();
        (token, model.session.view_generation())
    });
    opened.cx.run_until_parked_with_frame();
    right_click(&mut opened, "character-slot-1");
    assert!(opened.shows("settings-menu-delete-hold:비우기"));
    let selector = "settings-menu-delete-hold";
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    let modifiers = Modifiers::default();
    opened
        .cx
        .simulate_mouse_down(position, MouseButton::Left, modifiers);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-menu-delete-fill"));
    opened.session.update(&mut opened.cx, |model, cx| {
        assert!(
            model
                .session
                .finish_import(token, Ok(imported), "synthetic")
        );
        assert_eq!(model.session.view_generation(), generation);
        cx.notify();
    });
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("settings-menu-delete-fill"));
    assert!(opened.shows("settings-menu-delete-hold:삭제"));
    advance(&mut opened, 500);
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, modifiers);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-menu"));
}

#[test]
fn guide_tabs_preserve_the_condition_draft_and_gem_filter() {
    use exile_app::slots::{ImportTarget, ImportedPob};

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.cx.simulate_scale_factor_change(1.);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(620.)));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack =
        exile_core::datapack::DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    opened.session.update(&mut opened.cx, |model, cx| {
        let raw = include_str!("../../../../core/tests/fixtures/pob/fixed_build.xml");
        let imported = ImportedPob::parse(raw.into(), &pack).unwrap();
        let token = model.session.begin_import(ImportTarget::Current).unwrap();
        assert!(
            model
                .session
                .finish_import(token, Ok(imported), "synthetic")
        );
        model
            .session
            .set_acquired(
                &"Metadata/Items/Gems/SupportGemAddedLightningDamage".into(),
                true,
            )
            .unwrap();
        cx.notify();
    });
    opened.cx.run_until_parked_with_frame();

    assert!(opened.shows("settings-guide-fade-plus"));
    opened.click("settings-guide-tab-character");
    assert!(!opened.shows("settings-guide-tab-gems"));
    let card = opened.cx.debug_bounds("character-active-guide").unwrap();
    let add = opened.cx.debug_bounds("character-add-guide").unwrap();
    assert!(
        opened.cx.debug_bounds("character-slot-1").unwrap().bottom() <= card.top()
            && card.contains(
                &opened
                    .cx
                    .debug_bounds("character-conditions-section")
                    .unwrap()
                    .center()
            )
            && add.top() >= opened.cx.debug_bounds("character-slot-1").unwrap().bottom()
            && add.bottom() <= card.top()
    );
    assert_eq!((add.left(), add.right()), (card.left(), card.right()));
    for selector in [
        "character-duplicate-guide",
        "character-copy-pob",
        "character-reset-progress",
        "character-rename-start",
        "character-delete-1",
    ] {
        assert!(!opened.shows(selector), "{selector}");
    }
    let import = opened.cx.debug_bounds("character-import-pob").unwrap();
    assert!(
        import.left() >= card.left()
            && import.right() <= card.right()
            && import.top() >= card.top()
            && import.bottom() <= card.bottom()
            && import.right() <= gpui::px(780.)
    );
    assert!(!opened.shows("character-controls-scrollbar"));

    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(820.)));
    opened.cx.run_until_parked_with_frame();
    opened.click("character-condition-알리라");
    assert!(opened.shows("character-conditions-cancel"));
    opened.click("character-open-gems");
    assert!(opened.shows("character-gems-modal"));
    assert!(opened.shows("character-gems-count:1/40"));
    let acquired = "character-gem-Metadata/Items/Gems/SupportGemAddedLightningDamage";
    let missing = "character-gem-Metadata/Items/Gems/SkillGemFlameWall";
    assert!(
        opened
            .cx
            .debug_bounds(
                "character-gem-level-Metadata/Items/Gems/SupportGemAddedLightningDamage:8"
            )
            .is_some()
    );
    assert!(opened.shows(acquired));

    opened.click("character-gem-filter-true");
    assert!(!opened.shows(acquired));
    assert!(opened.shows(missing));
    opened.cx.deactivate_window();
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("character-gems-modal"));
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("character-gems-modal"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-guide-tab-general");
    assert!(opened.shows("settings-guide-fade-plus"));
    opened.click("settings-guide-tab-character");
    assert!(opened.shows("character-conditions-cancel"));
    opened.click("character-open-gems");
    opened.click("character-modal-close");
    assert!(!opened.shows("character-gems-modal"));
    assert!(opened.shows("character-conditions-cancel"));
    opened.click("character-open-gems");
    assert!(!opened.shows(acquired));
    assert!(opened.shows(missing));
    opened.click("character-gem-filter-false");
    assert!(opened.shows(acquired));
    use exile_app::ui::character_settings::CharacterEvent;
    let session = opened.session.downgrade();
    let _sub = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, move |_, event: &CharacterEvent, cx| {
            session
                .update(cx, |m, cx| {
                    if let CharacterEvent::Acquired(id, value) = event {
                        m.session.set_acquired(id, *value).unwrap();
                    } else if let CharacterEvent::Choice(id, choice) = event {
                        m.session.set_gem_choice(id, *choice).unwrap();
                    } else {
                        panic!("{event:?}");
                    }
                    cx.notify();
                })
                .unwrap();
        })
    });
    opened.click("character-gem-acquired-Metadata/Items/Gems/SkillGemFlameWall");
    assert!(opened.shows("character-gems-count:2/40"));
    opened.click("character-modal-close");
    assert!(!opened.shows("character-gems-modal"));
    assert!(opened.shows("character-conditions-cancel"));
    opened.click("character-open-gems");
    opened.click("character-gem-choice-Metadata/Items/Gems/SkillGemFlameWall-제외");
    assert!(opened.shows("character-gems-count:1/39"));
    assert!(opened.shows("character-gems-modal"));
    opened.cx.simulate_click(
        gpui::point(gpui::px(5.), gpui::px(5.)),
        Modifiers::default(),
    );
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("character-gems-modal"));
    assert!(opened.shows("character-gems-summary:1/39"));
    opened.click("character-open-gems");
    opened.click("character-gem-filter-true");
    let empty = "character-gems-unacquired-empty";
    assert!(!opened.shows(empty));
    opened.session.update(&mut opened.cx, |model, cx| {
        let missing: Vec<_> = model
            .session
            .active_plan()
            .unwrap()
            .gems
            .values()
            .filter(|gem| !gem.acquired)
            .map(|gem| gem.gem.clone())
            .collect();
        for gem in missing {
            model.session.set_acquired(&gem, true).unwrap();
        }
        cx.notify();
    });
    opened.cx.run_until_parked_with_frame();
    assert!(opened.cx.debug_bounds(empty).is_some());
    assert!(opened.cx.debug_bounds(missing).is_none());
    opened.click("character-gem-filter-false");
    assert!(opened.shows(acquired));
    assert!(opened.shows(missing));
    assert!(!opened.shows(empty));
    opened.session.update(&mut opened.cx, |m, cx| {
        m.session.add_slot().unwrap();
        cx.notify();
    });
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("character-gems-modal"));
    assert!(!opened.shows("character-pob-card"));
    assert!(opened.shows("character-import-pob"));
    assert!(!opened.shows("character-open-gems"));
}

#[test]
fn enter_in_the_alarm_time_input_adds_an_unnamed_timer() {
    let (mut opened, _dir) = open_alarm();

    opened.click("qol-timer-time-input");
    opened.cx.simulate_input("7");
    assert!(!opened.shows("qol-delete-timer-secs-420"));
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("qol-delete-timer-secs-420"));

    // 같은 시간의 이름 없는 타이머는 다시 넣지 않는다.
    opened.click("qol-timer-time-input");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("7");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    let row = opened.cx.debug_bounds("qol-delete-timer-secs-420").unwrap();
    let same = opened.cx.debug_bounds("same-entry").unwrap();
    assert!(same.contains(&row.center()));
    assert!(!opened.shows("qol-error"));
}

#[test]
fn a_full_timer_list_locks_the_inputs_until_a_row_is_deleted() {
    const FULL: &str = "read-only:타이머 12개를 모두 채웠습니다";
    let (mut opened, _dir) = open_alarm();
    let add = opened.cx.debug_bounds("qol-add-timer").unwrap();
    for minutes in 31..43 {
        if opened.shows(FULL) {
            break;
        }
        opened.click("qol-timer-time-input");
        opened.cx.simulate_input(&minutes.to_string());
        opened.cx.simulate_keystrokes("enter");
        opened.cx.run_until_parked_with_frame();
    }
    assert!(opened.shows(FULL));
    assert_eq!(
        opened.cx.debug_bounds("qol-add-timer").unwrap().size,
        add.size
    );
    opened.click("qol-delete-timer-secs-300");
    assert!(!opened.shows(FULL));
}

#[test]
fn closing_with_an_unsubmitted_timer_warns() {
    let (name, time) = ("qol-timer-name-input", "qol-timer-time-input");
    let (mut opened, _dir) = open_alarm();
    for (field, value) in [(name, "Boss"), (time, "7")] {
        opened.click(field);
        opened.cx.simulate_input(value);
        // 본문을 다시 클릭하면 경고가 풀리므로 입력란에 포커스를 둔 채 닫기를 요청한다.
        assert!(!opened.cx.simulate_close());
        opened.cx.run_until_parked_with_frame();
        assert!(opened.shows("settings-close-warning"), "{field}");
        assert!(opened.events.borrow().is_empty());

        opened.cx.simulate_keystrokes("ctrl-a space");
        assert!(!opened.shows("settings-close-warning"), "{field}");
    }
    opened.click("settings-close");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);

    let (mut opened, _dir) = open_alarm();
    opened.click(name);
    opened.cx.simulate_input("Boss");
    opened.click(time);
    opened.cx.simulate_input("7");
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close-keep");
    opened.click("qol-add-timer");
    assert!(opened.shows("qol-delete-timer-Boss"));
    opened.click("settings-close");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);

    // 끈 기능의 칸은 고칠 수 없으므로 닫기를 막지 않고, 다시 켜면 입력이 남아 있다.
    let (mut opened, _dir) = open_alarm();
    opened.click(name);
    opened.cx.simulate_input("Boss");
    opened.click("settings-alarm_enabled");
    opened.open_section("general");
    assert!(opened.shows("settings-section-alarm-off"));
    opened.open_section("alarm");
    assert!(!opened.shows("settings-apply-band"));
    // 알람은 즉시 저장된다. 재시작 버튼은 경로를 바꿔야 나타난다.
    edit_path(&mut opened, SettingKey::DatapackDir, "other-pack");
    opened.click("settings-apply");
    assert_eq!(
        opened.outcomes.borrow().last(),
        Some(&ApplyResult::RestartStarted(SettingsSection::Alarm))
    );
    opened.click("settings-close");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn alarm_time_field_previews_what_it_reads() {
    let (mut opened, _dir) = open_alarm();
    for (text, label) in [("5", "5분"), ("1시간 30분", "1시간 30분"), ("5:00", "5분")] {
        opened.click("qol-timer-time-input");
        opened.cx.simulate_keystrokes("ctrl-a");
        opened.cx.simulate_input(text);
        opened.cx.run_until_parked_with_frame();
        assert!(opened.shows(format!("input-note:{label}").leak()), "{text}");
    }
}

fn open_memo() -> (Opened, TempDir) {
    open_tall(SettingsSection::Memo)
}

fn open_alarm() -> (Opened, TempDir) {
    open_tall(SettingsSection::Alarm)
}

fn open_tall(section: SettingsSection) -> (Opened, TempDir) {
    let (opened, dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, section);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1000.)));
    opened.cx.run_until_parked_with_frame();
    (opened, dir)
}

#[test]
fn memo_editors_keep_side_and_bottom_padding() {
    let (mut opened, _dir) = open_memo();
    for (section, first, last) in [
        ("qol-sticky-section", "qol-body", "qol-body"),
        (
            "qol-quick-section",
            "qol-quick-note-input",
            "qol-clear-quick-note",
        ),
    ] {
        let card = opened.cx.debug_bounds(section).unwrap();
        let left = opened.cx.debug_bounds(first).unwrap().left() - card.left();
        let end = opened.cx.debug_bounds(last).unwrap();
        let right = card.right() - end.right();
        assert!(
            left > gpui::px(0.) && (left - right).abs() <= gpui::px(1.),
            "{section}: {left:?}, {right:?}"
        );
        assert!(end.bottom() < card.bottom(), "{section}");
    }
}

#[test]
fn note_palette_keeps_focus_through_mouse_down_and_release() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-body");
    opened.cx.simulate_input("메모");
    opened.cx.simulate_keystrokes("ctrl-a");
    let focus = opened.cx.update(|window, cx| window.focused(cx).unwrap());
    for id in [
        "qol-text-color-FF5555",
        "qol-bg-color-14264D",
        "qol-text-color-default",
        "qol-bg-color-default",
    ] {
        let point = opened.cx.debug_bounds(id).unwrap().center();
        opened
            .cx
            .simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
        opened
            .cx
            .update(|window, _| assert!(focus.is_focused(window), "{id} down"));
        opened
            .cx
            .simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
        opened
            .cx
            .update(|window, _| assert!(focus.is_focused(window), "{id} up"));
    }
    opened.cx.simulate_input("교체");
    assert!(opened.shows("qol-body-value:교체"));
}

#[test]
fn held_enter_after_note_color_keeps_selected_text() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-body");
    opened.cx.simulate_input("Atlas strategy");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.click("qol-text-color-other");
    opened.cx.simulate_input("FF8800");
    assert_key_consumed(&mut opened, "enter", false);
    assert_key_consumed(&mut opened, "enter", true);
    assert!(opened.shows("qol-body-value:Atlas strategy|FF8800:Atlas strategy"));
    opened.click("qol-add-tab");
    opened.click("qol-tab-0");
    assert!(opened.shows("qol-body-value:Atlas strategy|FF8800:Atlas strategy"));
}

#[test]
fn multiline_note_marks_uniform_but_not_mixed_colors() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-body");
    opened.cx.simulate_input("화염");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.simulate_input("냉기");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.click("qol-text-color-FF5555");
    assert!(opened.shows("qol-body-value:화염\n냉기|FF5555:화염|FF5555:냉기"));
    assert!(opened.shows("qol-text-color-FF5555-current"));
    opened.cx.simulate_keystrokes("right shift-left shift-left");
    opened.click("qol-text-color-55CCFF");
    assert!(opened.shows("qol-body-value:화염\n냉기|FF5555:화염|55CCFF:냉기"));
    opened.cx.simulate_keystrokes("ctrl-a");
    assert!(!opened.shows("qol-text-color-FF5555-current"));
    assert!(!opened.shows("qol-text-color-55CCFF-current"));
}

#[test]
fn other_color_opens_a_popup_that_applies_a_hex_value_on_enter() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-body");
    opened.cx.simulate_input("fire res");
    opened
        .cx
        .simulate_keystrokes("shift-left shift-left shift-left");
    let editor = opened.cx.debug_bounds("qol-body").unwrap();

    opened.click("qol-text-color-other");
    assert!(opened.shows("qol-color-hex"));
    assert_eq!(opened.cx.debug_bounds("qol-body").unwrap(), editor);
    opened.cx.simulate_input("녹색");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("qol-color-hex-invalid"));
    let field = opened.cx.debug_bounds("qol-color-hex-invalid").unwrap();
    let help = opened.cx.debug_bounds("qol-color-hex-error").unwrap();
    assert!(help.top() >= field.bottom());
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    assert!(!opened.shows("qol-color-hex-invalid"));
    assert!(!opened.shows("qol-color-hex-error"));
    opened.cx.simulate_input("ff8800");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("qol-color-hex"));
    assert!(opened.shows("qol-body-value:fire res|FF8800:res"));
    assert!(opened.shows("qol-text-color-other-current"));

    opened.click("qol-bg-color-other");
    opened.cx.simulate_input("#102030");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("qol-bg-color-saved:102030"));
    assert!(opened.shows("qol-bg-color-other-current"));
    assert!(opened.shows("qol-body-value:fire res|FF8800:res"));

    opened.click("qol-bg-color-default");
    assert!(!opened.shows("qol-bg-color-saved:102030"));
    assert!(opened.shows("qol-body-value:fire res|FF8800:res"));
}

#[test]
fn escape_and_an_outside_press_close_only_the_color_popup() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-text-color-other");
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("qol-color-hex"));
    assert!(opened.events.borrow().is_empty());

    opened.click("qol-bg-color-other");
    opened.click("qol-add-tab");
    assert!(!opened.shows("qol-color-hex"));
    assert!(!opened.shows("qol-tab-1"));
}

#[test]
fn color_rows_mark_the_color_at_the_selection() {
    let (mut opened, _dir) = open_memo();
    assert!(opened.shows("qol-text-color-default-current"));
    assert!(opened.shows("qol-bg-color-default-current"));
    opened.click("qol-body");
    opened.click("qol-text-color-FF5555");
    assert!(opened.shows("qol-text-color-FF5555-current"));
    opened.cx.simulate_input("fire");
    opened.click("qol-text-color-default");
    opened.cx.simulate_input(" res");
    assert!(opened.shows("qol-text-color-default-current"));
    opened.cx.simulate_keystrokes("home shift-right");
    assert!(opened.shows("qol-text-color-FF5555-current"));
    // 색이 섞인 글을 고르면 어느 색도 지금 색이 아니다.
    opened.cx.simulate_keystrokes("ctrl-a");
    assert!(!opened.shows("qol-text-color-FF5555-current"));
    assert!(!opened.shows("qol-text-color-default-current"));
}

#[test]
fn color_swatches_paint_the_picked_text_and_keep_the_editor_ready() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-body");
    opened.cx.simulate_input("fire res");
    opened
        .cx
        .simulate_keystrokes("shift-left shift-left shift-left");
    opened.click("qol-text-color-FF5555");
    assert!(opened.shows("qol-body-value:fire res|FF5555:res"));
    // 고른 글자가 남아 있어 다른 색으로 바로 바꾼다.
    opened.click("qol-text-color-55CCFF");
    assert!(opened.shows("qol-body-value:fire res|55CCFF:res"));
    opened.click("qol-text-color-default");
    assert!(opened.shows("qol-body-value:fire res"));
    opened.cx.simulate_keystrokes("ctrl-z");
    assert!(opened.shows("qol-body-value:fire res|55CCFF:res"));

    // 고르지 않고 누르면 이어서 치는 글자가 그 색이 된다.
    opened.cx.simulate_keystrokes("ctrl-end enter");
    opened.click("qol-text-color-FFE04D");
    opened.cx.simulate_input("bolt");
    assert!(opened.shows("qol-body-value:fire res\nbolt|55CCFF:res|FFE04D:bolt"));

    // 색은 200자 한도에 들지 않는다.
    let long = "가".repeat(200);
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.commit_text(&long);
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.click("qol-text-color-FF5555");
    assert!(opened.shows(format!("qol-body-value:{long}|FF5555:{long}").leak()));
    assert!(!opened.shows("qol-body-overflow"));
}

#[test]
fn typing_beside_painted_text_follows_its_color_until_another_is_picked() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-body");
    opened.click("qol-text-color-FF5555");
    opened.cx.simulate_input("fire");
    // 커서를 옮겨도 색 글자 바로 뒤에서는 그 색을 잇는다.
    opened.cx.simulate_keystrokes("home end");
    opened.cx.simulate_input("!");
    assert!(opened.shows("qol-body-value:fire!|FF5555:fire!"));
    opened.click("qol-text-color-default");
    opened.cx.simulate_input(" ok");
    assert!(opened.shows("qol-body-value:fire! ok|FF5555:fire!"));
    // 색 글자 앞에 넣은 글자는 칠하지 않고, 뒤의 색은 글자를 따라 밀린다.
    opened.cx.simulate_keystrokes("home");
    opened.cx.simulate_input("no ");
    assert!(opened.shows("qol-body-value:no fire! ok|FF5555:fire!"));
}

#[test]
fn copied_colors_come_back_when_pasted_in_a_note() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-body");
    opened.click("qol-text-color-FF5555");
    opened.cx.simulate_input("fire");
    opened.click("qol-text-color-default");
    opened.cx.simulate_input(" res");
    opened.cx.simulate_keystrokes("ctrl-a ctrl-c");
    let copied = opened
        .cx
        .platform()
        .read_clipboard(ClipboardKind::Standard)
        .and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("fire res"));

    opened.cx.simulate_keystrokes("ctrl-end enter ctrl-v");
    assert!(opened.shows("qol-body-value:fire res\nfire res|FF5555:fire|FF5555:fire"));

    // 다른 프로그램에서 복사한 글은 친 글자처럼 붙는 자리의 색을 따른다.
    opened.cx.platform().write_clipboard(
        ClipboardKind::Standard,
        gpui::ClipboardItem::new_string("cold".into()),
    );
    opened.cx.simulate_keystrokes("ctrl-v");
    assert!(opened.shows("qol-body-value:fire res\nfire rescold|FF5555:fire|FF5555:fire"));
    opened.cx.simulate_keystrokes("ctrl-a ctrl-v");
    assert!(opened.shows("qol-body-value:cold|FF5555:cold"));
}

#[test]
fn copied_colors_last_only_while_the_clipboard_is_unchanged() {
    use exile_app::ui::text_input::TextInputClipboard;
    use std::sync::{Arc, Mutex};
    let (mut opened, _dir) = open_memo();
    let board = Arc::new(Mutex::new((0u32, String::new())));
    let (reader, writer) = (board.clone(), board.clone());
    opened.cx.update(|_, cx| {
        cx.set_global(TextInputClipboard::new(
            move || {
                let (seq, text) = reader.lock().unwrap().clone();
                Ok((seq, Some(text)))
            },
            move |text| {
                let mut board = writer.lock().unwrap();
                *board = (board.0 + 1, text);
                std::future::ready(Some(board.0))
            },
        ));
    });
    opened.click("qol-body");
    opened.cx.simulate_input("ice ");
    opened.click("qol-text-color-FF5555");
    opened.cx.simulate_input("fire");
    opened.cx.run_until_parked_with_frame();

    let keys = |cx: &mut VisualTestContext, keys: &'static str| {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked_with_frame();
    };
    // 색 없는 글을 복사하면 색 글자 뒤에 붙여도 색이 없다.
    keys(
        &mut opened.cx,
        "ctrl-home shift-right shift-right shift-right ctrl-c",
    );
    keys(&mut opened.cx, "ctrl-end ctrl-v");
    assert!(opened.shows("qol-body-value:ice fireice|FF5555:fire"));
    keys(&mut opened.cx, "ctrl-z");

    keys(
        &mut opened.cx,
        "ctrl-end shift-left shift-left shift-left shift-left ctrl-c",
    );
    keys(&mut opened.cx, "ctrl-home ctrl-v");
    assert!(opened.shows("qol-body-value:fireice fire|FF5555:fire|FF5555:fire"));

    // 다른 프로그램에서 같은 글을 다시 복사하면 메모의 색을 되살리지 않는다.
    board.lock().unwrap().0 += 1;
    opened.cx.simulate_keystrokes("ctrl-home ctrl-v");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("qol-body-value:firefireice fire|FF5555:fire|FF5555:fire"));
}

#[test]
fn background_swatches_apply_at_once_and_text_swatches_keep_the_background() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-bg-color-14264D");
    assert!(opened.shows("qol-bg-color-saved:14264D"));
    opened.click("qol-body");
    opened.cx.simulate_input("ice");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.click("qol-text-color-FFE04D");
    assert!(opened.shows("qol-body-value:ice|FFE04D:ice"));
    assert!(opened.shows("qol-bg-color-saved:14264D"));
    opened.click("qol-text-color-default");
    assert!(opened.shows("qol-body-value:ice"));
    assert!(opened.shows("qol-bg-color-saved:14264D"));
}

#[test]
fn renaming_a_slot_takes_the_place_of_its_row() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-guide-tab-character");
    // 새 슬롯이 활성 슬롯이 되므로 1번은 고르지 않은 줄이다.
    opened.session.update(&mut opened.cx, |model, cx| {
        model.session.add_slot().unwrap();
        assert_eq!(model.session.active_slot(), 2);
        cx.notify();
    });
    opened.cx.run_until_parked_with_frame();
    let character = opened.character.clone();
    for (slot, row) in [(1, "character-slot-1"), (2, "character-slot-2")] {
        let place = opened.cx.debug_bounds(row).unwrap();
        let below = opened.cx.debug_bounds("character-add-guide").unwrap();
        opened.cx.update(|window, cx| {
            character.update(cx, |view, cx| view.start_rename(slot, window, cx));
        });
        opened.cx.run_until_parked_with_frame();
        let input = opened.cx.debug_bounds("character-rename").unwrap();
        assert_inline_editor(&mut opened, "character-rename-input");
        assert!(!opened.shows(row));
        assert_eq!(input.top(), place.top(), "{slot}");
        assert_eq!(
            opened.cx.debug_bounds("character-add-guide").unwrap(),
            below,
            "{slot}"
        );
        opened.click("character-rename-done");
    }
}

#[test]
fn note_tabs_end_with_the_same_plus_tab_as_presets() {
    let (mut opened, _dir) = open_memo();
    let note = opened.cx.debug_bounds("qol-tab-0").unwrap();
    let add = opened.cx.debug_bounds("qol-add-tab").unwrap();
    let underline = |opened: &mut Opened| {
        opened.cx.update(|window, _| {
            window.painted_quads().iter().any(|quad| {
                quad.bounds == add.scale(window.scale_factor()) && quad.border_color.a > 0.
            })
        })
    };
    assert!(!underline(&mut opened));
    opened
        .cx
        .simulate_mouse_move(add.center(), None, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
    assert!(underline(&mut opened));
    assert_eq!(opened.cx.debug_bounds("qol-add-tab").unwrap(), add);
    opened
        .cx
        .simulate_mouse_move(note.center(), None, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
    assert!(!underline(&mut opened));
    opened.open_section("map-info");
    let preset = opened
        .cx
        .debug_bounds("settings-preset-map-chip-default")
        .unwrap();
    let preset_add = opened.cx.debug_bounds("settings-preset-map-new").unwrap();
    assert_eq!(add.size, preset_add.size);
    assert_eq!(
        add.left() - note.right(),
        preset_add.left() - preset.right()
    );
    assert_eq!(note.size.height, preset.size.height);
}

#[test]
fn help_that_left_the_page_is_in_a_tooltip() {
    for (section, targets) in [
        (
            SettingsSection::Advanced,
            &[
                "settings-guide-export",
                "settings-guide-import",
                "settings-open-campaign-runs",
                "settings-help-이벤트별 화면 갱신",
            ][..],
        ),
        (SettingsSection::MapTracker, &["settings-map-note-add"]),
        (
            SettingsSection::MapEvents,
            &[
                "settings-help-은신처",
                "settings-help-악명 높은 용병",
                "settings-help-벌레집 피 거의 참",
            ],
        ),
        (
            SettingsSection::Memo,
            &["settings-help-글자색", "qol-body", "qol-show-quick-note"],
        ),
        (SettingsSection::CheatSheets, &["settings-help-에센스 안내"]),
    ] {
        let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, section);
        opened
            .cx
            .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(2400.)));
        opened.cx.run_until_parked_with_frame();
        // 끈 기능의 본문은 포인터를 받지 않으며, 이 기능은 기본이 꺼짐이다.
        if section == SettingsSection::MapEvents {
            opened.click("settings-map_events-enabled");
        }
        for &target in targets {
            let center = opened.cx.debug_bounds(target).expect(target).center();
            opened
                .cx
                .simulate_mouse_move(center, None, Modifiers::default());
            advance(&mut opened, 600);
            assert!(opened.shows("settings-hint"), "{target}");
            opened.cx.simulate_mouse_move(
                gpui::point(gpui::px(1.), gpui::px(1.)),
                None,
                Modifiers::default(),
            );
            advance(&mut opened, 600);
            assert!(!opened.shows("settings-hint"), "{target}");
        }
    }
}

#[test]
fn the_note_help_stays_away_while_the_note_is_written() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-body");
    let mut at = opened.cx.debug_bounds("qol-body").unwrap().center();
    at.x += gpui::px(5.);
    opened
        .cx
        .simulate_mouse_move(at, None, Modifiers::default());
    advance(&mut opened, 600);
    assert!(!opened.shows("settings-hint"));
}

#[test]
fn quick_note_enter_keycap_fits_the_pin_button_and_pins_the_note() {
    let (mut opened, _dir) = open_memo();
    for width in [780., 390.] {
        opened
            .cx
            .simulate_resize(gpui::size(gpui::px(width), gpui::px(1000.)));
        opened.cx.run_until_parked_with_frame();
        let input = opened.cx.debug_bounds("qol-quick-note-input").unwrap();
        let pin = opened.cx.debug_bounds("qol-show-quick-note").unwrap();
        let key = opened.cx.debug_bounds("keycap:Enter:Enter").unwrap();
        let clear = opened.cx.debug_bounds("qol-clear-quick-note").unwrap();
        assert!(input.size.width > pin.size.width && input.right() < pin.left());
        assert!(pin.left() < key.left() && key.right() < pin.right());
        assert!(pin.top() <= key.top() && key.bottom() <= pin.bottom());
        assert!(pin.right() < clear.left() && clear.right() <= gpui::px(width));
    }
    opened.click("qol-quick-note-input");
    opened.cx.simulate_input("포탈 열기");
    opened.click("keycap:Enter:Enter");
    assert!(opened.shows("qol-quick-note-shown:포탈 열기"));
}

#[test]
fn quick_note_is_shown_with_enter_and_taken_down_again() {
    let (mut opened, _dir) = open_memo();
    assert!(opened.shows("qol-quick-note-none"));

    opened.click("qol-quick-note-input");
    opened.cx.simulate_input("  포탈 열기 ");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("qol-quick-note-shown:포탈 열기"));

    // 입력칸은 비워지고, 다시 띄우면 새 글로 바뀐다.
    opened.cx.simulate_input("상인 들르기");
    opened.click("qol-show-quick-note");
    assert!(opened.shows("qol-quick-note-shown:상인 들르기"));
    assert!(!opened.shows("qol-quick-note-shown:포탈 열기"));

    opened.click("qol-clear-quick-note");
    assert!(opened.shows("qol-quick-note-none"));
}

#[test]
fn quick_note_survives_held_enter_until_pressed_again() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-quick-note-input");
    opened.cx.simulate_input("포탈 열기");
    assert_key_consumed(&mut opened, "enter", false);
    assert!(opened.shows("qol-quick-note-shown:포탈 열기"));

    assert_key_consumed(&mut opened, "enter", true);
    assert!(
        opened.shows("qol-quick-note-shown:포탈 열기"),
        "Enter 자동 반복으로 방금 띄운 퀵메모가 내려갔다"
    );

    opened.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: key("enter"),
    });
    assert_key_consumed(&mut opened, "enter", false);
    assert!(opened.shows("qol-quick-note-none"));
}

#[test]
fn quick_note_input_and_key_are_inactive_while_the_notepad_is_off() {
    let source = DEFAULT_SETTINGS_TOML.replace("notepad_enabled = true", "notepad_enabled = false");
    assert_ne!(source, DEFAULT_SETTINGS_TOML);
    let (mut opened, _dir, _) = open_pending_on(&source, SettingsSection::Memo);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1000.)));
    opened.cx.run_until_parked_with_frame();

    opened.click("qol-quick-note-input");
    opened.cx.simulate_input("포탈 열기");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("qol-quick-note-none"));
    opened.click("qol-show-quick-note");
    assert!(opened.shows("qol-quick-note-none"));
    opened.click("settings-quick_note-value:(없음)");
    assert!(!opened.shows("settings-recording"));
    opened.click("settings-notepad_enabled");
    assert!(opened.shows("qol-quick-note-none"));
    opened.click("qol-show-quick-note");
    assert!(opened.shows("qol-quick-note-none"));
    opened.click("settings-quick_note-value:(없음)");
    opened.cx.simulate_keystrokes("f7");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-quick_note-value:F7"));
}

#[test]
fn named_alarm_timers_are_saved_updated_and_deleted() {
    let (mut opened, _dir) = open_alarm();

    opened.click("qol-timer-name-input");
    opened.cx.simulate_input("오니");
    opened.click("qol-timer-time-input");
    opened.cx.simulate_input("5:");
    assert!(opened.shows("input-note:예: 5분, 1:30"));
    opened.click("qol-add-timer");
    assert!(!opened.shows("qol-delete-timer-오니"));

    opened.click("qol-timer-time-input");
    opened.cx.simulate_input("00");
    assert!(opened.shows("input-note:5분"));
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("qol-delete-timer-오니"));

    opened.click("qol-timer-name-input");
    opened.cx.simulate_input("오니");
    opened.click("qol-timer-time-input");
    opened.cx.simulate_input("90");
    opened.click("qol-add-timer");
    assert!(opened.shows("qol-delete-timer-오니"));
    assert!(opened.shows("qol-timer-time-input"));

    opened.click("qol-delete-timer-오니");
    assert!(!opened.shows("qol-delete-timer-오니"));

    // 24자를 넘긴 이름은 잘라 저장하지 않고 거절한다.
    let long = "가".repeat(25);
    opened.click("qol-timer-name-input");
    opened.commit_text(&long);
    opened.click("qol-timer-time-input");
    opened.cx.simulate_input("90");
    opened.click("qol-add-timer");
    assert!(!opened.shows(format!("qol-delete-timer-{}", "가".repeat(24)).leak()));
    assert!(!opened.shows(format!("qol-delete-timer-{long}").leak()));
}

#[test]
fn memo_edits_tabs_and_blocks_them_while_off() {
    let (mut opened, _dir) = open_memo();
    opened.open_section("general");
    assert!(!opened.shows("settings-section-memo-off"));
    opened.open_section("memo");

    opened.click("qol-add-tab");
    opened.click("qol-title");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("준비");
    opened.click("qol-body");
    opened.cx.simulate_input("장비 확인");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.simulate_input("보스");
    right_click(&mut opened, "qol-tab-1");
    opened.click("settings-menu-pin");
    assert!(opened.shows("qol-tab-1-pinned"));
    opened.click("qol-tab-0");
    assert!(opened.shows("qol-body-value:"));
    opened.click("qol-tab-1");
    assert!(opened.shows("qol-tab-title:준비"));
    assert!(opened.shows("qol-body-value:장비 확인\n보스"));
    assert!(opened.shows("qol-tab-1-pinned"));

    opened.click("settings-notepad_enabled");
    opened.open_section("general");
    assert!(opened.shows("settings-section-memo-off"));
    assert!(!opened.shows("settings-section-alarm-off"));
    opened.open_section("memo");
    opened.click("settings-toggle_notepad-value:(없음)");
    assert!(!opened.shows("settings-recording"));
    opened.click("qol-add-tab");
    assert!(!opened.shows("qol-tab-2"));
    right_click(&mut opened, "qol-tab-1");
    assert!(!opened.shows("settings-menu"));
    assert!(opened.shows("qol-tab-1-pinned"));
    opened.click("qol-text-color-other");
    assert!(!opened.shows("qol-color-hex"));
    opened.click("qol-body");
    opened.cx.simulate_input("차단");
    assert!(opened.shows("qol-body-value:장비 확인\n보스"));

    opened.click("settings-notepad_enabled");
    opened.open_section("general");
    assert!(!opened.shows("settings-section-memo-off"));
    opened.open_section("memo");
    opened.click("qol-body");
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    assert!(opened.shows("qol-body-value:"));
    activate_window(&mut opened.cx);
    right_click(&mut opened, "qol-tab-1");
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("qol-tab-1"));
}

#[test]
fn deleted_timers_leave_an_undo_row_and_defaults_need_a_hold() {
    let (mut opened, _dir) = open_alarm();
    activate_window(&mut opened.cx);
    opened.click("qol-timer-name-input");
    opened.cx.simulate_input("오니");
    opened.click("qol-timer-time-input");
    opened.cx.simulate_input("7");
    opened.click("qol-add-timer");

    // 지운 줄은 되돌리기 줄이 되어 아래 줄이 움직이지 않는다.
    let below = opened.cx.debug_bounds("qol-delete-timer-secs-600").unwrap();
    opened.click("qol-delete-timer-secs-300");
    assert!(opened.shows("settings-deleted:5분"));
    assert_eq!(
        opened.cx.debug_bounds("qol-delete-timer-secs-600").unwrap(),
        below
    );
    opened.click("settings-undo");
    assert!(!opened.shows("settings-deleted:5분"));
    assert_eq!(
        opened.cx.debug_bounds("qol-delete-timer-secs-600").unwrap(),
        below
    );

    opened.click("qol-delete-timer-오니");
    assert!(opened.shows("settings-deleted:오니"));
    opened.click("qol-delete-timer-secs-60");
    assert!(opened.shows("settings-deleted:1분"));
    assert!(!opened.shows("settings-deleted:오니"));
    opened.open_section("memo");
    opened.open_section("alarm");
    assert!(!opened.shows("settings-deleted:1분"));

    opened.click("qol-reset-timers");
    assert!(!opened.shows("qol-delete-timer-secs-60"));
    hold_open_menu(&mut opened, "qol-reset-timers", 500);
    assert!(opened.shows("qol-delete-timer-secs-60"));

    opened.click("settings-alarm_enabled");
    opened.open_section("general");
    assert!(opened.shows("settings-section-alarm-off"));
    opened.open_section("alarm");
    opened.click("qol-delete-timer-secs-60");
    assert!(!opened.shows("settings-deleted:1분"));
}

#[test]
fn timer_input_errors_stay_on_the_alarm_page() {
    let (mut opened, _dir) = open_alarm();
    let outlined = |opened: &mut Opened, field: &'static str| {
        opened.shows("input-invalid")
            && opened.cx.debug_bounds("input-invalid").unwrap()
                == opened.cx.debug_bounds(field).unwrap()
    };
    let (name, time) = ("qol-timer-name-input", "qol-timer-time-input");
    let fields = |opened: &mut Opened| {
        [name, time, "qol-add-timer", "qol-reset-timers"]
            .map(|field| opened.cx.debug_bounds(field).unwrap())
    };
    let before = fields(&mut opened);
    assert!(!opened.shows("input-invalid"));
    opened.click("qol-add-timer");
    assert!(outlined(&mut opened, time));
    opened.click(time);
    opened.cx.simulate_input("5");
    assert!(!opened.shows("input-invalid"));
    opened.cx.simulate_input(":");
    assert!(outlined(&mut opened, time));
    assert!(opened.shows("input-note:예: 5분, 1:30"));
    opened.cx.simulate_keystrokes("backspace");
    opened.click(name);
    let max = exile_core::notepad::MAX_TIMER_NAME_CHARS;
    opened.commit_text(&"가".repeat(max + 1));
    assert!(outlined(&mut opened, name));
    assert!(opened.shows("input-note:25/24"));
    // 말이 나타나도 칸과 아래 단추는 그 자리에 있다.
    assert_eq!(fields(&mut opened), before);
    assert!(!opened.shows("qol-error"));
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    opened.click(time);
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    opened.click("qol-add-timer");
    assert!(opened.shows("input-invalid"));
    opened.open_section("memo");
    opened.open_section("alarm");
    assert!(!opened.shows("input-invalid"));
}

#[test]
fn anoints_settings_keeps_loaded_recipe_count_out_of_hotkeys() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(exile_core::anoints::RECIPES_FILE);
    std::fs::create_dir(file.parent().unwrap()).unwrap();
    std::fs::write(
        file,
        r#"{"amulets":[{"name":"Ward","oils":[1,2,3],"stats":["생명력"]}],"rings":[]}"#,
    )
    .unwrap();
    let mut opened = open_configured_with_fonts(
        SettingsStore::new(
            Settings::default(),
            dir.path().join("settings.toml"),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        ),
        SettingsSection::Anoints,
        Vec::new(),
        Game::Poe1,
        Some(dir.path().to_path_buf()),
    );
    assert!(opened.shows("settings-toggle_anoints-value:(없음)"));
    assert!(!opened.shows("settings-anoints-data:레시피 1개"));
    assert!(!opened.shows("notice-icon:error"));
}

#[test]
fn anoints_settings_switch_off_badge_hotkey_and_missing_recipes_status() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Anoints);
    assert!(opened.shows("settings-anoints-data:데이터 팩에 조합 자료가 없습니다"));
    opened.open_section("general");
    assert!(!opened.shows("settings-section-anoints-off"));
    opened.open_section("anoints");
    assert!(opened.shows("notice-icon:error"));
    opened.click("settings-anoints-enabled");
    opened.open_section("general");
    assert!(opened.shows("settings-section-anoints-off"));
    opened.open_section("anoints");
    opened.click("settings-toggle_anoints-value:(없음)");
    assert!(!opened.shows("settings-recording"));
    opened.click("settings-anoints-enabled");
    opened.click("settings-toggle_anoints-value:(없음)");
    assert!(opened.shows("settings-recording"));
}

#[test]
fn essence_tooltip_toggle_is_blocked_while_cheatsheets_are_disabled() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::CheatSheets);
    opened.click("settings-cheatsheets-enabled");
    opened.click("settings-essence_tooltip");
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
    opened.click("settings-cheatsheets-enabled");
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 0);
    opened.click("settings-essence_tooltip");
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.cheatsheets.enabled);
    assert!(!saved.cheatsheets.essence_tooltip);
}

#[test]
fn disabling_rune_prices_preserves_stash_color_draft() {
    let (mut o, _dir, _path) = open_rune_settings();
    let color = settings_edit_input(&mut o, SettingKey::StashNinjaTextColor);
    color.update(&mut o.cx, |input, cx| input.set_text("ABC", cx));
    o.cx.run_until_parked_with_frame();
    o.click("settings-rune_ninja-enabled");
    assert_eq!(color.read_with(&o.cx, |i, _| i.text().to_owned()), "ABC");
    assert!(o.shows("settings-apply-band"));
}

#[test]
fn rune_ninja_edits_validate_revert_and_save() {
    use SettingKey::*;
    let (mut o, _dir, path) = open_rune_settings();
    let set = |o: &mut Opened, key, text: &str| {
        settings_edit_input(o, key).update(&mut o.cx, |input, cx| input.set_text(text, cx));
        o.cx.run_until_parked_with_frame();
    };
    set(&mut o, RuneNinjaAutocorrect, "abc=>def");
    set(&mut o, RuneNinjaColorHigh, "ZZ");
    o.click("settings-revert");
    for key in [RuneNinjaAutocorrect, RuneNinjaColorHigh] {
        let input = settings_edit_input(&mut o, key);
        assert!(input.read_with(&o.cx, |i, _| i.text().is_empty()));
    }
    for selector in [
        "rune-ocr-en",
        "rune-ocr-auto",
        "rune-ocr-ko",
        "settings-hold_ctrl",
        "settings-troubleshoot",
        "settings-font_size-plus",
    ] {
        o.click(selector);
    }
    set(&mut o, RuneNinjaColorHigh, "ZZ");
    set(&mut o, RuneNinjaFontSize, "9");
    set(&mut o, RuneNinjaAutocorrect, "abc=>def");
    o.click("settings-rune_ninja-enabled");
    assert!(!o.shows("settings-apply-band"));
    o.click("settings-rune_ninja-enabled");
    assert!(o.shows("settings-color_high-value:"));
    assert!(o.shows("settings-font_size-value:21"));
    set(&mut o, RuneNinjaFontSize, "49");
    assert!(o.shows("settings-apply-band"));
    set(&mut o, RuneNinjaFontSize, "48");
    for (key, selector) in [
        (
            RuneNinjaColorHigh,
            "settings-color_high-error:색은 6자리 16진수여야 합니다",
        ),
        (
            RuneNinjaColorStack,
            "settings-color_stack-error:색은 6자리 16진수여야 합니다",
        ),
        (
            RuneNinjaColorUnknown,
            "settings-color_unknown-error:색은 6자리 16진수여야 합니다",
        ),
    ] {
        set(&mut o, key, "ZZZZZZ");
        assert!(o.shows(selector));
        assert!(o.shows("settings-apply-band"));
        set(&mut o, key, "AA11CC");
        assert!(!o.shows(selector));
    }
    o.click("rune-reset-color_high");
    // 기본 규칙 뒤에 더한 규칙의 삭제 버튼.
    let added = exile_core::rune_ninja::default_autocorrect_entries().len();
    let added: &'static str = format!("rune-delete-{added}").leak();
    set(&mut o, RuneNinjaAutocorrect, "bad");
    assert!(o.shows("input-note:원문=>치환문 형식"));
    o.click("rune-add");
    assert!(!o.shows(added));
    set(&mut o, RuneNinjaAutocorrect, "abc,xyz=>def");
    o.click("rune-add");
    assert!(o.shows(added));
    o.click("rune-delete-0");
    assert!(!o.shows(added));
    o.click("settings-undo");
    assert!(o.shows(added));
    o.click("rune-delete-0");
    activate(&mut o);
    o.click("rune-defaults");
    assert!(
        o.shows("rune-defaults"),
        "한 번 누르는 것으로는 바꾸지 않는다"
    );
    hold_open_menu(&mut o, "rune-defaults", 500);
    assert!(o.shows("rune-defaults-disabled"));
    assert!(!o.shows("settings-undo"));
    set(&mut o, RuneNinjaAutocorrect, "abc,xyz=>def");
    o.click("settings-autocorrect");
    o.cx.simulate_keystrokes("enter");
    o.settle();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    let saved = saved.rune_ninja;
    assert!(saved.enabled && saved.hold_ctrl && saved.troubleshoot);
    assert_eq!(saved.ocr_language, "ko");
    assert_eq!(saved.font_size, 48);
    assert!(saved.color_high.is_empty());
    assert_eq!(saved.color_stack, "AA11CC");
    assert_eq!(saved.color_unknown, "AA11CC");
    let mut rules = exile_core::rune_ninja::default_autocorrect_entries();
    rules.push("abc,xyz=>def".into());
    assert_eq!(saved.autocorrect, rules);
}

#[test]
fn rune_ninja_calibration_follows_mode_during_composition() {
    use exile_app::{
        calibration_store::Template, omni::TemplateCache,
        ui::settings_window::CalibrationTestResult,
    };
    use exile_core::{
        detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
        rune_ninja::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID},
        search_strings::SearchStrings,
    };
    let (mut o, _dir, path) = open_rune_settings();
    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.,
    };
    let ids = [RUNESHAPING_ID, RUNESHAPING_CONTROLLER_ID];
    let templates = TemplateCache(
        ids.map(|id| {
            (
                id.into(),
                vec![Ok(Template {
                    entry: CalibrationEntry {
                        id: id.into(),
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
                    image: Image::new(8, 8, vec![0; 256]).unwrap().into(),
                })],
            )
        })
        .into(),
    );
    let saved = SearchStrings::parse(&path, "").unwrap();
    o.view.update(&mut o.cx, |view, cx| {
        view.update_search_calibration(&saved, &templates, true, true, Some(&context), cx)
    });
    o.cx.run_until_parked_with_frame();
    let input = settings_edit_input(&mut o, SettingKey::RuneNinjaColorHigh);
    assert_settings_button_guards(&mut o, "rune-calibrate", &input, |o| {
        assert!(o.events.borrow().is_empty())
    });
    for id in ids {
        assert!(!o.shows("search-calibration-test-Found"));
        for (selector, test) in [("rune-calibrate", false), ("rune-test", true)] {
            o.click(selector);
            assert_eq!(
                o.events.borrow_mut().pop(),
                Some(SettingsEvent::Calibrate {
                    list_id: id.into(),
                    test
                })
            );
        }
        o.view.update(&mut o.cx, |view, cx| {
            view.set_calibration_test(id.into(), CalibrationTestResult::Found, cx)
        });
        o.cx.run_until_parked_with_frame();
        assert!(o.shows("search-calibration-test-Found"));
        o.open_section("general");
        o.click("settings-controller_mode");
        o.open_section("rune-ninja");
    }
}

#[test]
fn map_events_have_their_own_page_only_in_poe1() {
    let nav = "settings-section-map-events";
    let (mut o, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    assert!(o.shows(nav));
    assert!(o.shows("settings-section-map-events-off"));
    o.open_section("map-events");
    o.click("settings-map_events-enabled");
    o.open_section("general");
    assert!(!o.shows("settings-section-map-events-off"));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let settings = SettingsStore::new(
        Settings {
            game: Game::Poe2,
            ..Default::default()
        },
        path.clone(),
        path.with_file_name("search_strings.toml"),
        |_| Ok(()),
    );
    let mut o = open_configured_for_game(settings, SettingsSection::MapEvents, Game::Poe2);
    assert!(!o.shows(nav));
    assert!(!o.shows("settings-infamous"));
    assert!(o.shows("settings-font-select"));
}

#[test]
fn rune_ninja_poe1_only_shows_a_notice() {
    let (mut o, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    o.open_section("rune-ninja");
    assert!(o.shows("rune-poe2-only"));
    assert!(!o.shows("settings-rune_ninja-enabled"));
}

#[test]
fn composition_updates_note_title_before_switching_tabs() {
    let (mut opened, _dir) = open_memo();
    opened.click("qol-add-tab");
    opened.click("qol-title");
    opened.cx.simulate_keystrokes("ctrl-a");
    let input = opened.view.read_with(&opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "장비", None, window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("qol-tab-title:장비"));
    opened.click("qol-tab-0");
    assert!(!input.read_with(&opened.cx, |input, _| input.is_composing()));
    opened.click("qol-tab-1");
    assert!(opened.shows("qol-tab-title:장비"));
}

#[test]
fn page_messages_fresh_failure_shows_over_a_pending_restart_and_then_returns_it() {
    let (mut opened, dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    assert!(!dir.path().join("guide").exists());
    edit_path(&mut opened, SettingKey::DatapackDir, "other-pack");
    assert!(opened.shows("settings-apply-band"));
    opened.click("settings-open-guide-folder");
    assert!(opened.shows("settings-shortcut-error"));
    assert!(!opened.shows("settings-apply-band"));
    opened.open_section("general");
    assert!(!opened.shows("settings-shortcut-error"));
    assert!(opened.shows("settings-apply-band"));
}

#[test]
fn page_messages_calibration_state_leaves_the_rows_in_place() {
    let (mut o, _dir, _path) = open_rune_settings();
    assert!(o.shows("rune-disconnected"));
    let row = o.cx.debug_bounds("rune-ocr-auto").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let saved = exile_core::search_strings::SearchStrings::parse(
        &dir.path().join("search_strings.toml"),
        "",
    )
    .unwrap();
    o.view.update(&mut o.cx, |view, cx| {
        view.update_search_calibration(
            &saved,
            &exile_app::omni::TemplateCache(Default::default()),
            true,
            true,
            None,
            cx,
        )
    });
    o.cx.run_until_parked_with_frame();
    assert!(!o.shows("rune-disconnected"));
    assert_eq!(o.cx.debug_bounds("rune-ocr-auto").unwrap(), row);
}

#[test]
fn search_and_other_pages_share_the_same_header_insets() {
    let bounds = [SettingsSection::MapInfo, SettingsSection::SearchStrings].map(|section| {
        let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, section);
        opened.cx.debug_bounds("settings-page-home").unwrap()
    });
    assert_eq!(bounds[0], bounds[1]);
}

#[test]
fn align_detail_hint_has_the_same_gap_as_other_sections() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    let home = opened.cx.debug_bounds("settings-page-home").unwrap();
    let hint = opened
        .cx
        .debug_bounds("settings-how-to-open:여는 방법: 지도 위에서 CapsLock")
        .unwrap();
    let gap = opened
        .cx
        .update(|window, cx| cx.global::<Theme>().px(14., window.scale_factor()));
    assert_eq!(hint.top() - home.bottom(), gap);
}

/// 주 스위치는 상태 문구와 함께 화면 제목 줄 오른쪽 끝에 있다.
#[test]
fn main_switches_sit_at_the_right_end_of_the_title_row() {
    use SettingsSection::*;
    for (section, switch) in [
        (Guide, "settings-guide-enabled"),
        (MapInfo, "settings-map_info-enabled"),
        (MapTracker, "settings-map_tracker-enabled"),
        (CheatSheets, "settings-cheatsheets-enabled"),
        (Anoints, "settings-anoints-enabled"),
        (StashNinja, "settings-stash_ninja-enabled"),
        (Memo, "settings-notepad_enabled"),
        (Alarm, "settings-alarm_enabled"),
        (ChatMacros, "settings-chat_macros-enabled"),
    ] {
        let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, section);
        let title = opened.cx.debug_bounds("settings-page-title").unwrap();
        let switch = opened.cx.debug_bounds(switch).unwrap();
        assert!(title.top() < switch.center().y && switch.center().y < title.bottom());
        let window = opened.cx.update(|window, _| window.viewport_size());
        assert!(window.width - switch.right() < gpui::px(30.), "{section:?}");
    }
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, RuneNinja);
    assert!(opened.shows("rune-poe2-only"));
    assert!(!opened.shows("settings-rune_ninja-enabled"));
}

#[test]
fn sections_stack_in_one_column_even_in_a_wide_window() {
    for (section, rows) in [
        (
            SettingsSection::Guide,
            ["section-title:단축키", "section-title:표시"],
        ),
        (
            SettingsSection::Advanced,
            ["section-title:화면 감지", "section-title:디버그"],
        ),
    ] {
        let (mut opened, _dir) = open_tall(section);
        let [first, second] = rows.map(|row| opened.cx.debug_bounds(row).unwrap());
        assert_eq!(first.left(), second.left());
        assert!(first.bottom() < second.top());
    }
}

fn guide_slots(names: [&str; 2]) -> Opened {
    let (mut opened, _dir, _) = open_pending_on(
        "[hotkeys]\ntoggle_settings = 'Ctrl+F2'\n",
        SettingsSection::Guide,
    );
    opened.click("settings-guide-tab-character");
    opened.session.update(&mut opened.cx, |model, cx| {
        model.session.track_character(1, names[0]).unwrap();
        let second = model.session.add_slot().unwrap();
        model.session.track_character(second, names[1]).unwrap();
        model.session.select_slot(1).unwrap();
        cx.notify();
    });
    opened.cx.run_until_parked_with_frame();
    opened
}

fn tracked(opened: &mut Opened, slot: u8) -> String {
    opened.session.read_with(&opened.cx, |model, _| {
        model
            .session
            .slot_state(slot)
            .unwrap()
            .character_name
            .clone()
    })
}

#[test]
fn settings_hotkey_commits_focused_tracked_character_before_close() {
    let mut o = guide_slots(["Alpha", "Bravo"]);
    activate(&mut o);
    o.click("character-tracked");
    o.cx.simulate_keystrokes("ctrl-a backspace");
    o.cx.simulate_input("Bravo");
    o.cx.simulate_keystrokes("ctrl-f2");
    assert!(o.events.borrow().is_empty());
    assert!(o.shows("settings-close-warning"));
    assert!(o.shows("character-tracked-error"));
    assert_eq!(tracked(&mut o, 1), "Alpha");

    o.cx.simulate_input("2");
    assert_eq!(tracked(&mut o, 1), "Alpha");
    let session = o.session.downgrade();
    let _on_close = o.cx.update(|_, cx| {
        cx.subscribe(&o.view, move |_, event: &SettingsEvent, cx| {
            if *event == SettingsEvent::Close {
                let session = session.upgrade().unwrap();
                let state = session.read(cx).session.active_state();
                assert_eq!(state.character_name, "Bravo2");
            }
        })
    });
    o.cx.simulate_keystrokes("ctrl-f2");
    assert_eq!(o.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn composing_tracked_character_blocks_restart_and_close_until_discarded() {
    let mut o = guide_slots(["Alpha", "Bravo"]);
    activate(&mut o);
    edit_path(&mut o, SettingKey::DatapackDir, "other-pack");
    assert!(o.shows("settings-apply"));
    o.click("character-tracked");
    let input = o
        .view
        .read_with(&o.cx, |view, _| view.rendered_text_input().unwrap().clone());
    input.update_in(&mut o.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(Some(0..5), "ㄱ", None, window, cx);
    });
    o.cx.run_until_parked_with_frame();
    assert!(o.shows("settings-apply-disabled"));
    edit_path(&mut o, SettingKey::DatapackDir, "");
    assert!(!o.shows("settings-apply-band"));
    assert!(!o.cx.simulate_close());
    o.cx.run_until_parked_with_frame();
    assert!(o.shows("settings-close-warning"));
    assert!(o.events.borrow().is_empty());
    assert_eq!(tracked(&mut o, 1), "Alpha");
    o.click("settings-close-discard");
    assert_eq!(o.events.borrow().as_slice(), [SettingsEvent::Close]);
    // 닫기 요청 뒤에 포커스를 잃어도 버린 이름이 등록되지 않는다.
    o.cx.update(|window, cx| window.blur(cx));
    o.cx.run_until_parked_with_frame();
    assert_eq!(tracked(&mut o, 1), "Alpha");
}

#[test]
fn a_typed_tracked_character_registers_on_enter_or_leaving_and_refuses_a_used_name() {
    let mut o = guide_slots(["Alpha", "Bravo"]);
    activate_window(&mut o.cx);
    let type_name = |o: &mut Opened, name: &str| {
        o.click("character-tracked");
        o.cx.simulate_keystrokes("ctrl-a backspace");
        o.cx.simulate_input(name);
    };
    type_name(&mut o, " Delta ");
    assert_eq!(tracked(&mut o, 1), "Alpha");
    o.cx.simulate_keystrokes("enter");
    assert_eq!(tracked(&mut o, 1), "Delta");

    type_name(&mut o, "Bravo");
    o.cx.simulate_keystrokes("enter");
    assert_eq!(tracked(&mut o, 1), "Delta");
    assert!(o.shows("character-tracked-error"));
    assert_eq!(
        o.cx.debug_bounds("input-invalid").unwrap(),
        o.cx.debug_bounds("character-tracked").unwrap()
    );
    o.cx.simulate_input("2");
    assert!(!o.shows("character-tracked-error"));

    // 칸을 떠나면 등록한다.
    o.click("settings-guide-tab-character");
    assert_eq!(tracked(&mut o, 1), "Bravo2");

    // 적는 동안 로그가 슬롯을 바꾸면 적던 이름이 새 슬롯에 붙지 않는다.
    type_name(&mut o, "Echo");
    o.session.update(&mut o.cx, |model, cx| {
        model.session.select_slot(2).unwrap();
        cx.notify();
    });
    o.cx.run_until_parked_with_frame();
    o.click("settings-guide-tab-character");
    assert_eq!(
        (tracked(&mut o, 1), tracked(&mut o, 2)),
        ("Bravo2".into(), "Bravo".into())
    );
}

#[test]
fn a_tracked_character_is_picked_from_the_names_seen_in_level_ups() {
    let mut o = guide_slots(["Alpha", "Bravo"]);
    o.click("character-tracked-list");
    assert!(!o.shows("settings-menu"));
    let level_up = |o: &mut Opened, name: &str| {
        o.session.update(&mut o.cx, |model, cx| {
            model.session.apply_log(
                &exile_core::log::LogEvent::LevelUp {
                    character: name.into(),
                    level: 3,
                },
                0,
            );
            cx.notify();
        });
        o.cx.run_until_parked_with_frame();
    };
    level_up(&mut o, "Charlie");
    level_up(&mut o, "Delta");
    o.click("character-tracked-list");
    let field = o.cx.debug_bounds("character-tracked").unwrap();
    let list = o.cx.debug_bounds("settings-menu").unwrap();
    assert!(
        list.top() >= field.bottom(),
        "목록이 입력칸을 가리면 안 된다"
    );
    // 떠 있는 목록은 물리 픽셀에 맞춰 놓여 반 픽셀까지 어긋난다.
    assert!((list.left() - field.left()).abs() < gpui::px(1.));
    assert_eq!(list.size.width, field.size.width);
    // 열려 있는 동안 순서가 바뀌어도 보이던 이름을 고른다.
    level_up(&mut o, "Echo");
    o.click("settings-menu-seen-1");
    assert_eq!(tracked(&mut o, 1), "Charlie");
    assert!(!o.shows("settings-menu"));
}

#[test]
fn a_refused_tracked_character_is_shown_with_the_refused_name_only() {
    let mut o = guide_slots(["Alpha", "Bravo"]);
    let select = |o: &mut Opened, slot| {
        o.session.update(&mut o.cx, |model, cx| {
            model.session.select_slot(slot).unwrap();
            cx.notify();
        });
        o.cx.run_until_parked_with_frame();
    };
    o.session.update(&mut o.cx, |model, _| {
        model.session.apply_log(
            &exile_core::log::LogEvent::LevelUp {
                character: "Bravo".into(),
                level: 3,
            },
            0,
        );
    });
    select(&mut o, 1);
    o.click("character-tracked-list");
    o.click("settings-menu-seen-0");
    assert_eq!(tracked(&mut o, 1), "Alpha");
    assert!(o.shows("character-tracked-error"));
    // 오류는 거절된 이름에만 붙는다.
    o.click("character-tracked");
    o.cx.simulate_keystrokes("ctrl-a backspace");
    o.cx.simulate_input("Alpha");
    assert!(
        !o.shows("character-tracked-error"),
        "제 캐릭터에는 오류가 없다"
    );
    o.cx.simulate_keystrokes("ctrl-a backspace");
    o.cx.simulate_input("Bravo");
    assert!(o.shows("character-tracked-error"));

    select(&mut o, 2);
    assert!(
        !o.shows("character-tracked-error"),
        "2번 슬롯은 제 캐릭터를 추적한다"
    );
}

#[test]
fn slot_switch_starts_on_and_toggles_only_itself() {
    let (mut o, _dir) = open(live("Gulim", 14));
    o.open_section("guide");
    o.click("settings-guide-tab-character");
    o.click("character-slot-switch");
    assert_eq!(
        o.changes(),
        [LiveSettings {
            guide: LiveGuideSettings {
                slot_switch: false,
                ..Default::default()
            },
            ..live("Gulim", 14)
        }]
    );
}

#[test]
fn gem_modal_sizes_to_content_with_a_maximum() {
    let dir = tempfile::tempdir().unwrap();
    let mut o = open_with(live("Gulim", 14), dir.path().join("settings.toml"), None);
    o.cx.simulate_scale_factor_change(1.);
    o.cx.simulate_resize(gpui::size(gpui::px(780.), gpui::px(820.)));
    o.cx.run_until_parked_with_frame();
    o.open_section("guide");
    o.click("settings-guide-tab-character");

    let pack = exile_core::datapack::DataPack::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini"),
        Game::Poe1,
    )
    .unwrap();
    // 젬 2줄짜리 PoB: 창 높이를 채우지 않고 내용만큼만 커진다.
    let two_gems = r#"<PathOfBuilding><Build className="Witch"/>
        <Skills><SkillSet id="1" title="Act 1"><Skill enabled="true">
            <Gem gemId="Metadata/Items/Gems/SkillGemFlameWall" nameSpec="Flame Wall" enabled="true"/>
            <Gem gemId="Metadata/Items/Gems/SupportGemAddedLightningDamage" nameSpec="Added Lightning Damage" enabled="true"/>
        </Skill></SkillSet></Skills></PathOfBuilding>"#;
    o.session.update(&mut o.cx, |model, cx| {
        let imported = exile_app::slots::ImportedPob::parse(two_gems.into(), &pack).unwrap();
        let token = model
            .session
            .begin_import(exile_app::slots::ImportTarget::Current)
            .unwrap();
        assert!(
            model
                .session
                .finish_import(token, Ok(imported), "synthetic")
        );
        cx.notify();
    });
    o.cx.run_until_parked_with_frame();
    o.click("character-open-gems");
    let short_modal = o.cx.debug_bounds("character-gems-modal").unwrap();
    let close = o.cx.debug_bounds("character-modal-close").unwrap();
    let flame =
        o.cx.debug_bounds("character-gem-Metadata/Items/Gems/SkillGemFlameWall")
            .unwrap();
    assert!(short_modal.contains(&flame.center()));
    assert!(short_modal.contains(&close.center()));
    assert!(
        short_modal.size.height < gpui::px(360.),
        "2줄 모달이 빈 공간을 채우면 안 된다: {short_modal:?}"
    );
    o.click("character-modal-close");

    // 젬 40줄짜리 PoB: 최대 높이를 넘지 않고 바닥 닫기 단추가 보인다.
    let many_gems = include_str!("../../../../core/tests/fixtures/pob/fixed_build.xml");
    o.session.update(&mut o.cx, |model, cx| {
        let imported = exile_app::slots::ImportedPob::parse(many_gems.into(), &pack).unwrap();
        let token = model
            .session
            .begin_import(exile_app::slots::ImportTarget::Current)
            .unwrap();
        assert!(
            model
                .session
                .finish_import(token, Ok(imported), "synthetic")
        );
        cx.notify();
    });
    o.cx.run_until_parked_with_frame();
    o.click("character-open-gems");
    let tall_modal = o.cx.debug_bounds("character-gems-modal").unwrap();
    let close = o.cx.debug_bounds("character-modal-close").unwrap();
    assert!(tall_modal.contains(&close.center()));
    assert!(
        tall_modal.size.height <= gpui::px(681.)
            && tall_modal.size.height > short_modal.size.height,
        "tall={tall_modal:?} short={short_modal:?}"
    );
}

#[test]
fn only_features_without_another_way_to_open_warn_about_a_missing_key() {
    let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::General);
    for section in [
        "settings-section-guide-no-hotkey",
        "settings-section-map-info-no-hotkey",
        "settings-section-map-tracker-no-hotkey",
        "settings-section-cheatsheets-no-hotkey",
        "settings-section-anoints-no-hotkey",
        "settings-section-memo-no-hotkey",
        "settings-section-alarm-no-hotkey",
        "settings-section-search-strings-no-hotkey",
    ] {
        assert!(!opened.shows(section), "{section}");
    }
    assert!(opened.shows("settings-section-chat-macros-no-hotkey"));
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::General);
    assert!(!opened.shows("settings-section-chat-macros-no-hotkey"));
}

#[test]
fn repeated_delete_before_redraw_keeps_the_next_alarm() {
    let (mut o, _dir) = open_alarm();
    o.delete_twice_before_redraw("qol-delete-timer-secs-300");
    assert!(o.shows("qol-delete-timer-secs-600"));
    assert!(o.shows("settings-deleted:5분"));
}

#[test]
fn level_up_preserves_a_tracked_name_in_progress() {
    let mut o = guide_slots(["", "Bravo"]);
    activate(&mut o);
    o.click("character-tracked");
    o.cx.simulate_input("Draft");
    let input = o
        .view
        .read_with(&o.cx, |view, _| view.rendered_text_input().unwrap().clone());
    input.update_in(&mut o.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
    });
    o.session.update(&mut o.cx, |model, cx| {
        model.session.apply_log(
            &exile_core::log::LogEvent::LevelUp {
                character: "Auto".into(),
                level: 3,
            },
            0,
        );
        cx.notify();
    });
    o.cx.run_until_parked_with_frame();
    assert_eq!(tracked(&mut o, 1), "Auto");
    input.read_with(&o.cx, |input, _| {
        assert_eq!(input.text(), "Draftㄱ");
        assert!(input.is_composing());
    });
}

#[test]
fn restart_explains_a_rejected_tracked_name_on_other_pages() {
    let mut o = guide_slots(["Alpha", "Bravo"]);
    activate(&mut o);
    edit_path(&mut o, SettingKey::DatapackDir, "other-pack");
    o.click("character-tracked");
    o.cx.simulate_keystrokes("ctrl-a backspace");
    o.cx.simulate_input("Bravo");
    o.cx.simulate_keystrokes("enter");
    o.open_section("advanced");
    assert!(o.shows("settings-apply-disabled"));
    o.click("settings-apply-tracked-dirty");
    assert!(o.shows("character-tracked-error"));
}

#[test]
fn rune_debug_help_avoids_unavailable_alt_chords() {
    for (key, available) in [
        ("F4", false),
        ("Tab", false),
        ("Alt+F8", false),
        ("F8", true),
        ("`", true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.hotkeys.guide_hint = None;
        settings.hotkeys.guide_next = settings.hotkeys.omni;
        settings.hotkeys.omni = Hotkey::parse(key).unwrap();
        settings.rune_ninja.enabled = true;
        let store = SettingsStore::new(
            settings,
            dir.path().join("settings.toml"),
            dir.path().join("search.toml"),
            |_| Ok(()),
        );
        let mut o = open_configured_for_game(store, SettingsSection::General, Game::Poe2);
        o.open_section("rune-ninja");
        let normal = format!(
            "settings-help-{}",
            SettingKey::RuneNinjaTroubleshoot.label(Game::Poe2)
        )
        .leak();
        assert_eq!(o.shows(normal), available, "{key}");
        assert!(o.shows("keycap:Ctrl:Ctrl"));
        assert_eq!(
            o.shows(format!("keycap:Alt+{key}:Alt").leak()),
            available,
            "{key}"
        );
        if available {
            assert!(o.shows(format!("keycap:Alt+{key}:{key}").leak()));
        }
        if !available {
            let target =
                o.cx.debug_bounds("settings-help-문제 해결 모드")
                    .unwrap()
                    .center();
            o.cx.simulate_mouse_move(target, None, Modifiers::default());
            advance(&mut o, 600);
            assert!(o.shows("settings-hint"));
        }
    }
}

#[test]
fn add_actions_show_the_enter_key_inside_the_button() {
    for (section, button) in [
        (SettingsSection::Alarm, "qol-add-timer"),
        (SettingsSection::MapTracker, "settings-map-note-add"),
        (
            SettingsSection::Advanced,
            "settings-game_exe_names-add-disabled",
        ),
    ] {
        let (mut o, _dir) = open_tall(section);
        assert_enter_cap(&mut o, button);
    }
    let (mut o, _dir, _) = open_rune_settings();
    assert_enter_cap(&mut o, "rune-add");
}

fn assert_enter_cap(o: &mut Opened, button: &'static str) {
    let bounds = o.cx.debug_bounds(button).expect(button);
    let cap = o.cx.debug_bounds("keycap:Enter:Enter").expect(button);
    assert!(bounds.contains(&cap.center()), "{button}");
}

#[test]
fn list_editors_add_below_their_rows() {
    let (mut o, _dir, _) = open_rune_settings();
    let last = exile_core::rune_ninja::default_autocorrect_entries().len() - 1;
    let last: &'static str = format!("rune-delete-{last}").leak();
    let row = o.cx.debug_bounds(last).unwrap();
    let add = o.cx.debug_bounds("rune-add").unwrap();
    assert!(row.bottom() <= add.top());
}
