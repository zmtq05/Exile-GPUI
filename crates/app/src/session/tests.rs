use std::{collections::BTreeMap, path::Path, time::Instant};

use exile_core::{
    guide::{guide_files_in, read_guide_files},
    ids::GemId,
    log::LogEvent,
    state::Loaded,
};

use super::{guide::VendorBadge, *};

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures")
}

fn mini_pack() -> DataPack {
    DataPack::load(&fixtures().join("datapack-mini"), Game::Poe1).unwrap()
}

fn valid_guide() -> Guide {
    read_guide_files(&guide_files_in(&fixtures().join("guide/valid"))).unwrap()
}

#[test]
fn import_summary_reports_availability_or_just_success_without_a_build() {
    let counts = AvailabilityCounts {
        yes: 2,
        no: 1,
        unknown: 3,
    };
    let summary = import_summary(Some(counts), &[], 0, 0);
    assert_eq!(
        summary,
        UiNotice::new(
            "pob-import-summary",
            "PoB를 불러왔습니다 | 젬 6개(획득 2, 획득 불가 1, 미상 3)",
            NoticeLevel::Info,
        )
    );
    assert_eq!(
        import_summary(Some(AvailabilityCounts::default()), &[], 0, 0).text,
        "PoB를 불러왔습니다 | 젬 0개"
    );
    assert_eq!(import_summary(None, &[], 0, 0).text, "PoB를 불러왔습니다");
}

#[test]
fn import_summary_limits_unresolved_gem_names() {
    let unresolved = ["Alpha", "Beta", "Gamma", "Delta"].map(str::to_owned);
    let summary = import_summary(None, &unresolved, 0, 0);
    assert_eq!(summary.level, NoticeLevel::Error);
    assert_eq!(
        summary.text,
        "PoB를 불러왔습니다 | 인식 못한 젬 4개: Alpha, Beta, Gamma 외 1개"
    );
}

#[test]
fn import_summary_marks_unsupported_trees_as_errors_and_legacy_trees_as_info() {
    let unsupported = import_summary(None, &[], 2, 0);
    assert_eq!(unsupported.level, NoticeLevel::Error);
    assert_eq!(
        unsupported.text,
        "PoB를 불러왔습니다 | 트리 2개는 이 데이터 팩에서 지원하지 않습니다"
    );

    let legacy = import_summary(None, &[], 0, 1);
    assert_eq!(legacy.level, NoticeLevel::Info);
    assert_eq!(
        legacy.text,
        "PoB를 불러왔습니다 | 트리를 지난 리그 버전으로 표시합니다"
    );
}

#[test]
fn campaign_timer_checkpoints_stay_with_slot_and_reset_only_guide_position() {
    use exile_core::timer::TimerStatus;

    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let gem = GemId::from("Metadata/Items/Gems/SkillGemFireball");
    let slots = (1..=2)
        .map(|number| {
            (
                number,
                Loaded {
                    value: SlotState {
                        character_name: "FixtureCharacter".into(),
                        acquired: vec![gem.clone()],
                        tree_stage: 3,
                        ..SlotState::default()
                    },
                    writable: true,
                    notices: Vec::new(),
                },
            )
        })
        .collect();
    let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.set_campaign_timer_enabled(true);
    let guide_start = session.displayed().step_id;
    assert!(
        session
            .toggle_campaign_timer(|| "2026-01-01T00:00:00Z".into())
            .unwrap()
    );
    assert_eq!(session.take_slot_saves()[0].slot, 1);
    let now = Instant::now();
    let sample = |session: &mut Session, seconds| {
        session.sample_campaign_timer(
            now + Duration::from_secs(seconds),
            true,
            Some(Duration::ZERO),
        );
    };
    for second in 0..60 {
        sample(&mut session, second);
    }
    assert!(session.take_slot_saves().is_empty());
    sample(&mut session, 60);
    let saves = session.take_slot_saves();
    assert_eq!(saves[0].slot, 1);
    sample(&mut session, 61);
    session.select_slot(2).unwrap();
    assert_eq!(session.take_slot_saves()[0].slot, 1);
    assert_eq!(session.campaign_timer_display().unwrap().total, 0);
    session.select_slot(1).unwrap();
    let saved = session.campaign_timer_display().unwrap();
    assert_eq!((saved.total, saved.status), (61, TimerStatus::Stopped));
    let town = AreaId::from("1_1_town");
    session.apply_log(
        &LogEvent::AreaGenerated {
            level: 2,
            area: town.clone(),
            seed: None,
        },
        0,
    );
    assert_ne!(session.displayed().step_id, guide_start);
    assert!(session.reset_campaign_timer().unwrap());
    let reset = session.campaign_timer_display().unwrap();
    assert_eq!(
        (reset.total, reset.act, reset.status),
        (0, "1막", TimerStatus::Stopped)
    );
    assert_eq!(
        session.max_and_display(),
        (guide_start.clone(), guide_start)
    );
    assert_eq!(session.last_area(), Some(&town));
    let state = session.active_state();
    assert_eq!(state.character_name, "FixtureCharacter");
    assert_eq!(state.acquired, [gem]);
    assert_eq!(state.tree_stage, 3);
}

#[test]
fn act_splits_report_the_running_total_against_the_best_run() {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let observe = |session: &mut Session, area: &str| {
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 0,
                area: AreaId::from(area),
                seed: None,
            },
            0,
        );
    };
    for (best, detail) in [
        (
            Some(vec![100, 200]),
            Some("최고 기록 대비 +0:30 | 최고 1:40"),
        ),
        (Some(vec![200]), Some("최고 기록 대비 −1:10 | 최고 3:20")),
        (None, None),
    ] {
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let mut session =
            Session::new(pack.clone(), guide.clone(), bank, &Settings::default()).unwrap();
        session.set_campaign_timer_enabled(true);
        session.set_campaign_best(best);
        observe(&mut session, "1_1_town");
        assert!(
            session
                .toggle_campaign_timer(|| "synthetic".into())
                .unwrap()
        );
        let now = Instant::now();
        for second in 0..=130 {
            session.sample_campaign_timer(
                now + Duration::from_secs(second),
                true,
                Some(Duration::ZERO),
            );
        }
        session.take_notices();
        observe(&mut session, "1_2_town");
        let notices = session.take_notices();
        let split = notices
            .iter()
            .find(|notice| notice.key == "campaign-split")
            .unwrap();
        assert_eq!(split.text, "1막 완료 | 2:10");
        assert_eq!(split.detail.as_deref(), detail);
    }
}

#[test]
fn a_finished_campaign_becomes_the_best_run_to_beat() {
    use exile_core::datapack::AreaEntry;

    let mut pack = mini_pack();
    for act in 2..=11 {
        pack.names.areas.insert(
            AreaId::from(format!("synthetic_act_{act}").as_str()),
            AreaEntry {
                en: format!("Synthetic {act}"),
                ko: format!("합성 {act}"),
                act,
                is_town: false,
                level: None,
            },
        );
    }
    let pack = Arc::new(pack);
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.set_campaign_timer_enabled(true);
    let observe = |session: &mut Session, area: &str| {
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 0,
                area: AreaId::from(area),
                seed: None,
            },
            0,
        );
    };
    let first_split = |session: &mut Session, seconds: u64| {
        observe(session, "1_1_town");
        assert!(
            session
                .toggle_campaign_timer(|| "synthetic".into())
                .unwrap()
        );
        let now = Instant::now();
        for second in 0..=seconds {
            session.sample_campaign_timer(
                now + Duration::from_secs(second),
                true,
                Some(Duration::ZERO),
            );
        }
        session.take_notices();
        observe(session, "synthetic_act_2");
        session.take_notices()
    };
    let notices = first_split(&mut session, 130);
    assert_eq!(notices[0].detail, None);
    for act in 3..=11 {
        observe(&mut session, &format!("synthetic_act_{act}"));
    }
    assert!(
        session
            .take_notices()
            .iter()
            .any(|n| n.text == "10막 완료 | 2:10 | 새 최고 기록")
    );
    assert_eq!(
        session.campaign_target(),
        None,
        "a finished run has no act to race"
    );
    assert!(session.reset_campaign_timer().unwrap());
    let notices = first_split(&mut session, 100);
    assert_eq!(session.campaign_target(), Some(130));
    assert_eq!(
        notices[0].detail.as_deref(),
        Some("최고 기록 대비 −0:30 | 최고 2:10")
    );
}

#[test]
fn poe2_campaign_advances_through_act_six_and_finishes_in_endgame() {
    use exile_core::{datapack::AreaEntry, timer::TimerStatus};

    let mut pack = mini_pack();
    pack.meta.game = Game::Poe2;
    for (area, act) in [
        ("G2_town", 2),
        ("G3_town", 3),
        ("G4_town", 4),
        ("G5_town", 5),
        ("G6_town", 6),
        ("G6_6_2", 6),
        ("G_Endgame_Town", 10),
    ] {
        pack.names.areas.insert(
            AreaId::from(area),
            AreaEntry {
                en: area.into(),
                ko: area.into(),
                act,
                is_town: area.ends_with("_town") || act == 10,
                level: None,
            },
        );
    }
    let pack = Arc::new(pack);
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.set_campaign_timer_enabled(true);
    assert!(
        session
            .toggle_campaign_timer(|| "synthetic".into())
            .unwrap()
    );
    for (area, label, status) in [
        ("G2_town", "2막", TimerStatus::Running),
        ("G3_town", "3막", TimerStatus::Running),
        ("G4_town", "4막", TimerStatus::Running),
        ("G5_town", "5막", TimerStatus::Running),
        ("G6_town", "6막", TimerStatus::Running),
        ("G6_6_2", "6막", TimerStatus::Running),
        ("G_Endgame_Town", "6막", TimerStatus::Completed),
    ] {
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 0,
                area: AreaId::from(area),
                seed: None,
            },
            0,
        );
        let display = session.campaign_timer_display().unwrap();
        assert_eq!((display.act, display.status), (label, status), "{area}");
    }
    assert_eq!(session.take_campaign_runs().len(), 1);
}

