use super::*;

#[test]
fn shown_windows_restart_after_each_toggle_without_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let path = home.join("state/app.json");
    let (pack, guide) = app_fixtures();
    let mut settings = Settings::default();
    let restore = |settings: &Settings| {
        restore_startup_session(home, &path, pack.clone(), guide.clone(), settings).unwrap()
    };
    let (mut state, session) = restore(&settings);
    assert!(state.saved.value.guide_open);
    assert!(!state.guide_visible(&session));
    assert!(state.notepad_visible(&settings.qol, false));
    let (done, results) = async_channel::unbounded();
    let queue = SaveQueue::start(done);
    for (window, guide_open, notes_open) in [
        (SavedWindow::Guide, false, true),
        (SavedWindow::Notepad, false, false),
        (SavedWindow::Guide, true, false),
        (SavedWindow::Notepad, true, true),
    ] {
        let generation = state
            .toggle_window(window, session.active_slot(), &path, Some(&queue))
            .unwrap();
        let saved = results.recv_blocking().unwrap();
        assert_eq!(saved.target, crate::save_queue::SaveTarget::AppState);
        assert_eq!(saved.generation, generation);
        saved.result.unwrap();
        let (fresh, mut resumed) = restore(&settings);
        assert_eq!(fresh.saved.value.guide_open, guide_open);
        assert!(!fresh.guide_visible(&resumed));
        resumed.restore_guide_area(&"1_1_town".into());
        assert_eq!(fresh.guide_visible(&resumed), guide_open);
        resumed.attach_log();
        assert!(!fresh.guide_visible(&resumed));
        sample_area(&mut resumed, "1_1_town", 1);
        assert_eq!(fresh.guide_visible(&resumed), guide_open);
        assert_eq!(fresh.notepad_visible(&settings.qol, false), notes_open);
        settings.qol.notepad_enabled = false;
        assert!(!fresh.notepad_visible(&settings.qol, true));
        settings.qol.notepad_enabled = true;
        assert!(fresh.notepad_visible(&settings.qol, true));
        assert_eq!(fresh.notepad_visible(&settings.qol, false), notes_open);
        state = fresh;
    }
    queue.shutdown();
}

#[test]
fn poe1_guide_waits_for_an_area_after_each_login_and_log_attachment() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/app.json");
    let (pack, guide) = app_fixtures();
    let (state, mut session) =
        restore_startup_session(dir.path(), &path, pack, guide, &Settings::default()).unwrap();

    session.attach_log();
    session.apply_log(&LogEvent::LoginServerConnected, 0);
    assert!(!state.guide_visible(&session));
    sample_area(&mut session, "1_1_town", 1);
    assert!(state.guide_visible(&session));

    session.apply_log(&LogEvent::LoginServerConnected, 1);
    assert!(!state.guide_visible(&session));
    sample_area(&mut session, "MapWorldsMock", 2);
    assert!(!state.guide_visible(&session));
    assert!(session.toggle_guide_peek());
    assert!(state.guide_visible(&session));
    session.apply_log(&LogEvent::LoginServerConnected, 2);
    assert!(!session.guide_peeking());
    assert!(!state.guide_visible(&session));

    sample_area(&mut session, "1_1_town", 3);
    assert!(state.guide_visible(&session));
    session.reset_log_status();
    assert!(!state.guide_visible(&session));
    session.attach_log();
    assert!(!state.guide_visible(&session));
    assert!(state.saved.value.guide_open);
}

#[test]
fn poe2_guide_waits_again_after_login_and_respects_the_saved_toggle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/app.json");
    let (pack, guide) = poe2_app_fixtures();
    let restore = || {
        restore_startup_session(
            dir.path(),
            &path,
            pack.clone(),
            guide.clone(),
            &Settings::default(),
        )
        .unwrap()
    };
    let (mut state, mut session) = restore();
    session.attach_log();
    assert!(!state.guide_visible(&session));
    session.restore_guide_area(&"G1_town".into());
    assert!(state.guide_visible(&session));
    assert_eq!(session.area_generation(), 0);
    session.apply_log(&LogEvent::LoginServerConnected, 1);
    assert!(!state.guide_visible(&session));
    sample_area(&mut session, "G3_10", 1);
    assert!(!state.guide_visible(&session));
    assert!(session.toggle_guide_peek());
    assert!(state.guide_visible(&session));
    session.apply_log(&LogEvent::LoginServerConnected, 2);
    assert!(!state.guide_visible(&session));
    assert!(!session.guide_peeking());
    sample_area(&mut session, "G1_town", 2);
    assert!(state.guide_visible(&session));
    let (done, results) = async_channel::unbounded();
    let queue = SaveQueue::start(done);
    state
        .toggle_window(
            SavedWindow::Guide,
            session.active_slot(),
            &path,
            Some(&queue),
        )
        .unwrap();
    queue.shutdown();
    results.recv_blocking().unwrap().result.unwrap();
    let (saved, mut resumed) = restore();
    resumed.restore_guide_area(&"G1_town".into());
    assert!(!saved.guide_visible(&resumed));
}

