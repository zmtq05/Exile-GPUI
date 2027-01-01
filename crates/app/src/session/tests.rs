use std::{collections::BTreeMap, path::Path, time::Instant};

use exile_core::{
    guide::{guide_files_in, read_guide_files},
    ids::GemId,
    log::LogEvent,
    state::Loaded,
};

use super::{guide::VendorBadge, *};

mod login;

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures")
}

fn mini_pack() -> DataPack {
    DataPack::load(&fixtures().join("datapack-mini"), Game::Poe1).unwrap()
}

/// PoE1 트리 점수를 셀 수 있는 팩.
fn tree_pack() -> DataPack {
    let mut pack = mini_pack();
    pack.dir = fixtures();
    pack.tree_index = Some(
        serde_json::from_str(r#"{"3_29":{"tag":"3.29.1","file":"data-3.29.1.json"}}"#).unwrap(),
    );
    pack
}

/// 점수가 `points`인 트리. 표본에 없는 노드도 점수로 센다.
fn tree_spec(title: &str, points: u32) -> String {
    let nodes: Vec<_> = (1..=points).map(|id| id.to_string()).collect();
    let nodes = nodes.join(",");
    format!(
        r#"<Spec title="{title}" treeVersion="3_29" nodes="{nodes}" classId="2" ascendClassId="0"/>"#
    )
}

fn valid_guide() -> Guide {
    read_guide_files(&guide_files_in(&fixtures().join("guide/valid"))).unwrap()
}

fn import_session(pack: DataPack) -> Session {
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap()
}

#[test]
fn restored_vaal_choices_follow_the_regular_gem_without_overwriting_it() {
    use exile_core::{datapack::NameEntry, state::GemChoice};
    let mut pack = mini_pack();
    let gem = pack.gems[&GemId::from("Metadata/Items/Gems/SkillGemFireball")].clone();
    for (id, en) in [
        ("vaal", "Vaal Impurity of Fire"),
        ("base", "Purity of Fire"),
    ] {
        pack.gems.insert(id.into(), gem.clone());
        pack.names.gems.insert(
            id.into(),
            NameEntry {
                en: en.into(),
                ko: en.into(),
            },
        );
    }
    for explicit in [false, true] {
        let mut state = SlotState::default();
        state.acquired.push("vaal".into());
        state.gem_choices.insert("vaal".into(), GemChoice::Skip);
        if explicit {
            state.acquired.push("base".into());
            state.gem_choices.insert("base".into(), GemChoice::Act(3));
        }
        let loaded = Loaded {
            value: state,
            writable: true,
            notices: vec![],
        };
        let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &valid_guide()).unwrap();
        let state = &bank.current().state;
        assert_eq!(state.acquired, [GemId::from("base")]);
        let choice = if explicit {
            GemChoice::Act(3)
        } else {
            GemChoice::Skip
        };
        assert_eq!(state.gem_choices, [("base".into(), choice)].into());
    }
}

#[test]
fn toggling_a_merged_penetration_support_unchecks_the_other_id() {
    use exile_core::datapack::NameEntry;
    let mut pack = mini_pack();
    pack.meta.game = Game::Poe2;
    let cold = GemId::from("Metadata/Items/Gems/SupportGemColdPenetration");
    let current = GemId::from("Metadata/Items/Gems/SupportGemElementalPenetration");
    for id in [&cold, &current] {
        pack.names.gems.insert(
            id.clone(),
            NameEntry {
                en: "Elemental Penetration".into(),
                ko: "원소 관통".into(),
            },
        );
    }
    let mut session = import_session(pack);
    session.toggle_purchase(&cold).unwrap();
    session.toggle_purchase(&current).unwrap();
    assert!(
        session.active_state().acquired.is_empty(),
        "{:?}",
        session.active_state().acquired
    );
    session.set_acquired(&current, true).unwrap();
    session.set_acquired(&cold, false).unwrap();
    assert!(
        session.active_state().acquired.is_empty(),
        "{:?}",
        session.active_state().acquired
    );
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
            "PoB를 불러왔습니다 | 젬 6개(획득 가능 2, 획득 불가 1, 미상 3)",
            NoticeLevel::Success,
        )
    );
    assert_eq!(
        import_summary(Some(AvailabilityCounts::default()), &[], 0, 0).text,
        "PoB를 불러왔습니다 | 젬 0개"
    );
    assert_eq!(import_summary(None, &[], 0, 0).text, "PoB를 불러왔습니다");
}

