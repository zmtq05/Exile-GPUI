use super::*;

#[test]
fn toggle_guide_select_uses_the_same_window_as_existing_entries() {
    let mut session = reconnect_session(slot_with_saved_area("1_1_9a"));
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    let mut slots = SlotOverlay::default();
    let mut last_opening = None;
    for entry in [
        GuideSelectInput::Toggle,
        GuideSelectInput::Start,
        GuideSelectInput::Menu(1),
    ] {
        if matches!(entry, GuideSelectInput::Menu(_)) {
            menu.open = Some(omni::MenuRequest::All);
        }
        assert!(guide_select_input(
            entry,
            &mut slots,
            &mut session,
            &mut menu,
            &mut paste
        ));
        assert!(slots.open_id() > last_opening, "다시 연 창은 새 창이다");
        last_opening = slots.open_id();
        let epoch = omni::ForegroundEpoch::default();
        for phase in [ActionPhase::Release, ActionPhase::Press] {
            let action = Action {
                key: ActionKey::ToggleGuideSelect,
                phase,
            };
            if accepts_action(
                action,
                Some(&Settings::default()),
                &epoch,
                epoch.current(),
                || true,
            ) {
                assert!(guide_select_input(
                    GuideSelectInput::Toggle,
                    &mut slots,
                    &mut session,
                    &mut menu,
                    &mut paste
                ));
            }
            assert_eq!(slots.is_open(), phase == ActionPhase::Release);
        }
    }
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_9a".into(),
            level: 3,
            seed: None,
        },
        1,
    );
    assert_eq!(omni_fallback(&session), omni::Fallback::Search);
}

#[test]
fn missing_pob_choice_opens_guide_picker_without_changing_slots() {
    let session = reconnect_session(slot_with_saved_area("1_1_9a"));
    let before = session.active_state().clone();
    let slot_number = session.active_slot();
    let occupancy = |session: &Session| {
        session
            .slot_summaries()
            .into_iter()
            .map(|row| (row.number, row.occupied))
            .collect::<Vec<_>>()
    };
    let before_occupancy = occupancy(&session);
    let mut overlay = SlotOverlay::default();
    let mut menu = MenuState::default();
    menu.open = Some(omni::MenuRequest::All);
    let mut paste = PasteState::default();

    assert!(!overlay.open_for_missing_pob(&session, true, &mut menu, &mut paste));
    assert!(!overlay.is_open());
    assert_eq!(menu.open, Some(omni::MenuRequest::All));
    assert!(overlay.open_for_missing_pob(&session, false, &mut menu, &mut paste));
    assert!(overlay.is_open());
    assert_eq!(menu.open, None);
    assert!(session.bank.jobs().next().is_none());
    assert_eq!(session.active_slot(), slot_number);
    assert_eq!(session.active_state(), &before);
    assert_eq!(occupancy(&session), before_occupancy);
}

#[test]
fn pob_copy_success_uses_success_level_and_failure_uses_error() {
    let mut session = reconnect_session(SlotState::default());
    let overlay = SlotOverlay::default();
    let generation = session.view_generation();

    let (copies, ticket) = overlay.submit_pob_copy();
    assert!(copies.publish(&mut session, ticket, generation, true));
    let notice = session.pob_copy_notice().expect("복사 성공 알림");
    assert_eq!(notice.key, "copy-pob");
    assert_eq!(notice.level, NoticeLevel::Success);

    let (copies, ticket) = overlay.submit_pob_copy();
    assert!(copies.publish(&mut session, ticket, generation, false));
    let notice = session.pob_copy_notice().expect("복사 실패 알림");
    assert_eq!(notice.key, "copy-pob");
    assert_eq!(notice.level, NoticeLevel::Error);
}

#[test]
fn gem_pob_prompt_tracks_import_and_slot_selection() {
    use crate::{session::NoticeAction, ui::toast::NoticeQueue};

    let mut session = reconnect_session(SlotState::default());
    let mut notices = NoticeQueue::default();
    let mut other = UiNotice::new("unrelated", "합성 알림", NoticeLevel::Info);
    other.actions.push(NoticeAction::OpenSlotSelect);
    let unrelated = notices.push(other, None);
    let prompt = notices.push(UiNotice::missing_gem_pob(true), None);
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_some());

    let raw = include_str!("../../../../core/tests/fixtures/pob/fixed_build.xml");
    let imported = ImportedPob::parse(raw.into(), session.pack()).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_some(), "가져오기가 끝날 때까지 유지");
    assert!(session.finish_import(token, Ok(imported), "synthetic"));
    assert!(!SlotOverlay::default().open_for_missing_pob(
        &session,
        false,
        &mut MenuState::default(),
        &mut PasteState::default()
    ));
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_none());
    assert_eq!(notices.choose(prompt, NoticeAction::OpenSlotSelect), None);

    session.select_slot(2).unwrap();
    let prompt = notices.push(UiNotice::missing_gem_pob(true), None);
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_some());
    session.select_slot(1).unwrap();
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(notices.get(prompt).is_none());
    assert_eq!(notices.choose(prompt, NoticeAction::OpenSlotSelect), None);
    assert!(notices.get(unrelated).is_some());
}

#[test]
fn gem_pob_prompt_clears_when_guide_is_disabled_but_plain_notice_remains() {
    use crate::{session::NoticeAction, ui::toast::NoticeQueue};

    let (pack, guide) = app_fixtures();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let session = Session::new(pack, guide, bank, &settings).unwrap();
    let mut notices = NoticeQueue::default();
    let actionable = notices.push(UiNotice::missing_gem_pob(true), None);

    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert_eq!(
        notices.choose(actionable, NoticeAction::OpenSlotSelect),
        None
    );
    assert!(notices.get(actionable).is_none());
    let plain = notices.push(UiNotice::missing_gem_pob(false), None);
    notices.sync_gem_pob_help(session.gem_pob_help_available());
    assert!(
        notices
            .get(plain)
            .is_some_and(|notice| notice.actions.is_empty())
    );
}