#[test]
fn poe1_guide_fade_starts_when_the_character_enters_an_area() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/app.json");
    let (pack, guide) = app_fixtures();
    let (_, mut session) =
        restore_startup_session(dir.path(), &path, pack, guide, &Settings::default()).unwrap();
    let mut watch = GuideFadeWatch::default();
    let start = Instant::now();
    let timeout = Some(Duration::from_secs(1));
    for offset in [0, 10] {
        session.apply_log(&LogEvent::LoginServerConnected, offset);
        let now = start + Duration::from_secs(u64::from(offset));
        assert_eq!(
            watch.update(now, timeout, &session, None, false),
            (false, None)
        );
        sample_area(&mut session, "1_1_2", 1);
        let entered = now + Duration::from_secs(5);
        assert!(watch.update(entered, timeout, &session, None, false).0);
        assert!(
            !watch
                .update(
                    entered + Duration::from_secs(2),
                    timeout,
                    &session,
                    None,
                    false
                )
                .0
        );
    }
}

#[test]
fn poe1_guide_fade_uses_the_restored_area_without_moving_the_saved_slot() {
    let now = Instant::now();
    let timeout = Some(Duration::from_secs(1));
    for (saved, current, stays_visible) in
        [("1_1_2", "1_1_town", true), ("1_1_town", "1_1_2", false)]
    {
        let mut session = reconnect_session(slot_with_saved_area(saved));
        session.attach_log();
        session.restore_guide_area(&current.into());
        let mut watch = GuideFadeWatch::default();
        assert!(watch.update(now, timeout, &session, None, false).0);
        let later = now + Duration::from_secs(2);
        assert_eq!(
            watch.update(later, timeout, &session, None, false).0,
            stays_visible,
            "{saved} -> {current}"
        );
        assert_eq!(session.last_area_for_omni().unwrap().as_str(), saved);
        assert_eq!(session.area_generation(), 0);
    }
}

#[test]
fn restoring_the_current_area_only_affects_guide_visibility() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/app.json");
    let (pack, guide) = app_fixtures();
    let (state, mut session) =
        restore_startup_session(dir.path(), &path, pack, guide, &Settings::default()).unwrap();

    let progress = session.max_and_display();
    for (area, visible) in [("MapWorldsMock", false), ("1_1_town", true)] {
        session.attach_log();
        session.restore_guide_area(&area.into());
        assert!(!session.guide_waits_for_area());
        assert_eq!(state.guide_visible(&session), visible);
        assert_eq!(session.area_generation(), 0);
        assert_eq!(session.max_and_display(), progress);
        assert!(session.last_area_for_omni().is_none());
    }
}

#[test]
fn guide_hides_in_maps_and_returns_in_hideouts_without_touching_the_saved_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/app.json");
    let (pack, guide) = app_fixtures();
    let settings = Settings::default();
    let (mut state, mut session) =
        restore_startup_session(dir.path(), &path, pack, guide, &settings).unwrap();
    let enter = |session: &mut Session, area: &str| {
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 70,
                area: area.into(),
                seed: None,
            },
            0,
        );
    };

    for (area, visible) in [
        ("MapWorldsMock", false),
        ("AbyssLeague", false),
        ("HideoutMock", true),
        ("AbyssLeague", true),
        ("EndGame_Labyrinth_boss_3", false),
        ("1_1_11_1", true),
    ] {
        enter(&mut session, area);
        assert_eq!(state.guide_visible(&session), visible, "{area}");
    }
    assert!(
        !session.toggle_guide_peek(),
        "숨기는 지역이 아니면 저장값을 바꾼다"
    );

    enter(&mut session, "MapWorldsMock");
    assert!(session.toggle_guide_peek());
    assert!(state.guide_visible(&session));
    enter(&mut session, "MapWorldsOther");
    assert!(!state.guide_visible(&session));

    state.saved.value.guide_open = false;
    assert!(session.toggle_guide_peek());
    assert!(state.guide_visible(&session));
    enter(&mut session, "HideoutMock");
    assert!(
        !state.guide_visible(&session),
        "꺼 둔 가이드는 꺼진 채 둔다"
    );
}

