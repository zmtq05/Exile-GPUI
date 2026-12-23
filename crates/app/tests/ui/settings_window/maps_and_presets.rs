use super::*;

#[test]
fn map_tracker_display_and_tracking_toggles_save() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    opened.click("settings-hide_when_paused");
    opened.click("settings-track_side_areas");
    opened.click("settings-mechanic-harvest:true");
    opened.click("settings-mechanic-blight:true");
    opened.click("settings-mechanic-blight:false");
    assert!(opened.shows("settings-mechanic-blight:true"));
    assert!(opened.shows("settings-mechanic-harvest:false"));
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 3);

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.map_tracker.hide_when_paused);
    assert!(!saved.map_tracker.track_side_areas);
    assert_eq!(saved.map_tracker.untracked_mechanics, ["harvest"]);
}

#[test]
fn map_notes_card_adds_removes_and_edits_past_run_notes() {
    use exile_app::ui::map_tracker::MapNoteAction;
    use exile_core::map_tracker::{MapNote, MapRunRecord};

    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    assert!(opened.shows("settings-map-notes"));
    let run = |started_at: &str, note: &str| MapRunRecord {
        started_at: started_at.into(),
        area_id: "MapSynthetic".into(),
        name: "견본 지도".into(),
        level: 80,
        elapsed_secs: 75,
        deaths: 0,
        portals: 1,
        mechanics: Vec::new(),
        note: note.into(),
    };
    publish_notes(
        &mut opened,
        vec![MapNote {
            text: "키락".into(),
            runs_left: None,
        }],
        vec![
            run("2026-01-01T00:00:02Z", ""),
            run("2026-01-01T00:00:01Z", "보스"),
        ],
    );
    assert!(opened.shows("settings-map-run-time-0:01/01 09:00"));
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("2#보스");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    opened.click("settings-map-note-remove:키락");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-map-run-input"));
    opened.click("settings-map-run-edit-1");
    opened.cx.run_until_parked();
    opened.click("settings-map-run-input");
    opened.cx.simulate_keystrokes("end");
    opened.cx.simulate_input("!");
    opened.click("settings-map-run-done");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-map-run-input"));
    assert_eq!(
        map_note_events(&opened),
        [
            MapNoteAction::Add("2#보스".into()),
            MapNoteAction::Remove("키락".into()),
            MapNoteAction::EditRun {
                started_at: "2026-01-01T00:00:01Z".into(),
                area_id: "MapSynthetic".into(),
                note: "보스!".into(),
            },
        ]
    );
    assert!(opened.changes().is_empty(), "메모는 설정 변경이 아니다");
}

fn map_note_events(opened: &Opened) -> Vec<exile_app::ui::map_tracker::MapNoteAction> {
    opened
        .events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            SettingsEvent::MapNote(action) => Some(action.clone()),
            SettingsEvent::GameKeysRead { .. }
            | SettingsEvent::LoadPriceLeagues
            | SettingsEvent::Close
            | SettingsEvent::StashNinja(_)
            | SettingsEvent::Calibrate { .. } => None,
        })
        .collect()
}

fn publish_notes(
    opened: &mut Opened,
    notes: Vec<exile_core::map_tracker::MapNote>,
    runs: Vec<exile_core::map_tracker::MapRunRecord>,
) {
    opened.cx.update(|_, cx| {
        cx.set_global(exile_app::ui::map_tracker::MapDisplay {
            enabled: true,
            snapshot: exile_core::map_tracker::MapTrackerSnapshot {
                notes,
                recent_runs: runs,
                ..Default::default()
            }
            .into(),
        })
    });
    opened.cx.run_until_parked();
}

#[test]
fn full_map_notes_keep_new_text_and_accept_run_count_updates() {
    use exile_app::ui::map_tracker::MapNoteAction;
    use exile_core::map_tracker::{MAX_MAP_NOTES, MapNote};

    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let notes: Vec<_> = (0..MAX_MAP_NOTES)
        .map(|index| MapNote {
            text: format!("메모{index}"),
            runs_left: None,
        })
        .collect();
    publish_notes(&mut opened, notes.clone(), Vec::new());
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("새 메모");
    opened.cx.simulate_keystrokes("enter");
    opened.click("settings-map-note-add");
    opened.cx.run_until_parked();
    assert!(map_note_events(&opened).is_empty());

    publish_notes(&mut opened, notes[1..].to_vec(), Vec::new());
    opened.click("settings-map-note-input");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert_eq!(
        map_note_events(&opened),
        [MapNoteAction::Add("새 메모".into())]
    );

    publish_notes(&mut opened, notes, Vec::new());
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("3#메모0");
    opened.click("settings-map-note-add");
    opened.cx.run_until_parked();
    assert_eq!(
        map_note_events(&opened),
        [
            MapNoteAction::Add("새 메모".into()),
            MapNoteAction::Add("3#메모0".into()),
        ]
    );
}

#[test]
fn a_new_map_note_blocks_close_until_added_or_cleared() {
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    publish_notes(&mut opened, Vec::new(), Vec::new());
    edit_path(&mut opened, SettingKey::DatapackDir, "restart-pack");
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("지도 메모");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-apply-disabled"));
    assert!(opened.shows("settings-apply-map-note-dirty"));
    edit_path(&mut opened, SettingKey::DatapackDir, "");
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-map-note-add");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(map_note_events(&opened).len(), 1);
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("   ");
    opened.click("settings-close");
    assert!(!opened.shows("settings-close-warning"));
}

