use super::*;

#[test]
fn align_window_controls_fit_at_max_font_and_undo_keeps_the_row() {
    use gpui::{px, size};

    let (mut opened, _dir, _) = open_pending_on(
        "[ui]\nfont_size = 48\n[ui.overlay_opacities]\nguide = 80\nlab = 70\n",
        SettingsSection::Windows,
    );
    opened.cx.simulate_scale_factor_change(1.);
    opened.cx.update(|_, cx| {
        cx.global_mut::<Theme>().font_size = 48;
        cx.refresh_windows();
    });
    for (width, height) in [(1152., 768.), (1366., 768.), (1024., 1080.)] {
        let viewport = size(px(width), px(height));
        opened.cx.simulate_resize(viewport);
        opened.cx.run_until_parked_with_frame();
        let [name, smaller, larger, dimmer, brighter, remove] = [
            "settings-help-액트 가이드",
            "settings-window-font-size-minus-guide",
            "settings-window-font-size-plus-guide",
            "settings-window-opacity-minus-guide",
            "settings-window-opacity-plus-guide",
            "settings-window-remove-guide",
        ]
        .map(|id| opened.cx.debug_bounds(id).unwrap());
        for rect in [name, smaller, larger, dimmer, brighter, remove] {
            assert!(
                rect.left() >= px(0.)
                    && rect.right() <= viewport.width
                    && rect.top() >= px(0.)
                    && rect.bottom() <= viewport.height,
                "{width} {rect:?}"
            );
        }
        assert!(
            name.size.width > px(0.)
                && name.size.height < px(2. * 48.)
                && name.right() <= remove.left()
                && (name.right() <= smaller.left() || name.bottom() <= smaller.top()),
            "{width} {name:?} {smaller:?}"
        );
        assert!(smaller.right() < larger.left() && dimmer.right() < brighter.left());
        assert!(larger.right() <= dimmer.left() || larger.bottom() <= dimmer.top());
        assert!(brighter.right() <= remove.left() || remove.bottom() <= brighter.top());
        let row = opened.cx.debug_bounds("settings-window-guide").unwrap();
        let below = opened.cx.debug_bounds("settings-window-lab").unwrap();
        opened.click("settings-window-remove-guide");
        assert_eq!(
            opened.cx.debug_bounds("settings-deleted:액트 가이드"),
            Some(row)
        );
        assert_eq!(opened.cx.debug_bounds("settings-window-lab"), Some(below));
        opened.click("settings-undo");
        assert_eq!(opened.cx.debug_bounds("settings-window-guide"), Some(row));
    }
}

#[test]
fn align_window_overrides_open_from_game_and_return_to_home() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    assert!(
        !opened.shows("settings-window-add"),
        "홈에 창별 편집기가 표시됨"
    );
    opened.open_section("windows");
    assert!(opened.shows("settings-window-add"));
    assert!(!opened.shows("settings-home-tiles"));
    opened.cx.simulate_keystrokes("escape");
    assert!(opened.shows("settings-home-tiles"));
    assert!(opened.shows("settings-section-windows"));
    assert!(!opened.shows("settings-window-add"));
}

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

/// 감지할 콘텐츠는 순서에 뜻이 없다. 순서만 다른 목록을 편집이나 충돌로 보면 안 된다.
#[test]
fn mechanic_order_is_neither_an_edit_nor_a_conflict() {
    let source = "[map_tracker]\nuntracked_mechanics = [\"blight\", \"harvest\"]\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::MapTracker);
    let reordered = source.replace("\"blight\", \"harvest\"", "\"harvest\", \"blight\"");
    std::fs::write(&path, &reordered).unwrap();
    opened.click("settings-mechanic-delve:true");
    assert!(!opened.shows("settings-apply-band"));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.map_tracker.untracked_mechanics.len(), 3);

    let outside = reordered.replace("\"blight\"", "\"blight\", \"betrayal\"");
    std::fs::write(&path, &outside).unwrap();
    opened.click("settings-mechanic-blight:false");
    assert!(opened.shows("settings-use-file-list"));
    opened.click("settings-mechanic-blight:true");
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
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
    opened.cx.run_until_parked_with_frame();
    opened.click("settings-map-note-remove:키락");
    assert!(!opened.shows("settings-map-run-input"));
    let before = opened.cx.debug_bounds("settings-map-run-1").unwrap();
    opened.click("settings-map-run-edit-1");
    assert_eq!(
        opened.cx.debug_bounds("settings-map-run-1").unwrap(),
        before
    );
    assert_inline_editor(&mut opened, "settings-map-run-input");
    opened.click("settings-map-run-input");
    opened.cx.simulate_keystrokes("end");
    opened.cx.simulate_input("!");
    opened.click("settings-map-run-done");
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
            notes_writable: true,
            snapshot: exile_core::map_tracker::MapTrackerSnapshot {
                notes,
                recent_runs: runs,
                ..Default::default()
            }
            .into(),
        })
    });
    opened.cx.run_until_parked_with_frame();
}