#[test]
fn startup_identifies_an_invalid_settings_backup_without_exposing_the_home() {
    let home = tempfile::tempdir().unwrap();
    let backup = home.path().join("settings.toml.saving-backup");
    std::fs::create_dir(&backup).unwrap();
    let error = startup_settings(home.path(), &mut Vec::new())
        .unwrap_err()
        .to_string();
    assert!(error.contains("settings.toml.saving-backup"), "{error}");
    assert!(error.contains("일반 파일"), "{error}");
    assert!(!error.contains("UTF-8"));
    assert!(!error.contains(home.path().to_str().unwrap()));
    assert!(backup.is_dir());
}

#[test]
fn restored_session_has_the_campaign_target_before_ui_creation() {
    let home = tempfile::tempdir().unwrap();
    let (pack, guide) = app_fixtures();
    let path = home
        .path()
        .join(exile_core::timer::runs_filename(Game::Poe1));
    std::fs::write(
        &path,
        format!("header\nrun,1:23,{}10:23\n", "1:00,".repeat(9)),
    )
    .unwrap();
    let (_, mut session) = restore_startup_session(
        home.path(),
        &home.path().join("state/app.json"),
        pack,
        guide,
        &Settings::default(),
    )
    .unwrap();
    session.set_campaign_timer_enabled(true);
    assert!(
        session
            .toggle_campaign_timer(|| "synthetic".into())
            .unwrap()
    );
    assert_eq!(session.campaign_target(), Some(83));
}

#[test]
fn initial_search_file_creation_is_queued_for_reload() {
    let (pack, _) = app_fixtures();
    let home = tempfile::tempdir().unwrap();
    let dirs = AppDirs::new(home.path().to_path_buf(), Game::Poe1);
    dirs.ensure().unwrap();
    std::fs::write(
        dirs.user_guide.join("act-1.toml"),
        include_str!("../../../../core/tests/fixtures/guide/valid/act-1.toml"),
    )
    .unwrap();
    assert!(!dirs.search_strings_file.exists());

    let (startup, guide) = load_startup_files(&dirs, &pack, None, false, Vec::new());
    // 꺼 둔 가이드를 재시작 없이 켤 수 있어 사본 알림 파일은 만들어 둔다.
    assert!(startup.copy_files.is_some());
    assert!(!guide.files.is_empty());
    let (_watcher, results) = startup.watch.expect("시작 시 파일 감시가 필요합니다");
    let deadline = Instant::now() + Duration::from_secs(5);
    let result = loop {
        match results.try_recv() {
            Ok(result) => break result,
            Err(async_channel::TryRecvError::Empty) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("초기 검색 목록 갱신 대기 실패: {error}"),
        }
    };
    let WatchResult::SearchStrings {
        result: Ok(search), ..
    } = result
    else {
        panic!("초기 검색 목록 쓰기를 감지해야 합니다");
    };
    assert_eq!(search, startup.search);
}