#[test]
fn disabled_guide_keeps_omni_search_and_ignores_guide_select_events_in_start_area() {
    let (pack, guide) = app_fixtures();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let mut session = Session::new(pack, guide, bank, &settings).unwrap();
    session.apply_log(
        &LogEvent::LevelUp {
            character: "Fixture".into(),
            level: 2,
        },
        0,
    );
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_1".into(),
            level: 1,
            seed: None,
        },
        0,
    );
    assert!(!session.guide_paused());
    assert_eq!(omni_fallback(&session), omni::Fallback::Search);

    let mut slots = SlotOverlay::default();
    let mut menu = MenuState::default();
    menu.open = Some(omni::MenuRequest::All);
    let mut paste = PasteState::default();
    assert!(!slots.open_for_missing_pob(&session, false, &mut menu, &mut paste));
    assert!(!slots.is_open());
    for input in [GuideSelectInput::Start, GuideSelectInput::Menu(1)] {
        assert!(!guide_select_input(
            input,
            &mut slots,
            &mut session,
            &mut menu,
            &mut paste
        ));
        assert!(!slots.is_open());
        assert_eq!(menu.open, Some(omni::MenuRequest::All));
    }
}

#[test]
fn disabled_poe1_guide_allows_startup_with_empty_or_invalid_files() {
    let (pack, _) = app_fixtures();
    let home = tempfile::tempdir().unwrap();
    let dirs = AppDirs::new(home.path().to_path_buf(), Game::Poe1);
    dirs.ensure().unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    for contents in [None, Some("[meta]\nact = [\n")] {
        if let Some(contents) = contents {
            std::fs::write(dirs.user_guide.join("act-1.toml"), contents).unwrap();
        }
        let (startup, guide) = load_startup_files(
            &dirs,
            &pack,
            Some(&dirs.user_guide),
            settings.guide.enabled,
            Vec::new(),
        );
        assert!(startup.watch.is_some());
        assert!(startup.copy_files.is_none());
        assert!(guide.files.is_empty());
        let (_, mut session) = restore_startup_session(
            &dirs.game_home,
            &dirs.state.join("app.json"),
            Arc::clone(&pack),
            guide,
            &settings,
        )
        .unwrap();
        assert_eq!(omni_fallback(&session), omni::Fallback::Search);

        let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills></PathOfBuilding>"#;
        let imported = ImportedPob::parse(raw.into(), session.pack()).unwrap();
        let token = session.begin_import(ImportTarget::Current).unwrap();
        assert!(session.finish_import(token, Ok(imported), "fixture"));
        assert!(session.active_plan().is_some());
        session.delete_slot(session.active_slot()).unwrap();
    }
    let (startup, guide) =
        load_startup_files(&dirs, &pack, Some(&dirs.user_guide), true, Vec::new());
    assert!(guide.files.is_empty());
    assert!(startup.guide_off_by_error);
    assert!(
        startup
            .notices
            .iter()
            .any(|notice| notice.key == crate::startup_messages::GUIDE_STARTUP_NOTICE)
    );
}

const BROKEN_GUIDE: &str = "[meta]\nact = [\n";

/// 1·2막 기본 가이드가 든 팩.
fn guide_pack_fixture() -> (tempfile::TempDir, Arc<DataPack>, AppDirs) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let home = tempfile::tempdir().unwrap();
    let mut pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap();
    pack.dir = home.path().join("pack");
    std::fs::create_dir_all(pack.dir.join("guide")).unwrap();
    for name in ["act-1.toml", "act-2.toml"] {
        std::fs::copy(
            fixtures.join("guide/valid").join(name),
            pack.dir.join("guide").join(name),
        )
        .unwrap();
    }
    let dirs = AppDirs::new(home.path().join("app"), Game::Poe1);
    dirs.ensure().unwrap();
    (home, Arc::new(pack), dirs)
}

fn broken_copy_fixture() -> (tempfile::TempDir, Arc<DataPack>, AppDirs) {
    let (home, pack, dirs) = guide_pack_fixture();
    for name in ["act-1.toml", "act-2.toml"] {
        std::fs::write(dirs.user_guide.join(name), BROKEN_GUIDE).unwrap();
    }
    (home, pack, dirs)
}

#[cfg(windows)]
#[test]
fn blocked_guide_copy_is_preserved_even_on_a_stale_reset_request() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_home, pack, dirs) = guide_pack_fixture();
    let copy = dirs.user_guide.join("act-1.toml");
    std::fs::copy(pack.dir.join("guide/act-1.toml"), &copy).unwrap();
    let lock = std::fs::File::options()
        .read(true)
        .share_mode(4)
        .open(&copy)
        .unwrap();
    assert!(std::fs::read(&copy).is_err());
    let (startup, _) = load_startup_files(&dirs, &pack, None, true, Vec::new());
    let notice = startup
        .notices
        .iter()
        .find(|n| n.key == crate::startup_messages::GUIDE_STARTUP_NOTICE)
        .unwrap();
    let detail = notice.detail.as_deref().unwrap();
    let reset = reset_broken_guide(&pack, &startup.copy_files.unwrap(), "01");
    assert!(copy.exists(), "{reset:?}");
    assert!(
        !notice
            .actions
            .contains(&crate::session::NoticeAction::ResetBrokenGuide)
    );
    assert!(
        detail.contains("읽기 권한") && !detail.contains("정상 팩"),
        "{detail}"
    );
    drop(lock);
    assert!(std::fs::read(copy).is_ok());
}