#[test]
fn a_deleted_map_note_returns_to_its_place_with_its_run_count() {
    use exile_app::ui::map_tracker::MapNoteAction;
    use exile_core::map_tracker::MapNote;

    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let notes = ["하나", "3#둘", "셋"].map(|raw| MapNote::parse(raw).unwrap());
    let [first, second, third] = notes.clone();
    publish_notes(&mut opened, notes.to_vec(), Vec::new());
    let below = "settings-map-note-remove:셋";
    let place = opened.cx.debug_bounds(below).unwrap();
    let add = opened.cx.debug_bounds("settings-map-note-add").unwrap();
    assert!(place.bottom() <= add.top(), "입력칸은 목록 아래에 있다");
    opened.click("settings-map-note-remove:둘");
    assert!(
        !opened.shows("settings-undo"),
        "트래커가 지운 뒤에 되돌린다"
    );
    publish_notes(&mut opened, vec![first.clone(), third.clone()], Vec::new());
    assert!(opened.shows("settings-deleted:둘 (3판)"));
    assert_eq!(opened.cx.debug_bounds(below).unwrap(), place);
    opened.click("settings-undo");
    assert!(!opened.shows("settings-undo"));
    assert_eq!(
        map_note_events(&opened),
        [
            MapNoteAction::Remove("둘".into()),
            MapNoteAction::Restore {
                index: 1,
                note: second,
            },
        ]
    );

    // 게임 위에서 같은 메모를 다시 붙였으면 되돌리지 않는다.
    opened.click("settings-map-note-remove:하나");
    publish_notes(&mut opened, vec![third.clone()], Vec::new());
    assert!(opened.shows("settings-undo"));
    publish_notes(&mut opened, vec![third, first], Vec::new());
    assert!(!opened.shows("settings-undo"));
}

#[test]
fn read_only_map_notes_keep_the_draft_until_storage_is_writable() {
    use exile_app::ui::map_tracker::{MapDisplay, MapNoteAction};
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let read_only = |opened: &mut Opened| {
        opened.cx.update(|_, cx| {
            cx.set_global(MapDisplay {
                enabled: true,
                ..Default::default()
            })
        });
        opened.cx.run_until_parked_with_frame();
    };
    const LOCKED: &str = "read-only:앱 상태를 저장할 수 없어 새 맵 메모를 추가할 수 없습니다.";
    read_only(&mut opened);
    assert!(opened.shows(LOCKED));
    publish_notes(&mut opened, vec![], vec![]);
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("3#보스");
    // 적던 글이 있으면 지울 수 있게 칸을 열어 둔다.
    read_only(&mut opened);
    assert!(!opened.shows(LOCKED));
    let reason = "input-note:앱 상태를 저장할 수 없어 새 맵 메모를 추가할 수 없습니다.";
    assert!(opened.shows(reason));
    opened.cx.simulate_keystrokes("enter");
    opened.click("settings-map-note-add");
    assert!(map_note_events(&opened).is_empty());
    publish_notes(&mut opened, vec![], vec![]);
    opened.click("settings-map-note-add");
    assert_eq!(
        map_note_events(&opened),
        [MapNoteAction::Add("3#보스".into())]
    );
}

#[test]
fn duplicate_map_note_preserves_the_draft_and_existing_count() {
    use exile_core::map_tracker::MapNote;
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    publish_notes(
        &mut opened,
        vec![MapNote::parse("2#보스").unwrap()],
        Vec::new(),
    );
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("3# 보스 ");
    opened.cx.simulate_keystrokes("enter");
    opened.click("settings-map-note-add");
    assert!(map_note_events(&opened).is_empty());
    let row = opened
        .cx
        .debug_bounds("settings-map-note-remove:보스")
        .unwrap();
    let same = opened.cx.debug_bounds("same-entry").unwrap();
    assert!(same.contains(&row.center()));
    publish_notes(&mut opened, Vec::new(), Vec::new());
    opened.click("settings-map-note-add");
    assert_eq!(map_note_events(&opened).len(), 1);
}

#[test]
fn full_map_notes_keep_new_text_and_reject_duplicates() {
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
    publish_notes(&mut opened, notes[1..].to_vec(), Vec::new());
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("새 메모");
    publish_notes(&mut opened, notes.clone(), Vec::new());
    assert!(opened.shows("input-note:메모 8개를 모두 채웠습니다"));
    opened.cx.simulate_keystrokes("enter");
    opened.click("settings-map-note-add");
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
    assert!(opened.shows("read-only:메모 8개를 모두 채웠습니다"));
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("3#메모0");
    opened.click("settings-map-note-add");
    assert_eq!(
        map_note_events(&opened),
        [MapNoteAction::Add("새 메모".into())]
    );
}