#[test]
fn poe1_campaign_timer_starts_in_act_one_and_resumes_in_act_three() {
    use exile_core::{datapack::AreaEntry, timer::TimerStatus};

    let mut pack = mini_pack();
    pack.names.areas.insert(
        AreaId::from("1_3_town"),
        AreaEntry {
            en: "The Sarn Encampment".into(),
            ko: "사안 야영지".into(),
            act: 3,
            is_town: true,
            level: None,
        },
    );
    let pack = Arc::new(pack);
    let guide = valid_guide();
    let slots = BTreeMap::from([(
        1,
        Loaded {
            value: SlotState::default(),
            writable: true,
            notices: Vec::new(),
        },
    )]);
    let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.set_campaign_timer_enabled(true);
    let observe = |session: &mut Session, area: &str| {
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 0,
                area: AreaId::from(area),
                seed: None,
            },
            0,
        );
    };
    let stamp = || "2026-01-01T00:00:00Z".into();

    observe(&mut session, "1_3_town");
    let notice = session.toggle_campaign_timer(stamp).unwrap_err();
    assert_eq!(
        notice.text,
        "새 캠페인 타이머는 1막에서만 시작할 수 있습니다"
    );
    assert_eq!(notice.level, NoticeLevel::Error);
    assert!(!session.active_state().campaign_timer.has_started());
    assert_eq!(
        session.campaign_timer_display().unwrap().status,
        TimerStatus::Stopped
    );

    observe(&mut session, "1_1_town");
    assert!(session.toggle_campaign_timer(stamp).unwrap());
    let started = session.campaign_timer_display().unwrap();
    assert_eq!((started.act, started.status), ("1막", TimerStatus::Running));

    observe(&mut session, "1_2_town");
    observe(&mut session, "1_3_town");
    assert!(session.toggle_campaign_timer(stamp).unwrap());
    let stopped = session.campaign_timer_display().unwrap();
    assert_eq!((stopped.act, stopped.status), ("3막", TimerStatus::Stopped));
    assert!(
        session
            .toggle_campaign_timer(|| panic!("재개는 시작 시각을 갱신하지 않습니다"))
            .unwrap()
    );
    let resumed = session.campaign_timer_display().unwrap();
    assert_eq!((resumed.act, resumed.status), ("3막", TimerStatus::Running));
}

#[test]
fn poe2_campaign_timer_starts_only_in_act_one() {
    use exile_core::{datapack::AreaEntry, timer::TimerStatus};

    let mut pack = mini_pack();
    pack.meta.game = Game::Poe2;
    for (area, act) in [("G1_town", 1), ("G3_town", 3)] {
        pack.names.areas.insert(
            AreaId::from(area),
            AreaEntry {
                en: area.into(),
                ko: area.into(),
                act,
                is_town: true,
                level: None,
            },
        );
    }
    let pack = Arc::new(pack);
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.set_campaign_timer_enabled(true);
    let observe = |session: &mut Session, area: &str| {
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 0,
                area: AreaId::from(area),
                seed: None,
            },
            0,
        );
    };
    let stamp = || "2026-01-01T00:00:00Z".into();

    observe(&mut session, "G3_town");
    let notice = session.toggle_campaign_timer(stamp).unwrap_err();
    assert_eq!(notice.key, "campaign-timer-start-act");
    assert!(!session.active_state().campaign_timer.has_started());

    observe(&mut session, "G1_town");
    assert!(session.toggle_campaign_timer(stamp).unwrap());
    let started = session.campaign_timer_display().unwrap();
    assert_eq!((started.act, started.status), ("1막", TimerStatus::Running));
}

#[test]
fn renaming_saves_the_guide_name_and_keeps_the_character_binding() {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let make_session = |writable| {
        let state = SlotState {
            character_name: "Bound".into(),
            ..SlotState::default()
        };
        let slots = BTreeMap::from([(
            1,
            Loaded {
                value: state,
                writable,
                notices: Vec::new(),
            },
        )]);
        let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
        Session::new(pack.clone(), guide.clone(), bank, &Settings::default()).unwrap()
    };

    let mut session = make_session(true);
    session.take_slot_saves();
    session
        .rename_slot(session.active_slot(), "  리그   시작\n빌드 ")
        .unwrap();
    let saves = session.take_slot_saves();
    assert_eq!(saves.len(), 1);
    let saved: SlotState = serde_json::from_slice(&saves[0].bytes).unwrap();
    assert_eq!(saved.guide_name, "리그 시작 빌드");
    assert_eq!(saved.character_name, "Bound");
    assert_eq!(session.slot_summaries()[0].label, "리그 시작 빌드");

    let active = session.active_slot();
    session
        .rename_slot(active, &"가".repeat(GUIDE_NAME_MAX_CHARS + 5))
        .unwrap();
    assert_eq!(
        session.active_state().guide_name.chars().count(),
        GUIDE_NAME_MAX_CHARS
    );
    session.rename_slot(session.active_slot(), "").unwrap();
    assert_eq!(session.slot_summaries()[0].label, "Bound");

    let mut read_only = make_session(false);
    assert!(
        read_only
            .rename_slot(read_only.active_slot(), "이름")
            .is_err()
    );
    assert!(read_only.active_state().guide_name.is_empty());
}

#[test]
fn adding_a_guide_selects_a_new_empty_guide_until_nine_are_saved() {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let slots = BTreeMap::from([(
        2,
        Loaded {
            value: SlotState::default(),
            writable: true,
            notices: Vec::new(),
        },
    )]);
    let bank = SlotBank::new(slots, 2, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.take_slot_saves();

    assert_eq!(session.add_slot().unwrap(), 1);
    assert_eq!(session.active_slot(), 1);
    assert_eq!(session.slot_summaries()[0].label, "새 가이드");
    assert_eq!(session.take_slot_saves()[0].slot, 1);
    for expected in 3..=9 {
        assert_eq!(session.add_slot().unwrap(), expected);
    }
    assert_eq!(
        session.add_slot().unwrap_err().text,
        "가이드 9개가 모두 저장되어 있습니다"
    );
    assert_eq!(session.active_slot(), 9);
}

#[test]
fn set_tree_stage_saves_and_rejects_read_only() {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let make_session = |writable| {
        let slots = BTreeMap::from([(
            1,
            Loaded {
                value: SlotState::default(),
                writable,
                notices: Vec::new(),
            },
        )]);
        let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
        Session::new(pack.clone(), guide.clone(), bank, &Settings::default()).unwrap()
    };

    let mut writable = make_session(true);
    writable.take_slot_saves();
    writable.set_tree_stage(3).unwrap();
    let saves = writable.take_slot_saves();
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0].slot, 1);
    let expected = SlotState {
        tree_stage: 3,
        ..writable.active_state().clone()
    };
    assert_eq!(saves[0].bytes, exile_core::state::to_json_bytes(&expected));
    writable.set_tree_stage(3).unwrap();
    assert!(writable.take_slot_saves().is_empty());

    let mut read_only = make_session(false);
    assert!(read_only.set_tree_stage(3).is_err());
    assert_eq!(read_only.active_state().tree_stage, 0);
    assert!(read_only.take_slot_saves().is_empty());
}

#[test]
fn disabled_guide_preserves_omni_area_and_ignores_progress_and_timer() {
    use exile_core::input::{Action, ActionKey, ActionPhase};

    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    settings.guide.campaign_timer = true;
    let mut session = Session::new(pack, guide, bank, &settings).unwrap();
    let start = session.max_and_display();
    let generation = session.area_generation();
    let area = AreaId::from("1_1_town");
    session.apply_log(
        &LogEvent::AreaGenerated {
            level: 2,
            area: area.clone(),
            seed: None,
        },
        0,
    );
    assert_eq!(session.last_area_for_omni(), Some(&area));
    assert_eq!(session.area_generation(), generation + 1);
    assert!(session.last_area().is_none());
    assert_eq!(session.max_and_display(), start);
    for key in [ActionKey::GuideNext, ActionKey::GuidePrev] {
        for phase in [ActionPhase::Short, ActionPhase::Long] {
            session.apply_action(Action { key, phase }, 0);
            assert_eq!(session.max_and_display(), start);
        }
    }
    session.set_campaign_timer_enabled(true);
    assert!(!session.campaign_timer_enabled());
    assert!(!session.toggle_campaign_timer(|| unreachable!()).unwrap());
    assert!(!session.reset_campaign_timer().unwrap());
    assert!(!session.sample_campaign_timer(Instant::now(), true, Some(Duration::ZERO)));
    assert!(session.campaign_timer_display().is_none());
}

#[test]
fn xp_tracks_active_character_without_invalidating_the_guide_page() {
    let guide = valid_guide();
    for game in [Game::Poe1, Game::Poe2] {
        let mut pack = mini_pack();
        pack.meta.game = game;
        let slots = (1..=2)
            .map(|slot| {
                (
                    slot,
                    Loaded {
                        value: SlotState::default(),
                        writable: true,
                        notices: Vec::new(),
                    },
                )
            })
            .collect();
        let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
        let mut session =
            Session::new(Arc::new(pack), guide.clone(), bank, &Settings::default()).unwrap();
        let level_up = |character: &str, level| LogEvent::LevelUp {
            character: character.into(),
            level,
        };
        let area = |id: &str, level| LogEvent::AreaGenerated {
            area: id.into(),
            level,
            seed: None,
        };
        let map = area("SyntheticCombatArea", 10);
        session.apply_log(&map, 0);
        assert!(session.xp_status().is_none());

        let generation = session.guide_page_generation();
        session.apply_log(&level_up("FixtureCharacter", 10), 0);
        assert_eq!(session.active_state().character_name, "FixtureCharacter");
        assert_eq!(session.active_state().last_level, Some(10));
        let safe = session.xp_status().unwrap();
        let saves = session.take_slot_saves();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot-1.json");
        std::fs::write(&path, &saves[0].bytes).unwrap();
        let saved = exile_core::state::load_or_default::<SlotState>(&path);
        assert_eq!(saved.value.last_level, Some(10));

        session.apply_log(&level_up("OtherFixtureCharacter", 40), 0);
        assert_eq!(session.xp_status(), Some(safe));
        assert!(session.take_slot_saves().is_empty());
        session.apply_log(&area("SyntheticCombatArea", 25), 0);
        assert!(matches!(
            session.xp_status(),
            Some(exile_core::xp::XpStatus::Penalty { .. })
        ));
        assert!(session.set_guide_xp_penalty_enabled(false));
        assert!(session.xp_status().is_none());
        assert!(session.set_guide_xp_penalty_enabled(true));
        assert_eq!(session.guide_page_generation(), generation);

        session.apply_log(&area("SyntheticHideout", 1), 0);
        assert_eq!(session.xp_status(), Some(safe));
        session.reset_log_status();
        assert!(session.xp_status().is_none());
        session.apply_log(&map, 0);
        assert_eq!(session.xp_status(), Some(safe));
        session.select_slot(2).unwrap();
        session.select_slot(1).unwrap();
        assert_eq!(session.active_state().last_level, Some(10));
        assert!(session.xp_status().is_none());
        session.apply_log(&map, 0);
        session.delete_slot(1).unwrap();
        assert!(session.current_area_level.is_none());
    }
}