#[test]
fn unchanged_past_run_note_with_trailing_space_in_csv_allows_close() {
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let (runs, _) = exile_core::map_tracker::parse_map_history_csv(
        "2026-01-01T00:00:01Z,MapSynthetic,견본 지도,80,75,0,1,,\"보스 \"\n",
    );
    publish_notes(&mut opened, Vec::new(), runs);
    opened.click("settings-map-run-edit-0");
    opened.click("settings-close");
    assert!(
        !opened.shows("settings-close-warning"),
        "CSV에서 읽은 메모를 고치지 않았으면 끝 공백이 있어도 닫혀야 한다"
    );
}

#[test]
fn past_run_note_is_saved_as_typed_and_never_blocks_close() {
    use exile_app::ui::map_tracker::MapNoteAction;
    use exile_core::map_tracker::MapRunRecord;

    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let run = |started_at: &str, note: &str| MapRunRecord {
        started_at: started_at.into(),
        area_id: "MapSynthetic".into(),
        name: "견본 지도".into(),
        level: 80,
        elapsed_secs: 75,
        deaths: 0,
        portals: 1,
        mechanics: Vec::new(),
        note: note.into(),
    };
    publish_notes(
        &mut opened,
        Vec::new(),
        vec![
            run("2026-01-01T00:00:02Z", ""),
            run("2026-01-01T00:00:01Z", "보스"),
        ],
    );
    opened.click("settings-map-run-edit-1");
    opened.click("settings-map-run-input");
    opened.cx.simulate_keystrokes("end");
    opened.cx.simulate_input(" ");
    opened.cx.run_until_parked();
    assert!(
        map_note_events(&opened).is_empty(),
        "저장할 때 지우는 끝 공백은 바뀐 글이 아니다"
    );

    opened.cx.simulate_input("처치");
    opened.cx.run_until_parked();
    assert_eq!(
        map_note_events(&opened).last(),
        Some(&MapNoteAction::EditRun {
            started_at: "2026-01-01T00:00:01Z".into(),
            area_id: "MapSynthetic".into(),
            note: "보스 처치".into(),
        })
    );
    opened.click("settings-map-run-edit-0");
    opened.click("settings-close");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(opened.events.borrow().last(), Some(&SettingsEvent::Close));
}

#[test]
fn past_run_note_editor_survives_the_run_leaving_the_recent_list() {
    use exile_app::ui::map_tracker::MapNoteAction;
    use exile_core::map_tracker::MapRunRecord;

    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let run = |second: u32| MapRunRecord {
        started_at: format!("2026-01-01T00:00:{second:02}Z"),
        area_id: "MapSynthetic".into(),
        name: "견본 지도".into(),
        level: 80,
        elapsed_secs: 75,
        deaths: 0,
        portals: 1,
        mechanics: Vec::new(),
        note: String::new(),
    };
    let mut runs: Vec<_> = (1..=10).rev().map(run).collect();
    publish_notes(&mut opened, Vec::new(), runs.clone());
    opened.click("settings-map-run-edit-9");
    opened.click("settings-map-run-input");
    opened.cx.simulate_input("보");
    opened.cx.run_until_parked();

    runs.insert(0, run(11));
    publish_notes(&mut opened, Vec::new(), runs);
    assert!(opened.shows("settings-map-run-input"));
    opened.click("settings-map-run-input");
    opened.cx.simulate_keystrokes("end");
    opened.cx.simulate_input("스");
    opened.cx.run_until_parked();
    opened.click("settings-map-run-done");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-map-run-input"));
    assert_eq!(
        map_note_events(&opened).last(),
        Some(&MapNoteAction::EditRun {
            started_at: "2026-01-01T00:00:01Z".into(),
            area_id: "MapSynthetic".into(),
            note: "보스".into(),
        })
    );
}

#[test]
fn map_notes_follow_the_running_tracker_not_the_saved_or_draft_settings() {
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    opened
        .cx
        .update(|_, cx| cx.set_global(exile_app::ui::map_tracker::MapDisplay::default()));
    opened.cx.run_until_parked();
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("보스");
    opened.cx.simulate_keystrokes("enter");
    opened.click("settings-map-note-add");
    opened.cx.run_until_parked();
    assert!(
        !opened
            .events
            .borrow()
            .iter()
            .any(|event| matches!(event, SettingsEvent::MapNote(_))),
        "설정은 켜져 있어도 실행 중인 트래커가 꺼져 있으면 받지 않는다"
    );
}

#[test]
fn portal_reminder_key_records_and_saves() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    assert!(opened.shows("settings-portal_reminder-value:(없음)"));
    record(&mut opened, "settings-portal_reminder", "t");
    assert!(opened.shows("settings-portal_reminder-value:T"));

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        saved.hotkeys.portal_reminder,
        Some(Hotkey::parse("T").unwrap())
    );
}

#[test]
fn map_info_recall_hold_toggle_saves_and_follows_the_module_switch() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    assert!(opened.shows("settings-map_info_recall-value:(없음)"));
    opened.click("settings-map_info-enabled");
    opened.click("settings-recall_hold");
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
    opened.click("settings-map_info-enabled");
    opened.click("settings-recall_hold");
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.map_info.enabled);
    assert!(!saved.map_info.recall_hold);
}