#[test]
fn disabled_tracker_draft_allows_restart_and_close() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    publish_notes(&mut opened, Vec::new(), Vec::new());
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("지도 메모");
    opened.click("settings-map_tracker-enabled");
    edit_path(&mut opened, SettingKey::DatapackDir, "restart-pack");
    assert!(opened.shows("settings-apply"));
    assert!(!opened.shows("settings-apply-map-note-dirty"));
    opened.click("settings-map_tracker-enabled");
    assert!(opened.shows("settings-apply-map-note-dirty"));
    opened.click("settings-map_tracker-enabled");
    edit_path(&mut opened, SettingKey::DatapackDir, "");
    opened.click("settings-close");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn a_new_map_note_blocks_close_until_added_or_cleared() {
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    publish_notes(&mut opened, Vec::new(), Vec::new());
    edit_path(&mut opened, SettingKey::DatapackDir, "restart-pack");
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("지도 메모");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-apply-disabled"));
    assert!(opened.shows("settings-apply-map-note-dirty"));
    edit_path(&mut opened, SettingKey::DatapackDir, "");
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-map-note-add");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(map_note_events(&opened).len(), 1);
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("   ");
    opened.click("settings-close");
    assert!(!opened.shows("settings-close-warning"));
}

#[test]
fn duplicate_past_run_keys_cannot_open_an_ambiguous_editor() {
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let (runs, _) = exile_core::map_tracker::parse_map_history_csv(
        "2026-01-01T00:00:01Z,MapSynthetic,견본 지도,80,75,0,1,,보스\n"
            .repeat(2)
            .as_str(),
    );
    assert_eq!(runs.len(), 2);
    publish_notes(&mut opened, Vec::new(), runs);
    opened.click("settings-map-run-edit-0");
    assert!(!opened.shows("settings-map-run-input"));
    assert!(opened.shows("settings-map-run-duplicate-0"));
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

    let input = opened.view.read_with(&opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "처치", None, window, cx);
    });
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
    assert_eq!(map_note_events(&opened).len(), 1);
    assert!(!input.read_with(&opened.cx, |input, _| input.is_composing()));
    opened.click("settings-close");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(opened.events.borrow().last(), Some(&SettingsEvent::Close));
}

#[test]
fn full_run_note_rejects_insertion_without_losing_existing_text() {
    use exile_app::ui::map_tracker::MapNoteAction;
    use exile_core::map_tracker::parse_map_history_csv;

    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let tail = format!("{}끝", "가".repeat(974));
    let (runs, _) = parse_map_history_csv(&format!(
        "2026-01-01T00:00:01Z,MapSynthetic,견본 지도,80,75,0,1,,가{tail}\n"
    ));
    publish_notes(&mut opened, Vec::new(), runs);
    opened.click("settings-map-run-edit-0");
    opened.click("settings-map-run-input");
    opened.cx.simulate_keystrokes("home x");
    assert!(map_note_events(&opened).is_empty());
    opened.view.read_with(&opened.cx, |view, cx| {
        let input = view.rendered_text_input().unwrap().read(cx);
        assert_eq!(input.text(), format!("가{tail}"));
    });

    opened.cx.simulate_keystrokes("home shift-right x");
    assert_eq!(
        map_note_events(&opened),
        [MapNoteAction::EditRun {
            started_at: "2026-01-01T00:00:01Z".into(),
            area_id: "MapSynthetic".into(),
            note: format!("x{tail}"),
        }]
    );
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
    opened.cx.run_until_parked_with_frame();
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("보스");
    opened.cx.simulate_keystrokes("enter");
    opened.click("settings-map-note-add");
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
fn map_recall_mode_appears_with_its_key_and_saves() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    assert!(opened.shows("settings-map_info_recall-value:(없음)"));
    assert!(!opened.shows("settings-recall-hold:true"));
    opened.click("settings-map_info_recall");
    opened.cx.simulate_keystrokes("f2");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-recall-hold:true"));
    let row = opened.cx.debug_bounds("settings-map_info_recall").unwrap();
    opened.click("settings-recall-toggle:false");
    assert!(opened.shows("settings-recall-toggle:true"));
    assert_eq!(
        opened.cx.debug_bounds("settings-map_info_recall").unwrap(),
        row
    );
    let saved = |path: &std::path::Path| {
        Settings::parse(path, &std::fs::read_to_string(path).unwrap()).unwrap()
    };
    assert!(!saved(&path).map_info.recall_hold);

    opened.click("settings-map_info-enabled");
    opened.click("settings-recall-hold:false");
    assert!(!saved(&path).map_info.recall_hold);
}