#[test]
fn xp_warns_when_the_displayed_pages_last_area_is_higher_than_the_current_area() {
    use exile_core::{
        input::{Action, ActionKey, ActionPhase},
        xp::XpStatus,
    };

    let mut pack = mini_pack();
    pack.names
        .areas
        .get_mut(&AreaId::from("1_1_town"))
        .unwrap()
        .level = Some(13);
    let guide = valid_guide();
    let slots = BTreeMap::from([(
        1,
        Loaded {
            value: SlotState::default(),
            writable: true,
            notices: Vec::new(),
        },
    )]);
    let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
    let mut session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
    let area = |level| LogEvent::AreaGenerated {
        area: "SyntheticCombatArea".into(),
        level,
        seed: None,
    };
    session.apply_log(
        &LogEvent::LevelUp {
            character: "FixtureCharacter".into(),
            level: 1,
        },
        0,
    );
    session.apply_log(&area(10), 0);
    let displayed = session.displayed();
    let generation = session.guide_page_generation();
    assert_eq!(
        session.xp_status(),
        Some(XpStatus::UnderleveledNextHigher {
            multiplier_pct: 2,
            safezone_diff: 6,
        })
    );
    assert_eq!(session.displayed(), displayed);
    assert_eq!(session.guide_page_generation(), generation);

    session.apply_log(&area(13), 0);
    assert!(matches!(
        session.xp_status(),
        Some(XpStatus::Penalty { .. })
    ));

    session.apply_log(&area(10), 0);
    session.apply_action(
        Action {
            key: ActionKey::GuideNext,
            phase: ActionPhase::Short,
        },
        0,
    );
    assert_ne!(session.displayed().step_id, displayed.step_id);
    assert!(matches!(
        session.xp_status(),
        Some(XpStatus::Penalty { .. })
    ));
}

#[test]
fn reimport_preserves_the_level_and_picks_the_tree_for_it() {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.apply_log(
        &LogEvent::LevelUp {
            character: "FixtureCharacter".into(),
            level: 42,
        },
        0,
    );
    session.set_tree_stage(5).unwrap();
    assert!(session.set_gem_cut_only_eligible(true));
    let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills><Tree><Spec title="Level 1" classId="3" ascendClassId="0"/><Spec title="Level 30" classId="3" ascendClassId="0"/><Spec title="Level 60" classId="3" ascendClassId="0"/></Tree></PathOfBuilding>"#;
    let pob = exile_core::pob::xml::parse_xml(raw.as_bytes(), session.pack()).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    assert!(session.finish_import(
        token,
        Ok(ImportedPob {
            raw: raw.into(),
            pob
        }),
        "fixture"
    ));
    assert_eq!(session.active_state().last_level, Some(42));
    assert_eq!(session.active_state().tree_stage, 1);
    assert!(session.active_state().gem_cut_only_eligible);
}

#[test]
fn poe2_vendor_badge_obeys_town_immediate_off_and_level_cap() {
    use exile_core::{datapack::AreaEntry, settings::VendorAlert};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
    pack.meta.game = Game::Poe2;
    pack.names.areas.insert(
        "SyntheticTown".into(),
        AreaEntry {
            en: "Synthetic Town".into(),
            ko: "합성 마을".into(),
            act: 1,
            is_town: true,
            level: None,
        },
    );
    let pack = Arc::new(pack);
    let enter = |id: &str| LogEvent::AreaGenerated {
        level: 10,
        area: id.into(),
        seed: None,
    };
    let level_up = |level| LogEvent::LevelUp {
        character: "FixtureCharacter".into(),
        level,
    };
    let badge = |opacity, update| {
        Some(VendorBadge {
            level: 10,
            opacity,
            update,
        })
    };

    for (mode, initial, town) in [
        (VendorAlert::Town, None, badge(1., VendorBadgeUpdate::Idle)),
        (
            VendorAlert::LevelUp,
            badge(1., VendorBadgeUpdate::WakeAt(3_200)),
            badge(1., VendorBadgeUpdate::WakeAt(3_200)),
        ),
        (VendorAlert::Off, None, None),
    ] {
        let guide = Guide::new(vec![]);
        let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
        let settings = Settings {
            vendor_alert: mode,
            ..Settings::default()
        };
        let mut session = Session::new(pack.clone(), guide, bank, &settings).unwrap();
        session.apply_log(&enter("SyntheticCombat"), 100);
        session.apply_log(&level_up(10), 200);
        assert_eq!(session.vendor_badge(200), initial);
        session.apply_log(&enter("SyntheticTown"), 300);
        assert_eq!(session.vendor_badge(300), town);
        if mode == VendorAlert::LevelUp {
            assert_eq!(
                session.vendor_badge(3_199),
                badge(1., VendorBadgeUpdate::WakeAt(3_200))
            );
            assert_eq!(
                session.vendor_badge(3_200),
                badge(1., VendorBadgeUpdate::Animate)
            );
            assert_eq!(
                session.vendor_badge(3_700),
                badge(0.5, VendorBadgeUpdate::Animate)
            );
            assert_eq!(
                session.vendor_badge(4_199),
                badge(0.001, VendorBadgeUpdate::Animate)
            );
            assert_eq!(session.vendor_badge(4_200), None);
        }
        session.apply_log(&enter("HideoutSynthetic"), 320);
        assert_eq!(session.vendor_badge(320), town);
        session.apply_log(&enter("MapHideoutCanalClaimable"), 350);
        assert_eq!(session.vendor_badge(350), None);
        session.apply_log(&enter("SyntheticCombat"), 4_300);
        assert_eq!(session.vendor_badge(4_300), None);
        session.apply_log(&level_up(66), 4_400);
        session.apply_log(&enter("SyntheticTown"), 4_500);
        assert_eq!(session.vendor_badge(4_500), None);

        session.guide_enabled = false;
        session.apply_log(&level_up(10), 4_600);
        session.apply_log(&enter("SyntheticTown"), 4_700);
        assert_eq!(session.search_context().level, Some(10));
        assert_eq!(session.vendor_badge(4_700), None);
        assert!(!session.vendor_pending);
        assert!(session.vendor_visible_at.is_none());
    }
}

fn reward_test_session() -> Session {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
    pack.meta.game = Game::Poe2;
    for (id, is_town) in [
        ("G1_12", false),
        ("FixtureTown", true),
        ("FixtureHideout", false),
    ] {
        pack.names.areas.insert(
            id.into(),
            exile_core::datapack::AreaEntry {
                en: id.into(),
                ko: id.into(),
                act: 1,
                is_town,
                level: None,
            },
        );
    }
    let guide = Guide::new(vec![]);
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
    session.apply_log(
        &LogEvent::LevelUp {
            character: "FixtureOwner".into(),
            level: 12,
        },
        0,
    );
    session
}

#[test]
fn gem_cut_preference_only_saves_the_writable_active_slot() {
    let mut session = reward_test_session();
    session.take_slot_saves();
    let generation = session.view_generation();
    assert!(session.set_gem_cut_only_eligible(true));
    assert_eq!(session.view_generation(), generation);

    let saves = session.take_slot_saves();
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0].slot, 1);
    let restored: SlotState = serde_json::from_slice(&saves[0].bytes).unwrap();
    assert!(restored.gem_cut_only_eligible);
    assert!(!session.set_gem_cut_only_eligible(true));
    assert!(session.take_slot_saves().is_empty());

    assert_ne!(session.add_slot().unwrap(), 1);
    assert!(!session.active_state().gem_cut_only_eligible);
    session.select_slot(1).unwrap();
    assert!(session.active_state().gem_cut_only_eligible);
    session.take_slot_saves();
    session.bank.current_mut().writable = false;
    assert!(!session.set_gem_cut_only_eligible(false));
    assert!(session.active_state().gem_cut_only_eligible);
    assert!(session.take_slot_saves().is_empty());
}

#[test]
fn reset_progress_clears_the_previous_character_level() {
    let mut session = reward_test_session();
    assert_eq!(session.active_state().last_level, Some(12));
    session.reset_progress(session.active_slot()).unwrap();
    assert_eq!(session.active_state().last_level, None);
    assert_eq!(session.active_state().tree_stage, 0);
    assert!(session.active_state().character_name.is_empty());
    assert!(session.xp_status().is_none());
    assert!(session.next_pob_milestone().is_none());
}

#[test]
fn slot_save_retries_wait_and_report_each_failure_streak_once() {
    use crate::save_queue::{SaveDone, SaveTracker};

    let mut session = reward_test_session();
    assert!(session.set_gem_cut_only_eligible(true));
    let snapshot = session.take_slot_saves().pop().unwrap();
    assert!(session.take_slot_saves().is_empty());
    let mut tracker = SaveTracker::default();
    let path = std::path::PathBuf::from("slot.json");
    tracker.record(path.clone(), 2, snapshot.slot, snapshot.epoch);
    let mut done = SaveDone {
        path,
        generation: 1,
        result: Err("fixture write failure".into()),
    };
    assert_eq!(
        tracker.current_slot(&done, |slot| session.slot_epoch(slot)),
        None
    );
    done.generation = 2;
    let slot = tracker
        .current_slot(&done, |slot| session.slot_epoch(slot))
        .unwrap();
    let now = Instant::now();
    let due = now + Duration::from_secs(3);
    assert_eq!(
        session.finish_slot_save(0, &done.result, now),
        SlotSaveFollowUp::ReportFailure
    );
    assert_eq!(
        session.finish_slot_save(slot, &Ok(()), now),
        SlotSaveFollowUp::None
    );
    session.bank.current_mut().dirty = true;
    assert_eq!(
        session.finish_slot_save(slot, &Ok(()), now),
        SlotSaveFollowUp::None
    );
    assert_eq!(
        session.finish_slot_save(slot, &done.result, now),
        SlotSaveFollowUp::ReportFailure
    );
    assert!(!session.slot_retry_due(now));
    assert!(session.bank.snapshots(false, now).is_empty());
    assert!(session.slot_retry_due(due));
    assert_eq!(
        session.bank.snapshots(false, due).pop().unwrap().bytes,
        snapshot.bytes
    );
    session.bank.current_mut().dirty = true;
    assert!(!session.slot_retry_due(due));
    assert!(session.bank.snapshots(false, due).is_empty());
    assert_eq!(
        session.finish_slot_save(slot, &done.result, due),
        SlotSaveFollowUp::None
    );
    assert!(session.bank.snapshots(false, due).is_empty());
    let next_due = due + Duration::from_secs(3);
    assert_eq!(session.bank.snapshots(false, next_due).len(), 1);
    session.bank.current_mut().dirty = true;
    assert_eq!(
        session.finish_slot_save(slot, &Ok(()), next_due),
        SlotSaveFollowUp::FlushPending
    );
    assert_eq!(session.bank.snapshots(false, next_due).len(), 1);

    assert_eq!(
        session.finish_slot_save(slot, &done.result, next_due),
        SlotSaveFollowUp::ReportFailure
    );
    session.delete_slot(slot).unwrap();
    assert_eq!(
        tracker.current_slot(&done, |slot| session.slot_epoch(slot)),
        None
    );
    let replacement = session.bank.snapshots(false, next_due).pop().unwrap();
    assert_ne!(replacement.epoch, snapshot.epoch);
    assert!(!session.active_state().gem_cut_only_eligible);
    assert_eq!(
        session.finish_slot_save(replacement.slot, &done.result, next_due),
        SlotSaveFollowUp::ReportFailure
    );
    assert_eq!(session.bank.snapshots(true, next_due).len(), 1);
}