#[test]
fn hold_view_toggles_save_and_follow_their_feature_switches() {
    let source = DEFAULT_SETTINGS_TOML.replace("alarm_enabled = true", "alarm_enabled = false");
    let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::General);
    assert!(opened.shows("settings-guide_hint-value:Tab"));
    opened.click("settings-alarm");
    assert_eq!(
        saved_changes(&source, &path),
        0,
        "끈 기능의 창은 고를 수 없습니다"
    );
    opened.click("settings-map_tracker");
    assert_eq!(saved_changes(&source, &path), 1);

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.hold_view.alarm && saved.hold_view.notepad && saved.hold_view.map_info);
    assert!(!saved.hold_view.map_tracker);
}

#[test]
fn disabled_map_tracker_blocks_display_and_tracking_toggles() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    opened.click("settings-map_tracker-enabled");
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
    for toggle in [
        "settings-hide_when_paused",
        "settings-track_side_areas",
        "settings-mechanic-harvest:true",
        "settings-portal_reminder",
    ] {
        opened.click(toggle);
        assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
    }

    opened.click("settings-map_tracker-enabled");
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 0);
    opened.click("settings-hide_when_paused");
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);
    opened.click("settings-track_side_areas");
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 2);

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.map_tracker.enabled);
    assert!(saved.map_tracker.hide_when_paused);
    assert!(!saved.map_tracker.track_side_areas);
}

#[test]
fn disabling_map_info_restores_last_valid_threshold_and_saves_it() {
    let (mut opened, _dir, path) =
        open_pending_on("[map_info]\nmin_quantity = 60\n", SettingsSection::MapInfo);
    let input = settings_edit_input(&mut opened, SettingKey::MapInfoMinQuantity);
    for value in ["72", "1000", ""] {
        input.update(opened.cx, |input, cx| input.set_text(value, cx));
        opened.cx.run_until_parked();
    }
    assert!(opened.shows("settings-apply-band"));
    opened.click("settings-map_info-enabled");
    assert_eq!(
        input.read_with(opened.cx, |input, _| input.text().to_owned()),
        "72"
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!saved.map_info.enabled);
    assert_eq!(saved.map_info.min_quantity, 72);
}

#[test]
fn map_info_threshold_error_sits_under_its_own_input() {
    for (key, column, error) in [
        (
            SettingKey::MapInfoMinQuantity,
            "settings-min_quantity",
            "settings-min_quantity-error:0~999 사이여야 합니다",
        ),
        (
            SettingKey::MapInfoMinRarity,
            "settings-min_rarity",
            "settings-min_rarity-error:0~999 사이여야 합니다",
        ),
        (
            SettingKey::MapInfoMinPackSize,
            "settings-min_pack_size",
            "settings-min_pack_size-error:0~999 사이여야 합니다",
        ),
    ] {
        let (mut opened, _dir, _) =
            open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
        settings_edit_input(&mut opened, key)
            .update(opened.cx, |input, cx| input.set_text("1000", cx));
        opened.cx.run_until_parked();

        let input = opened.cx.debug_bounds(column).unwrap();
        let error = opened.cx.debug_bounds(error).unwrap();
        let mods = opened.cx.debug_bounds("settings-map-mod-card").unwrap();
        assert!(error.top() >= input.bottom(), "{column}");
        assert!(error.bottom() <= mods.top(), "{column}");
        assert!(error.left() <= input.center().x && input.center().x <= error.right());
    }
}

#[test]
fn map_info_threshold_steppers_share_a_row_and_save() {
    let (mut opened, _dir, path) =
        open_pending_on("[map_info]\nmin_quantity = 998\n", SettingsSection::MapInfo);
    let plus = [
        "settings-min_quantity-plus",
        "settings-min_rarity-plus",
        "settings-min_pack_size-plus",
    ];
    assert!(opened.shows("settings-min_rarity"));
    let [quantity, rarity, pack] =
        plus.map(|selector| opened.cx.debug_bounds(selector).unwrap().center());
    assert_eq!(quantity.y, rarity.y);
    assert_eq!(rarity.y, pack.y);
    assert!(quantity.x < rarity.x && rarity.x < pack.x);

    opened.click("settings-map_info-enabled");
    for selector in [
        "settings-min_quantity-plus-disabled",
        "settings-min_rarity-plus-disabled",
        "settings-min_pack_size-plus-disabled",
    ] {
        assert!(opened.shows(selector), "{selector}");
        opened.click(selector);
    }
    assert_eq!(saved_changes("[map_info]\nmin_quantity = 998\n", &path), 1);
    opened.click("settings-map_info-enabled");
    for selector in plus {
        opened.click(selector);
    }
    assert_eq!(
        settings_edit_input(&mut opened, SettingKey::MapInfoMinQuantity)
            .read_with(opened.cx, |input, _| input.text().to_owned()),
        "999"
    );
    assert!(opened.shows("settings-min_quantity-plus-disabled"));
    settings_edit_input(&mut opened, SettingKey::MapInfoMinPackSize)
        .update(opened.cx, |input, cx| input.set_text("37", cx));
    opened.cx.run_until_parked();
    opened.click("settings-min_pack_size-plus");
    opened.click("settings-min_rarity-minus");
    assert_eq!(
        settings_edit_input(&mut opened, SettingKey::MapInfoMinRarity)
            .read_with(opened.cx, |input, _| input.text().to_owned()),
        "0"
    );
    opened.click("settings-min_rarity-plus");
    assert_eq!(saved_changes("[map_info]\nmin_quantity = 998\n", &path), 3);

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.map_info.min_quantity, 999);
    assert_eq!(saved.map_info.min_rarity, 5);
    assert_eq!(saved.map_info.min_pack_size, 42);
}