#[test]
fn hold_view_chips_list_only_features_that_are_on_and_save() {
    let source = DEFAULT_SETTINGS_TOML.replace("alarm_enabled = true", "alarm_enabled = false");
    let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::General);
    assert!(opened.shows("settings-guide_hint-value:Tab"));
    for chip in [
        "settings-hold-view-guide_hint:true",
        "settings-hold-view-zone_layout:true",
        "settings-hold-view-faded_guide:true",
        "settings-hold-view-notepad:true",
        "settings-hold-view-map_info:true",
        "settings-hold-view-map_tracker:true",
    ] {
        assert!(opened.shows(chip), "{chip}");
    }
    assert!(!opened.shows("settings-hold-view-alarm:true"));
    assert!(!opened.shows("settings-hold-view-alarm:false"));

    opened.click("settings-hold-view-map_tracker:true");
    assert!(opened.shows("settings-hold-view-map_tracker:false"));
    opened.click("settings-hold-view-zone_layout:true");
    assert_eq!(saved_changes(&source, &path), 2);
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.hold_view.alarm && saved.hold_view.notepad && saved.hold_view.map_info);
    assert!(!saved.hold_view.map_tracker && !saved.hold_view.zone_layout);

    opened.open_section("guide");

    opened.click("settings-guide-tab-general");
    opened.click("settings-guide-enabled");
    opened.open_section("general");
    assert!(!opened.shows("settings-hold-view-guide_hint:true"));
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
    let rarity = settings_edit_input(&mut opened, SettingKey::MapInfoMinRarity);
    rarity.update(&mut opened.cx, |input, cx| input.set_text("045", cx));
    opened.cx.run_until_parked_with_frame();
    let input = settings_edit_input(&mut opened, SettingKey::MapInfoMinQuantity);
    for value in ["72", "1000", ""] {
        input.update(&mut opened.cx, |input, cx| input.set_text(value, cx));
        opened.cx.run_until_parked_with_frame();
    }
    assert!(opened.shows("settings-apply-band"));
    opened.click("settings-map_info-enabled");
    assert_eq!(
        input.read_with(&opened.cx, |input, _| input.text().to_owned()),
        "72"
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!saved.map_info.enabled);
    assert_eq!(saved.map_info.min_quantity, 72);
    assert_eq!(saved.map_info.min_rarity, 45);
    assert_eq!(
        rarity.read_with(&opened.cx, |input, _| input.text().to_owned()),
        "045"
    );
}

#[test]
fn disabling_map_events_restores_last_valid_notice_time_and_saves_it() {
    let (mut opened, _dir, path) = open_pending_on(
        "[map_events]\nenabled = true\ngraftblood = true\n",
        SettingsSection::MapEvents,
    );
    let input = settings_edit_input(&mut opened, SettingKey::MapEventNoticeSecs);
    for value in ["8", "11", ""] {
        input.update(&mut opened.cx, |input, cx| input.set_text(value, cx));
        opened.cx.run_until_parked_with_frame();
    }
    assert!(opened.shows("settings-apply-band"));
    opened.click("settings-map_events-enabled");
    assert_eq!(
        input.read_with(&opened.cx, |input, _| input.text().to_owned()),
        "8"
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!saved.map_events.enabled);
    assert_eq!(saved.map_events.notice_secs, 8);
}

#[test]
fn map_info_threshold_error_sits_beside_its_own_input() {
    for (key, field, error) in [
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
        let below = opened.cx.debug_bounds("section-title:모드 위험도").unwrap();
        settings_edit_input(&mut opened, key)
            .update(&mut opened.cx, |input, cx| input.set_text("1000", cx));
        opened.cx.run_until_parked_with_frame();

        let input = opened.cx.debug_bounds(field).unwrap();
        let error = opened.cx.debug_bounds(error).unwrap();
        assert!(error.right() <= input.left(), "{field}");
        assert!(error.top() <= input.center().y && input.center().y <= error.bottom());
        assert_eq!(
            opened.cx.debug_bounds("section-title:모드 위험도").unwrap(),
            below
        );
    }
}

#[test]
fn a_zero_threshold_reads_as_off_until_it_is_edited() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    let off = "settings-min_rarity-off";
    assert!(opened.shows("settings-min_quantity-off"));
    opened.click(off);
    assert!(
        !opened.shows(off),
        "the input shows its number while it is edited"
    );
    assert!(opened.shows("settings-min_quantity-off"));
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    opened.cx.simulate_input("7");
    opened.settle();
    assert!(!opened.shows(off));
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.map_info.min_rarity, 7);
}

#[test]
fn map_shortcut_and_thresholds_precede_danger_and_the_page_scrolls_as_one() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    let (width, height) = SettingsWindow::content_size(14);
    let scale = opened.cx.update(|window, _| window.scale_factor());
    let size = gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    );
    opened.cx.simulate_resize(size);
    opened.cx.run_until_parked_with_frame();

    let visible = exile_core::map_info::rules(Game::Poe1)
        .iter()
        .filter(|rule| {
            let chip: &'static str = format!("map-mod-chip-{}", rule.id).leak();
            opened.cx.debug_bounds(chip).unwrap().bottom() <= size.height
        })
        .count();
    assert!(visible >= 8, "only {visible} mods are visible");

    let order = [
        "section-title:단축키",
        "settings-map_info_recall",
        "section-title:기준",
        "section-title:모드 위험도",
        MAP_MOD_PHYS,
    ];
    let tops = |opened: &mut Opened| order.map(|id| opened.cx.debug_bounds(id).unwrap().top());
    let before = tops(&mut opened);
    assert!(before.is_sorted(), "{before:?}");
    // 모드 위에서 휠을 굴려도 페이지 전체가 같은 만큼 움직인다.
    let position = opened.cx.debug_bounds(MAP_MOD_PHYS).unwrap().center();
    opened.cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-60.))),
        ..Default::default()
    });
    opened.cx.run_until_parked_with_frame();
    assert_eq!(tops(&mut opened), before.map(|top| top - gpui::px(60.)));
}