#[test]
fn startup_reparses_stored_raw_without_rewriting_slots() {
    use exile_core::{
        pob,
        state::{PobRaw, initial_skill_selection, initial_tree_selection, store::save_atomic},
    };

    const CODE: &str = include_str!("../../../../core/tests/fixtures/pob/urlsafe_unpadded.txt");
    const XML: &str = include_str!("../../../../core/tests/fixtures/pob/fixed_build.xml");

    let (pack, guide) = app_fixtures();
    let name = format!("exile-pobbin-startup-restore-{}", std::process::id());
    let home = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&home);
    let app_state_path = home.join("state/app.json");
    save_atomic(
        &app_state_path,
        &AppState {
            active_slot: 3,
            slot_order: vec![0, 3, 3, 9, 10],
            ..AppState::default()
        },
    )
    .unwrap();

    let parsed = pob::parse(CODE, &pack).unwrap();
    let stored = |raw: &str, imported_at: &str| SlotState {
        pob: Some(PobRaw {
            raw: raw.into(),
            imported_at: imported_at.into(),
        }),
        skill_set_selection: initial_skill_selection(&parsed),
        tree_selection: initial_tree_selection(&parsed),
        ..SlotState::default()
    };
    let mut slots = [
        (1, stored(CODE, "stored-one")),
        (3, stored(XML, "stored-three")),
    ];
    let files = slots.each_ref().map(|(number, state)| {
        let path = slot_path(&home, *number).unwrap();
        save_atomic(&path, state).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        (path, bytes)
    });
    for (_, slot) in &mut slots {
        let view = exile_core::guide::visible_steps(&guide, &slot.conditions, None);
        slot.progress = exile_core::progress::Progress::start(&view);
    }

    let (app_state, mut session) =
        restore_startup_session(&home, &app_state_path, pack, guide, &Settings::default()).unwrap();
    assert_eq!(app_state.saved.value.active_slot, 3);
    assert_eq!(session.slot_order(), &[3, 1]);
    assert_eq!(app_state.saved.value.slot_order, [3, 1]);
    assert_eq!(session.active_slot(), 3);
    for (number, state) in &slots {
        assert_eq!(session.slot_state(*number).unwrap(), state);
    }
    assert_eq!(session.active_pob(), Some(&parsed));
    assert!(session.active_plan().is_some());
    assert!(session.take_slot_saves().is_empty());
    for (path, bytes) in files {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    let slots_dir = home.join("state/slots");
    assert_eq!(std::fs::read_dir(slots_dir).unwrap().count(), 2);

    session.select_slot(1).unwrap();
    assert_eq!(session.active_pob(), Some(&parsed));
    assert!(session.active_plan().is_some());
    assert!(session.take_slot_saves().is_empty());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn shutdown_preserves_an_externally_restored_inactive_slot() {
    use exile_core::state::save_atomic;

    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let path = home.join("state/app.json");
    let (pack, guide) = app_fixtures();
    let mut slot = slot_with_saved_area("1_1_town");
    for number in 1..=3 {
        save_atomic(&slot_path(home, number).unwrap(), &slot).unwrap();
    }
    let (mut state, mut session) =
        restore_startup_session(home, &path, pack, guide, &Settings::default()).unwrap();
    assert!(session.take_slot_saves().is_empty());
    let second = slot_path(home, 2).unwrap();
    slot.guide_name = "복원한 가이드".into();
    save_atomic(&second, &slot).unwrap();
    let restored = std::fs::read(&second).unwrap();

    let (done, results) = async_channel::unbounded();
    let queue = SaveQueue::start(done);
    let mut tracker = SaveTracker::default();
    session.set_campaign_timer_enabled(true);
    assert!(session.toggle_campaign_timer(|| "run".into()).unwrap());
    enqueue_slots(&mut session, home, &queue, &mut tracker, false);
    session
        .bank
        .current_mut()
        .state
        .campaign_timer
        .elapse(Duration::from_secs(5));
    assert!(session.take_slot_saves().is_empty());
    session.rename_slot(3, "편집한 가이드").unwrap();
    state
        .enqueue_shutdown(&mut session, &[], home, &path, &queue, &mut tracker)
        .unwrap();
    queue.shutdown();
    while let Ok(done) = results.try_recv() {
        done.result.unwrap();
    }

    assert_eq!(std::fs::read(second).unwrap(), restored);
    let saved = |number| load_or_default::<SlotState>(&slot_path(home, number).unwrap()).value;
    assert_eq!(saved(1).campaign_timer.display(Game::Poe1, false).total, 5);
    assert_eq!(saved(3).guide_name, "편집한 가이드");
}

#[test]
fn deleting_and_reusing_a_middle_slot_keeps_display_order_and_identity() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("state/app.json");
    let (pack, guide) = app_fixtures();
    let (mut state, mut session) =
        restore_startup_session(home.path(), &path, pack, guide, &Settings::default()).unwrap();
    session.add_slot().unwrap();
    session.add_slot().unwrap();
    session.rename_slot(3, "셋째").unwrap();
    session.delete_slot(2).unwrap();
    assert_eq!(session.slot_order(), &[1, 3]);
    assert_eq!(session.slot_rank(3), 2);
    assert_eq!(session.duplicate_slot(1).unwrap(), 2);
    assert_eq!(session.slot_order(), &[1, 3, 2]);
    session.move_slot(3, 0);
    let (done, results) = async_channel::unbounded();
    let queue = SaveQueue::start(done);
    state
        .enqueue_shutdown(
            &mut session,
            &[],
            home.path(),
            &path,
            &queue,
            &mut SaveTracker::default(),
        )
        .unwrap();
    queue.shutdown();
    while let Ok(done) = results.try_recv() {
        done.result.unwrap();
    }
    let (pack, guide) = app_fixtures();
    let (_, mut session) =
        restore_startup_session(home.path(), &path, pack, guide, &Settings::default()).unwrap();
    assert_eq!(session.slot_order(), &[3, 1, 2]);
    assert_eq!(session.active_slot(), 3);
    assert_eq!(session.slot_summaries()[2].label, "셋째");
    session.delete_slot(1).unwrap();
    session.delete_slot(2).unwrap();
    session.delete_slot(3).unwrap();
    assert_eq!(session.slot_order(), &[1]);
}