#[cfg(windows)]
#[test]
fn blocked_builtin_guide_recommends_retry_instead_of_pack_replacement() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_home, pack, dirs) = guide_pack_fixture();
    let file = pack.dir.join("guide/act-1.toml");
    let notice = || {
        let (startup, _) = load_startup_files(&dirs, &pack, None, true, Vec::new());
        startup
            .notices
            .into_iter()
            .find(|notice| notice.key == crate::startup_messages::GUIDE_STARTUP_NOTICE)
            .and_then(|notice| notice.detail)
    };
    let lock = std::fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&file)
        .unwrap();
    assert!(file.metadata().is_ok());
    assert!(std::fs::read(&file).is_err());
    let detail = notice().unwrap();
    assert!(!detail.contains("정상 팩으로 교체"), "{detail}");
    assert!(detail.contains("읽기 권한") && detail.contains("다시"));
    assert!(
        !detail.contains(&pack.dir.to_string_lossy().to_string()) && !detail.contains("os error")
    );
    drop(lock);
    assert_eq!(notice(), None);
    for bytes in [BROKEN_GUIDE.as_bytes(), &[0xff]] {
        std::fs::write(&file, bytes).unwrap();
        assert!(notice().unwrap().contains("정상 팩으로 교체"));
    }
}

#[test]
fn step_id_conflict_with_a_later_pack_act_offers_to_reset_the_copy() {
    let (_home, pack, dirs) = guide_pack_fixture();
    let copy = std::fs::read_to_string(pack.dir.join("guide/act-1.toml"))
        .unwrap()
        .replace("a1-001", "a2-001");
    std::fs::write(dirs.user_guide.join("act-1.toml"), &copy).unwrap();

    let (startup, _) = load_startup_files(&dirs, &pack, None, true, Vec::new());
    let notice = startup
        .notices
        .iter()
        .find(|notice| notice.key == crate::startup_messages::GUIDE_STARTUP_NOTICE)
        .unwrap();
    assert!(
        notice
            .actions
            .contains(&crate::session::NoticeAction::ResetBrokenGuide)
    );
    let detail = notice.detail.as_deref().unwrap();
    assert!(!detail.contains("정상 팩으로 교체"));

    let result = reset_broken_guide(&pack, &startup.copy_files.unwrap(), "20261219000000");
    assert!(result.text.starts_with("1막을 기본 가이드로"));
    assert_eq!(
        std::fs::read_to_string(dirs.user_guide.join("backup/act-1.toml.20261219000000")).unwrap(),
        copy
    );
    let sources = SourceDirs {
        guide_dir: None,
        user_dir: &dirs.user_guide,
        pack_dir: &pack.dir,
    };
    let (guide, _) = load_guide(&sources, &pack).unwrap();
    assert_eq!(guide.files.len(), 2);
    assert_eq!(guide.files[0].path, pack.dir.join("guide/act-1.toml"));
}

#[test]
fn guide_reset_preserves_both_custom_copies_when_step_ids_conflict() {
    use crate::session::NoticeAction::ResetBrokenGuide;
    use std::fs;

    for custom in [false, true] {
        let (_home, pack, dirs) = guide_pack_fixture();
        for act in [1, 2] {
            exile_core::guide::sources::copy_act(
                act,
                &dirs.user_guide,
                &pack.dir,
                &dirs.guide_copies_file,
                "3.29",
            )
            .unwrap();
        }
        let one = dirs.user_guide.join("act-1.toml");
        let two = dirs.user_guide.join("act-2.toml");
        let first = fs::read_to_string(&one)
            .unwrap()
            .replace("a1-001", "a2-001");
        let mut second = fs::read_to_string(&two).unwrap();
        if custom {
            second = second.replace(
                "Look for a vendor with a useful item.",
                "직접 적은 구매 순서",
            );
            assert!(second.contains("직접 적은 구매 순서"));
        }
        fs::write(&one, &first).unwrap();
        fs::write(&two, &second).unwrap();
        let copies = fs::read(&dirs.guide_copies_file).unwrap();
        let (startup, _) = load_startup_files(&dirs, &pack, None, true, Vec::new());
        let notice = startup
            .notices
            .iter()
            .find(|n| n.key == crate::startup_messages::GUIDE_STARTUP_NOTICE)
            .unwrap();
        let detail = notice.detail.as_deref().unwrap();
        assert!(detail.contains("act-1.toml") && detail.contains("act-2.toml"));
        // 알림을 띄운 뒤 파일이 바뀌어 이전 되돌리기 요청이 도착할 수도 있다.
        let stale = reset_broken_guide(&pack, &startup.copy_files.unwrap(), "01");
        assert_eq!(fs::read_to_string(&two).unwrap(), second);
        assert_eq!(fs::read_to_string(&one).unwrap(), first);
        assert_eq!(fs::read(&dirs.guide_copies_file).unwrap(), copies);
        assert_eq!(stale.level, NoticeLevel::Error);
        assert!(!stale.actions.contains(&ResetBrokenGuide));
        assert!(!notice.actions.contains(&ResetBrokenGuide));
        fs::write(&one, first.replace("a2-001", "a1-001")).unwrap();
        let sources = SourceDirs {
            guide_dir: None,
            user_dir: &dirs.user_guide,
            pack_dir: &pack.dir,
        };
        assert!(load_guide(&sources, &pack).is_ok());
        assert_eq!(fs::read_to_string(&two).unwrap(), second);
    }
}