#[test]
fn align_map_threshold_off_uses_the_same_surface_as_the_stepper() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    let off = opened.cx.debug_bounds("settings-min_quantity-off").unwrap();
    opened.cx.update(|window, cx| {
        let off = off.scale(window.scale_factor());
        let inset = gpui::Background::from(cx.global::<Theme>().colors.settings_inset);
        assert!(
            window
                .painted_quads()
                .iter()
                .any(|quad| { quad.bounds == off && quad.background == inset })
        );
    });
}

#[test]
fn map_info_threshold_steppers_stack_and_save() {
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
    assert_eq!(quantity.x, rarity.x);
    assert_eq!(rarity.x, pack.x);
    assert!(quantity.y < rarity.y && rarity.y < pack.y);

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
            .read_with(&opened.cx, |input, _| input.text().to_owned()),
        "999"
    );
    assert!(opened.shows("settings-min_quantity-plus-disabled"));
    settings_edit_input(&mut opened, SettingKey::MapInfoMinPackSize)
        .update(&mut opened.cx, |input, cx| input.set_text("37", cx));
    opened.cx.run_until_parked_with_frame();
    opened.click("settings-min_pack_size-plus");
    opened.click("settings-min_rarity-minus");
    assert_eq!(
        settings_edit_input(&mut opened, SettingKey::MapInfoMinRarity)
            .read_with(&opened.cx, |input, _| input.text().to_owned()),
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
    opened.open_section("map-tracker");
    assert!(opened.shows("settings-toggle_map_tracker-value:(없음)"));
    record(&mut opened, "settings-toggle_map_tracker", "f8");
    assert!(opened.shows("settings-toggle_map_tracker-value:F8"));
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 1);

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
        opened.open_section("general");
        assert!(opened.shows("settings-section-map-info"));
        opened.open_section("map-info");
        assert!(opened.shows("settings-map_info-enabled"));
        assert!(opened.shows(MAP_MOD_SEARCH));
        assert_eq!(opened.shows("settings-min_quantity"), poe1);
        assert!(opened.shows("settings-min_rarity") && opened.shows("settings-min_pack_size"));
        assert_eq!(opened.shows("map-mod-chip-crit-badge:주의"), poe1);
        assert_eq!(opened.shows("map-mod-chip-poe2_max_res-badge:치명"), !poe1);
        assert!(!opened.shows("settings-apply-band"));

        if game == Game::Poe2 {
            opened.open_section("general");
            assert!(opened.shows("settings-font-select"));
            assert!(!opened.shows("settings-font-input"));
            opened.open_section("advanced");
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
fn layout_shift_map_search_stays_fixed_when_override_count_gains_a_digit() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    opened.cx.simulate_scale_factor_change(1.);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(1000.)));
    opened.cx.run_until_parked_with_frame();
    for chip in [
        MAP_MOD_PHYS,
        MAP_MOD_ELE,
        "map-mod-chip-void_on_death",
        "map-mod-chip-no_regen",
        "map-mod-chip-no_leech",
        "map-mod-chip-less_leech_cap",
        "map-mod-chip-less_recovery",
        "map-mod-chip-max_res",
        "map-mod-chip-less_aura",
    ] {
        opened.click(chip);
    }
    assert!(opened.shows("settings-map_info-override-count:변경한 위험도 9개"));
    let before = opened.cx.debug_bounds(MAP_MOD_SEARCH).unwrap();
    opened.click("map-mod-chip-less_block");
    assert!(opened.shows("settings-map_info-override-count:변경한 위험도 10개"));
    assert_eq!(opened.cx.debug_bounds(MAP_MOD_SEARCH).unwrap(), before);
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
    assert!(opened.shows(REFLECT_IGNORED), "우클릭은 바로 바꾸지 않는다");
    assert!(opened.shows("settings-menu-danger-safe-checked"));
    opened.click("settings-menu-danger-warn");
    assert!(opened.shows(REFLECT_WARN));
    right_click(&mut opened, REFLECT);
    assert!(opened.shows("settings-menu-danger-warn-checked"));
    assert!(!opened.shows("settings-menu-danger-safe-checked"));
    opened.click("settings-menu-danger-default");
    assert!(opened.shows(REFLECT_CRITICAL));
    right_click(&mut opened, REFLECT);
    assert!(opened.shows("settings-menu-danger-default-disabled"));
    close_menu(&mut opened);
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
    open_font_list(&mut opened);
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

    opened.cx.simulate_keystrokes("escape");
    opened.open_section("map-info");
    opened.click(MAP_MOD_SEARCH);
    let position = opened
        .cx
        .debug_bounds("settings-section-general")
        .unwrap()
        .center();
    let search = opened.view.read_with(&opened.cx, |view, _| {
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
    for redraw in [false, true] {
        if redraw {
            opened.cx.update(start_composition);
            opened.cx.run_until_parked_with_frame();
        }
        opened.cx.update(|window, cx| {
            if !redraw {
                start_composition(window, cx);
            }
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(result.propagate);
            assert!(!search.read(cx).is_composing());
        });
        opened
            .cx
            .simulate_mouse_up(position, MouseButton::Left, modifiers);
        opened.cx.run_until_parked_with_frame();
        assert!(!opened.shows(MAP_MOD_SEARCH));
        assert!(opened.changes().is_empty());
        opened.open_section("map-info");
        assert!(opened.shows(MAP_MOD_SEARCH_EMPTY));
        search.update_in(&mut opened.cx, |input, _, cx| {
            assert_eq!(input.text(), mark);
            input.set_text(String::new(), cx);
        });
        opened.click(MAP_MOD_SEARCH);
    }
    opened.cx.update(start_composition);
    right_click(&mut opened, "settings-section-general");
    assert!(opened.shows(MAP_MOD_SEARCH));
    search.read_with(&opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), mark);
    });
    opened.open_section("general");
    open_font_list(&mut opened);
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
fn map_mod_search_composition_filters_partial_syllables_and_allows_clicks() {
    let (mut opened, _dir, _) = open_map_overrides();
    filter_map_mods(&mut opened, "reflect_");
    let search = opened.view.read_with(&opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    assert_eq!(
        search.read_with(&opened.cx, |input, _| input.text().to_owned()),
        "reflect_"
    );
    for (query, matches) in [("없는 규칙", false), ("물리 피해 반ㅅ", true)] {
        search.update_in(&mut opened.cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(Some(0..8), query, None, window, cx);
        });
        opened.cx.run_until_parked_with_frame();
        assert!(search.read_with(&opened.cx, |input, _| input.is_composing()));
        assert_eq!(opened.shows(MAP_MOD_PHYS), matches);
        assert!(!opened.shows(MAP_MOD_ELE));
        assert_eq!(opened.shows(MAP_MOD_SEARCH_EMPTY), !matches);
        assert!(opened.shows(MAP_MOD_COUNT_3));
        assert!(!opened.shows("settings-apply-band"));
    }
    opened.click(MAP_MOD_PHYS);
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:참고"));
    search.read_with(&opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "물리 피해 반ㅅ");
    });
    assert!(opened.shows(MAP_MOD_COUNT_3));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn the_button_below_the_mods_restores_the_active_preset() {
    let (mut opened, _dir, _) = open_map_overrides();
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(4000.)));
    opened.cx.run_until_parked_with_frame();
    activate_window(&mut opened.cx);
    assert!(opened.shows(MAP_MOD_COUNT_3));
    opened.assert_below("settings-map-mods-defaults", "settings-preset-map-card");
    opened.click("settings-map-mods-defaults");
    assert!(opened.shows(MAP_MOD_COUNT_3));
    hold_open_menu(&mut opened, "settings-map-mods-defaults", 500);
    assert!(opened.shows(MAP_MOD_COUNT_0));
    assert!(opened.shows("settings-map-mods-defaults-disabled"));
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
fn map_mod_reset_and_chips_ignore_middle_clicks_during_composition() {
    let (mut opened, _dir, _) = open_map_overrides();
    let modifiers = Modifiers::default();
    for selector in [
        "settings-preset-map-chip-default",
        "map-mod-chip-reflect_phys",
    ] {
        let position = opened.cx.debug_bounds(selector).unwrap().center();
        for before_redraw in [true, false] {
            let down = MouseDownEvent {
                position,
                button: MouseButton::Middle,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            opened.cx.update(|window, cx| {
                opened.input.update(cx, |input, cx| {
                    input.replace_and_mark_text_in_range(Some(0..100), "명", None, window, cx);
                });
                if before_redraw {
                    window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
                }
            });
            if !before_redraw {
                opened.cx.run_until_parked_with_frame();
                opened.cx.simulate_event(down);
            }
            opened
                .cx
                .simulate_mouse_up(position, MouseButton::Middle, modifiers);
            opened.cx.run_until_parked_with_frame();
            opened.input.read_with(&opened.cx, |input, _| {
                assert!(!input.is_composing());
                assert_eq!(input.text(), "명");
            });
            assert!(opened.shows("map-mod-chip-reflect_phys-badge:무해"));
            assert!(opened.shows(MAP_MOD_COUNT_3));
            assert!(!opened.shows("settings-apply-band"));
        }
    }
}

#[gpui::test]
fn map_info_stays_reachable_at_max_font_size_on_a_small_screen(app: &mut TestAppContext) {
    let (mut opened, _dir, _path) =
        open_pending_in(app, DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    let (width, height) = SettingsWindow::content_size(14);
    let scale = opened.cx.update(|window, _| window.scale_factor());
    opened.cx.simulate_resize(gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    ));
    opened.cx.run_until_parked_with_frame();
    let window_size = gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    );
    for cramped in [false, true] {
        let size = if cramped {
            cramp(&mut opened)
        } else {
            window_size
        };
        scroll_page(&mut opened, size);
        for selector in ["settings-min_pack_size-plus", "settings-map_info_recall"] {
            let control = opened.cx.debug_bounds(selector).unwrap();
            assert!(
                control.right() <= size.width && control.bottom() <= size.height,
                "{selector} {control:?}"
            );
        }
    }
}