#[test]
fn map_tracker_section_records_and_clears_its_hotkey() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-맵핑 트래커");
    assert!(opened.shows("settings-toggle_map_tracker-value:(없음)"));
    record(&mut opened, "settings-toggle_map_tracker", "f8");
    assert!(opened.shows("settings-toggle_map_tracker-value:F8"));
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);

    opened.click("settings-toggle_map_tracker");
    opened.click("settings-toggle_map_tracker-clear");
    assert!(opened.shows("settings-toggle_map_tracker-value:(없음)"));
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 0);
}

#[test]
fn map_mod_controls_list_the_current_games_rules_and_poe2_saves_preserve_map_info() {
    let source = concat!(
        "[debug]\npanel = false\n\n",
        "[map_info]\nenabled = true # 맵 설정\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, source).unwrap();

    for game in [Game::Poe1, Game::Poe2] {
        let poe1 = game == Game::Poe1;
        let mut base = Settings::parse(&path, source).unwrap();
        base.game = game;
        let settings = SettingsStore::new(
            base,
            path.clone(),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(settings, SettingsSection::MapInfo, game);
        assert!(opened.shows("settings-section-지도 정보"));
        assert!(opened.shows("settings-map_info-enabled"));
        assert!(opened.shows(MAP_MOD_SEARCH));
        assert_eq!(opened.shows("map-mod-chip-crit-badge:주의"), poe1);
        assert_eq!(opened.shows("map-mod-chip-poe2_max_res-badge:치명"), !poe1);
        assert!(!opened.shows("settings-apply-band"));

        if game == Game::Poe2 {
            opened.click("settings-section-일반");
            assert!(opened.shows("settings-font-select"));
            assert!(!opened.shows("settings-font-input"));
            opened.click("settings-section-고급");
            opened.click("settings-panel");
            assert_eq!(opened.outcomes.borrow().as_slice(), [ApplyResult::Applied]);
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                source.replace("panel = false", "panel = true")
            );
        }
    }
}

#[test]
fn poe2_applies_unrelated_edits_and_preserves_map_thresholds() {
    let source = concat!(
        "[timing]\r\ncopy_wait_ms = 100 # 대기\r\n\r\n",
        "[map_info]\r\nenabled = true # 맵 설정\r\n",
        "min_rarity = 25 # 희귀도\r\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, source).unwrap();
    let mut base = Settings::parse(&path, source).unwrap();
    base.game = Game::Poe2;
    let settings = SettingsStore::new(
        base,
        path.clone(),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened = open_configured_for_game(settings, SettingsSection::Advanced, Game::Poe2);
    assert!(!opened.shows("settings-apply-band"));

    opened.click("settings-copy_wait_ms-plus");

    assert_eq!(opened.outcomes.borrow().as_slice(), [ApplyResult::Applied]);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        source.replace("copy_wait_ms = 100", "copy_wait_ms = 110")
    );
}

#[test]
fn map_mod_chips_cycle_independently_of_settings() {
    const REFLECT: &str = "map-mod-chip-reflect_phys";
    const REFLECT_CRITICAL: &str = "map-mod-chip-reflect_phys-badge:치명";
    const REFLECT_WARN: &str = "map-mod-chip-reflect_phys-badge:주의";
    const REFLECT_INFO: &str = "map-mod-chip-reflect_phys-badge:참고";
    const REFLECT_IGNORED: &str = "map-mod-chip-reflect_phys-badge:무해";
    let source = "# 설정 보존\n[map_info]\nenabled = true\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::MapInfo);
    assert!(opened.shows(REFLECT_CRITICAL));
    assert!(!opened.shows("settings-apply-band"));

    for badge in [
        REFLECT_IGNORED,
        REFLECT_INFO,
        REFLECT_WARN,
        REFLECT_CRITICAL,
    ] {
        opened.click(REFLECT);
        assert!(opened.shows(badge));
        assert!(!opened.shows("settings-apply-band"));
    }

    assert!(opened.shows("map-mod-chip-poison_bleed-badge:참고"));
    for badge in [
        "map-mod-chip-poison_bleed-badge:주의",
        "map-mod-chip-poison_bleed-badge:치명",
        "map-mod-chip-poison_bleed-badge:무해",
        "map-mod-chip-poison_bleed-badge:참고",
    ] {
        opened.click("map-mod-chip-poison_bleed");
        assert!(opened.shows(badge));
    }
    assert!(!opened.shows("settings-apply-band"));

    opened.click(REFLECT);
    assert!(opened.shows(REFLECT_IGNORED));
    right_click(&mut opened, REFLECT);
    assert!(opened.shows(REFLECT_CRITICAL));
    opened.click(REFLECT);
    opened.click("settings-map_info-enabled");
    assert!(opened.shows(REFLECT));
    assert!(opened.shows(MAP_MOD_SEARCH));
    assert!(opened.shows(REFLECT_IGNORED));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        source.replace("true", "false")
    );
}

#[test]
fn returning_to_fonts_preserves_map_mod_search_composition_and_requires_a_left_click() {
    let (mut opened, _dir, _) = open_pending(MAP_SETTINGS);
    open_font_dropdown(&mut opened);
    let font_row = "settings-font-row:굴림";
    let position = opened.cx.debug_bounds(font_row).unwrap().center();
    let modifiers = Modifiers::default();
    for (down, up) in [
        (MouseButton::Left, MouseButton::Right),
        (MouseButton::Right, MouseButton::Left),
        (MouseButton::Right, MouseButton::Right),
    ] {
        opened.cx.simulate_mouse_down(position, down, modifiers);
        opened.cx.simulate_mouse_up(position, up, modifiers);
        assert!(opened.changes().is_empty());
    }

    opened.click("settings-section-지도 정보");
    opened.click(MAP_MOD_SEARCH);
    let position = opened
        .cx
        .debug_bounds("settings-section-일반")
        .unwrap()
        .center();
    let search = opened.view.read_with(opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    let down = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    let mark = "없는 규칙";
    let start_composition = |window: &mut gpui::Window, cx: &mut gpui::App| {
        search.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, mark, None, window, cx);
        });
    };
    let check_mark = |opened: &mut Opened| {
        search.update_in(opened.cx, |input, window, cx| {
            assert_eq!(
                input.marked_text_range(window, cx),
                Some(0..mark.encode_utf16().count())
            );
            assert!(input.focus_handle(cx).is_focused(window));
        });
        assert!(opened.shows(MAP_MOD_SEARCH));
        assert!(opened.changes().is_empty());
    };
    for redraw in [false, true] {
        if redraw {
            opened.cx.update(start_composition);
            opened.cx.run_until_parked();
        }
        opened.cx.update(|window, cx| {
            if !redraw {
                start_composition(window, cx);
            }
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(result.default_prevented);
            assert!(!result.propagate);
        });
        opened
            .cx
            .simulate_mouse_up(position, MouseButton::Left, modifiers);
        check_mark(&mut opened);
        if redraw {
            opened
                .cx
                .simulate_mouse_down(position, MouseButton::Right, modifiers);
            opened
                .cx
                .simulate_mouse_up(position, MouseButton::Right, modifiers);
            check_mark(&mut opened);
        }
        search.update_in(opened.cx, |input, window, cx| {
            input.replace_text_in_range(None, "", window, cx);
        });
    }

    opened.cx.update(|window, cx| {
        let _ = window.dispatch_event(PlatformInput::MouseDown(down), cx);
        window.focus(&search.read(cx).focus_handle(cx), cx);
        start_composition(window, cx);
        let _ = window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
            }),
            cx,
        );
    });
    check_mark(&mut opened);
    search.update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
    opened.click("settings-section-일반");
    open_font_dropdown(&mut opened);
    opened.click(font_row);
    assert!(matches!(opened.changes().as_slice(), [live] if live.ui.font_family == "굴림"));
}