fn reward_test_enter(session: &mut Session, area: &str) {
    session.apply_log(
        &LogEvent::AreaGenerated {
            level: 1,
            area: area.into(),
            seed: None,
        },
        0,
    );
}

fn reward_test_notice(session: &mut Session, text: &str) {
    let line = format!("[synthetic] : {text}.");
    session.apply_log(&exile_core::log::parse_line(&line).expect(&line), 0);
}

#[test]
fn named_reward_gain_and_loss_only_apply_to_the_active_character() {
    let mut session = reward_test_session();
    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(&mut session, "FixtureOther님이 정신력 +30을 획득했습니다");
    assert!(
        !session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
    reward_test_notice(&mut session, "FixtureOwner님이 정신력 +30을 획득했습니다");
    reward_test_notice(&mut session, "FixtureOther님이 정신력 +30을 잃었습니다");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
    reward_test_notice(&mut session, "You have lost 30 Spirit");
    assert!(
        !session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
}

fn reward_test_level(session: &mut Session, character: &str, level: u32) {
    reward_test_notice(
        session,
        &format!("{character}(Fixture) 님이 {level}레벨이 되었습니다"),
    );
}

fn reward_test_waiting_for_slot(character: &str) -> Session {
    let mut session = reward_test_session();
    session.guide_enabled = true;
    reward_test_enter(&mut session, "G1_1");
    reward_test_notice(
        &mut session,
        &format!("{character}(Fixture) 님이 2레벨이 되었습니다"),
    );
    assert!(session.pending_new_run_token().is_some());
    reward_test_enter(&mut session, "G1_12");
    session
}

#[test]
fn unnamed_rewards_skip_the_previous_slot_and_resume_after_selection() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    let previous = session.active_slot();
    let has_bonus = |slot: &SlotState| slot.permanent_bonuses.contains("gembloom");
    for (initial, notice) in [
        (true, "You have lost 30 Spirit"),
        (false, "You have gained 30 Spirit"),
    ] {
        session.set_permanent_bonus("gembloom", initial).unwrap();
        session.take_slot_saves();
        reward_test_notice(&mut session, notice);
        assert_eq!(has_bonus(session.active_state()), initial, "{notice}");
        assert!(session.take_slot_saves().is_empty(), "{notice}");
    }

    session.add_slot().unwrap();
    assert_eq!(session.active_state().character_name, "FixtureNext");
    assert!(
        session.active_state().permanent_bonuses.is_empty(),
        "no replay"
    );
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(has_bonus(session.active_state()));
    assert!(!has_bonus(session.slot_state(previous).unwrap()));
    reward_test_notice(&mut session, "You have lost 30 Spirit");
    assert!(session.active_state().permanent_bonuses.is_empty());
}

#[test]
fn rewards_resume_when_the_bound_character_levels_up_in_combat() {
    for (initial, notice) in [
        (false, "You have gained 30 Spirit"),
        (true, "You have lost 30 Spirit"),
    ] {
        let mut session = reward_test_waiting_for_slot("FixtureNext");
        let offer = session.pending_new_run_token().unwrap();
        assert_eq!(new_character_notices(&mut session).len(), 1);
        session.reset_log_status();
        reward_test_enter(&mut session, "G1_12");
        session.set_permanent_bonus("gembloom", initial).unwrap();

        let has_bonus = |session: &Session| {
            session
                .active_state()
                .permanent_bonuses
                .contains("gembloom")
        };
        reward_test_notice(&mut session, notice);
        assert_eq!(
            has_bonus(&session),
            initial,
            "while the new character waits"
        );

        reward_test_notice(
            &mut session,
            "FixtureOwner(Fixture) 님이 13레벨이 되었습니다",
        );
        assert_eq!(has_bonus(&session), initial, "no reward replay");
        assert_eq!(session.last_area(), Some(&AreaId::from("G1_12")));

        session.take_slot_saves();
        reward_test_notice(&mut session, notice);
        assert_eq!(has_bonus(&session), !initial, "{notice}");
        assert_eq!(session.take_slot_saves().len(), 1);
        assert_eq!(session.pending_new_run_token(), None);
        assert!(
            session.start_new_run(offer).is_err(),
            "the old offer is stale"
        );
        reward_test_enter(&mut session, "G1_2");
        assert_eq!(session.last_area(), Some(&AreaId::from("G1_12")));
    }
}

#[test]
fn resumed_unlinked_character_blocks_unnamed_reward_gain_and_loss() {
    let mut outcomes = Vec::new();
    for (initial, notice) in [
        (false, "You have gained 30 Spirit"),
        (true, "You have lost 30 Spirit"),
    ] {
        let mut session = reward_test_session();
        session.guide_enabled = true;
        reward_test_enter(&mut session, "G1_1");
        reward_test_level(&mut session, "FixtureNext", 1);
        let offer = session.pending_new_run_token().unwrap();
        assert_eq!(new_character_notices(&mut session).len(), 1);
        reward_test_enter(&mut session, "G1_12");
        reward_test_level(&mut session, "FixtureNext", 3);
        assert_eq!(session.pending_new_run_token(), Some(offer));

        reward_test_level(&mut session, "FixtureOwner", 13);
        assert_eq!(session.pending_new_run_token(), None);
        session.set_permanent_bonus("gembloom", initial).unwrap();
        reward_test_level(&mut session, "FixtureNext", 4);
        session.take_slot_saves();
        reward_test_notice(&mut session, notice);
        outcomes.push((
            session
                .active_state()
                .permanent_bonuses
                .contains("gembloom"),
            session.take_slot_saves().len(),
        ));
        assert_eq!(session.active_state().character_name, "FixtureOwner");
        assert_eq!(
            session.pending_new_run_token(),
            None,
            "do not reopen the offer"
        );
    }
    assert_eq!(outcomes, [(false, 0), (true, 0)]);
}

#[test]
fn an_unrecognized_leveler_does_not_block_anonymous_rewards_for_the_owner() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    reward_test_level(&mut session, "FixtureOwner", 13);
    assert_eq!(session.pending_new_run_token(), None);
    reward_test_level(&mut session, "FixtureParty", 14);
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
}

#[test]
fn a_known_return_retires_a_different_offer_without_advancing_its_slot() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    let previous_area = session.last_area().cloned();
    reward_test_enter(&mut session, "G1_1");
    reward_test_level(&mut session, "FixtureThird", 2);
    let stale = session.pending_new_run_token().unwrap();
    for area in ["FixtureTown", "FixtureHideout", "G_fixture_unknown"] {
        reward_test_enter(&mut session, area);
        reward_test_level(&mut session, "FixtureNext", 4);
        assert_eq!(session.pending_new_run_token(), Some(stale), "{area}");
    }

    reward_test_enter(&mut session, "G1_12");
    reward_test_level(&mut session, "FixtureParty", 15);
    assert_eq!(session.pending_new_run_token(), Some(stale));
    reward_test_level(&mut session, "FixtureNext", 5);
    assert_eq!(session.pending_new_run_token(), None);
    assert!(session.start_new_run(stale).is_err());

    reward_test_enter(&mut session, "G1_12");
    assert_eq!(session.last_area(), previous_area.as_ref());
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(session.active_state().permanent_bonuses.is_empty());

    reward_test_level(&mut session, "FixtureOwner", 13);
    assert!(
        session.active_state().permanent_bonuses.is_empty(),
        "no replay"
    );
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    reward_test_level(&mut session, "FixtureThird", 3);
    reward_test_notice(&mut session, "You have lost 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
    assert_eq!(session.pending_new_run_token(), None);
}

#[test]
fn a_reused_name_requires_its_own_slot_even_after_the_offer_goes_away() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    let old_slot = session.active_slot();
    reward_test_level(&mut session, "FixtureOwner", 13);
    reward_test_enter(&mut session, "G1_1");
    reward_test_level(&mut session, "FixtureOwner", 2);
    let stale = session.pending_new_run_token().unwrap();

    reward_test_enter(&mut session, "G1_12");
    reward_test_level(&mut session, "FixtureNext", 4);
    assert_eq!(session.pending_new_run_token(), None);
    assert!(session.start_new_run(stale).is_err());
    session.take_slot_saves();
    reward_test_level(&mut session, "FixtureOwner", 3);
    assert_eq!(session.active_state().last_level, Some(13));
    assert!(session.take_slot_saves().is_empty());
    for notice in [
        "FixtureOwner님이 정신력 +30을 획득했습니다",
        "You have gained 30 Spirit",
    ] {
        reward_test_notice(&mut session, notice);
        assert!(
            session.active_state().permanent_bonuses.is_empty(),
            "{notice}"
        );
    }

    let new_slot = session.add_slot().unwrap();
    reward_test_enter(&mut session, "G1_12");
    reward_test_level(&mut session, "FixtureOwner", 4);
    assert_eq!(session.active_state().last_level, Some(4));
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );

    session.select_slot(old_slot).unwrap();
    reward_test_enter(&mut session, "G1_12");
    reward_test_level(&mut session, "FixtureOwner", 5);
    assert_eq!(session.active_state().last_level, Some(13));
    for notice in [
        "FixtureOwner님이 정신력 +30을 획득했습니다",
        "You have gained 30 Spirit",
    ] {
        reward_test_notice(&mut session, notice);
        assert!(
            session.active_state().permanent_bonuses.is_empty(),
            "{notice}"
        );
    }
    session.select_slot(new_slot).unwrap();
    reward_test_notice(&mut session, "You have lost 30 Spirit");
    assert!(session.active_state().permanent_bonuses.is_empty());
}