#[test]
fn guide_reset_reports_a_conflict_that_remains_and_retries_it() {
    use crate::session::NoticeAction::{DismissGuideError, ResetBrokenGuide};
    use std::fs;

    // 1막을 읽을 수 없을 때는 2막 사본이 1막과 겹치는 것이 드러나지 않는다.
    let stamp = "02";
    let (_home, pack, dirs) = guide_pack_fixture();
    let second = fs::read_to_string(pack.dir.join("guide/act-2.toml"))
        .unwrap()
        .replace("a2-001", "a1-001");
    fs::write(dirs.user_guide.join("act-1.toml"), BROKEN_GUIDE).unwrap();
    fs::write(dirs.user_guide.join("act-2.toml"), second).unwrap();
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        copies_file: dirs.guide_copies_file.clone(),
        pack_dir: pack.dir.clone(),
    };

    let notice = reset_broken_guide(&pack, &files, stamp);
    assert_eq!(notice.level, NoticeLevel::Error, "{stamp}");
    assert_eq!(notice.actions, [ResetBrokenGuide, DismissGuideError]);

    let retry = reset_broken_guide(&pack, &files, stamp);
    assert_eq!(retry.level, NoticeLevel::Success, "{stamp}");
    let sources = SourceDirs {
        guide_dir: None,
        user_dir: &dirs.user_guide,
        pack_dir: &pack.dir,
    };
    assert!(load_guide(&sources, &pack).is_ok());
}

#[test]
fn guide_reset_does_not_offer_to_reset_a_broken_pack() {
    let (_home, pack, dirs) = guide_pack_fixture();
    std::fs::write(dirs.user_guide.join("act-1.toml"), BROKEN_GUIDE).unwrap();
    std::fs::write(pack.dir.join("guide/act-1.toml"), BROKEN_GUIDE).unwrap();
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide,
        copies_file: dirs.guide_copies_file,
        pack_dir: pack.dir.clone(),
    };
    let notice = reset_broken_guide(&pack, &files, "01");
    assert_eq!(notice.level, NoticeLevel::Error);
    assert_eq!(
        notice.actions,
        [crate::session::NoticeAction::DismissGuideError]
    );
    assert!(outdated_guide_retry(&notice, true));
}

#[test]
fn broken_guide_copy_starts_with_guide_off_and_reset_restores_the_pack_guide() {
    let (_home, pack, dirs) = broken_copy_fixture();
    let (startup, guide) = load_startup_files(&dirs, &pack, None, true, Vec::new());
    assert!(guide.files.is_empty());
    assert!(startup.guide_off_by_error);
    assert!(
        startup
            .notices
            .iter()
            .any(|notice| notice.key == crate::startup_messages::GUIDE_STARTUP_NOTICE)
    );
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let (_, session) = restore_startup_session(
        &dirs.game_home,
        &dirs.state.join("app.json"),
        Arc::clone(&pack),
        guide,
        &settings,
    )
    .unwrap();
    assert!(!session.guide_enabled());

    // 시작한 뒤 1막 사본을 직접 고쳤으면 버튼은 아직 깨진 2막만 옮긴다.
    let fixed = std::fs::read_to_string(pack.dir.join("guide/act-1.toml")).unwrap();
    std::fs::write(dirs.user_guide.join("act-1.toml"), &fixed).unwrap();
    let files = startup.copy_files.unwrap();
    let notice = reset_broken_guide(&pack, &files, "20261219000000");
    assert_eq!(notice.level, NoticeLevel::Success);
    assert!(notice.text.starts_with("2막을 기본 가이드로"));
    assert_eq!(
        std::fs::read_to_string(dirs.user_guide.join("act-1.toml")).unwrap(),
        fixed
    );
    assert!(!dirs.user_guide.join("act-2.toml").exists());
    assert!(
        !dirs
            .user_guide
            .join("backup/act-1.toml.20261219000000")
            .exists()
    );
    assert_eq!(
        std::fs::read_to_string(dirs.user_guide.join("backup/act-2.toml.20261219000000")).unwrap(),
        BROKEN_GUIDE
    );
    let sources = SourceDirs {
        guide_dir: None,
        user_dir: &dirs.user_guide,
        pack_dir: &pack.dir,
    };
    assert!(load_guide(&sources, &pack).is_ok());
    let again = reset_broken_guide(&pack, &files, "20261219000001");
    assert_eq!(again.text, "되돌릴 오류 사본이 없습니다");
    assert_eq!(again.level, NoticeLevel::Info);
}

#[test]
fn broken_guide_reset_failure_reports_done_acts_and_retries_only_the_rest() {
    let (_home, pack, dirs) = broken_copy_fixture();
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        copies_file: dirs.guide_copies_file.clone(),
        pack_dir: pack.dir.clone(),
    };
    std::fs::create_dir_all(dirs.user_guide.join("backup")).unwrap();
    std::fs::write(
        dirs.user_guide.join("backup/act-2.toml.20261219000000"),
        "기존 백업",
    )
    .unwrap();
    let notice = reset_broken_guide(&pack, &files, "20261219000000");
    assert_eq!(notice.level, NoticeLevel::Error);
    assert_eq!(notice.text, "2막 가이드를 되돌리지 못했습니다");
    let detail = notice.detail.as_deref().unwrap();
    assert!(detail.contains("1막은 되돌렸고"));
    assert!(detail.contains("다시 누르면"));
    assert!(
        notice
            .actions
            .contains(&crate::session::NoticeAction::ResetBrokenGuide)
    );
    assert!(!dirs.user_guide.join("act-1.toml").exists());
    assert!(dirs.user_guide.join("act-2.toml").exists());
    // 사용자가 남은 파일을 고쳐 가이드가 켜진 뒤 도착한 재시도 알림은 띄우지 않는다.
    assert!(!outdated_guide_retry(&notice, false));
    assert!(outdated_guide_retry(&notice, true));
    assert_eq!(notice.key, GUIDE_RESET_NOTICE);

    let retry = reset_broken_guide(&pack, &files, "20261219000001");
    assert_eq!(retry.level, NoticeLevel::Success);
    assert!(!outdated_guide_retry(&retry, true));
    // 가이드가 켜질 때 걷는 재시도 알림과 키가 달라 복원 결과는 남는다.
    assert_ne!(retry.key, GUIDE_RESET_NOTICE);
    assert!(retry.text.starts_with("2막을 기본 가이드로"));
    assert!(!dirs.user_guide.join("act-2.toml").exists());
    assert_eq!(
        std::fs::read_to_string(dirs.user_guide.join("backup/act-2.toml.20261219000000")).unwrap(),
        "기존 백업"
    );
}