#[test]
fn first_run_default_slot_choice_survives_a_crash() {
    type AddSecondSlot = fn(&mut Session);
    let cases: [(&str, AddSecondSlot); 3] = [
        ("add", |session| {
            session.add_slot().unwrap();
        }),
        ("duplicate", |session| {
            session.duplicate_slot(1).unwrap();
        }),
        ("import", |session| {
            let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills></PathOfBuilding>"#;
            let imported = ImportedPob::parse(raw.into(), session.pack()).unwrap();
            let token = session.begin_import(ImportTarget::New).unwrap();
            assert!(session.finish_import(token, Ok(imported), "fixture"));
            session.select_slot(token.slot).unwrap();
        }),
    ];
    for (label, add_second_slot) in cases {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let path = home.join("state/app.json");
        let (pack, guide) = app_fixtures();
        let restore = || {
            restore_startup_session(
                home,
                &path,
                pack.clone(),
                guide.clone(),
                &Settings::default(),
            )
            .unwrap()
        };
        let (done, done_rx) = async_channel::unbounded();
        let queue = SaveQueue::start(done);
        let mut tracker = SaveTracker::default();

        let (mut state, mut session) = restore();
        enqueue_slots(&mut session, home, &queue, &mut tracker, false);
        add_second_slot(&mut session);
        assert_eq!(session.active_slot(), 2, "{label}");
        assert_eq!(session.slot_order(), &[1, 2], "{label}");
        assert!(state.sync_slot_order(&session));
        enqueue_slots(&mut session, home, &queue, &mut tracker, false);
        state.save_placement(session.active_slot(), &path, Some(&queue));

        session.select_slot(1).unwrap();
        enqueue_slots(&mut session, home, &queue, &mut tracker, false);
        state.save_placement(session.active_slot(), &path, Some(&queue));

        session.move_slot(2, 0);
        assert!(state.sync_slot_order(&session));
        state.save_placement(session.active_slot(), &path, Some(&queue));
        assert!(!state.sync_slot_order(&session));

        // 이미 요청한 저장만 끝내고 정상 종료 저장(`enqueue_shutdown`)은 하지 않는다.
        queue.shutdown();
        while let Ok(done) = done_rx.try_recv() {
            done.result.unwrap();
        }

        let (_, session) = restore();
        assert_eq!(session.active_slot(), 1, "{label}");
        assert!(session.slot_state(2).is_some(), "{label}");
        assert_eq!(session.slot_order(), &[2, 1], "{label}");
    }
}