#[test]
fn import_distinguishes_available_gems_from_acquired_gems() {
    let mut session = import_session(mini_pack());
    let raw = r#"<PathOfBuilding><Build className="Witch"/>
        <Skills activeSkillSet="1"><SkillSet id="1">
        <Skill><Gem nameSpec="Flame Dash"/></Skill>
        </SkillSet></Skills></PathOfBuilding>"#
        .to_owned();
    let imported = ImportedPob::parse(raw, session.pack()).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    let job = session.bank.take_import(token).unwrap();
    let summary = session.apply_import(job, Ok(imported), "fixture").unwrap();
    assert_eq!(
        summary.text,
        "PoB를 불러왔습니다 | 젬 1개(획득 가능 1, 획득 불가 0, 미상 0)"
    );
    assert_eq!(
        crate::ui::character_settings::gem_plan_counts(&session),
        Some((0, 1))
    );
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
    assert_eq!(legacy.level, NoticeLevel::Success);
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
    // 확인한 뒤 다른 슬롯에 다녀왔으면 늦게 온 초기화를 따르지 않는다.
    let confirmed = session.view_generation();
    session.select_slot(2).unwrap();
    assert!(!session.reset_campaign_timer(confirmed).unwrap());
    session.select_slot(1).unwrap();
    assert!(!session.reset_campaign_timer(confirmed).unwrap());
    assert_eq!(session.campaign_timer_display().unwrap().total, 61);
    assert!(
        session
            .reset_campaign_timer(session.view_generation())
            .unwrap()
    );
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

fn observe(session: &mut Session, area: &str, level: u32, now: u32) {
    session.apply_log(
        &LogEvent::AreaGenerated {
            level,
            area: AreaId::from(area),
            seed: None,
        },
        now,
    );
}

#[test]
fn act_splits_report_the_running_total_against_the_best_run() {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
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
        observe(&mut session, "1_1_town", 0, 0);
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
        observe(&mut session, "1_2_town", 0, 0);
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
    let first_split = |session: &mut Session, seconds: u64| {
        observe(session, "1_1_town", 0, 0);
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
        observe(session, "synthetic_act_2", 0, 0);
        session.take_notices()
    };
    let notices = first_split(&mut session, 130);
    assert_eq!(notices[0].detail, None);
    for act in 3..=11 {
        observe(&mut session, &format!("synthetic_act_{act}"), 0, 0);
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
    assert!(
        session
            .reset_campaign_timer(session.view_generation())
            .unwrap()
    );
    let notices = first_split(&mut session, 100);
    assert_eq!(session.campaign_target(), Some(130));
    assert_eq!(
        notices[0].detail.as_deref(),
        Some("최고 기록 대비 −0:30 | 최고 2:10")
    );
}

#[test]
fn completed_legacy_poe2_timer_has_no_campaign_target() {
    use exile_core::timer::TimerStatus;
    let mut session = reward_test_session();
    session.set_campaign_timer_enabled(true);
    session.set_campaign_best(Some(vec![60, 120, 180, 240, 300, 360]));
    for completed in [false, true] {
        session.bank.current_mut().state.campaign_timer =
            serde_json::from_value(serde_json::json!({
                "started_at": "synthetic",
                "splits": vec![Duration::from_secs(90); 5],
                "act_index": if completed { 4 } else { 5 },
                "current": Duration::ZERO,
                "completed": completed,
            }))
            .unwrap();
        let status = session.campaign_timer_display().unwrap().status;
        assert_eq!(status == TimerStatus::Completed, completed);
        assert_eq!(session.campaign_target(), (!completed).then_some(360));
    }
}

#[test]
fn poe2_campaign_finishes_after_act_six_and_restarts_for_a_new_character() {
    use exile_core::{datapack::AreaEntry, timer::TimerStatus};

    let mut pack = mini_pack();
    pack.meta.game = Game::Poe2;
    for (area, act) in [
        ("G1_1", 1),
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
    let stamp = || "synthetic".into();
    assert!(session.toggle_campaign_timer(stamp).unwrap());
    let now = Instant::now();
    session.sample_campaign_timer(now, true, Some(Duration::ZERO));
    session.sample_campaign_timer(now + Duration::from_secs(5), true, None);

    for (area, label, status) in [
        ("G2_town", "2막", TimerStatus::Running),
        ("G3_town", "3막", TimerStatus::Running),
        ("G4_town", "4막", TimerStatus::Running),
        ("G5_town", "5막", TimerStatus::Running),
        ("G6_town", "6막", TimerStatus::Running),
        ("G6_6_2", "6막", TimerStatus::Running),
        ("G_Endgame_Town", "6막", TimerStatus::Completed),
    ] {
        observe(&mut session, area, 0, 0);
        let display = session.campaign_timer_display().unwrap();
        assert_eq!((display.act, display.status), (label, status), "{area}");
    }

    session.reset_progress(1).unwrap();
    assert_eq!(session.take_campaign_runs().len(), 1);
    observe(&mut session, "G1_1", 0, 0);
    assert!(
        session.toggle_campaign_timer(stamp).unwrap(),
        "완주한 슬롯에서도 새 캐릭터의 타이머를 시작할 수 있어야 합니다"
    );
    let timer = session.campaign_timer_display().unwrap();
    assert_eq!(
        (timer.act, timer.total, timer.status),
        ("1막", 0, TimerStatus::Running)
    );
    assert_eq!(session.campaign_target(), Some(5));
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
    let stamp = || "2026-01-01T00:00:00Z".into();

    observe(&mut session, "1_3_town", 0, 0);
    let notice = session.toggle_campaign_timer(stamp).unwrap_err();
    assert_eq!(
        notice.text,
        "새 캠페인 타이머는 1막에서만 시작할 수 있습니다"
    );
    assert_eq!(notice.level, NoticeLevel::Error);
    session.reset_log_status();
    assert_eq!(session.toggle_campaign_timer(stamp), Err(notice));
    assert!(!session.active_state().campaign_timer.has_started());
    assert_eq!(
        session.campaign_timer_display().unwrap().status,
        TimerStatus::Stopped
    );

    observe(&mut session, "1_1_town", 0, 0);
    assert!(session.toggle_campaign_timer(stamp).unwrap());
    let started = session.campaign_timer_display().unwrap();
    assert_eq!((started.act, started.status), ("1막", TimerStatus::Running));

    observe(&mut session, "1_2_town", 0, 0);
    observe(&mut session, "1_3_town", 0, 0);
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

    session.reset_progress(1).unwrap();
    assert!(!session.active_state().campaign_timer.has_started());
    assert_eq!(
        session.campaign_timer_display().unwrap().status,
        TimerStatus::Stopped
    );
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
    let stamp = || "2026-01-01T00:00:00Z".into();

    observe(&mut session, "G3_town", 0, 0);
    let notice = session.toggle_campaign_timer(stamp).unwrap_err();
    assert_eq!(notice.key, "campaign-timer-start-act");
    assert!(!session.active_state().campaign_timer.has_started());

    observe(&mut session, "G1_town", 0, 0);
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
fn relocated_slot_notice_uses_the_restored_display_number() {
    let mut session = import_session(mini_pack());
    session.add_slot().unwrap();
    session.add_slot().unwrap();
    session.restore_slot_order(&[3, 1, 2]);
    session.take_slot_saves();
    session.bank.slot_mut(3).unwrap().dirty = true;

    let notice = session.protect_relocated().unwrap();
    assert!(notice.text.contains("1번 슬롯"), "{}", notice.text);
    assert!(!session.bank.get(3).unwrap().writable);
    assert!(session.bank.get(1).unwrap().writable);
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
    assert_eq!(session.slot_summaries()[0].label, "이름 없음");
    assert_eq!(session.take_slot_saves()[0].slot, 1);
    for expected in 3..=9 {
        assert_eq!(session.add_slot().unwrap(), expected);
    }
    assert_eq!(
        session.add_slot().unwrap_err().text,
        "슬롯 9개가 모두 차 있습니다"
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
    assert!(
        !session
            .reset_campaign_timer(session.view_generation())
            .unwrap()
    );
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
fn guide_hiding_follows_the_slot_until_an_area_is_seen_and_survives_a_restart() {
    let mut empty_guide_pack = mini_pack();
    empty_guide_pack.meta.game = Game::Poe2;
    for (pack, guide) in [
        (mini_pack(), valid_guide()),
        (empty_guide_pack, Guide::new(Vec::new())),
    ] {
        let pack = Arc::new(pack);
        let start = |states: [SlotState; 2]| {
            let slots = (1..)
                .zip(states)
                .map(|(slot, value)| {
                    let loaded = Loaded {
                        value,
                        writable: true,
                        notices: Vec::new(),
                    };
                    (slot, loaded)
                })
                .collect();
            let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
            Session::new(pack.clone(), guide.clone(), bank, &Settings::default()).unwrap()
        };
        let mut session = start([SlotState::default(), SlotState::default()]);
        observe(&mut session, "MapWorldsMock", 70, 0);
        observe(&mut session, "Abyss_Mock", 70, 0);
        assert!(session.guide_hidden_by_area());
        let saves = session.take_slot_saves();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot-1.json");
        std::fs::write(&path, &saves[0].bytes).unwrap();
        let saved = || exile_core::state::load_or_default::<SlotState>(&path).value;
        assert!(session.toggle_guide_peek());
        session.select_slot(2).unwrap();
        assert!(session.guide_peeking(), "본 지역은 슬롯을 바꿔도 그대로다");
        session.select_slot(1).unwrap();
        session.reset_log_status();
        assert!(session.guide_hidden_by_area());

        let mut session = start([saved(), SlotState::default()]);
        assert!(session.guide_hidden_by_area());
        assert!(session.toggle_guide_peek());
        session.select_slot(2).unwrap();
        assert!(!session.guide_hidden_by_area() && !session.guide_peeking());
        session.select_slot(1).unwrap();
        assert!(session.guide_hidden_by_area());
        observe(&mut session, "SyntheticHideout", 1, 0);
        assert!(!session.guide_hidden_by_area());

        let mut session = start([saved(), saved()]);
        assert!(session.toggle_guide_peek());
        session.delete_slot(1).unwrap();
        assert!(session.guide_hidden_by_area());

        assert!(session.toggle_guide_peek());
        session.reset_progress(2).unwrap();
        assert!(!session.guide_hidden_by_area() && !session.guide_peeking());
        let saves = session.take_slot_saves();
        let reset = saves.iter().find(|save| save.slot == 2).unwrap();
        std::fs::write(&path, &reset.bytes).unwrap();
        assert!(!start([saved(), SlotState::default()]).guide_hidden_by_area());

        let mut session = start([SlotState::default(), SlotState::default()]);
        observe(&mut session, "MapWorldsMock", 70, 0);
        session.reset_progress(1).unwrap();
        assert!(
            session.guide_hidden_by_area(),
            "초기화해도 지금 보고 있는 맵에서는 숨긴다"
        );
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
    session.apply_log(&level_event("FixtureCharacter", 1), 0);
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
fn poe2_xp_warns_before_the_higher_level_dream_of_oriana() {
    use exile_core::xp::XpStatus;

    let mut pack = mini_pack();
    pack.meta.game = Game::Poe2;
    pack.names.areas.insert(
        AreaId::from("G6_5"),
        exile_core::datapack::AreaEntry {
            en: "Oriana's Dream".into(),
            ko: "오리아나의 꿈".into(),
            act: 6,
            is_town: false,
            level: Some(63),
        },
    );
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../guide-poe2/act-6.toml");
    let guide = read_guide_files(&[path]).unwrap();
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
    session.apply_log(&level_event("FixtureCharacter", 54), 0);
    observe(&mut session, "G6_1", 61, 0);
    for dream in ["G6_2", "G6_3", "G6_4"] {
        observe(&mut session, dream, 61, 0);
        observe(&mut session, "G6_1", 61, 0);
    }
    assert_eq!(session.displayed().step_id, "a6.G6_1.oriana");
    let status = session.xp_status();
    assert!(
        matches!(
            status,
            Some(XpStatus::UnderleveledNextHigher {
                safezone_diff: 1,
                ..
            })
        ),
        "오리아나의 꿈 진입 전에는 보라색 +1 경고가 표시되어야 합니다. 실제 상태는 {status:?}"
    );
}

fn import_trees(session: &mut Session, [a, b, c]: [u32; 3]) {
    let trees = [("3 - A", a), ("2 - B", b), ("1 - C", c)]
        .map(|(title, points)| tree_spec(title, points))
        .concat();
    let raw = format!(
        r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills><Tree>{trees}</Tree></PathOfBuilding>"#
    );
    let imported = ImportedPob::parse(raw, session.pack()).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    assert!(session.finish_import(token, Ok(imported), "fixture"));
}

#[test]
fn reimport_without_a_level_starts_at_the_first_tree() {
    let mut session = import_session(tree_pack());
    import_trees(&mut session, [10, 30, 50]);
    session.set_tree_stage(2).unwrap();
    assert_eq!(session.active_state().tree_stage, 2);

    import_trees(&mut session, [13, 60, 90]);
    assert_eq!(session.active_state().tree_stage, 0);
    session.apply_log(&level_event("FixtureCharacter", 12), 0);
    assert_eq!(session.active_state().tree_stage, 1);
}

#[test]
fn reimport_preserves_the_level_and_picks_the_tree_for_it() {
    let mut session = import_session(tree_pack());
    session.apply_log(&level_event("FixtureCharacter", 42), 0);
    session.set_tree_stage(5).unwrap();
    assert!(session.set_gem_cut_only_eligible(true));
    // 13점은 12레벨, 60점은 50레벨에 다 찍는다.
    import_trees(&mut session, [13, 60, 90]);
    assert_eq!(session.active_state().last_level, Some(42));
    assert_eq!(session.active_state().tree_stage, 1);
    assert!(session.active_state().gem_cut_only_eligible);

    // 빈 트리에는 시작 레벨이 없어 이전 단계가 남으면 안 된다.
    import_trees(&mut session, [0; 3]);
    assert_eq!(session.active_state().tree_stage, 0);
}

fn poe2_pack_with_town() -> Arc<DataPack> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
    pack.meta.game = Game::Poe2;
    pack.names.areas.insert(
        "SyntheticTown".into(),
        exile_core::datapack::AreaEntry {
            en: "Synthetic Town".into(),
            ko: "합성 마을".into(),
            act: 1,
            is_town: true,
            level: None,
        },
    );
    Arc::new(pack)
}

#[test]
fn empty_guide_keeps_the_vendor_town_across_restart() {
    let pack = poe2_pack_with_town();
    let start = |value| {
        let guide = Guide::new(vec![]);
        let slot = Loaded {
            value,
            writable: true,
            notices: vec![],
        };
        let bank = SlotBank::new(BTreeMap::from([(1, slot)]), 1, &pack, &guide).unwrap();
        Session::new(pack.clone(), guide, bank, &Settings::default()).unwrap()
    };
    let mut session = start(SlotState::default());
    session.apply_log(&generated("SyntheticTown"), 200);
    assert_eq!(session.last_area(), Some(&"SyntheticTown".into()));
    let saved = session.take_slot_saves().pop().unwrap();
    let restored = start(serde_json::from_slice(&saved.bytes).unwrap());
    assert!(!restored.active_state().progress.has_position());
    assert_eq!(restored.last_area_for_omni(), Some(&"SyntheticTown".into()));
}

#[test]
fn resetting_progress_or_turning_the_guide_off_drops_the_vendor_badge() {
    use exile_core::settings::VendorAlert;

    let pack = poe2_pack_with_town();
    for action in ["reset", "toggle"] {
        let guide = Guide::new(vec![]);
        let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
        let settings = Settings {
            vendor_alert: VendorAlert::Town,
            ..Settings::default()
        };
        let mut session = Session::new(pack.clone(), guide, bank, &settings).unwrap();
        session.apply_log(&level_event("FixtureCharacter", 10), 100);
        session.apply_log(&generated("SyntheticTown"), 200);
        assert!(session.vendor_badge(200).is_some());
        match action {
            "reset" => session.reset_progress(1).unwrap(),
            _ => {
                session.disable_guide();
                session.enable_guide(Guide::new(vec![])).unwrap();
            }
        }
        assert_eq!(session.vendor_badge(300), None, "{action}");
    }
}

#[test]
fn town_badge_waits_through_combat_but_never_replays_a_saved_level() {
    use exile_core::settings::VendorAlert;

    let pack = poe2_pack_with_town();
    for action in ["same_slot", "switch", "reconnect", "off", "disable"] {
        let guide = Guide::new(vec![]);
        let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
        let mut settings = Settings {
            vendor_alert: VendorAlert::Town,
            ..Settings::default()
        };
        let mut session = Session::new(pack.clone(), guide, bank, &settings).unwrap();
        let level_up = |level| LogEvent::LevelUp {
            character: "FixtureCharacter".into(),
            level,
        };
        session.apply_log(&level_up(10), 100);
        session.apply_log(&generated("SyntheticCombat"), 200);
        assert_eq!(session.vendor_badge(200), None);
        match action {
            "same_slot" => session.select_slot(1).unwrap(),
            "switch" => {
                session.add_slot().unwrap();
                session.select_slot(1).unwrap();
            }
            "reconnect" => session.reset_log_status(),
            "off" => {
                settings.vendor_alert = VendorAlert::Off;
                session.apply_settings(&settings);
                settings.vendor_alert = VendorAlert::Town;
                session.apply_settings(&settings);
            }
            "disable" => {
                session.disable_guide();
                session.enable_guide(Guide::new(vec![])).unwrap();
            }
            _ => unreachable!(),
        }
        assert_eq!(session.active_state().last_level, Some(10));
        session.apply_log(&generated("SyntheticTown"), 300);
        assert_eq!(
            session.vendor_badge(300).map(|badge| badge.level),
            (action == "same_slot").then_some(10),
            "{action}"
        );
        session.apply_log(&level_up(11), 400);
        session.apply_log(&generated("SyntheticTown"), 500);
        assert_eq!(session.vendor_badge(500).unwrap().level, 11, "{action}");
    }
}

#[test]
fn poe2_vendor_badge_obeys_town_immediate_off_and_level_cap() {
    use exile_core::settings::VendorAlert;

    let pack = poe2_pack_with_town();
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

        session.disable_guide();
        session.apply_log(&level_up(10), 4_600);
        session.apply_log(&enter("SyntheticTown"), 4_700);
        assert_eq!(session.search_context().level, Some(10));
        assert_eq!(session.vendor_badge(4_700), None);
        assert_eq!(session.vendor_notice, VendorNotice::Hidden);
    }
}

fn reward_test_session() -> Session {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
    pack.meta.game = Game::Poe2;
    let guide = Guide::new(vec![]);
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
    session.apply_log(&level_event("FixtureOwner", 12), 0);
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
    use crate::save_queue::{SaveDone, SaveTarget, SaveTracker};

    let mut session = reward_test_session();
    assert!(session.set_gem_cut_only_eligible(true));
    let snapshot = session.take_slot_saves().pop().unwrap();
    assert!(session.take_slot_saves().is_empty());
    let mut tracker = SaveTracker::default();
    let path = std::path::PathBuf::from("slot.json");
    let target = SaveTarget::Slot {
        id: snapshot.slot,
        epoch: snapshot.epoch,
    };
    tracker.record(path.clone(), 2, target);
    let mut done = SaveDone {
        target,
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

#[test]
fn books_used_in_ogham_farmlands_leave_the_lute_unchecked() {
    for notice in [
        "FixtureOwner님이 무기 세트 패시브 스킬 포인트를 2 획득했습니다",
        "FixtureOwner님이 패시브 스킬 포인트 2포인트를 획득했습니다",
    ] {
        let mut session = reward_test_session();
        reward_test_enter(&mut session, "G1_11");
        reward_test_enter(&mut session, "G1_13_1");
        reward_test_notice(&mut session, notice);
        assert!(
            session.active_state().permanent_bonuses.is_empty(),
            "{notice}"
        );

        reward_test_enter(&mut session, "G1_11");
        reward_test_notice(&mut session, notice);
        session.set_permanent_bonus("lute", true).unwrap();
        let bonuses = &session.active_state().permanent_bonuses;
        assert!(bonuses.contains("crowbell"));
        assert!(bonuses.contains("lute"));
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
fn level_notes_survive_a_failed_import_but_not_a_replacement_without_notes() {
    let mut session = import_session(mini_pack());
    let raw = r#"<PathOfBuilding><Build className="Ranger"/><Skills><SkillSet id="1"/></Skills><Notes>Level 12</Notes></PathOfBuilding>"#;
    let imported = ImportedPob::parse(raw.into(), session.pack()).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    assert!(session.finish_import(token, Ok(imported), "fixture"));
    session.duplicate_slot(1).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    assert!(!session.finish_import(token, Err(PobError::InvalidLink), "fixture"));
    session.take_notices();
    session.apply_log(&level_event("FixtureCharacter", 12), 0);
    assert!(session.take_notices().iter().any(|notice| {
        notice.key == "pob-level" && notice.detail.as_deref() == Some("노트\u{a0}「Level\u{a0}12」")
    }));

    let imported = ImportedPob::parse(raw.replace("Level 12", ""), session.pack()).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    assert!(session.finish_import(token, Ok(imported), "fixture"));
    session.take_notices();
    session.apply_log(&level_event("FixtureCharacter", 12), 0);
    assert!(!session.take_notices().iter().any(|n| n.key == "pob-level"));
}

#[test]
fn level_up_names_the_pob_tree_and_skill_set_for_that_level() {
    let guide = valid_guide();
    let pack = tree_pack();
    // 13점은 12레벨에 다 찍는다. 이름 없는 트리도 순서로 알린다.
    let raw = r#"<PathOfBuilding><Build className="Ranger"/><Skills>
<SkillSet id="1" title="3 - Start"/><SkillSet id="2" title="Default"/>
</Skills><Tree>TREES</Tree>
<Notes>Lvl 1
start
Level 12:
swap links
Act 2
town</Notes></PathOfBuilding>"#
        .replace("TREES", &(tree_spec("3 - Start", 13) + &tree_spec("", 40)));
    let state = SlotState {
        character_name: "FixtureCharacter".into(),
        pob: Some(exile_core::state::PobRaw {
            raw,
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
            "트리\u{a0}「트리\u{a0}2」 | 스킬\u{a0}세트\u{a0}「Default」 | 노트\u{a0}「Level\u{a0}12」 | 쓸\u{a0}수\u{a0}있는\u{a0}젬\u{a0}「권능\u{a0}착취」"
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
fn start_area_on_bound_slot_pauses_until_a_slot_is_picked() {
    for (game, start, town, field) in [
        (Game::Poe1, "1_1_1", "1_1_town", "1_1_2"),
        (Game::Poe2, "G1_1", "G1_town", "G1_2"),
    ] {
        let mut pack = mini_pack();
        pack.meta.game = game;
        let guide = valid_guide();
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        let mut session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
        session.guide_state = GuideState::Running;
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
        assert!(!session.guide_paused());
        session.apply_log(&level("FixtureMule", 2), 1);
        session.apply_log(&area(town), 2);
        session.take_slot_saves();
        session.take_notices();
        session.apply_log(&area(start), 3);
        assert!(session.guide_paused());
        assert!(session.take_slot_select_request());
        assert!(!session.take_slot_select_request());
        assert!(session.guide_paused());
        session.apply_log(&level("FixtureMain", 2), 4);
        session.apply_log(&area(field), 5);
        assert_eq!(session.last_area(), Some(&AreaId::from(town)));
        assert_eq!(session.last_area_for_omni(), Some(&AreaId::from(field)));
        assert_eq!(session.active_state().character_name, "FixtureMule");
        assert!(session.take_slot_saves().is_empty());
        assert!(session.take_notices().is_empty());
        session.apply_log(&area(start), 6);
        assert!(session.take_slot_select_request());
        session.select_slot(1).unwrap();
        session.apply_log(&area(start), 7);
        assert!(!session.guide_paused());
        session.apply_log(&level("FixtureMain", 2), 8);
        assert_eq!(session.take_notices()[0].key, "different-character");
        assert_eq!(session.active_state().character_name, "FixtureMule");
        session.reset_progress(1).unwrap();
        session.apply_log(&level("FixtureMain", 3), 9);
        assert_eq!(session.active_state().character_name, "FixtureMain");
        assert_eq!(session.take_slot_saves().len(), 1);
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
    session.track_character(session.active_slot(), "").unwrap();
    assert!(session.active_state().character_name.is_empty());
    assert_eq!(session.active_state().last_level, None);
    assert_eq!(session.vendor_badge(0), None);
    assert_eq!(session.take_slot_saves().len(), 1);
    session.apply_log(&level_event("FixtureMain", 17), 0);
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
        session.apply_log(&level_event(character, level), 0);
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
fn poe2_endgame_town_keeps_the_previous_area_without_a_town_flag() {
    use exile_core::datapack::AreaEntry;

    let town = "G_Endgame_Town";
    for name in [None, Some("엔드게임 마을")] {
        let mut pack = mini_pack();
        pack.meta.game = Game::Poe2;
        if let Some(ko) = name {
            pack.names.areas.insert(
                town.into(),
                AreaEntry {
                    en: town.into(),
                    ko: ko.into(),
                    act: 10,
                    is_town: false,
                    level: None,
                },
            );
        }
        let mut session = import_session(pack);
        session.bank.current_mut().state.progress.last_area = Some(town.into());
        assert!(session.guide_in_town());
        observe(&mut session, "1_1_11_1", 10, 1);
        assert!(!session.guide_in_town());
        observe(&mut session, town, 65, 2);
        assert!(session.in_town());
        assert!(session.guide_in_town());
        assert_eq!(session.search_context().current_town, name);
        assert_eq!(session.search_context().previous_area, Some("진노의 암굴"));
    }

    let mut session = import_session(mini_pack());
    observe(&mut session, town, 65, 1);
    assert!(!session.guide_in_town());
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
    session.apply_log(&level_event("FixtureBound", 50), 0);
    session.apply_log(&enter("1_1_1"), 1);
    session.apply_log(&enter("FixtureField"), 100);
    assert_eq!(session.search_context().current_town, None);
    assert_eq!(session.active_state().last_level, Some(50));
    for town in ["FixtureTownOne", "FixtureTownTwo"] {
        session.apply_log(&enter(town), 200);
        assert_eq!(session.search_context().current_town, Some("테스트 마을"));
        assert_eq!(session.search_context().previous_area, Some("테스트 지역"));
        assert_eq!(session.search_context().level, None);
        session.enable_guide(valid_guide()).unwrap();
        assert!(session.take_slot_select_request());
        assert_eq!(session.search_context().level, None);
        session.disable_guide();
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

        // Unbinding or resetting forgets the character, so the league goes with it.
        session.track_character(session.active_slot(), "").unwrap();
        assert_eq!(session.active_state().last_league, None, "unbound");
        assert_eq!(session.guide_slot_summaries()[0].league, None);
        session.apply_start_patch(Some(patch));
        session.apply_log(&level_up("FixtureCharacter", 13), 0);
        session.reset_progress(session.active_slot()).unwrap();
        assert_eq!(session.active_state().last_league, None, "reset");

        // A new character on an unknown patch must not inherit the previous league.
        session.apply_log(&level_up("FixtureCharacter", 14), 0);
        session.apply_start_patch(None);
        session.guide_state = GuideState::Running;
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
        session.reset_progress(1).unwrap();
        session.apply_log(&level_up("FixtureNext", 3), 0);
        assert_eq!(session.active_state().character_name, "FixtureNext");
        assert_eq!(session.active_state().last_league, None, "new character");
    }
}

fn level_event(character: &str, level: u32) -> LogEvent {
    LogEvent::LevelUp {
        character: character.into(),
        level,
    }
}

fn generated(id: &str) -> LogEvent {
    LogEvent::AreaGenerated {
        area: id.into(),
        level: 1,
        seed: None,
    }
}

fn bound_session(game: Game) -> Session {
    let mut pack = mini_pack();
    pack.meta.game = game;
    let guide = valid_guide();
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = true;
    let mut session = Session::new(Arc::new(pack), guide, bank, &settings).unwrap();
    session.apply_log(&level_event("FixtureBound", 10), 0);
    session
}

#[test]
fn gear_is_kept_per_character_and_only_for_a_confirmed_one() {
    use exile_core::{gear, gear::GearSlot, item_text};

    const AMULET: &str = "아이템 종류: 목걸이\n아이템 희귀도: 희귀\n견본 목걸이\n오닉스 목걸이\n\
--------\n아이템 레벨: 80\n--------\n생명력 최대치 +40";
    let edit = |session: &Session| {
        let pack = session.pack();
        let item = item_text::parse(AMULET, pack).unwrap();
        let view = gear::view(&item, AMULET, pack, &session.active_state().gear).unwrap();
        view.edits()[0].clone()
    };
    let mut session = bound_session(Game::Poe2);
    session.bank.current_mut().dirty = false;
    let save = edit(&session);
    assert!(save.is_save());
    session.edit_gear(save.clone()).unwrap();
    assert!(session.active_state().gear.contains_key(&GearSlot::Amulet));
    assert!(std::mem::take(&mut session.bank.current_mut().dirty));
    session.edit_gear(save.clone()).unwrap();
    assert!(
        !session.bank.current().dirty,
        "the same item changes nothing"
    );

    let clear = edit(&session);
    assert!(!clear.is_save());
    session.apply_log(&generated("G1_1"), 1);
    assert!(!session.can_use_slot_for_omni());
    assert_eq!(
        session.edit_gear(clear.clone()).unwrap_err().text,
        notice::CONFIRM_GEAR_SLOT
    );
    assert_eq!(session.active_state().gear.len(), 1);
    session.apply_log(&level_event("FixtureBound", 11), 2);
    session.edit_gear(clear).unwrap();
    assert!(session.active_state().gear.is_empty());

    session.edit_gear(save).unwrap();
    session.reset_progress(1).unwrap();
    assert!(
        session.active_state().gear.is_empty(),
        "a new character starts without gear"
    );
}

#[test]
fn disabled_guide_keeps_gem_and_vendor_shortcuts_available() {
    let mut session = bound_session(Game::Poe2);
    session.disable_guide();
    session.apply_log(&generated("G1_1"), 1);
    assert!(!session.take_slot_select_request());
    assert!(session.character_unconfirmed());
    assert!(session.can_use_slot_for_omni());
    assert_eq!(session.search_context().level, None);
    session.enable_guide(valid_guide()).unwrap();
    assert!(session.take_slot_select_request());
    assert!(!session.can_use_slot_for_omni());
    assert_eq!(session.search_context().level, None);
    session.apply_log(&level_event("FixtureBound", 11), 2);
    assert_eq!(session.active_state().last_level, Some(10));
    assert_eq!(session.search_context().level, Some(11));
}

#[test]
fn missing_poe2_guide_keeps_gem_and_vendor_shortcuts_available() {
    let mut session = bound_session(Game::Poe2);
    session.reload_guide(Guide::new(vec![])).unwrap();
    session.apply_log(&generated("G1_1"), 1);
    assert!(session.character_unconfirmed());
    assert!(session.can_use_slot_for_omni());
    assert_eq!(session.search_context().level, None);
    session.apply_log(&level_event("FixtureBound", 11), 2);
    assert_eq!(session.active_state().last_level, Some(10));
    assert_eq!(session.search_context().level, Some(11));
}

#[test]
fn tracked_level_confirms_shortcuts_without_resuming_the_guide() {
    let mut session = bound_session(Game::Poe2);
    session.apply_log(&generated("G1_1"), 1);
    assert!(session.take_slot_select_request());
    session.apply_log(&level_event("FixtureOther", 2), 2);
    assert!(!session.can_use_slot_for_omni());
    session.apply_log(&level_event("FixtureBound", 11), 3);
    assert!(session.guide_paused());
    assert!(!session.character_unconfirmed());
    assert!(session.can_use_slot_for_omni());
    assert_eq!(session.active_state().last_level, Some(10));
    assert_eq!(session.search_context().level, Some(11));
    session.disable_guide();
    session.enable_guide(valid_guide()).unwrap();
    assert!(session.take_slot_select_request());
}

#[test]
fn library_detour_allows_siosa_carryovers_only_on_site() {
    use exile_core::acquire::{Availability, BuildPlan, Candidate, GemPlan, Source};
    let mut session = import_session(mini_pack());
    session.guide.files[0].meta.act = 3;
    assert_eq!(session.displayed_act(), 3);
    let offer = |act, quest: &str| Candidate {
        source: Source::Vendor,
        act,
        quest: quest.into(),
        npc: "vendor".into(),
        anchor: None,
    };
    let gem = GemId::from("Metadata/Items/Gems/SkillGemFreezingPulse");
    let plan = GemPlan {
        gem: gem.clone(),
        selected: Some(offer(1, "a1q1")),
        candidates: vec![offer(3, "a3q12")],
        availability: Availability::Yes,
        skipped: false,
        acquired: false,
    };
    let other = GemId::from("Metadata/Items/Gems/SkillGemFireball");
    let regular = GemPlan {
        gem: other.clone(),
        selected: Some(offer(3, "a3q1")),
        candidates: vec![offer(3, "a3q1")],
        ..plan.clone()
    };
    session.bank.current_mut().build = Some(BuildPlan {
        skips_library: true,
        gems: [(gem.clone(), plan), (other.clone(), regular)].into(),
        ..Default::default()
    });
    session.apply_log(&generated("1_3_17_1"), 1);
    assert_eq!(session.purchase_targets(), [other.clone(), gem]);
    session.apply_log(&generated("1_3_town"), 2);
    assert_eq!(session.purchase_targets(), [other]);
    session.guide.files[0].meta.act = 1;
    session.advance_view();
    assert_eq!(session.displayed_act(), 1);
    session.apply_log(&generated("1_3_17_1"), 3);
    let mut paste = crate::omni::PasteState::default();
    let request = paste.purchase(&session).unwrap();
    assert_eq!(paste.last_snapshot().selection.label, "3막 상인 정규식");
    paste.complete(
        crate::paste::PasteOutcome::Done {
            id: request.id,
            restored: true,
        },
        &session,
        true,
    );
    let purchase = paste.popup.unwrap();
    assert_eq!(purchase.act, 3);
    assert!(purchase.auto_acquire());
    assert_eq!(
        purchase
            .rows
            .iter()
            .map(|row| row.original_act)
            .collect::<Vec<_>>(),
        [3, 1]
    );
}

#[test]
fn confirmed_level_changes_the_vendor_range_before_slot_selection() {
    use exile_core::search_strings::{SearchStrings, default_toml};
    let search =
        SearchStrings::parse(Path::new("search_strings.toml"), default_toml(Game::Poe2)).unwrap();
    let vendor = search
        .detect_lists()
        .find(|list| list.id == "vendor")
        .unwrap();
    let mut session = bound_session(Game::Poe2);
    session.apply_log(&level_event("FixtureBound", 21), 1);
    session.apply_log(&generated("G1_1"), 2);
    session.apply_log(&level_event("FixtureBound", 22), 3);
    assert!(session.take_slot_select_request());
    let visible: Vec<_> = vendor
        .entries
        .iter()
        .filter(|e| e.visible(session.search_context()))
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(visible, ["레벨 22~45"]);
    assert_eq!(session.active_state().last_level, Some(21));
    session.apply_log(&LogEvent::LoginServerConnected, 4);
    assert!(
        !vendor
            .entries
            .iter()
            .any(|entry| entry.visible(session.search_context()))
    );
    session.apply_log(&level_event("FixtureBound", 23), 5);
    assert_eq!(session.search_context().level, Some(23));
    session.select_slot(1).unwrap();
    assert_eq!(session.active_state().last_level, Some(21));
}

#[test]
fn poe2_vendor_search_waits_for_slot_confirmation() {
    for (guide, enabled) in [
        (Guide::new(vec![]), true),
        (valid_guide(), true),
        (valid_guide(), false),
    ] {
        check_vendor_confirmation(guide, enabled);
    }
}

fn check_vendor_confirmation(guide: Guide, enabled: bool) {
    use exile_core::search_strings::{SearchStrings, default_toml};

    let pack = poe2_pack_with_town();
    let missing = guide.files.is_empty();
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    if !enabled {
        session.disable_guide();
    }
    session.apply_log(&level_event("FixtureBound", 50), 1);
    session.apply_log(&generated("G1_1"), 2);
    assert_eq!(session.take_slot_select_request(), enabled);
    session.apply_log(&level_event("FixtureNext", 2), 3);
    session.apply_log(&generated("SyntheticTown"), 4);

    let search =
        SearchStrings::parse(Path::new("search_strings.toml"), default_toml(Game::Poe2)).unwrap();
    let vendor = search
        .detect_lists()
        .find(|list| list.id == "vendor")
        .unwrap();
    let context = session.search_context();
    assert_eq!(session.active_state().last_level, Some(50));
    assert!(session.character_unconfirmed());
    assert_eq!(session.can_use_slot_for_omni(), missing || !enabled);
    assert_eq!(context.current_town, Some("합성 마을"));
    assert!(!vendor.entries.iter().any(|entry| entry.visible(context)));
    assert_eq!(context.level, None);

    session.select_slot(1).unwrap();
    let context = session.search_context();
    assert!(!session.character_unconfirmed());
    assert!(session.can_use_slot_for_omni());
    assert_eq!(context.level, Some(50));
    assert!(vendor.entries.iter().any(|entry| entry.visible(context)));
}

#[test]
fn resetting_the_log_clears_only_the_pending_picker_request() {
    let mut session = bound_session(Game::Poe2);
    session.apply_log(&generated("G1_1"), 1);
    session.reset_log_status();
    assert!(!session.take_slot_select_request());
    assert!(session.guide_paused());
    session.disable_guide();
    session.select_slot(1).unwrap();
    assert!(!session.guide_enabled());
    assert!(!session.guide_paused());
}

#[test]
fn disabling_a_paused_guide_keeps_tracking_the_bound_character() {
    let mut session = bound_session(Game::Poe2);
    session.apply_log(&generated("G1_1"), 1);
    assert!(session.guide_paused());
    session.disable_guide();
    session.apply_log(&generated("G1_2"), 2);
    session.apply_log(&level_event("FixtureBound", 11), 3);
    session.apply_log(
        &LogEvent::PermanentReward {
            character: None,
            kind: exile_core::permanent_bonuses::RewardKind::ColdResistance,
            delta: 10,
            gained: true,
        },
        4,
    );
    assert_eq!(session.active_state().last_level, Some(11));
    assert!(!session.active_state().permanent_bonuses.is_empty());
    assert!(!session.take_slot_select_request());
}

#[test]
fn disabling_a_paused_guide_keeps_unnamed_rewards_off_the_unconfirmed_slot() {
    let mut session = bound_session(Game::Poe2);
    session.apply_log(&generated("G1_1"), 1);
    session.disable_guide();
    session.apply_log(&generated("G1_2"), 2);
    session.apply_log(&level_event("FixtureOther", 2), 3);
    session.apply_log(
        &LogEvent::PermanentReward {
            character: None,
            kind: exile_core::permanent_bonuses::RewardKind::ColdResistance,
            delta: 10,
            gained: true,
        },
        4,
    );
    assert!(session.active_state().permanent_bonuses.is_empty());
}

#[test]
fn disabled_guide_blocks_unnamed_gains_until_the_bound_character_levels() {
    let gain = "냉기 저항 +10%를 획득했습니다";
    let mut session = bound_session(Game::Poe2);
    session.disable_guide();
    session.take_slot_saves();

    reward_test_enter(&mut session, "G1_1");
    reward_test_enter(&mut session, "G1_2");
    reward_test_notice(&mut session, gain);
    assert!(session.active_state().permanent_bonuses.is_empty());
    assert!(session.take_slot_saves().is_empty());
    assert!(!session.take_slot_select_request());

    session.apply_log(&level_event("FixtureBound", 11), 0);
    session.take_slot_saves();
    reward_test_notice(&mut session, gain);
    assert!(session.active_state().permanent_bonuses.contains("beira"));
    assert_eq!(session.take_slot_saves().len(), 1);
}

#[test]
fn a_disabled_guide_selects_a_slot_saved_at_a_removed_step() {
    use exile_core::{ids::StepId, progress::StepPos};

    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let removed = StepPos {
        step: StepId("a1-removed".into()),
        act: 1,
    };
    let slots = [1, 2]
        .map(|number| {
            let progress = if number == 2 {
                exile_core::progress::Progress {
                    max: removed.clone(),
                    display: removed.clone(),
                    last_area: None,
                    last_manual_at: None,
                }
            } else {
                Default::default()
            };
            let value = SlotState {
                progress,
                ..SlotState::default()
            };
            (
                number,
                Loaded {
                    value,
                    writable: true,
                    notices: Vec::new(),
                },
            )
        })
        .into_iter()
        .collect();
    let bank = SlotBank::new_with_guide_enabled(slots, 1, &pack, &guide, false).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let mut session = Session::new(pack, guide, bank, &settings).unwrap();
    session.select_slot(2).unwrap();
    assert_eq!(session.displayed().step_id, "a1-001");
}

#[test]
fn campaign_timer_checks_stale_or_disabled_commands_before_slot_writability() {
    let mut session = import_session(mini_pack());
    session.bank.current_mut().writable = false;
    session.set_campaign_timer_enabled(true);
    let view = session.view_generation();
    assert_eq!(
        session.reset_campaign_timer(view.wrapping_add(1)),
        Ok(false)
    );
    let error = session
        .toggle_campaign_timer(|| unreachable!())
        .unwrap_err();
    assert_eq!(session.reset_campaign_timer(view), Err(error));
    session.set_campaign_timer_enabled(false);
    assert_eq!(session.toggle_campaign_timer(|| unreachable!()), Ok(false));
    assert_eq!(session.reset_campaign_timer(view), Ok(false));
}

#[test]
fn paused_guide_drops_rewards_levels_and_timer_edits() {
    for character in [None, Some("FixtureBound".to_owned())] {
        let mut session = bound_session(Game::Poe2);
        session.set_campaign_timer_enabled(true);
        assert!(session.toggle_campaign_timer(|| "fixture".into()).unwrap());
        session.apply_log(&generated("G1_1"), 1);
        assert!(session.guide_paused());
        assert!(!session.campaign_timer_running());
        session.take_slot_saves();
        session.reset_log_status();
        session.apply_log(&generated("G1_2"), 2);
        session.apply_log(&level_event("FixtureBound", 11), 3);
        let reward = LogEvent::PermanentReward {
            character,
            kind: exile_core::permanent_bonuses::RewardKind::ColdResistance,
            delta: 10,
            gained: true,
        };
        session.apply_log(&reward, 4);
        assert_eq!(session.active_state().last_level, Some(10));
        assert!(session.active_state().permanent_bonuses.is_empty());
        assert!(!session.toggle_campaign_timer(String::new).unwrap());
        assert!(
            !session
                .reset_campaign_timer(session.view_generation())
                .unwrap()
        );
        assert!(session.take_slot_saves().is_empty());
        session.select_slot(1).unwrap();
        session.apply_log(&reward, 5);
        assert!(!session.active_state().permanent_bonuses.is_empty());
    }
}

#[test]
fn paused_guide_resumes_only_for_active_slot_choices_or_lost_binding() {
    for action in [
        "select",
        "add",
        "duplicate",
        "reset",
        "unbind",
        "delete",
        "clear",
    ] {
        let mut session = bound_session(Game::Poe1);
        session.add_slot().unwrap();
        session.apply_log(&level_event("FixtureOther", 4), 0);
        session.select_slot(1).unwrap();
        session.apply_log(&generated("1_1_1"), 1);
        let copy = session.duplicate_slot(2).unwrap();
        assert!(session.guide_paused());
        session.reset_progress(copy).unwrap();
        assert!(session.guide_paused());
        session.delete_slot(copy).unwrap();
        assert!(session.guide_paused());
        assert_eq!(session.active_slot(), 1);
        match action {
            "select" => session.select_slot(2).unwrap(),
            "add" => {
                session.add_slot().unwrap();
            }
            "duplicate" => {
                session.duplicate_slot(1).unwrap();
            }
            "reset" => session.reset_progress(1).unwrap(),
            "unbind" => session.track_character(session.active_slot(), "").unwrap(),
            "delete" => {
                session.reset_progress(2).unwrap();
                session.delete_slot(1).unwrap();
            }
            "clear" => {
                session.delete_slot(1).unwrap();
                assert!(session.guide_paused());
                session.delete_slot(2).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(!session.guide_paused(), "{action}");
    }
}

#[test]
fn applied_settings_refresh_key_labels_and_view_without_a_new_session() {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let bank = crate::slots::SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let generation = session.view_generation();
    session.apply_settings(&Settings::default());
    assert_eq!(session.view_generation(), generation);

    let mut settings = Settings::default();
    settings.hotkeys.guide_prev = exile_core::settings::Hotkey::parse("F5").unwrap();
    settings.progress.lookahead_steps = 7;
    session.apply_settings(&settings);
    assert_eq!(session.guide_key_labels().0, "F5");
    assert_eq!(session.lookahead, 7);
    assert!(session.view_generation() > generation);
}

#[test]
fn a_disabled_guide_turns_on_without_a_new_session_and_back_off() {
    let pack = Arc::new(mini_pack());
    let guide = valid_guide();
    let bank =
        SlotBank::new_with_guide_enabled(Default::default(), 1, &pack, &guide, false).unwrap();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let mut session = Session::new(pack, Guide::new(Vec::new()), bank, &settings).unwrap();

    let refused = session.enable_guide(Guide::new(Vec::new())).unwrap_err();
    assert_eq!(refused.text, notice::NO_VISIBLE_STEP);
    assert!(!session.guide_enabled());

    session.enable_guide(guide).unwrap();
    assert!(session.guide_enabled());
    session.apply_log(
        &LogEvent::AreaGenerated {
            level: 2,
            area: AreaId::from("1_1_town"),
            seed: None,
        },
        0,
    );
    assert!(session.last_area().is_some());
    session.set_campaign_timer_enabled(true);
    assert!(session.campaign_timer_enabled());

    session.disable_guide();
    assert!(!session.guide_enabled());
    assert!(!session.campaign_timer_enabled());
    assert!(session.xp_status().is_none());
}