#[test]
fn layout_shift_preset_rename_keeps_neighbors_and_add_button_in_place() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    opened.cx.simulate_scale_factor_change(1.);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(680.)));
    opened.cx.run_until_parked_with_frame();
    add_preset(&mut opened, "map", "보스용");
    for (target, neighbor) in [("default", "p1"), ("p1", "default")] {
        let controls = [
            preset_chip("map", neighbor),
            "settings-preset-map-new",
            MAP_MOD_SEARCH,
        ];
        let bounds = |o: &mut Opened| controls.map(|id| o.cx.debug_bounds(id).unwrap());
        let before = bounds(&mut opened);
        menu_click(&mut opened, "map", target, "rename");
        assert!(opened.shows("settings-preset-map-name"));
        let field = opened.cx.debug_bounds("settings-preset-map-name").unwrap();
        opened.cx.update(|window, _| {
            let bounds = field.scale(window.scale_factor());
            let quads = window.painted_quads();
            let frame = quads
                .iter()
                .find(|q| q.bounds == bounds && q.border_color.a > 0.)
                .expect("편집 중에도 탭 강조선 유지");
            assert_eq!(frame.corner_radii.top_left.as_f32(), 0., "{target}");
            assert_eq!(frame.border_widths.top.as_f32(), 0., "{target}");
            assert_eq!(frame.border_widths.left.as_f32(), 0., "{target}");
            assert_eq!(frame.border_widths.right.as_f32(), 0., "{target}");
        });
        assert_eq!(bounds(&mut opened), before, "편집 시작 {target}");
        opened.commit_text("기존 이름보다 긴 새 이름");
        assert_eq!(preset_name_text(&mut opened), "기존 이름보다 긴 새 이름");
        assert_eq!(bounds(&mut opened), before, "입력 중 {target}");
        opened.cx.simulate_keystrokes("escape");
        assert!(!opened.shows("settings-preset-map-name"));
        assert_eq!(bounds(&mut opened), before, "편집 취소 {target}");
    }
}