#[test]
fn search_reload_invalidates_pending_paste_before_templates_finish() {
    use futures::{FutureExt as _, channel::oneshot};

    let parse = |name| {
        SearchStrings::parse(
            Path::new("synthetic-search.toml"),
            &format!(
                "[[list]]\nid = \"universal\"\nname = \"{name}\"\n\
                 [[list.entry]]\nname = \"검색\"\nstrings = [\"x\"]\n"
            ),
        )
        .unwrap()
    };
    let mut search = parse("이전");
    let mut paste = PasteState::default();
    let pending = paste
        .pick_generated("상인 정규식".into(), vec!["^x$".into(), "^y$".into()])
        .unwrap()
        .unwrap();
    let mut menu = MenuState::default();
    menu.open = Some(omni::MenuRequest::Universal);
    let (send, events) = async_channel::unbounded();
    let (release, held) = oneshot::channel();
    let read_at = Instant::now();
    let reload = WatchResult::SearchStrings {
        read_at,
        result: Ok(parse("새 목록")),
    };
    let mut publication = pin!(publish_search_reload(&send, reload, async {
        held.await.unwrap();
        TemplateStore::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests"))
            .reload_templates()
    }));

    assert!(publication.as_mut().now_or_never().is_none());
    let MenuInput::Reload(WatchResult::SearchStrings {
        result,
        read_at: received,
    }) = events.try_recv().expect("list before templates")
    else {
        panic!("expected immediate search reload");
    };
    assert_eq!(received, read_at);
    let notice = apply_search_reload(&mut menu, &mut paste, &mut search, result);
    assert_eq!(notice.key, "search-reload");
    assert_eq!(search.lists[0].name, "새 목록");
    assert!(menu.open.is_none());
    assert!(paste.pending_id().is_none());
    assert!(
        paste
            .outcome(crate::paste::PasteOutcome::Done {
                id: pending.id,
                restored: true,
            })
            .is_none()
    );
    assert!(paste.wheel.is_none());
    assert!(events.is_empty(), "template refresh is still pending");

    release.send(()).unwrap();
    assert_eq!(publication.as_mut().now_or_never(), Some(true));
    assert!(matches!(
        events.try_recv(),
        Ok(MenuInput::TemplatesReloaded(_))
    ));
}