#[test]
fn an_owner_is_remembered_after_a_later_character_chooses_another_slot() {
    for first_start in [true, false] {
        let mut session = reward_test_session();
        session.guide_enabled = true;
        if first_start {
            session.unbind_character();
            reward_test_enter(&mut session, "G1_1");
            reward_test_level(&mut session, "FixtureOwner", 2);
        }
        reward_test_enter(&mut session, "G1_1");
        reward_test_level(&mut session, "FixtureNext", 2);
        assert!(session.pending_new_run_token().is_some());
        session.add_slot().unwrap();

        session.reset_log_status();
        reward_test_enter(&mut session, "G1_12");
        reward_test_notice(&mut session, "You have gained 30 Spirit");
        assert!(
            session.active_state().permanent_bonuses.is_empty(),
            "two possible owners"
        );

        reward_test_level(&mut session, "FixtureNext", 3);
        reward_test_level(&mut session, "FixtureOwner", 13);
        reward_test_notice(&mut session, "You have gained 30 Spirit");
        assert!(
            session.active_state().permanent_bonuses.is_empty(),
            "{first_start}"
        );
    }
}

#[test]
fn a_known_unlinked_character_can_bind_before_the_next_area_is_observed() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    reward_test_level(&mut session, "FixtureOwner", 13);
    reward_test_level(&mut session, "FixtureNext", 4);
    assert_eq!(session.pending_new_run_token(), None);
    session.add_slot().unwrap();
    session.reset_log_status();
    reward_test_level(&mut session, "FixtureNext", 5);
    assert_eq!(session.active_state().character_name, "FixtureNext");
    assert_eq!(session.active_state().last_level, Some(5));

    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session.active_state().permanent_bonuses.is_empty(),
        "observation is still unknown"
    );

    reward_test_level(&mut session, "FixtureNext", 6);
    assert_eq!(session.active_state().last_level, Some(6));
    for (notice, acquired) in [
        ("You have gained 30 Spirit", true),
        ("You have lost 30 Spirit", false),
    ] {
        reward_test_notice(&mut session, notice);
        assert_eq!(
            session
                .active_state()
                .permanent_bonuses
                .contains("gembloom"),
            acquired,
            "{notice}"
        );
    }
}

#[test]
fn an_ordinary_binding_cannot_take_over_a_live_same_name_slot() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    let chosen = session.add_slot().unwrap();
    session.add_slot().unwrap();
    reward_test_enter(&mut session, "G1_12");
    session.take_slot_saves();
    reward_test_level(&mut session, "FixtureNext", 4);
    assert!(session.active_state().character_name.is_empty());
    assert_eq!(session.active_state().last_level, None);
    assert!(session.take_slot_saves().is_empty());
    for notice in [
        "FixtureNext님이 정신력 +30을 획득했습니다",
        "You have gained 30 Spirit",
    ] {
        reward_test_notice(&mut session, notice);
        assert!(
            session.active_state().permanent_bonuses.is_empty(),
            "{notice}"
        );
    }
    session.select_slot(chosen).unwrap();
    reward_test_enter(&mut session, "G1_12");
    reward_test_level(&mut session, "FixtureNext", 5);
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
}

#[test]
fn a_reused_slot_number_needs_a_fresh_binding_for_rewards() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    let slot = session.add_slot().unwrap();
    let old_epoch = session.slot_epoch(slot);
    session.delete_slot(slot).unwrap();
    assert_eq!(session.add_slot().unwrap(), slot);
    assert_ne!(session.slot_epoch(slot), old_epoch);

    session.reset_log_status();
    reward_test_enter(&mut session, "FixtureTown");
    reward_test_level(&mut session, "FixtureNext", 4);
    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(session.active_state().permanent_bonuses.is_empty());
    reward_test_level(&mut session, "FixtureNext", 5);
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );

    session.unbind_character();
    reward_test_notice(&mut session, "You have lost 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
    reward_test_level(&mut session, "FixtureNext", 6);
    reward_test_notice(&mut session, "You have lost 30 Spirit");
    assert!(session.active_state().permanent_bonuses.is_empty());
}

#[test]
fn a_log_reset_does_not_unlock_unnamed_rewards_for_a_known_other_character() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    reward_test_level(&mut session, "FixtureOwner", 13);
    reward_test_level(&mut session, "FixtureNext", 4);
    session.reset_log_status();
    reward_test_level(&mut session, "FixtureOwner", 14);
    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(session.active_state().permanent_bonuses.is_empty());
    reward_test_level(&mut session, "FixtureOwner", 15);
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
}

#[test]
fn an_ordinary_first_character_still_tracks_rewards_after_a_log_reset() {
    let mut session = reward_test_session();
    session.unbind_character();
    session.guide_enabled = true;
    reward_test_enter(&mut session, "G1_1");
    reward_test_level(&mut session, "FixtureOwner", 2);
    assert_eq!(session.active_state().character_name, "FixtureOwner");
    assert_eq!(session.pending_new_run_token(), None);

    session.reset_log_status();
    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
}

#[test]
fn a_first_start_in_an_empty_slot_can_still_collide_with_an_inactive_name() {
    let mut session = reward_test_session();
    let old_slot = session.active_slot();
    session.guide_enabled = true;
    session.add_slot().unwrap();
    reward_test_enter(&mut session, "G1_1");
    reward_test_level(&mut session, "FixtureOwner", 2);
    assert_eq!(session.active_state().character_name, "FixtureOwner");
    assert_eq!(session.pending_new_run_token(), None);
    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );

    session.select_slot(old_slot).unwrap();
    reward_test_enter(&mut session, "G1_12");
    reward_test_level(&mut session, "FixtureOwner", 3);
    assert_eq!(session.active_state().last_level, Some(12));
    for notice in [
        "FixtureOwner님이 정신력 +30을 획득했습니다",
        "You have gained 30 Spirit",
    ] {
        reward_test_notice(&mut session, notice);
        assert!(
            session.active_state().permanent_bonuses.is_empty(),
            "{notice}"
        );
    }
}

#[test]
fn initial_unbound_slot_still_accepts_unnamed_rewards() {
    let mut session = reward_test_session();
    session.add_slot().unwrap();
    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
}

#[test]
fn an_unconfirmed_level_notice_does_not_cancel_the_waiting_character() {
    for (area, waiting, leveler) in [
        (None, "FixtureNext", "FixtureOwner"),
        (Some("FixtureTown"), "FixtureNext", "FixtureOwner"),
        (Some("FixtureHideout"), "FixtureNext", "FixtureOwner"),
        (Some("G1_12"), "FixtureNext", "FixtureNext"),
        (Some("G1_12"), "FixtureNext", "FixtureThird"),
        (Some("G1_12"), "FixtureOwner", "FixtureOwner"),
    ] {
        let mut session = reward_test_waiting_for_slot(waiting);
        let offer = session.pending_new_run_token();
        session.reset_log_status();
        if let Some(area) = area {
            reward_test_enter(&mut session, area);
        }
        reward_test_notice(
            &mut session,
            &format!("{leveler}(Fixture) 님이 13레벨이 되었습니다"),
        );
        assert_eq!(
            session.pending_new_run_token(),
            offer,
            "{area:?}, {waiting}, {leveler}"
        );

        reward_test_enter(&mut session, "G1_12");
        reward_test_notice(&mut session, "You have gained 30 Spirit");
        assert!(session.active_state().permanent_bonuses.is_empty());
    }
}

#[test]
fn an_unknown_area_does_not_confirm_the_bound_character() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    let offer = session.pending_new_run_token();
    reward_test_enter(&mut session, "G_fixture_unknown");
    reward_test_notice(
        &mut session,
        "FixtureOwner(Fixture) 님이 13레벨이 되었습니다",
    );
    assert_eq!(session.pending_new_run_token(), offer);

    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(session.active_state().permanent_bonuses.is_empty());
}

#[test]
fn poe1_keeps_its_existing_new_character_offer() {
    let mut session = new_character_session();
    start_character(&mut session, "FixtureOwner", 2);
    reward_test_enter(&mut session, "1_1_2");
    start_character(&mut session, "FixtureNext", 2);
    let offer = session.pending_new_run_token().unwrap();
    reward_test_enter(&mut session, "1_1_3");
    reward_test_notice(
        &mut session,
        "FixtureOwner(Fixture) 님이 3레벨이 되었습니다",
    );
    assert_eq!(session.pending_new_run_token(), Some(offer));
    assert_eq!(session.active_state().last_level, Some(3));
    assert_eq!(session.last_area(), Some(&AreaId::from("1_1_2")));
}

#[test]
fn a_slots_previous_area_cannot_confirm_return_after_a_slot_switch() {
    let mut session = reward_test_session();
    let earlier = session.active_slot();
    let other = session.add_slot().unwrap();
    reward_test_notice(
        &mut session,
        "FixtureOther(Fixture) 님이 12레벨이 되었습니다",
    );
    session.select_slot(earlier).unwrap();
    session.guide_enabled = true;
    reward_test_enter(&mut session, "G1_1");
    reward_test_notice(&mut session, "FixtureNext(Fixture) 님이 2레벨이 되었습니다");
    reward_test_enter(&mut session, "G1_12");
    session.select_slot(other).unwrap();
    let offer = session.pending_new_run_token().unwrap();
    assert_eq!(session.last_area_for_omni(), Some(&AreaId::from("G1_12")));
    assert!(session.current_area_level.is_none());
    reward_test_notice(
        &mut session,
        "FixtureOther(Fixture) 님이 13레벨이 되었습니다",
    );
    assert_eq!(session.pending_new_run_token(), Some(offer));

    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(
        &mut session,
        "FixtureOther(Fixture) 님이 14레벨이 되었습니다",
    );
    assert_eq!(session.pending_new_run_token(), None);
}