#[test]
fn map_mod_search_filters_committed_labels_ids_and_patterns_without_editing() {
    let (mut opened, _dir, path) = open_map_overrides();
    for query in [
        "  물리 피해 반사  ",
        "  ReFlEcT_PhYs  ",
        "  pHySiCaL tHoRnS  ",
        "몬스터가 받는 물리 피해의",
    ] {
        filter_map_mods(&mut opened, query);
        assert!(opened.shows(MAP_MOD_PHYS), "{query}");
        assert!(!opened.shows(MAP_MOD_ELE), "{query}");
        assert!(!opened.shows(MAP_MOD_SEARCH_EMPTY));
        assert!(opened.shows(MAP_MOD_COUNT_3));
        assert!(!opened.shows("settings-apply-band"));
    }

    filter_map_mods(&mut opened, "없는 규칙");
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows(MAP_MOD_SEARCH_EMPTY));
    assert!(!opened.shows(MAP_MOD_PHYS));
    assert!(opened.shows(MAP_MOD_COUNT_3));
    assert!(!opened.shows("settings-apply-band"));
    assert!(opened.outcomes.borrow().is_empty());
    assert!(opened.changes().is_empty());
    assert_eq!(std::fs::read_to_string(path).unwrap(), MAP_SETTINGS);

    filter_map_mods(&mut opened, "");
    assert!(opened.shows(MAP_MOD_PHYS));
    assert!(opened.shows(MAP_MOD_ELE));
    assert!(!opened.shows(MAP_MOD_SEARCH_EMPTY));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn build_dependent_map_mods_are_grouped_first_until_searching() {
    const BUILD: &str = "settings-map-mod-heading:빌드마다 다른 모드";
    const ALL: &str = "settings-map-mod-heading:모든 모드";
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    let build = opened.cx.debug_bounds(BUILD).unwrap();
    let all = opened.cx.debug_bounds(ALL).unwrap();
    let hexproof = opened.cx.debug_bounds("map-mod-chip-hexproof").unwrap();
    let leech_cap = opened
        .cx
        .debug_bounds("map-mod-chip-less_leech_cap")
        .unwrap();
    assert!(build.bottom() <= hexproof.top() && hexproof.bottom() <= all.top());
    assert!(all.bottom() <= leech_cap.top());

    filter_map_mods(&mut opened, "reflect_");
    assert!(!opened.shows(BUILD));
    assert!(!opened.shows(ALL));
    assert!(opened.shows(MAP_MOD_PHYS));
}

