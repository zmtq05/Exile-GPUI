use super::*;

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

    let (startup, guide) = load_startup_files(&dirs, &pack, None, false, Vec::new(), None).unwrap();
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
    let WatchResult::SearchStrings(Ok(search)) = result else {
        panic!("초기 검색 목록 쓰기를 감지해야 합니다");
    };
    assert_eq!(search, startup.search);
}

#[test]
fn startup_reparses_stored_raw_without_rewriting_slots() {
    use exile_core::{
        pob,
        state::{PobRaw, initial_skill_selection, store::save_atomic},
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
        ..SlotState::default()
    };
    let slots = [
        (1, stored(CODE, "stored-one")),
        (3, stored(XML, "stored-three")),
    ];
    let files = slots.each_ref().map(|(number, state)| {
        let path = slot_path(&home, *number).unwrap();
        save_atomic(&path, state).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        (path, bytes)
    });

    let (app_state, mut session) =
        restore_startup_session(&home, &app_state_path, pack, guide, &Settings::default()).unwrap();
    assert_eq!(app_state.saved.value.active_slot, 3);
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
    let mut publication = pin!(publish_search_reload(&send, parse("새 목록"), async {
        held.await.unwrap();
        TemplateStore::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests"))
            .reload_templates()
    }));

    assert!(publication.as_mut().now_or_never().is_none());
    let MenuInput::SearchReloaded(result) = events.try_recv().expect("list before templates")
    else {
        panic!("expected immediate search reload");
    };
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
fn startup_settings_reports_legacy_conflict_and_migrates_remaining_entries() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    for dir in ["state", "poe1/state", "guide"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    std::fs::write(home.join("state/marker"), b"legacy state").unwrap();
    std::fs::write(home.join("poe1/state/marker"), b"current state").unwrap();
    std::fs::write(home.join("guide/marker"), b"legacy guide").unwrap();

    let mut notices = Vec::new();
    startup_settings(home, &mut notices).unwrap();

    assert_eq!(
        notices,
        [UiNotice::new(
            "legacy-poe1-migration",
            "state 항목이 기존 PoE1 데이터와 겹쳐 이전을 건너뛰었습니다. 두 사본을 보존하고 기존 PoE1 데이터를 사용합니다",
            NoticeLevel::Info,
        )]
    );
    assert_eq!(
        std::fs::read(home.join("state/marker")).unwrap(),
        b"legacy state"
    );
    assert_eq!(
        std::fs::read(home.join("poe1/state/marker")).unwrap(),
        b"current state"
    );
    assert!(!home.join("guide").exists());
    assert_eq!(
        std::fs::read(home.join("poe1/guide/marker")).unwrap(),
        b"legacy guide"
    );
}

#[test]
fn missing_home_pack_error_explains_automatic_and_manual_install() {
    let temp = tempfile::tempdir().unwrap();
    let exe_dir = temp.path().join("exe");
    let home = temp.path().join("home");
    for (game, folder) in [(Game::Poe1, "datapack"), (Game::Poe2, "datapack-poe2")] {
        let default_dir = paths::datapack_dir(&exe_dir, &home, game);
        let (pack_dir, pack) = load_startup_pack(&default_dir, None, game);
        let error = startup_pack_error(
            pack.unwrap_err(),
            pack_dir,
            &exe_dir,
            &home,
            game,
            None,
            true,
        );
        let text = format!("{error:#}");
        assert!(text.starts_with("사용자 폴더의 데이터 팩 파일이 없습니다 (meta.json). 앱을 다시 실행하면 데이터 팩을 자동으로 받습니다."));
        assert!(text.contains(&format!(
            "데이터 팩을 실행 파일 옆이나 사용자 폴더의 {folder} 폴더에 풀어 넣으세요"
        )));
        assert!(!text.contains(&exe_dir.display().to_string()));
        assert!(!text.contains(&home.display().to_string()));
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
    let default_dir = paths::datapack_dir(&exe_dir, &home, game);
    let (pack_dir, pack) = load_startup_pack(&default_dir, None, game);
    let error = startup_pack_error(
        pack.unwrap_err(),
        pack_dir,
        &exe_dir,
        &home,
        game,
        None,
        false,
    );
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
    let (pack_dir, pack) = load_startup_pack(temp.path(), None, game);
    let error = startup_pack_error(
        pack.unwrap_err(),
        pack_dir,
        temp.path(),
        temp.path(),
        game,
        None,
        false,
    );
    assert!(format!("{error:#}").ends_with(
        ". 이 데이터 팩은 더 새 프로그램용입니다. 프로그램을 최신 버전으로 업데이트하세요"
    ));
}

#[test]
fn format_two_pack_warns_about_missing_item_links() {
    let (mut pack, _) = app_fixtures();
    Arc::get_mut(&mut pack).unwrap().meta.format_version = 2;
    let notice = old_pack_format_notice(&pack).unwrap();
    assert_eq!(notice.key, "datapack-format");
    assert_eq!(notice.level, NoticeLevel::Info);
    assert_eq!(
        notice.text,
        format!(
            "데이터 팩 형식 2은 이 프로그램의 형식 {DATAPACK_FORMAT}보다 오래되었습니다. 아이템 링크 메뉴가 비어 있을 수 있으니 새 데이터 팩으로 교체하세요"
        )
    );

    Arc::get_mut(&mut pack).unwrap().meta.format_version = DATAPACK_FORMAT;
    assert!(old_pack_format_notice(&pack).is_none());
}