#[test]
fn layout_shift_preset_selection_keeps_each_tab_in_place() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    add_preset(&mut opened, "map", "보스용");
    let first = "settings-preset-map-chip-default";
    let second = "settings-preset-map-chip-p1";
    let controls = [first, second, "settings-preset-map-new", MAP_MOD_SEARCH];
    let before = controls.map(|id| opened.cx.debug_bounds(id).unwrap());
    for target in [first, second] {
        opened.click(target);
        assert!(!opened.shows("settings-preset-map-menu"));
        assert_eq!(
            controls.map(|id| opened.cx.debug_bounds(id).unwrap()),
            before
        );
    }
}

#[test]
fn map_presets_are_added_duplicated_renamed_and_deleted_without_touching_the_settings_file() {
    let (mut opened, _dir, path) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    assert!(opened.shows("section-title:모드 위험도"));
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
    opened.cx.simulate_keystrokes("escape");
    opened.cx.run_until_parked_with_frame();
    assert!(
        opened.shows("settings-preset-map-chip-p2"),
        "the copy exists at once"
    );
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:무해"));

    menu_click(&mut opened, "map", "p2", "rename");
    assert_eq!(preset_name_text(&mut opened), "두 번째 복사");
    type_preset_name(&mut opened, "이름 바꿈");
    assert!(!opened.shows("settings-preset-map-name"));
    menu_click(&mut opened, "map", "p2", "rename");
    assert_eq!(preset_name_text(&mut opened), "이름 바꿈");
    opened.cx.simulate_keystrokes("escape");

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
    opened.cx.run_until_parked_with_frame();

    assert!(
        opened.shows("settings-preset-map-chip-p2"),
        "Enter did not save the suggested name: {suggested}"
    );
    assert_eq!(suggested, format!("{prefix} 복사"));
}