#[test]
fn map_mod_search_composition_keeps_committed_matches_and_blocks_mutations() {
    let (mut opened, _dir, _) = open_map_overrides();
    filter_map_mods(&mut opened, "reflect_");
    let search = opened.view.read_with(opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    assert_eq!(
        search.read_with(opened.cx, |input, _| input.text().to_owned()),
        "reflect_"
    );
    let modifiers = Modifiers::default();
    for selector in [
        MAP_MOD_PHYS,
        "settings-preset-map-chip-default",
        "settings-map_info-enabled",
    ] {
        let position = opened.cx.debug_bounds(selector).unwrap().center();
        let down = MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            click_count: 1,
            first_mouse: false,
        };

        search.update_in(opened.cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(Some(0..8), "없는 규칙", None, window, cx);
        });
        opened.cx.run_until_parked();
        assert!(opened.shows(MAP_MOD_PHYS));
        assert!(opened.shows(MAP_MOD_ELE));
        assert!(!opened.shows(MAP_MOD_SEARCH_EMPTY));
        opened.cx.update(|window, cx| {
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(result.default_prevented);
            assert!(!result.propagate);
            assert!(search.read(cx).focus_handle(cx).is_focused(window));
        });
        search.update_in(opened.cx, |input, window, cx| {
            input.replace_text_in_range(None, "reflect_", window, cx);
        });
        opened
            .cx
            .simulate_mouse_up(position, MouseButton::Left, modifiers);
        assert!(opened.shows(MAP_MOD_COUNT_3));
        assert!(!opened.shows("settings-apply-band"));

        opened.cx.update(|window, cx| {
            let _ = window.dispatch_event(PlatformInput::MouseDown(down), cx);
            window.focus(&search.read(cx).focus_handle(cx), cx);
            search.update(cx, |input, cx| {
                input.replace_and_mark_text_in_range(Some(0..8), "없는 규칙", None, window, cx);
            });
            let _ = window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    modifiers,
                    click_count: 1,
                }),
                cx,
            );
        });
        opened.cx.run_until_parked();
        assert!(opened.shows(MAP_MOD_PHYS));
        assert!(opened.shows(MAP_MOD_COUNT_3));
        assert!(!opened.shows("settings-apply-band"));
        search.update_in(opened.cx, |input, window, cx| {
            input.unmark_text(window, cx);
        });
        opened.cx.run_until_parked();
        assert!(opened.shows(MAP_MOD_SEARCH_EMPTY));
        assert!(opened.shows(MAP_MOD_COUNT_3));
        assert!(!opened.shows("settings-apply-band"));
        filter_map_mods(&mut opened, "reflect_");
    }
}

#[test]
fn map_mod_reset_updates_the_preset_without_applying_settings() {
    let (mut opened, _dir, path) = open_map_overrides();
    let overridden_badges = [
        "map-mod-chip-less_leech_cap-badge:치명",
        "map-mod-chip-reflect_ele-badge:주의",
        "map-mod-chip-reflect_phys-badge:무해",
    ];
    assert!(opened.shows("settings-map_info-override-count"));
    assert!(opened.shows(MAP_MOD_COUNT_3));
    for badge in overridden_badges {
        assert!(opened.shows(badge));
    }

    menu_hold(&mut opened, "map", "default", "reset", 500);
    assert!(!opened.shows("settings-menu"));
    assert!(opened.shows(MAP_MOD_COUNT_0));
    open_preset_menu(&mut opened, "map", "default");
    assert!(opened.shows("settings-menu-reset-disabled"));
    close_menu(&mut opened);
    for badge in [
        "map-mod-chip-less_leech_cap-badge:주의",
        "map-mod-chip-reflect_ele-badge:치명",
        "map-mod-chip-reflect_phys-badge:치명",
    ] {
        assert!(opened.shows(badge));
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), MAP_SETTINGS);

    assert!(!opened.shows("settings-apply-band"));
    assert!(opened.outcomes.borrow().is_empty());
}

#[test]
fn map_mod_reset_and_chips_ignore_non_left_clicks_and_composition() {
    let (mut opened, _dir, _) = open_map_overrides();
    let modifiers = Modifiers::default();
    for (selector, buttons) in [
        (
            "settings-preset-map-chip-default",
            [MouseButton::Middle, MouseButton::Middle],
        ),
        (
            "map-mod-chip-reflect_phys",
            [MouseButton::Middle, MouseButton::Middle],
        ),
    ] {
        let position = opened.cx.debug_bounds(selector).unwrap().center();
        for button in buttons {
            opened.cx.simulate_mouse_down(position, button, modifiers);
            opened.cx.simulate_mouse_up(position, button, modifiers);
            assert!(opened.shows(MAP_MOD_COUNT_3));
            assert!(!opened.shows("settings-apply-band"));
        }

        let down = MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            click_count: 1,
            first_mouse: false,
        };
        for before_redraw in [true, false] {
            opened.cx.update(|window, cx| {
                opened.input.update(cx, |input, cx| {
                    input.replace_and_mark_text_in_range(None, "명", None, window, cx);
                });
                if before_redraw {
                    let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
                    assert!(result.default_prevented);
                    assert!(!result.propagate);
                }
            });
            if !before_redraw {
                opened.cx.run_until_parked();
                opened.cx.update(|window, cx| {
                    let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
                    assert!(result.default_prevented);
                    assert!(!result.propagate);
                });
            }
            opened
                .cx
                .simulate_mouse_up(position, MouseButton::Left, modifiers);
            assert!(opened.shows(MAP_MOD_COUNT_3));
            assert!(!opened.shows("settings-apply-band"));
            opened
                .input
                .update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
            opened.cx.run_until_parked();
        }
    }
}