#[test]
fn reload_diagnostics_use_file_names_lines_and_overflow_count() {
    let diagnostics = (1..=7)
        .map(|line| exile_core::Diagnostic {
            file: PathBuf::from("parent/act-3.toml"),
            line,
            column: 1,
            severity: exile_core::Severity::Error,
            kind: exile_core::DiagnosticKind::Parse,
            message: "검사 실패".into(),
            suggestions: Vec::new(),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        diagnostics_text(&diagnostics),
        "act-3.toml:1: 검사 실패\nact-3.toml:2: 검사 실패\nact-3.toml:3: 검사 실패\nact-3.toml:4: 검사 실패\nact-3.toml:5: 검사 실패\n외 2개"
    );
}

#[test]
fn settings_error_does_not_save_progress_moved_to_another_guide() {
    let home = tempfile::tempdir().unwrap();
    let dirs = AppDirs::new(home.path().to_path_buf(), Game::Poe1);
    dirs.ensure().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let custom = home.path().join("player's guide");
    std::fs::create_dir(&custom).unwrap();
    for act in ["act-1.toml", "act-2.toml"] {
        std::fs::copy(fixtures.join("guide/valid").join(act), custom.join(act)).unwrap();
    }
    // 기본 경로에는 1막만 있고, 지정한 가이드에는 2막도 있다.
    std::fs::copy(
        custom.join("act-1.toml"),
        dirs.user_guide.join("act-1.toml"),
    )
    .unwrap();
    let mut slot = slot_with_saved_area("1_1_1");
    slot.progress.display = StepPos {
        step: StepId("a2-003".into()),
        act: 2,
    };
    slot.progress.max = slot.progress.display.clone();
    std::fs::write(slot_path(&dirs.game_home, 1).unwrap(), to_json_bytes(&slot)).unwrap();

    let settings = format!(
        "[paths]\nguide_dir = {}\n",
        toml_edit::Value::from(custom.to_str().unwrap())
    );
    let start = |text: &str| {
        std::fs::write(&dirs.settings_file, text).unwrap();
        let mut notices = Vec::new();
        let settings = load_settings(&dirs.settings_file, &mut notices);
        let prepared = pack_startup::PreparedPack {
            pack: DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap(),
            pack_source: "테스트",
            notices: Vec::new(),
            check_for_update: false,
        };
        load_startup(&dirs, settings, notices, prepared)
            .unwrap()
            .session
    };

    let mut broken = start(&format!("{settings}[debug]\npanel ="));
    assert_eq!(broken.displayed().step_id, "a1-001");
    assert!(broken.final_slot_saves().is_empty());

    assert_eq!(start(&settings).displayed().step_id, "a2-003");

    // 설정에서 가이드 폴더를 직접 지우면 옮긴 위치를 저장한다.
    assert_eq!(start("").final_slot_saves().len(), 1);
}

#[test]
fn reload_diagnostics_show_errors_before_truncating_warnings() {
    use exile_core::{Diagnostic, DiagnosticKind, Severity};

    let diagnostic = |line, severity, kind, message: &str| Diagnostic {
        file: PathBuf::from("act-1.toml"),
        line,
        column: 1,
        severity,
        kind,
        message: message.into(),
        suggestions: Vec::new(),
    };
    let mut diagnostics: Vec<_> = (1..=5)
        .map(|line| diagnostic(line, Severity::Warning, DiagnosticKind::PageTooLong, "경고"))
        .collect();
    diagnostics.push(diagnostic(
        9,
        Severity::Error,
        DiagnosticKind::Parse,
        "오류",
    ));
    assert_eq!(
        diagnostics_text(&diagnostics),
        "act-1.toml:9: 오류\nact-1.toml:1: 경고\nact-1.toml:2: 경고\nact-1.toml:3: 경고\nact-1.toml:4: 경고\n외 1개"
    );
}

#[test]
fn reload_notice_shows_invalid_quest_before_five_long_page_warnings() {
    let mut session = empty_session();
    let dir = tempfile::tempdir().unwrap();
    let dirs = SourceDirs {
        guide_dir: Some(dir.path()),
        user_dir: dir.path(),
        pack_dir: &session.pack().dir,
    };
    let mut text = String::from(
        "[meta]\nformat_version=3\nact=1\ndatapack_min='3.29'\n[[section]]\nid='start'\n",
    );
    for page in 1..=5 {
        text.push_str(&format!(
            "[[section.page]]\narea='1_1_1'\n[[section.page.step]]\nid='step-{page}'\n\
             text='이동'\nsub=['1','2','3','4','5','6','7','8']\n"
        ));
    }
    let line = text.lines().count() + 1;
    text.push_str("quest='missing'\n");
    std::fs::write(dir.path().join("act-1.toml"), text).unwrap();

    let result = load_guide(&dirs, session.pack());
    let notice = watch::apply_guide_reload(&mut session, result);
    let error = format!("act-1.toml:{line}: 알 수 없는 퀘스트 Id입니다");
    assert_eq!(
        notice.text.lines().nth(1),
        Some(error.as_str()),
        "재읽기 알림의 첫 진단에 가이드 적용을 막은 오류와 줄 번호가 필요합니다"
    );
    assert!(notice.text.ends_with("외 1개"), "{}", notice.text);
}

#[test]
fn unreadable_settings_use_defaults_without_overwriting() {
    let path = std::env::temp_dir().join(format!("exile-settings-{}.toml", std::process::id()));
    std::fs::write(&path, [0xff, 0xfe]).unwrap();
    let mut notices = Vec::new();
    let settings = load_settings(&path, &mut notices);
    assert_eq!(
        settings.progress.lookahead_steps,
        Settings::default().progress.lookahead_steps
    );
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].key, "settings");
    assert!(notices[0].text.contains("settings.toml"));
    assert!(!notices[0].text.contains(&path.display().to_string()));
    assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe]);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn startup_settings_leaves_unscoped_files_in_place() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    for dir in ["state", "guide", "poe2/state"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    let files = [
        "state/marker",
        "guide/marker",
        "search_strings.toml",
        "poe2/state/marker",
    ];
    for name in files {
        std::fs::write(home.join(name), name).unwrap();
    }
    let mut notices = Vec::new();
    startup_settings(home, &mut notices).unwrap();

    assert!(!home.join("poe1").exists());
    assert!(home.join("settings.toml").is_file());
    assert!(notices.is_empty());
    for name in files {
        assert_eq!(std::fs::read_to_string(home.join(name)).unwrap(), name);
    }
}