#[test]
fn a_same_name_start_replaces_the_old_offer_without_unlocking_rewards() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    let previous = session.pending_new_run_token().unwrap();
    reward_test_enter(&mut session, "G1_1");
    reward_test_notice(
        &mut session,
        "FixtureOwner(Fixture) 님이 2레벨이 되었습니다",
    );
    let current = session.pending_new_run_token().unwrap();
    assert_ne!(current, previous);
    assert!(session.start_new_run(previous).is_err());

    reward_test_enter(&mut session, "G1_12");
    reward_test_notice(
        &mut session,
        "FixtureOwner(Fixture) 님이 3레벨이 되었습니다",
    );
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert_eq!(session.pending_new_run_token(), Some(current));
    assert!(session.active_state().permanent_bonuses.is_empty());
}

#[test]
fn a_named_reward_on_a_pending_offer_needs_an_unambiguous_slot_owner() {
    for waiting in ["FixtureNext", "FixtureOwner"] {
        let mut session = reward_test_waiting_for_slot(waiting);
        reward_test_notice(
            &mut session,
            &format!("{waiting}님이 정신력 +30을 획득했습니다"),
        );
        assert!(
            session.active_state().permanent_bonuses.is_empty(),
            "{waiting}"
        );

        reward_test_notice(&mut session, "FixtureOwner님이 정신력 +30을 획득했습니다");
        assert_eq!(
            session
                .active_state()
                .permanent_bonuses
                .contains("gembloom"),
            waiting != "FixtureOwner",
            "{waiting}"
        );
    }
}

#[test]
fn ambiguous_town_books_leave_the_manual_checklist_untouched() {
    let mut session = reward_test_session();
    for area in ["G1_town", "G2_town"] {
        reward_test_enter(&mut session, area);
        reward_test_notice(
            &mut session,
            "FixtureOwner님이 무기 세트 패시브 스킬 포인트를 2 획득했습니다",
        );
        reward_test_notice(
            &mut session,
            "FixtureOwner님이 패시브 스킬 포인트 2포인트를 획득했습니다",
        );
        assert!(
            session.active_state().permanent_bonuses.is_empty(),
            "{area}"
        );
    }
    session.set_permanent_bonus("lute", true).unwrap();
    session.set_permanent_bonus("last-letter", true).unwrap();
    assert_eq!(session.active_state().permanent_bonuses.len(), 2);
}

#[test]
fn exclusive_rewards_replace_previous_choices_and_loss_targets_only_its_bonus() {
    let mut session = reward_test_session();
    session.set_permanent_bonus("charm-slot", true).unwrap();
    session.set_permanent_bonus("charm-charges", true).unwrap();
    reward_test_enter(&mut session, "G2_6");
    reward_test_notice(
        &mut session,
        "FixtureOwner님이 호신부 지속시간 30% 증가를 획득했습니다",
    );
    reward_test_notice(
        &mut session,
        "FixtureOwner님이 호신부 충전량 30% 증가를 잃었습니다",
    );
    let bonuses = &session.active_state().permanent_bonuses;
    assert_eq!(
        bonuses.iter().map(String::as_str).collect::<Vec<_>>(),
        ["charm-duration", "charm-slot"]
    );
    session.set_permanent_bonus("charm-charges", true).unwrap();
    assert_eq!(
        session
            .active_state()
            .permanent_bonuses
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["charm-charges", "charm-slot"]
    );
    for (first, second) in [
        ("venom-stun", "venom-mana"),
        ("venom-mana", "venom-ailment"),
        ("justice-life", "justice-mana"),
    ] {
        session.set_permanent_bonus(first, true).unwrap();
        session.set_permanent_bonus(second, true).unwrap();
        assert!(!session.active_state().permanent_bonuses.contains(first));
        assert!(session.active_state().permanent_bonuses.contains(second));
    }
}

#[test]
fn act_four_tattoo_alternatives_and_manual_shark_fin_can_be_checked() {
    let mut session = reward_test_session();
    reward_test_enter(&mut session, "G4_4_2");
    for (attribute, resistance, id) in [
        ("민첩", "번개", "tawhoa"),
        ("지능", "냉기", "tasalio"),
        ("힘", "화염", "ngamahu"),
    ] {
        reward_test_notice(
            &mut session,
            &format!("FixtureOwner님이 [Attribute|{attribute}] +5를 획득했습니다"),
        );
        assert!(session.active_state().permanent_bonuses.contains(id));
        reward_test_notice(
            &mut session,
            &format!("FixtureOwner님이 {attribute} +5를 잃었습니다"),
        );
        assert!(!session.active_state().permanent_bonuses.contains(id));
        reward_test_notice(
            &mut session,
            &format!("FixtureOwner님이 {resistance} 저항 +5%를 획득했습니다"),
        );
        assert!(session.active_state().permanent_bonuses.contains(id));
    }
    assert!(
        exile_core::permanent_bonuses::BONUSES
            .iter()
            .any(|bonus| bonus.id == "shark-fin" && bonus.act == 4)
    );
    session.set_permanent_bonus("shark-fin", true).unwrap();
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("shark-fin")
    );
}

#[test]
fn level_up_names_the_pob_tree_and_skill_set_for_that_level() {
    let guide = valid_guide();
    let pack = mini_pack();
    let raw = r#"<PathOfBuilding><Build className="Ranger"/><Skills>
<SkillSet id="1" title="Lvl 1-11"/><SkillSet id="2" title="Level 12"><Skill label="Lvl 12 Arc" enabled="true"/></SkillSet>
</Skills><Tree><Spec title="Lvl 1-11" classId="2" ascendClassId="0"/><Spec title="12-30" classId="2" ascendClassId="0"/></Tree>
<Notes>Lvl 1
start
Level 12:
swap links
Act 2
town</Notes></PathOfBuilding>"#;
    let state = SlotState {
        character_name: "FixtureCharacter".into(),
        pob: Some(exile_core::state::PobRaw {
            raw: raw.into(),
            imported_at: "synthetic".into(),
        }),
        tree_selection: vec![true, true],
        acquired: [
            GemId::from("Metadata/Items/Gems/SkillGemPowerSiphon"),
            GemId::from("Metadata/Items/Gems/SkillGemArcticArmour"),
        ]
        .into_iter()
        .chain(
            pack.gems
                .iter()
                .filter(|(_, gem)| gem.required_level == 5)
                .map(|(id, _)| id.clone())
                .take(6),
        )
        .collect(),
        ..Default::default()
    };
    let loaded = Loaded {
        value: state,
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
    session.take_notices();
    let level_up = |level| LogEvent::LevelUp {
        character: "FixtureCharacter".into(),
        level,
    };

    session.apply_log(&level_up(11), 0);
    assert!(session.take_notices().is_empty());
    assert_eq!(session.active_state().tree_stage, 0);
    session.apply_log(&level_up(12), 0);
    let notices = session.take_notices();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].key, "pob-level");
    assert_eq!(notices[0].text, "Lv.12: PoB 전환");
    assert_eq!(
        notices[0].detail.as_deref(),
        Some(
            "트리\u{a0}「12-30」 | 스킬\u{a0}세트\u{a0}「Level\u{a0}12」 | 묶음\u{a0}「Lvl\u{a0}12\u{a0}Arc」 | 노트\u{a0}「Level\u{a0}12」 | 쓸\u{a0}수\u{a0}있는\u{a0}젬\u{a0}「권능\u{a0}착취」"
        )
    );
    assert_eq!(session.active_state().tree_stage, 1);
    session.set_tree_stage(0).unwrap();
    session.apply_log(&level_up(12), 0);
    assert_eq!(session.active_state().tree_stage, 1);
    session.set_tree_stage(3).unwrap();
    session.apply_log(&level_up(12), 0);
    assert_eq!(session.active_state().tree_stage, 3);
    session.take_notices();
    session.apply_log(&level_up(16), 0);
    let notices = session.take_notices();
    assert_eq!(notices[0].text, "Lv.16: 젬 사용 가능");
    assert_eq!(
        notices[0].detail.as_deref(),
        Some("쓸\u{a0}수\u{a0}있는\u{a0}젬\u{a0}「한기의\u{a0}방어구」")
    );
    session.apply_log(&level_up(5), 0);
    let detail = session.take_notices()[0].detail.clone().unwrap();
    assert_eq!(detail.matches('「').count(), 4, "{detail}");
    assert!(detail.ends_with(" 외\u{a0}2개"), "{detail}");
}

#[test]
fn campaign_start_rebinds_after_a_mule_but_town_and_party_do_not() {
    for (game, start, town, field) in [
        (Game::Poe1, "1_1_1", "1_1_town", "1_1_2"),
        (Game::Poe2, "G1_1", "G1_town", "G1_2"),
    ] {
        let mut pack = mini_pack();
        pack.meta.game = game;
        let guide = valid_guide();
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let mut session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
        session.guide_enabled = true;
        let area = |id: &str| LogEvent::AreaGenerated {
            area: id.into(),
            level: 1,
            seed: None,
        };
        let level = |name: &str, level| LogEvent::LevelUp {
            character: name.into(),
            level,
        };
        session.apply_log(&area(start), 0);
        assert_eq!(session.last_area(), Some(&AreaId::from(start)));
        session.apply_log(&level("FixtureMule", 2), 1);
        session.apply_log(&area(town), 2);
        session.apply_log(&area(start), 3);
        // A character can leave the starting area without leveling.
        session.apply_log(&area(field), 3);
        assert_eq!(session.last_area(), Some(&AreaId::from(field)));
        session.take_slot_saves();
        session.apply_log(&area(start), 3);
        assert_eq!(session.last_area(), Some(&AreaId::from(field)));
        assert_eq!(session.last_area_for_omni(), Some(&AreaId::from(start)));
        assert_eq!(session.active_state().character_name, "FixtureMule");
        // A new start on a bound slot waits for the player's answer before it rebinds.
        session.apply_log(&level("FixtureMain", 2), 4);
        assert_eq!(session.active_state().character_name, "FixtureMule");
        assert!(session.take_slot_saves().is_empty());
        let token = session.pending_new_run_token().unwrap();
        session.start_new_run(token).unwrap();
        assert_eq!(session.active_state().character_name, "FixtureMain");
        assert_eq!(session.take_slot_saves().len(), 1);
        session.apply_log(&level("FixtureParty", 2), 5);
        assert_eq!(session.active_state().character_name, "FixtureMain");
        session.apply_log(&level("FixtureMain", 3), 6);
        session.apply_log(&area(town), 7);
        session.apply_log(&level("FixtureMule", 2), 8);
        assert_eq!(session.active_state().character_name, "FixtureMain");
        assert_eq!(session.active_state().last_level, Some(3));
    }
}