#[gpui::test]
fn map_info_stays_reachable_at_max_font_size_on_a_small_screen() {
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    let (width, height) = SettingsWindow::content_size(14);
    let scale = opened.cx.update(|window, _| window.scale_factor());
    opened.cx.simulate_resize(gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    ));
    opened.cx.run_until_parked();
    let window_size = gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    );
    scroll_page(&mut opened, window_size);
    let list = opened.cx.debug_bounds("settings-map-mod-list").unwrap();
    assert!(
        list.top() >= gpui::px(0.) && list.bottom() <= window_size.height,
        "{list:?}"
    );

    let size = cramp(&mut opened);
    let stepper = opened
        .cx
        .debug_bounds("settings-min_pack_size-plus")
        .unwrap();
    assert!(stepper.right() <= size.width, "{stepper:?}");
    scroll_page(&mut opened, size);
    let list = opened.cx.debug_bounds("settings-map-mod-list").unwrap();
    assert!(list.size.height >= stepper.size.height * 2., "{list:?}");
    assert!(
        list.top() >= gpui::px(0.) && list.bottom() <= size.height,
        "{list:?}"
    );
}

#[test]
fn map_presets_are_added_duplicated_renamed_and_deleted_without_touching_the_settings_file() {
    let (mut opened, _dir, path) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    assert!(opened.shows("settings-preset-map-title"));
    assert!(opened.shows("settings-preset-map-chip-default"));
    open_preset_menu(&mut opened, "map", "default");
    assert!(opened.shows("settings-menu-delete-disabled"));
    assert!(opened.shows("settings-menu-reset-disabled"));
    close_menu(&mut opened);

    add_preset(&mut opened, "map", "두 번째");
    assert!(opened.shows("settings-preset-map-chip-p1"));
    assert!(!opened.shows("settings-preset-map-name"));
    opened.click(MAP_MOD_PHYS);
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:무해"));
    open_preset_menu(&mut opened, "map", "p1");
    assert!(opened.shows("settings-menu-delete-hold"));
    assert!(opened.shows("settings-menu-reset-hold"));
    close_menu(&mut opened);
    opened.click("settings-preset-map-chip-default");
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:치명"));
    opened.click("settings-preset-map-chip-p1");
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:무해"));

    menu_click(&mut opened, "map", "p1", "duplicate");
    assert_eq!(preset_name_text(&mut opened), "두 번째 복사");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-preset-map-chip-p2"));
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:무해"));

    menu_click(&mut opened, "map", "p2", "rename");
    assert_eq!(preset_name_text(&mut opened), "두 번째 복사");
    type_preset_name(&mut opened, "이름 바꿈");
    assert!(!opened.shows("settings-preset-map-name"));
    menu_click(&mut opened, "map", "p2", "rename");
    assert_eq!(preset_name_text(&mut opened), "이름 바꿈");
    opened.click("settings-preset-map-cancel");

    menu_hold(&mut opened, "map", "p2", "delete", 500);
    assert!(!opened.shows("settings-preset-map-chip-p2"));
    assert!(opened.shows("settings-preset-map-chip-p1"));
    open_preset_menu(&mut opened, "map", "default");
    assert!(opened.shows("settings-menu-delete-disabled"));
    close_menu(&mut opened);
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:치명"));
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), MAP_SETTINGS);
}

#[test]
fn duplicating_a_max_length_preset_saves_the_suggested_name_on_enter() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    let prefix = "지도용".repeat(7);
    add_preset(&mut opened, "map", &format!("{prefix}프리셋"));
    menu_click(&mut opened, "map", "p1", "duplicate");
    let suggested = preset_name_text(&mut opened);
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();

    assert!(
        opened.shows("settings-preset-map-chip-p2"),
        "Enter did not save the suggested name: {suggested}"
    );
    assert_eq!(suggested, format!("{prefix} 복사"));
}

#[test]
fn settings_hotkey_closes_after_cancelling_or_saving_a_preset_name() {
    let settings = "[hotkeys]\ntoggle_settings = 'F2'\n";
    for key in ["escape", "enter"] {
        let (mut opened, _dir, _) = open_pending_on(settings, SettingsSection::MapInfo);
        #[allow(clippy::disallowed_methods, reason = "시험 창을 활성 상태로 만든다")]
        opened.cx.update(|window, _| window.activate_window());
        opened.cx.run_until_parked();
        assert!(opened.cx.update(|window, _| window.is_window_active()));

        opened.click("settings-preset-map-new");
        assert!(opened.shows("settings-preset-map-name"));
        opened.cx.simulate_input("지도용");
        opened.cx.simulate_keystrokes(key);
        assert!(!opened.shows("settings-preset-map-name"));
        assert_eq!(opened.shows("settings-preset-map-chip-p1"), key == "enter");
        assert!(opened.events.borrow().is_empty());

        opened.cx.simulate_keystrokes("f2");
        assert_eq!(
            opened.events.borrow().as_slice(),
            [SettingsEvent::Close],
            "{key}"
        );
    }
}