#[test]
fn settings_hotkey_closes_after_leaving_a_preset_name() {
    let settings = "[hotkeys]\ntoggle_settings = 'F2'\n";
    for (key, name) in [
        (Some("escape"), "새 프리셋"),
        (Some("enter"), "지도용"),
        (None, "지도용"),
    ] {
        let (mut opened, _dir, _) = open_pending_on(settings, SettingsSection::MapInfo);
        activate_window(&mut opened.cx);
        opened.cx.run_until_parked();
        assert!(opened.cx.update(|window, _| window.is_window_active()));

        opened.click("settings-preset-map-new");
        assert!(opened.shows("settings-preset-map-name"));
        opened.cx.simulate_input("지도용");
        if let Some(key) = key {
            opened.cx.simulate_keystrokes(key);
            assert!(!opened.shows("settings-preset-map-name"));
            assert!(opened.shows("settings-preset-map-chip-p1"));
        }
        assert!(opened.events.borrow().is_empty());

        opened.cx.simulate_keystrokes("f2");
        assert_eq!(
            opened.events.borrow().as_slice(),
            [SettingsEvent::Close],
            "{key:?}"
        );
        assert_eq!(
            opened
                .view
                .read_with(&opened.cx, |view, cx| view.map_preset_names(cx)),
            ["기본", name],
            "{key:?}"
        );
    }
}

#[test]
fn a_new_preset_exists_at_once_and_is_named_inside_its_tab() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    let names = |opened: &mut Opened| {
        opened.cx.run_until_parked();
        opened
            .view
            .read_with(&opened.cx, |view, cx| view.map_preset_names(cx))
    };
    let below = opened.cx.debug_bounds(MAP_MOD_SEARCH).unwrap();
    let new = "settings-preset-map-new";
    let field = "settings-preset-map-name";

    opened.click(new);
    assert_eq!(names(&mut opened), ["기본", "새 프리셋"]);
    assert!(opened.shows(field));
    assert_eq!(opened.cx.debug_bounds(MAP_MOD_SEARCH).unwrap(), below);
    // 있던 이름이 골라져 있어 바로 치면 바뀌고, 다른 곳을 누르면 저장된다.
    opened.cx.simulate_input("보스용");
    opened.click(MAP_MOD_PHYS);
    assert_eq!(names(&mut opened), ["기본", "보스용"]);
    assert!(!opened.shows(field));
    assert!(
        opened.shows("map-mod-chip-reflect_phys-badge:무해"),
        "the click still acts"
    );

    opened.click(new);
    opened.cx.simulate_input("버림");
    opened.cx.simulate_keystrokes("escape");
    assert_eq!(names(&mut opened), ["기본", "보스용", "새 프리셋"]);

    for leave in ["enter", "click"] {
        menu_click(&mut opened, "map", "p1", "rename");
        opened.cx.simulate_keystrokes("ctrl-a backspace");
        if leave == "enter" {
            opened.cx.simulate_keystrokes("enter");
        } else {
            opened.click("settings-page-title");
        }
        assert_eq!(
            names(&mut opened),
            ["기본", "보스용", "새 프리셋"],
            "{leave}"
        );
        assert!(!opened.shows(field), "{leave}");
    }

    opened.click(new);
    opened.click("settings-preset-map-chip-default");
    assert_eq!(
        names(&mut opened),
        ["기본", "보스용", "새 프리셋", "새 프리셋 2"]
    );
    assert!(
        opened.shows("map-mod-chip-reflect_phys-badge:치명"),
        "the pressed tab opens"
    );
}

#[test]
fn renaming_a_tab_in_a_full_row_moves_nothing_below() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(620.)));
    opened.cx.run_until_parked_with_frame();
    for index in 0..8 {
        add_preset(&mut opened, "map", &format!("견본 프리셋 이름 {index}"));
        for id in ["default", "p1", "p2"].into_iter().take(index + 2) {
            let below = opened.cx.debug_bounds(MAP_MOD_SEARCH).unwrap();
            menu_click(&mut opened, "map", id, "rename");
            let name = "훨씬 더 길게 고쳐 쓰는 이름";
            opened.commit_text(name);
            assert_eq!(preset_name_text(&mut opened), name);
            assert!(opened.shows("settings-preset-map-name"));
            assert_eq!(
                opened.cx.debug_bounds(MAP_MOD_SEARCH).unwrap(),
                below,
                "{index} {id}"
            );
            opened.cx.simulate_keystrokes("escape");
        }
    }
}

#[test]
fn a_full_preset_book_disables_new_and_duplicate() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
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
fn closing_or_leaving_the_page_keeps_the_typed_preset_name() {
    for close in [true, false] {
        let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
        menu_click(&mut opened, "map", "default", "rename");
        opened.cx.simulate_input("바꾼 이름");
        if close {
            opened.click("settings-close");
        } else {
            opened.open_section("cheatsheets");
        }
        assert!(!opened.shows("settings-close-warning"));
        assert_eq!(
            opened
                .view
                .read_with(&opened.cx, |view, cx| view.map_preset_names(cx)),
            ["바꾼 이름"]
        );
        let closed = opened.events.borrow().as_slice() == [SettingsEvent::Close];
        assert_eq!(closed, close);
    }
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
        assert!(opened.shows("section-title:배신 보상 순위 프리셋"));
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