#[test]
fn incomplete_bundled_pack_error_recommends_replacing_or_removing_it() {
    let temp = tempfile::tempdir().unwrap();
    let exe_dir = temp.path().join("exe");
    let home = temp.path().join("home");
    let game = Game::Poe1;
    let bundled = exe_dir.join("datapack");
    std::fs::create_dir_all(&bundled).unwrap();
    let error = load_local_pack(&exe_dir, &home, game, None).unwrap_err();
    let text = format!("{error:#}");
    assert_eq!(
        text,
        "실행 파일 옆 폴더의 데이터 팩 파일이 없습니다 (meta.json). 실행 파일 옆 datapack 폴더가 우선 사용됩니다. 이 폴더를 새 데이터 팩으로 통째로 바꾸거나 지우세요",
    );
    assert!(!text.contains(&bundled.display().to_string()));
}

#[test]
fn newer_startup_pack_error_recommends_updating_the_program() {
    let temp = tempfile::tempdir().unwrap();
    let game = Game::Poe1;
    let newer = DATAPACK_FORMAT + 1;
    std::fs::write(
        temp.path().join("meta.json"),
        format!(r#"{{"format_version":{newer}}}"#),
    )
    .unwrap();
    let error = load_local_pack(temp.path(), temp.path(), game, Some(temp.path())).unwrap_err();
    let message = error
        .downcast_ref::<PublicStartupError>()
        .unwrap()
        .to_string();
    assert!(message.contains(&format!("새롭습니다 (팩 {newer}, 앱 {DATAPACK_FORMAT})")));
    assert!(
        message.ends_with(". 이 데이터 팩은 더 새 앱용입니다. 앱을 최신 버전으로 업데이트하세요")
    );
    assert!(matches!(
        error.downcast_ref::<exile_core::datapack::manifest::ManifestError>(),
        Some(exile_core::datapack::manifest::ManifestError::NeedsNewerApp)
    ));
}

#[test]
fn older_packs_warn_about_missing_item_links() {
    let (mut pack, _) = app_fixtures();
    for found in [1, 2] {
        Arc::get_mut(&mut pack).unwrap().meta.format_version = found;
        let notice = old_pack_format_notice(&pack).unwrap();
        assert_eq!(notice.key, "datapack-format");
        assert_eq!(notice.level, NoticeLevel::Info);
        assert_eq!(
            notice.text,
            format!(
                "데이터 팩 형식이 앱의 지원 형식보다 오래되었습니다 (팩 {found}, 앱 {DATAPACK_FORMAT}). 아이템 링크가 비어 있을 수 있으니 새 데이터 팩으로 교체하세요"
            )
        );
    }

    Arc::get_mut(&mut pack).unwrap().meta.format_version = DATAPACK_FORMAT;
    assert!(old_pack_format_notice(&pack).is_none());
}

#[test]
fn failed_app_swap_discards_the_update_only_while_the_app_can_start_again() {
    let stage_broken_update = |folder: &AppFolder, dir: &Path, exe_left: bool| {
        let update = folder.begin().unwrap();
        let new_exe = update.exe();
        std::fs::write(&new_exe, "new").unwrap();
        update.finish("99999.0.0").unwrap();
        if exe_left {
            std::fs::rename(&new_exe, dir.join("missing.exe")).unwrap();
            std::fs::write(folder.exe(), "old").unwrap();
        }
        new_exe
    };

    for exe_left in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let folder = AppFolder::new(dir.path().join("앱.exe"));
        let mut new_exe = stage_broken_update(&folder, dir.path(), exe_left);

        let notice = if exile_core::patch::PatchVersion::parse(env!("CARGO_PKG_VERSION")).is_ok() {
            super::switch_to_staged(&folder, None).unwrap_err()
        } else {
            assert_eq!(super::switch_to_staged(&folder, None), Ok(false));
            assert!(!new_exe.parent().unwrap().exists());
            if exe_left {
                std::fs::remove_file(dir.path().join("missing.exe")).unwrap();
            }
            new_exe = stage_broken_update(&folder, dir.path(), exe_left);
            let error = folder.apply_staged("0.0.1").unwrap_err();
            if folder.exe().is_file() {
                folder.discard_staged().unwrap();
            }
            super::swap_failed(&folder, &error)
        };

        assert_eq!(new_exe.parent().unwrap().exists(), !exe_left);
        let detail = notice.detail.unwrap_or_default();
        assert_eq!(detail.contains("앱.exe.old"), !exe_left, "{detail}");
    }
}