#[test]
fn preset_name_errors_stay_in_the_card_and_a_full_book_disables_new_and_duplicate() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    opened.click("settings-preset-map-new");
    type_preset_name(&mut opened, "");
    assert!(opened.shows("settings-preset-map-name"));
    assert!(opened.shows("settings-preset-map-error:프리셋 이름을 입력하세요."));
    opened.cx.simulate_keystrokes("escape");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-preset-map-name"));
    assert!(!opened.shows("settings-preset-map-error:프리셋 이름을 입력하세요."));
    assert!(opened.events.borrow().is_empty());

    for index in 0..8 {
        assert!(opened.shows("settings-preset-map-new"), "{index}");
        add_preset(&mut opened, "map", &format!("프리셋 {index}"));
    }
    assert!(opened.shows("settings-preset-map-new-disabled"));
    open_preset_menu(&mut opened, "map", "p1");
    assert!(opened.shows("settings-menu-duplicate-disabled"));
    assert!(opened.shows("settings-menu-rename"));
    assert!(opened.shows("settings-menu-delete-hold"));
    close_menu(&mut opened);
}

#[test]
fn an_open_preset_name_draft_counts_as_unsaved_until_saved_cancelled_or_discarded() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    menu_click(&mut opened, "map", "default", "rename");
    assert!(opened.shows("settings-preset-map-name"));
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close-keep");
    assert!(!opened.shows("settings-close-warning"));
    assert!(opened.shows("settings-preset-map-name"));

    opened.click("settings-preset-map-cancel");
    assert!(!opened.shows("settings-preset-map-name"));
    menu_click(&mut opened, "map", "default", "rename");
    opened.click("settings-preset-map-save");
    assert!(!opened.shows("settings-preset-map-name"));
    opened.click("settings-close");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);

    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    opened.click("settings-preset-map-new");
    opened.click("settings-close");
    opened.click("settings-close-discard");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn betrayal_presets_are_managed_only_for_poe1_and_share_the_map_preset_controls() {
    let dir = tempfile::tempdir().unwrap();
    for game in [Game::Poe1, Game::Poe2] {
        let base = Settings {
            game,
            ..Default::default()
        };
        let settings = SettingsStore::new(
            base,
            dir.path().join("settings.toml"),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(settings, SettingsSection::CheatSheets, game);
        let poe1 = game == Game::Poe1;
        assert_eq!(opened.shows("settings-preset-betrayal-card"), poe1);
        if !poe1 {
            continue;
        }
        assert!(opened.shows("settings-preset-betrayal-title"));
        open_preset_menu(&mut opened, "betrayal", "default");
        assert!(opened.shows("settings-menu-delete-disabled"));
        close_menu(&mut opened);
        add_preset(&mut opened, "betrayal", "순위 2");
        assert!(opened.shows("settings-preset-betrayal-chip-p1"));
        menu_click(&mut opened, "betrayal", "p1", "duplicate");
        type_preset_name(&mut opened, "순위 3");
        assert!(opened.shows("settings-preset-betrayal-chip-p2"));
        menu_hold(&mut opened, "betrayal", "p2", "delete", 500);
        assert!(!opened.shows("settings-preset-betrayal-chip-p2"));
        assert!(!opened.shows("settings-preset-map-card"));
        assert!(!opened.shows("settings-apply-band"));
    }
}

#[test]
fn wheel_over_the_mod_list_moves_the_page_only_from_the_lists_end() {
    const CARD: &str = "settings-map-mod-card";
    const HEADING: &str = "settings-map-mod-heading:모든 모드";
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(900.), gpui::px(340.)));
    scroll_page(&mut opened, gpui::size(gpui::px(900.), gpui::px(340.)));
    // 페이지가 위아래로 모두 움직일 수 있는 곳에서 시작한다.
    opened.cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(gpui::px(450.), gpui::px(60.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(10.))),
        ..Default::default()
    });
    opened.cx.run_until_parked();
    let mut wheel = |dy: f32| {
        let card = opened.cx.debug_bounds(CARD).unwrap();
        opened.cx.simulate_event(gpui::ScrollEvent {
            position: gpui::point(card.center().x, card.top() + gpui::px(115.)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy))),
            ..Default::default()
        });
        opened.cx.run_until_parked();
        let heading = opened.cx.debug_bounds(HEADING).unwrap();
        let card = opened.cx.debug_bounds(CARD).unwrap();
        (card.top(), heading.top() - card.top())
    };

    let start = wheel(0.);
    let down = wheel(-40.);
    assert_eq!(down.1, start.1 - gpui::px(40.), "the list scrolls");
    assert_eq!(down.0, start.0, "the page stays");
    assert_eq!(wheel(100.), start, "the event that reaches the edge stays");
    assert_eq!(wheel(-40.), down);
    assert_eq!(wheel(40.), start);
    let past = wheel(10.);
    assert_eq!(past.1, start.1);
    assert_eq!(past.0, start.0 + gpui::px(10.), "the page takes over");
}