#[test]
fn manual_character_change_preserves_the_guide_and_accepts_the_next_level() {
    let mut session = reward_test_session();
    session
        .rename_slot(session.active_slot(), "FixtureGuide")
        .unwrap();
    session.set_tree_stage(3).unwrap();
    session.take_slot_saves();
    session.unbind_character();
    assert_eq!(session.active_state().character_name, "FixtureOwner");
    assert_eq!(session.active_state().last_level, Some(12));
    assert!(session.take_slot_saves().is_empty());
    session.apply_log(
        &LogEvent::LevelUp {
            character: "FixtureMain".into(),
            level: 17,
        },
        0,
    );
    assert_eq!(session.active_state().character_name, "FixtureMain");
    assert_eq!(session.active_state().last_level, Some(17));
    assert_eq!(session.active_state().guide_name, "FixtureGuide");
    assert_eq!(session.active_state().tree_stage, 3);
}

#[test]
fn another_characters_level_ups_are_noticed_once_per_character() {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let level_up = |session: &mut Session, character: &str, level| {
        session.apply_log(
            &LogEvent::LevelUp {
                character: character.into(),
                level,
            },
            0,
        );
        session
            .take_notices()
            .iter()
            .filter(|notice| notice.key == "different-character")
            .count()
    };
    assert_eq!(level_up(&mut session, "FixtureSelf", 2), 0);
    assert_eq!(level_up(&mut session, "FixtureParty", 2), 1);
    assert_eq!(level_up(&mut session, "FixtureParty", 3), 0);
    assert_eq!(level_up(&mut session, "FixtureOther", 5), 1);
    assert_eq!(session.active_state().last_level, Some(2));
}

#[test]
fn search_context_keeps_last_non_town_area_across_towns() {
    use exile_core::datapack::AreaEntry;

    let mut pack = mini_pack();
    for (id, ko, is_town) in [
        ("FixtureField", "테스트 지역", false),
        ("FixtureTownOne", "테스트 마을", true),
        ("FixtureTownTwo", "테스트 마을", true),
    ] {
        pack.names.areas.insert(
            id.into(),
            AreaEntry {
                en: id.into(),
                ko: ko.into(),
                act: 1,
                is_town,
                level: None,
            },
        );
    }
    let pack = Arc::new(pack);
    let guide = valid_guide();
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let mut session = Session::new(pack, guide, bank, &settings).unwrap();
    let enter = |id: &str| LogEvent::AreaGenerated {
        area: id.into(),
        level: 10,
        seed: None,
    };
    session.apply_log(&enter("FixtureField"), 100);
    assert_eq!(session.search_context().current_town, None);
    for town in ["FixtureTownOne", "FixtureTownTwo"] {
        session.apply_log(&enter(town), 200);
        assert_eq!(session.search_context().current_town, Some("테스트 마을"));
        assert_eq!(session.search_context().previous_area, Some("테스트 지역"));
        assert_eq!(session.search_context().level, None);
    }
}

#[test]
fn level_up_stamps_the_league_of_the_running_game_on_the_slot() {
    let guide = valid_guide();
    for (game, patch, league) in [
        (Game::Poe1, "3.27.1.3", "3.27"),
        (Game::Poe2, "0.4.0.12", "0.4.0"),
    ] {
        let mut pack = mini_pack();
        pack.meta.game = game;
        let slots = BTreeMap::from([(
            1,
            Loaded {
                value: SlotState::default(),
                writable: true,
                notices: Vec::new(),
            },
        )]);
        let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
        let mut session =
            Session::new(Arc::new(pack), guide.clone(), bank, &Settings::default()).unwrap();
        let level_up = |character: &str, level| LogEvent::LevelUp {
            character: character.into(),
            level,
        };
        session.apply_log(&level_up("FixtureCharacter", 10), 0);
        assert_eq!(session.active_state().last_league, None);
        session.apply_start_patch(Some(patch));
        session.apply_log(&level_up("FixtureOther", 3), 0);
        assert_eq!(
            session.active_state().last_league,
            None,
            "another character"
        );
        session.apply_log(&level_up("FixtureCharacter", 11), 0);
        assert_eq!(session.active_state().last_league.as_deref(), Some(league));
        assert_eq!(
            session.guide_slot_summaries()[0].league.as_deref(),
            Some(league)
        );
        session.apply_start_patch(None);
        session.apply_log(&level_up("FixtureCharacter", 12), 0);
        assert_eq!(
            session.active_state().last_league.as_deref(),
            Some(league),
            "an unknown patch keeps the last league"
        );

        session.unbind_character();
        let expected = (game == Game::Poe2).then_some(league);
        assert_eq!(session.active_state().last_league.as_deref(), expected);
        assert_eq!(
            session.guide_slot_summaries()[0].league.as_deref(),
            expected
        );
        session.apply_start_patch(Some(patch));
        session.apply_log(&level_up("FixtureCharacter", 13), 0);
        session.reset_progress(session.active_slot()).unwrap();
        assert_eq!(session.active_state().last_league, None, "reset");

        // A new character on an unknown patch must not inherit the previous league.
        session.apply_log(&level_up("FixtureCharacter", 14), 0);
        session.apply_start_patch(None);
        session.guide_enabled = true;
        let start = match game {
            Game::Poe1 => "1_1_1",
            Game::Poe2 => "G1_1",
        };
        session.apply_log(
            &LogEvent::AreaGenerated {
                area: start.into(),
                level: 1,
                seed: None,
            },
            0,
        );
        session.apply_log(&level_up("FixtureNext", 2), 0);
        let token = session.pending_new_run_token().unwrap();
        session.start_new_run(token).unwrap();
        assert_eq!(session.active_state().character_name, "FixtureNext");
        assert_eq!(session.active_state().last_league, None, "new character");
    }
}

fn new_character_session() -> Session {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.guide_enabled = true;
    session
}

fn start_character(session: &mut Session, character: &str, level: u32) {
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_1".into(),
            level: 1,
            seed: None,
        },
        0,
    );
    session.apply_log(
        &LogEvent::LevelUp {
            character: character.into(),
            level,
        },
        0,
    );
}

fn new_character_notices(session: &mut Session) -> Vec<UiNotice> {
    session
        .take_notices()
        .into_iter()
        .filter(|notice| notice.key == NEW_CHARACTER_KEY)
        .collect()
}

#[test]
fn a_new_character_on_a_bound_slot_offers_to_restart_the_build() {
    use exile_core::input::{Action, ActionKey, ActionPhase};

    let mut session = new_character_session();
    let level_up = |character: &str, level| LogEvent::LevelUp {
        character: character.into(),
        level,
    };

    // The first character binds an empty slot without asking.
    start_character(&mut session, "FixtureOld", 2);
    assert!(new_character_notices(&mut session).is_empty());
    let first_step = session.displayed().step_id;
    for _ in 0..3 {
        session.apply_action(
            Action {
                key: ActionKey::GuideNext,
                phase: ActionPhase::Short,
            },
            0,
        );
    }
    assert_ne!(session.displayed().step_id, first_step);
    let act = session.bank.current().progress.display.act;

    // A level up in the starting area that isn't a new start doesn't ask either.
    session.apply_log(&level_up("FixtureOld", 3), 0);
    assert!(new_character_notices(&mut session).is_empty());

    start_character(&mut session, "FixtureNew", 2);
    let token = session.pending_new_run_token().unwrap();
    let notices = new_character_notices(&mut session);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].text, "현재 캐릭터: FixtureNew (Lv.2)");
    assert_eq!(
        notices[0].detail.as_deref(),
        Some(format!("사용 중인 빌드: FixtureOld  {act}막").as_str()),
        "a slot without a guide name or PoB goes by its character"
    );
    assert_eq!(
        notices[0].actions,
        [
            NoticeAction::StartNewRun { token },
            NoticeAction::SwitchBuild { token }
        ]
    );
    // The slot keeps its character until the player answers.
    assert_eq!(session.active_state().character_name, "FixtureOld");
    assert_eq!(session.active_state().last_level, Some(3));
    assert_ne!(session.displayed().step_id, first_step, "nothing reset yet");

    // The waiting character's next level is kept for it, not flagged as another character.
    session.apply_log(&level_up("FixtureNew", 3), 0);
    assert!(session.take_notices().is_empty());
    assert_eq!(session.active_state().last_level, Some(3));
    assert_eq!(session.active_state().character_name, "FixtureOld");

    // Its area moves don't move the slot's progress either.
    let last_area = session.bank.current().progress.last_area.clone();
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: "1_1_3".into(),
            level: 3,
            seed: None,
        },
        0,
    );
    assert_eq!(session.bank.current().progress.last_area, last_area);
    assert_ne!(session.displayed().step_id, first_step);

    assert!(session.start_new_run(token + 1).is_err(), "another offer");
    assert_ne!(session.displayed().step_id, first_step);
    session.start_new_run(token).unwrap();
    assert_eq!(session.displayed().step_id, first_step);
    assert_eq!(session.active_state().character_name, "FixtureNew");
    assert_eq!(session.active_state().last_level, Some(3));
    assert_eq!(session.pending_new_run_token(), None);
    assert!(session.start_new_run(token).is_err(), "used once");
}

#[test]
fn inactive_slot_edits_leave_the_active_slot_timer_and_waiting_character_alone() {
    let mut session = new_character_session();
    start_character(&mut session, "FixtureOld", 2);
    let second = session.add_slot().unwrap();
    start_character(&mut session, "FixtureThird", 2);
    session.select_slot(1).unwrap();
    start_character(&mut session, "FixtureNew", 2);
    let offer = session.pending_new_run_token().unwrap();
    let running = session.campaign_timer_running();
    let view = session.view_generation();

    let copy = session.duplicate_slot(second).unwrap();
    assert_eq!(session.active_slot(), 1);
    assert_eq!(session.slot_state(copy).unwrap().guide_name, "");
    session.rename_slot(second, "Renamed").unwrap();
    assert_eq!(session.slot_state(second).unwrap().guide_name, "Renamed");
    assert!(session.active_state().guide_name.is_empty());
    session.reset_progress(second).unwrap();
    assert!(
        session
            .slot_state(second)
            .unwrap()
            .character_name
            .is_empty()
    );
    assert_eq!(session.active_state().character_name, "FixtureOld");
    assert_eq!(session.active_slot(), 1);
    assert_eq!(session.campaign_timer_running(), running);
    assert_eq!(session.pending_new_run_token(), Some(offer));
    assert!(session.view_generation() > view);
    assert!(session.rename_slot(9, "없음").is_err());
    assert!(session.reset_progress(9).is_err());
    assert!(session.duplicate_slot(9).is_err());

    session.reset_progress(1).unwrap();
    assert_eq!(session.pending_new_run_token(), None);

    let copy = session.duplicate_slot(1).unwrap();
    assert_eq!(session.active_slot(), copy);
}