#[test]
fn saved_start_area_routes_omni_to_guide_select_before_the_first_log() {
    let session = reconnect_session(slot_with_saved_area("1_1_1"));
    assert_eq!(omni_fallback(&session), omni::Fallback::GuideSelect);
}

#[test]
fn poe2_omni_uses_the_saved_start_until_an_area_is_observed() {
    let (pack, guide) = poe2_app_fixtures();
    let saved = Loaded {
        value: slot_with_saved_area("G1_1"),
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new([(1, saved)].into(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    assert_eq!(omni_fallback(&session), omni::Fallback::GuideSelect);
    sample_area(&mut session, "G1_town", 1);
    assert_eq!(omni_fallback(&session), omni::Fallback::Search);
    sample_area(&mut session, "G1_1", 2);
    assert_eq!(omni_fallback(&session), omni::Fallback::GuideSelect);
    session.disable_guide();
    assert_eq!(omni_fallback(&session), omni::Fallback::Search);
}

#[test]
fn start_area_log_opens_guide_select_once_per_entry_and_keeps_it_open_on_departure() {
    let mut app = gpui::TestAppContext::single();
    let model = app.new(|_| SessionModel {
        session: reconnect_session(SlotState {
            character_name: "Fixture".into(),
            ..slot_with_saved_area("1_1_1")
        }),
        debug: DebugState::default(),
        force_redraw: false,
    });
    let mut slots = SlotOverlay::default();
    let mut menu = MenuState::default();
    let mut paste = PasteState::default();
    for (area, close_first, reset_attachment, expected) in [
        ("1_1_1", false, false, true),
        ("1_1_1", true, false, false),
        ("1_1_1", false, true, true),
        ("1_1_1", true, false, false),
        ("1_1_town", false, false, false),
        ("1_1_1", false, false, true),
        ("1_1_town", false, false, true),
    ] {
        if close_first {
            model.update(&mut app, |m, _| slots.close(&mut m.session));
        }
        let entered = model.update(&mut app, |m, _| {
            if reset_attachment {
                let progress = m.session.max_and_display();
                let saved_area = m.session.last_area().cloned();
                assert_eq!(saved_area.as_ref().map(AreaId::as_str), Some("1_1_1"));
                m.session.reset_log_status();
                assert_eq!(m.session.max_and_display(), progress);
                assert_eq!(m.session.last_area(), saved_area.as_ref());
            }
            apply_log_event(
                &mut m.session,
                &LogEvent::AreaGenerated {
                    area: area.into(),
                    level: 1,
                    seed: None,
                },
                0,
                None,
            )
        });
        if entered {
            model.update(&mut app, |m, _| {
                guide_select_input(
                    GuideSelectInput::Start,
                    &mut slots,
                    &mut m.session,
                    &mut menu,
                    &mut paste,
                )
            });
        }
        assert_eq!(slots.is_open(), expected);
    }
}

#[test]
fn closing_the_selector_cancels_only_guide_imports_and_closing_settings_only_its_own() {
    let imports = gpui::TestAppContext::builder().with_seed(21).build();
    let executor = imports.background_executor();
    let mut session = empty_session();
    let mut slots = SlotOverlay::default();

    let (guide, settings, guide_token, settings_token) =
        start_origin_jobs(&mut slots, &mut session, executor);
    imports.run_until_parked();
    slots.close(&mut session);
    imports.run_until_parked();
    assert!(guide.is_canceled(), "the selector's import ends with it");
    assert!(!settings.is_canceled(), "a settings import survives");
    assert!(!session.import_is_current(guide_token));
    assert!(session.import_is_current(settings_token));
    slots.close(&mut session);
    imports.run_until_parked();
    assert!(!settings.is_canceled());

    let mut session = empty_session();
    let mut slots = SlotOverlay::default();
    let (guide, settings, guide_token, settings_token) =
        start_origin_jobs(&mut slots, &mut session, executor);
    imports.run_until_parked();
    slots.cancel_origin(&mut session, ImportOrigin::Settings(8));
    imports.run_until_parked();
    assert!(
        !guide.is_canceled() && !settings.is_canceled(),
        "another window's id"
    );
    slots.cancel_origin(&mut session, ImportOrigin::Settings(7));
    imports.run_until_parked();
    assert!(settings.is_canceled());
    assert!(
        !guide.is_canceled(),
        "closing settings keeps the selector's import"
    );
    assert!(session.import_is_current(guide_token));
    assert!(!session.import_is_current(settings_token));
}

#[test]
fn import_errors_go_to_their_own_window() {
    use ImportErrorRoute::*;
    for (origin, open, expected) in [
        (ImportOrigin::Guide, None, Notice),
        (ImportOrigin::Guide, Some(3), Notice),
        (ImportOrigin::Settings(3), Some(3), SettingsLine),
        (ImportOrigin::Settings(2), Some(3), Discard),
        (ImportOrigin::Settings(3), None, Discard),
    ] {
        assert_eq!(
            import_error_route(origin, open),
            expected,
            "{origin:?} {open:?}"
        );
    }
}

#[test]
fn guide_select_inputs_need_attachment_current_epoch_foreground_and_no_calibration() {
    let epoch = omni::ForegroundEpoch::default();
    epoch.foreground(true);
    let ui = GuideSelectInput::Menu;
    let current = epoch.current();
    let stale = current.wrapping_sub(1);
    for (event, attached, calibrating, foreground, expected) in [
        (ui(current), true, false, true, true),
        (ui(stale), true, false, true, false),
        (ui(current), true, false, false, false),
        (ui(current), false, false, true, false),
        (ui(current), true, true, true, false),
        (GuideSelectInput::Start, true, false, true, true),
        (GuideSelectInput::Start, true, true, true, false),
        (GuideSelectInput::Start, false, false, true, false),
    ] {
        assert_eq!(
            guide_select_allowed(event, attached, calibrating, foreground, &epoch),
            expected
        );
    }
}

#[test]
fn confirmed_slot_edit_cancels_only_its_stale_import() {
    use exile_core::guide::{Conditions, guide_files_in, read_guide_files};
    use futures::channel::oneshot;
    use gpui::{AppContext as _, TestAppContext};

    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let session = Session::new(pack.clone(), guide, bank, &Settings::default()).unwrap();
    let mut app = TestAppContext::single();
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState {
            game_foreground: true,
            ..DebugState::default()
        },
        force_redraw: false,
    });
    let imports = TestAppContext::builder().with_seed(15).build();
    let executor = imports.background_executor();
    let (edited, pending_edit) = oneshot::channel::<()>();
    let (other, pending_other) = oneshot::channel::<()>();
    let (events, _) = async_channel::unbounded();
    let mut slots = SlotOverlay::default();
    model.update(&mut app, |model, _| {
        slots
            .start_import(
                &mut model.session,
                ImportOrigin::Settings(1),
                ImportTarget::Current,
                |_| {
                    executor.spawn(async move {
                        let _ = pending_edit.await;
                    })
                },
            )
            .unwrap();
        slots
            .start_import(
                &mut model.session,
                ImportOrigin::Guide,
                ImportTarget::New,
                |_| {
                    executor.spawn(async move {
                        let _ = pending_other.await;
                    })
                },
            )
            .unwrap();
    });
    imports.run_until_parked();
    assert!(!edited.is_canceled());
    assert!(!other.is_canceled());

    let conditions = Conditions {
        library: true,
        ..Conditions::default()
    };
    model.update(&mut app, |model, cx| {
        apply_slot_event(
            model,
            cx,
            &mut slots,
            &CharacterEvent::ConfirmConditions(conditions),
            ImportOrigin::Settings(1),
            &events,
        )
        .unwrap();
        assert_eq!(model.session.active_state().conditions, conditions);
        assert_eq!(
            model.session.begin_import(ImportTarget::New).unwrap().slot,
            3
        );
    });
    imports.run_until_parked();
    assert!(edited.is_canceled());
    assert!(!other.is_canceled());
}

fn reset_copy_action(act: u8) -> CopyNoticeAction {
    use sha2::{Digest, Sha256};

    CopyNoticeAction::ResetCopy {
        act,
        user_hash: Sha256::digest("이전 원본".as_bytes()).into(),
    }
}

#[test]
fn stale_notice_per_act_with_two_actions() {
    let (root, dirs, pack) = stale_fixture("notices");
    let copies = load_or_default::<GuideCopies>(&dirs.guide_copies_file).value;
    let notices = stale_notices(&copies, &dirs.user_guide, &pack);
    assert_eq!(notices.len(), 2);
    for (notice, act) in notices.iter().zip([1, 3]) {
        assert_eq!(notice.key, format!("stale-copy-{act}"));
        assert_eq!(
            notice
                .actions
                .iter()
                .filter_map(|action| action.copy())
                .collect::<Vec<_>>(),
            vec![reset_copy_action(act), CopyNoticeAction::KeepCopy { act }]
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn copy_keep_then_no_notice() {
    let (root, dirs, pack_dir) = stale_fixture("keep");
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        copies_file: dirs.guide_copies_file.clone(),
        pack_dir,
    };
    let action = select_copy_notice(&files, CopyNoticeAction::KeepCopy { act: 1 });
    assert!(
        apply_notice_action(action, &files, "20261117010203")
            .unwrap()
            .is_none()
    );
    let notices = files.notices();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].key, "stale-copy-3");
    assert_eq!(
        std::fs::read_to_string(dirs.user_guide.join("act-1.toml")).unwrap(),
        "이전 원본"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn copy_reset_then_no_notice_and_backup_exists() {
    let (root, dirs, pack_dir) = stale_fixture("reset");
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        copies_file: dirs.guide_copies_file.clone(),
        pack_dir,
    };
    let action = select_copy_notice(&files, reset_copy_action(1));
    let notice = apply_notice_action(action, &files, "20261117010203")
        .unwrap()
        .unwrap();
    assert!(notice.actions.is_empty());
    assert_eq!(notice.level, NoticeLevel::Success);
    assert_eq!(files.notices()[0].key, "stale-copy-3");
    assert_eq!(files.notices().len(), 1);
    assert!(!dirs.user_guide.join("act-1.toml").exists());
    assert_eq!(
        std::fs::read_to_string(dirs.user_guide.join("backup/act-1.toml.20261117010203")).unwrap(),
        "이전 원본"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn old_reset_choice_keeps_edits_and_refreshes_the_choice() {
    let (root, dirs, pack_dir) = stale_fixture("edited");
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide,
        copies_file: dirs.guide_copies_file,
        pack_dir,
    };
    let action = select_copy_notice(&files, reset_copy_action(1));
    let before = std::fs::read(&files.copies_file).unwrap();
    let path = files.user_dir.join("act-1.toml");
    std::fs::write(&path, "수정 사본").unwrap();
    let error = apply_notice_action(action, &files, "01").unwrap_err();
    assert_eq!(error.level, NoticeLevel::Error);
    assert!(error.text.contains("바뀌어"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "수정 사본");
    assert_eq!(std::fs::read(&files.copies_file).unwrap(), before);
    assert!(!files.user_dir.join("backup").exists());
    let fresh = files.notices()[0].actions[0].copy().unwrap();
    assert_ne!(action, fresh);
    assert!(apply_notice_action(fresh, &files, "02").is_ok());
    assert_eq!(
        std::fs::read_to_string(files.user_dir.join("backup/act-1.toml.02")).unwrap(),
        "수정 사본"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn copy_reset_collision_returns_error_without_removing_copy() {
    let (root, dirs, pack_dir) = stale_fixture("collision");
    let files = CopyNoticeFiles {
        user_dir: dirs.user_guide.clone(),
        copies_file: dirs.guide_copies_file.clone(),
        pack_dir,
    };
    std::fs::create_dir_all(dirs.user_guide.join("backup")).unwrap();
    std::fs::write(
        dirs.user_guide.join("backup/act-1.toml.20261117010203"),
        "기존 백업",
    )
    .unwrap();
    let error = apply_notice_action(reset_copy_action(1), &files, "20261117010203").unwrap_err();
    assert_eq!(error.level, NoticeLevel::Error);
    assert!(error.actions.is_empty());
    assert!(dirs.user_guide.join("act-1.toml").exists());
    assert_eq!(files.notices().len(), 2);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn newer_slot_is_not_treated_as_missing() {
    let home = std::env::temp_dir().join(format!(
        "exile-startup-{}-{}",
        std::process::id(),
        exile_platform::hook::tick_ms()
    ));
    std::fs::create_dir_all(home.join("state/slots")).unwrap();
    let path = home.join("state/slots/2.json");
    let bytes = b"{\"format_version\":999}";
    std::fs::write(&path, bytes).unwrap();
    let loaded = load_slots(&home).unwrap();
    assert_eq!(loaded.len(), 1);
    assert!(!loaded[&2].writable);
    assert!(!home.join("state/slots/1.json").exists());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn start_area_signal_requires_bound_slot_and_fresh_entry() {
    for (game, start) in [(Game::Poe1, "1_1_1"), (Game::Poe2, "G1_1")] {
        let (mut pack, guide) = app_fixtures();
        Arc::get_mut(&mut pack).unwrap().meta.game = game;
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let mut settings = Settings::default();
        settings.guide.enabled = true;
        let mut session = Session::new(pack, guide, bank, &settings).unwrap();
        let area = |session: &mut Session, id: &str| {
            apply_sampled_log_event(
                session,
                &LogEvent::AreaGenerated {
                    area: id.into(),
                    level: 1,
                    seed: None,
                },
                0,
                None,
                None,
            )
        };
        assert!(!area(&mut session, start));
        session.apply_log(
            &LogEvent::LevelUp {
                character: "Fixture".into(),
                level: 2,
            },
            0,
        );
        assert!(!area(&mut session, start));
        for _ in 0..2 {
            assert!(!area(&mut session, "field"));
            assert!(area(&mut session, start));
            assert!(!area(&mut session, start));
        }
    }
}

#[test]
fn start_area_mismatch_protects_resumed_owner() {
    let mut session = resumed_start_session();
    session.set_campaign_timer_enabled(true);
    assert!(session.toggle_campaign_timer(|| "fixture".into()).unwrap());
    let owner = session.active_state().clone();
    let last_area = session.last_area().cloned();
    let requested = apply_sampled_log_event(
        &mut session,
        &LogEvent::LevelUp {
            character: "Next".into(),
            level: 2,
        },
        0,
        None,
        None,
    );
    assert!(
        session
            .take_notices()
            .iter()
            .any(|notice| notice.key == "different-character")
    );
    assert!(requested);
    assert!(session.guide_paused());
    assert!(!sample_area(&mut session, "1_2_town", 2));
    assert_eq!(session.last_area(), last_area.as_ref());
    assert_eq!(session.active_state(), &owner);
}

#[test]
fn start_area_changed_seed_reopens_picker() {
    let mut session = resumed_start_session();
    assert!(!sample_area(&mut session, "G1_1", 1));
    assert!(!session.guide_paused());
    assert!(sample_area(&mut session, "G1_1", 2));
    assert!(session.guide_paused());
}

#[test]
fn late_guide_import_preserves_newer_selection() {
    let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills></PathOfBuilding>"#;
    type ResumeAction = fn(&mut Session);
    let cases: [(&str, ResumeAction, u8); 4] = [
        (
            "return",
            |session| {
                session.select_slot(2).unwrap();
                session.select_slot(1).unwrap();
            },
            1,
        ),
        ("select", |session| session.select_slot(2).unwrap(), 2),
        ("reset", |session| session.reset_progress(1).unwrap(), 1),
        (
            "unbind",
            |session| session.track_character(1, "").unwrap(),
            1,
        ),
    ];
    for (label, resume, expected_slot) in cases {
        let mut session = reconnect_session(SlotState {
            character_name: "Owner".into(),
            ..Default::default()
        });
        let mut imports = SlotOverlay::default();
        imports.open(&mut MenuState::default(), &mut PasteState::default());
        let token = imports
            .start_import(&mut session, ImportOrigin::Guide, ImportTarget::New, |_| {
                gpui::Task::ready(())
            })
            .unwrap();
        assert_eq!(token.slot, 3, "{label}");
        resume(&mut session);
        let selected = session.active_state().clone();
        let imported = ImportedPob::parse(raw.into(), session.pack()).unwrap();
        assert!(
            imports
                .finish_import(&mut session, token, Ok(imported), "fixture")
                .unwrap()
                .is_some(),
            "{label}"
        );
        assert_eq!(session.raw_pob(3), Some(raw), "{label}");
        assert_eq!(session.active_slot(), expected_slot, "{label}");
        assert_eq!(session.active_state(), &selected, "{label}");
        assert!(imports.is_open(), "{label}");
    }
}

#[test]
fn paused_guide_blocks_gem_purchase_until_the_same_slot_is_reselected() {
    let act_two = StepPos {
        act: 2,
        step: "a2-001".into(),
    };
    let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills><SkillSet id="1">
        <Skill><Gem nameSpec="Tempest Shield"/></Skill>
    </SkillSet></Skills></PathOfBuilding>"#;
    let mut session = reconnect_session(SlotState {
        character_name: "Fixture".into(),
        progress: exile_core::progress::Progress {
            max: act_two.clone(),
            display: act_two,
            ..Default::default()
        },
        pob: Some(exile_core::state::PobRaw {
            raw: raw.into(),
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        ..Default::default()
    });
    let mut paste = PasteState::default();

    assert!(sample_area(&mut session, "1_1_1", 1));
    assert!(session.guide_paused());
    assert!(matches!(paste.purchase(&session), Err(None)));

    session.select_slot(1).unwrap();
    assert!(paste.purchase(&session).is_ok());
}

#[test]
fn paused_picker_resumes_only_after_successful_guide_import() {
    let mut session = reconnect_session(SlotState {
        character_name: "Fixture".into(),
        ..Default::default()
    });
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_1".into(),
            level: 1,
            seed: None,
        },
        0,
    );
    assert!(session.guide_paused());
    let mut imports = SlotOverlay::default();
    imports.open(&mut MenuState::default(), &mut PasteState::default());
    let token = imports
        .start_import(
            &mut session,
            ImportOrigin::Guide,
            crate::slots::ImportTarget::New,
            |_| gpui::Task::ready(()),
        )
        .unwrap();
    assert!(
        imports
            .finish_import(
                &mut session,
                token,
                Err(SlotImportError::ClipboardUnavailable),
                "fixture"
            )
            .is_err()
    );
    assert!(imports.is_open());
    assert!(session.guide_paused());
    imports.close(&mut session);
    assert!(session.guide_paused());
    imports.open(&mut MenuState::default(), &mut PasteState::default());
    for origin in [ImportOrigin::Settings(1), ImportOrigin::Guide] {
        let token = imports
            .start_import(
                &mut session,
                origin,
                crate::slots::ImportTarget::New,
                |_| gpui::Task::ready(()),
            )
            .unwrap();
        let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills></PathOfBuilding>"#;
        let imported = ImportedPob::parse(raw.into(), session.pack()).unwrap();
        let result = imports
            .finish_import(&mut session, token, Ok(imported), "fixture")
            .unwrap();
        assert!(result.is_some());
        let picked = origin == ImportOrigin::Guide;
        assert_eq!(session.guide_paused(), !picked);
        assert_eq!(imports.is_open(), !picked);
        assert_eq!(session.active_slot(), if picked { token.slot } else { 1 });
    }
}

#[gpui::test]
fn paused_guide_hides_both_panels_and_add_click_selects_new_slot(app: &mut gpui::TestAppContext) {
    use crate::ui::{guide_select::GuideSelect, theme::Theme};
    let mut session = reconnect_session(SlotState {
        character_name: "Fixture".into(),
        ..Default::default()
    });
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_1".into(),
            level: 1,
            seed: None,
        },
        0,
    );
    assert!(session.guide_paused());
    let state = RuntimeAppState {
        game: Game::Poe1,
        saved: Loaded {
            value: AppState::default(),
            writable: false,
            notices: Vec::new(),
        },
        guide_fade: GuideFadeWatch::default(),
        debug_open: false,
    };
    let panels = |session: &Session, state: &RuntimeAppState| {
        panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: state.guide_visible(session),
            has_pob_notes: true,
            ..Default::default()
        })
    };
    let hidden = panels(&session, &state);
    assert!(!hidden.guide && !hidden.pob_notes);
    let epoch = omni::ForegroundEpoch::default();
    let action = Action {
        key: ActionKey::ToggleGuide,
        phase: ActionPhase::Press,
    };
    assert!(accepts_action(
        action,
        Some(&Settings::default()),
        &epoch,
        epoch.current(),
        || true
    ));
    assert!(state.saved.value.guide_open);
    let slots = Rc::new(RefCell::new(SlotOverlay::default()));
    assert!(guide_select_input(
        GuideSelectInput::Start,
        &mut slots.borrow_mut(),
        &mut session,
        &mut MenuState::default(),
        &mut PasteState::default()
    ));
    app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState {
            game_foreground: true,
            ..Default::default()
        },
        force_redraw: false,
    });
    let (view, ref mut cx) = app.add_window_view(|_, cx| GuideSelect::new(model.clone(), cx));
    let weak = model.downgrade();
    let picker = slots.clone();
    let (tx, _rx) = async_channel::unbounded();
    let _sub = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event, cx| {
            weak.update(cx, |model, cx| {
                coordinator::apply_guide_select(model, cx, &mut picker.borrow_mut(), event, &tx)
            })
            .unwrap()
            .unwrap();
        })
    });
    cx.run_until_parked_with_frame();
    let pos = cx.debug_bounds("guide-add").unwrap().center();
    cx.simulate_click(pos, gpui::Modifiers::default());
    assert!(!slots.borrow().is_open());
    model.read_with(cx, |m, _| {
        assert_eq!(
            m.session
                .slot_summaries()
                .iter()
                .filter(|r| r.occupied)
                .count(),
            3
        );
        assert_eq!(m.session.active_slot(), 3);
        assert!(!m.session.guide_paused());
        let shown = panels(&m.session, &state);
        assert!(shown.guide && shown.pob_notes);
    });
}