#[test]
fn a_waiting_character_binds_only_to_the_slot_picked_for_it() {
    let mut session = new_character_session();
    let area = |id: &str| LogEvent::AreaGenerated {
        area: id.into(),
        level: 3,
        seed: None,
    };
    start_character(&mut session, "FixtureOld", 2);
    session.apply_log(&area("1_1_2"), 0);
    let old_save = session.take_slot_saves().pop().unwrap();
    let second = session.add_slot().unwrap();
    start_character(&mut session, "FixtureThird", 2);
    assert_eq!(session.active_state().character_name, "FixtureThird");
    session.select_slot(1).unwrap();
    session.take_notices();
    session.take_slot_saves();

    start_character(&mut session, "FixtureNew", 2);
    let first_offer = session.pending_new_run_token().unwrap();
    assert_eq!(session.last_area(), Some(&AreaId::from("1_1_2")));
    assert_eq!(session.last_area_for_omni(), Some(&AreaId::from("1_1_1")));
    assert!(session.take_slot_saves().is_empty());
    session.take_notices();
    // The waiting character moves on before the player answers.
    session.apply_log(&area("1_1_3"), 0);

    // A slot bound to another character gets its own offer, and the old one goes stale.
    session.select_slot(second).unwrap();
    let second_offer = session.pending_new_run_token().unwrap();
    assert_ne!(second_offer, first_offer);
    let notices = new_character_notices(&mut session);
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].detail.as_deref(),
        Some("사용 중인 빌드: FixtureThird  1막")
    );
    assert!(session.start_new_run(first_offer).is_err());
    assert_eq!(session.active_state().character_name, "FixtureThird");

    // A read-only slot can't restart, so the offer only lets the player pick another build.
    session.bank.current_mut().writable = false;
    assert_eq!(
        session.pending_new_run_notice().unwrap().actions,
        [NoticeAction::SwitchBuild {
            token: second_offer
        }]
    );
    assert!(session.start_new_run(second_offer).is_err());
    assert_eq!(
        session.pending_new_run_token(),
        Some(second_offer),
        "still waits"
    );
    session.bank.current_mut().writable = true;

    // Importing another build into the slot replaces the offer.
    let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills><Tree><Spec title="Level 1" classId="3" ascendClassId="0"/></Tree></PathOfBuilding>"#;
    let pob = exile_core::pob::xml::parse_xml(raw.as_bytes(), session.pack()).unwrap();
    let import = session.begin_import(ImportTarget::Current).unwrap();
    assert!(session.finish_import(
        import,
        Ok(ImportedPob {
            raw: raw.into(),
            pob
        }),
        "fixture"
    ));
    assert!(
        session.start_new_run(second_offer).is_err(),
        "made for the old build"
    );
    assert_ne!(session.pending_new_run_token(), Some(second_offer));
    assert_eq!(new_character_notices(&mut session).len(), 1);

    // A new slot is free, so the character binds there with its level.
    let third = session.add_slot().unwrap();
    assert_eq!(session.pending_new_run_token(), None);
    assert!(new_character_notices(&mut session).is_empty());
    assert_eq!(session.active_state().character_name, "FixtureNew");
    assert_eq!(session.active_state().last_level, Some(2));
    assert!(session.start_new_run(second_offer).is_err());
    for (slot, character) in [(1, "FixtureOld"), (second, "FixtureThird")] {
        session.select_slot(slot).unwrap();
        assert_eq!(session.active_state().character_name, character);
    }
    session.select_slot(third).unwrap();

    // Deleting the offered slot moves the offer to the slot that becomes active.
    session.select_slot(second).unwrap();
    start_character(&mut session, "FixtureFourth", 2);
    let offer = session.pending_new_run_token().unwrap();
    session.delete_slot(second).unwrap();
    assert_ne!(session.pending_new_run_token(), Some(offer));
    assert!(session.start_new_run(offer).is_err());

    let saved = session
        .final_slot_saves()
        .into_iter()
        .find(|save| save.slot == old_save.slot)
        .unwrap();
    assert_eq!(saved.bytes, old_save.bytes);
}

#[test]
fn clearing_the_last_slot_does_not_bind_a_waiting_character() {
    let mut session = new_character_session();
    start_character(&mut session, "FixtureOld", 2);
    start_character(&mut session, "FixtureNew", 2);
    let offer = session.pending_new_run_token().unwrap();
    assert_eq!(session.slot_delete_action(1), Some(SlotDeleteAction::Clear));

    session.delete_slot(1).unwrap();
    assert_eq!(session.active_state().character_name, "");
    assert_eq!(session.active_state().last_level, None);
    assert_eq!(session.active_state().last_league, None);
    assert_eq!(session.pending_new_run_token(), None);
    assert!(session.start_new_run(offer).is_err());
    assert_eq!(session.slot_delete_action(1), None);
}

#[test]
fn an_unplaced_character_cannot_save_an_anonymous_area_to_the_owner_slot() {
    let mut pack = mini_pack();
    pack.meta.game = Game::Poe2;
    for (id, act) in [("G1_2", 1), ("G1_12", 1), ("G1_8", 2)] {
        pack.names.areas.insert(
            id.into(),
            exile_core::datapack::AreaEntry {
                en: id.into(),
                ko: id.into(),
                act,
                is_town: false,
                level: None,
            },
        );
    }
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
    session.guide_enabled = true;
    session.set_campaign_timer_enabled(true);
    reward_test_level(&mut session, "FixtureOwner", 12);
    reward_test_enter(&mut session, "G1_2");
    reward_test_enter(&mut session, "G1_1");
    reward_test_level(&mut session, "FixtureNext", 2);
    reward_test_enter(&mut session, "G1_12");
    reward_test_level(&mut session, "FixtureNext", 3);
    reward_test_level(&mut session, "FixtureOwner", 13);
    assert_eq!(session.last_area(), Some(&AreaId::from("G1_12")));
    reward_test_notice(&mut session, "You have gained 30 Spirit");
    assert!(
        session
            .active_state()
            .permanent_bonuses
            .contains("gembloom")
    );
    assert!(
        session
            .toggle_campaign_timer(|| "2026-12-18T00:00:00Z".into())
            .unwrap()
    );
    let timer = session.active_state().campaign_timer.clone();
    session.take_slot_saves();

    reward_test_enter(&mut session, "G1_8");
    assert_eq!(session.last_area_for_omni(), Some(&AreaId::from("G1_8")));
    assert_eq!(session.last_area(), Some(&AreaId::from("G1_12")));
    assert!(session.take_slot_saves().is_empty());
    reward_test_level(&mut session, "FixtureNext", 4);
    assert!(session.take_slot_saves().is_empty());
    reward_test_level(&mut session, "FixtureOwner", 14);
    let saves = session.take_slot_saves();
    assert_eq!(saves.len(), 1);
    let saved: SlotState = serde_json::from_slice(&saves[0].bytes).unwrap();
    assert_eq!(
        saved.progress.unwrap().last_area,
        Some(AreaId::from("G1_8"))
    );
    assert_eq!(saved.campaign_timer, timer);

    reward_test_enter(&mut session, "G1_1");
    reward_test_level(&mut session, "FixtureNext", 2);
    session.add_slot().unwrap();
    reward_test_enter(&mut session, "G1_2");
    assert_eq!(session.last_area(), Some(&AreaId::from("G1_2")));
}

#[test]
fn a_manual_change_keeps_both_slots_when_the_next_character_is_already_linked() {
    for loaded in [false, true] {
        let mut session = if loaded {
            let mut session = reward_test_session();
            let slots = [("FixtureOwner", 12), ("FixtureNext", 3)]
                .into_iter()
                .enumerate()
                .map(|(ix, (name, level))| {
                    (
                        ix as u8 + 1,
                        Loaded {
                            value: SlotState {
                                character_name: name.into(),
                                last_level: Some(level),
                                ..SlotState::default()
                            },
                            writable: true,
                            notices: Vec::new(),
                        },
                    )
                })
                .collect();
            session.bank = SlotBank::new(slots, 1, &session.pack, &session.guide).unwrap();
            session.guide_enabled = true;
            session
        } else {
            let mut session = reward_test_waiting_for_slot("FixtureNext");
            session.add_slot().unwrap();
            session.select_slot(1).unwrap();
            session
        };
        let before: Vec<_> = session
            .final_slot_saves()
            .into_iter()
            .map(|save| save.bytes)
            .collect();
        session.take_notices();

        session.unbind_character();
        assert_eq!(session.active_state().character_name, "FixtureOwner");
        assert!(session.take_slot_saves().is_empty());
        reward_test_enter(&mut session, "G1_12");
        reward_test_notice(&mut session, "You have gained 30 Spirit");
        reward_test_level(&mut session, "FixtureNext", 4);
        assert_eq!(session.active_slot(), 1);
        reward_test_enter(&mut session, "G1_12");
        reward_test_notice(&mut session, "You have gained 30 Spirit");
        assert!(session.take_slot_saves().is_empty());
        let after: Vec<_> = session
            .final_slot_saves()
            .into_iter()
            .map(|save| save.bytes)
            .collect();
        assert_eq!(before, after);
        assert!(
            session
                .take_notices()
                .iter()
                .any(|notice| notice.text.contains("2번"))
        );

        reward_test_level(&mut session, "FixtureOwner", 13);
        reward_test_notice(&mut session, "You have gained 30 Spirit");
        assert!(
            session
                .active_state()
                .permanent_bonuses
                .contains("gembloom")
        );
        session.select_slot(2).unwrap();
        assert_eq!(session.active_state().character_name, "FixtureNext");
    }
}

#[test]
fn a_manual_change_does_not_follow_the_user_to_another_slot() {
    let mut session = reward_test_waiting_for_slot("FixtureNext");
    let next = session.add_slot().unwrap();
    session.select_slot(1).unwrap();
    session.unbind_character();
    session.select_slot(next).unwrap();
    session.select_slot(1).unwrap();
    reward_test_enter(&mut session, "G1_12");
    reward_test_level(&mut session, "FixtureOther", 4);
    assert_eq!(session.active_state().character_name, "FixtureOwner");
}
