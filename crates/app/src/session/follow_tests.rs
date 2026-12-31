use std::{collections::BTreeMap, path::Path, time::Instant};

use exile_core::{
    guide::{guide_files_in, read_guide_files, schema::Page},
    input::{Action, ActionKey, ActionPhase},
    log::LogEvent,
    permanent_bonuses::RewardKind,
    state::Loaded,
};

use super::*;

const FIREBALL: &str = "Metadata/Items/Gems/SkillGemFireball";

/// 1막 세 쪽(`start` → `reward` → `after`)과 `reward`에서 받는 젬 하나.
fn fixture(game: Game) -> (Arc<DataPack>, Guide, SlotState) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let mut pack = DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    let mut guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    pack.quest_rewards
        .offers
        .retain(|id, _| id.as_str() == "a1q1");
    pack.quest_rewards
        .offers
        .get_mut(&"a1q1".into())
        .unwrap()
        .choices = vec![exile_core::datapack::Choice {
        gem: FIREBALL.into(),
        classes: vec!["Metadata/Characters/DexInt/DexInt".into()],
    }];
    pack.vendor.as_mut().unwrap().rewards.clear();
    pack.meta.game = game;
    for act in 2..=11 {
        pack.names.areas.insert(
            format!("act{act}").as_str().into(),
            exile_core::datapack::AreaEntry {
                en: String::new(),
                ko: String::new(),
                act,
                is_town: false,
                level: None,
            },
        );
    }
    guide.files.truncate(1);
    guide.files[0].sections.truncate(1);
    let template = guide.files[0].sections[0].pages[0].steps[0].clone();
    guide.files[0].sections[0].pages = [
        ("start", "1_1_1"),
        ("reward", "1_1_town"),
        ("after", "1_1_2"),
        ("last", "1_1_3"),
    ]
    .into_iter()
    .map(|(id, area)| {
        let mut step = template.clone();
        step.id = id.into();
        step.optional = false;
        if id == "after" {
            step.when.bandit = Some(vec![exile_core::guide::Bandit::None]);
        }
        step.reward_offers = if id == "reward" {
            vec!["a1q1".into()]
        } else {
            Vec::new()
        };
        Page {
            area: area.into(),
            steps: vec![step],
        }
    })
    .collect();
    let slot = SlotState {
        pob: Some(PobRaw {
            raw: r#"<PathOfBuilding><Build className="Shadow"/><Skills activeSkillSet="9"><SkillSet id="9"><Skill><Gem nameSpec="Fireball"/></Skill></SkillSet></Skills></PathOfBuilding>"#.into(),
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        ..SlotState::default()
    };
    (Arc::new(pack), guide, slot)
}

fn session_with(game: Game, slots: &[(&str, bool)]) -> Session {
    let (pack, guide, state) = fixture(game);
    let loaded: BTreeMap<_, _> = (1..)
        .zip(slots)
        .map(|(number, &(name, writable))| {
            let value = SlotState {
                character_name: name.into(),
                ..state.clone()
            };
            let slot = Loaded {
                value,
                writable,
                notices: Vec::new(),
            };
            (number, slot)
        })
        .collect();
    let bank = SlotBank::new(loaded, 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.set_campaign_timer_enabled(true);
    session.reset_log_status();
    session
}

/// 세 슬롯: 1 Alpha(활성), 2 Bravo, 3 Charlie.
fn three_slots() -> Session {
    session_with(
        Game::Poe1,
        &[("Alpha", true), ("Bravo", true), ("Charlie", true)],
    )
}

fn area(session: &mut Session, id: &str) {
    session.apply_log(
        &LogEvent::AreaGenerated {
            area: id.into(),
            level: 2,
            seed: None,
        },
        10_000,
    );
}

fn login(session: &mut Session) {
    session.apply_log(&LogEvent::LoginServerConnected, 0);
}

fn level_up(session: &mut Session, name: &str) {
    session.apply_log(
        &LogEvent::LevelUp {
            character: name.into(),
            level: 7,
        },
        10_000,
    );
}

fn step(session: &Session, slot: u8) -> &str {
    session
        .slot_state(slot)
        .unwrap()
        .progress
        .display
        .step
        .as_str()
}

fn gems(session: &Session, slot: u8) -> usize {
    session.slot_state(slot).unwrap().acquired.len()
}

fn run_timer(session: &mut Session, seconds: u64) {
    let now = Instant::now();
    for second in 0..=seconds {
        session.sample_campaign_timer(
            now + Duration::from_secs(second),
            true,
            Some(Duration::ZERO),
        );
    }
}

/// 다시 켠 앱: 파일에 저장된 내용만 남는다.
fn restart(session: &mut Session) -> Session {
    let (pack, guide, _) = fixture(session.game());
    let active = session.active_slot();
    let loaded = session
        .bank
        .residents()
        .map(|(number, slot)| {
            let slot = Loaded {
                value: serde_json::from_slice(&exile_core::state::to_json_bytes(
                    slot.saved_state().as_ref(),
                ))
                .unwrap(),
                writable: slot.writable,
                notices: Vec::new(),
            };
            (number, slot)
        })
        .collect();
    let bank = SlotBank::new(loaded, active, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    session.attach_log();
    session
}

#[test]
fn fresh_attachment_uses_the_saved_layout_until_a_log_gap() {
    let mut s = three_slots();
    area(&mut s, "1_1_2");
    let mut s = restart(&mut s);
    assert_eq!(s.area_for_layout(), Some(&"1_1_2".into()));
    let now = gpui::TestAppContext::single().executor().now();
    s.toggle_log_pause(now, None);
    s.toggle_log_pause(now, None);
    assert_eq!(s.area_for_layout(), None);
    s.reset_log_status();
    assert_eq!(s.area_for_layout(), None);
    s.attach_log();
    assert_eq!(s.area_for_layout(), None);
    area(&mut s, "1_1_3");
    assert_eq!(s.area_for_layout(), Some(&"1_1_3".into()));
}

#[test]
fn recovering_the_log_does_not_restore_a_saved_layout() {
    let mut s = three_slots();
    area(&mut s, "1_1_2");
    let mut s = restart(&mut s);
    s.apply_log_status(LogStatus::Unreadable {
        path: "fixture.log".into(),
        kind: std::io::ErrorKind::NotFound,
        reason: String::new(),
    });
    s.apply_log_status(LogStatus::Healthy);
    assert_eq!(s.area_for_layout(), None);
    area(&mut s, "1_1_3");
    assert_eq!(s.area_for_layout(), Some(&"1_1_3".into()));
}

#[test]
fn login_waits_for_a_new_layout_area() {
    let mut s = three_slots();
    area(&mut s, "1_1_2");
    login(&mut s);
    assert_eq!(s.area_for_layout(), None);
    area(&mut s, "1_1_3");
    assert_eq!(s.area_for_layout(), Some(&"1_1_3".into()));
}

#[test]
fn first_visible_position_on_live_reload_follows_the_same_town() {
    let (pack, guide, _) = fixture(Game::Poe2);
    let empty = Guide::new(vec![]);
    let bank = SlotBank::new(Default::default(), 1, &pack, &empty).unwrap();
    let mut s = Session::new(pack, empty, bank, &Settings::default()).unwrap();
    area(&mut s, "1_1_town");
    assert_eq!(s.last_area(), Some(&"1_1_town".into()));
    s.reload_guide(guide).unwrap();
    assert_eq!(step(&s, 1), "start");
    area(&mut s, "1_1_town");
    assert_eq!(step(&s, 1), "reward");
}

#[test]
fn restored_guide_keeps_the_saved_town_for_shortcuts_until_the_first_log() {
    let (pack, _, _) = fixture(Game::Poe2);
    let empty = Guide::new(vec![]);
    let bank = SlotBank::new(Default::default(), 1, &pack, &empty).unwrap();
    let mut s = Session::new(pack, empty, bank, &Settings::default()).unwrap();
    area(&mut s, "1_1_town");
    let mut s = restart(&mut s);
    assert_eq!(s.area_for_layout(), Some(&"1_1_town".into()));
    assert!(s.search_context().current_town.is_some());
    let mut s = restart(&mut s);
    assert!(s.search_context().current_town.is_some());
    let saved = s.final_slot_saves().pop().unwrap();
    let state: SlotState = serde_json::from_slice(&saved.bytes).unwrap();
    assert_eq!(state.progress.last_area, Some("1_1_town".into()));
    assert!(!state.progress.has_position());
    assert_eq!(step(&s, 1), "start");
    area(&mut s, "1_1_town");
    assert_eq!(step(&s, 1), "reward");
}

#[test]
fn first_visible_position_does_not_skip_the_saved_town() {
    let mut s = three_slots();
    s.bank.current_mut().state.progress = Progress {
        last_area: Some("1_1_town".into()),
        ..Default::default()
    };
    let mut s = restart(&mut s);
    assert_eq!(step(&s, 1), "start");
    area(&mut s, "1_1_town");
    assert_eq!(step(&s, 1), "reward");
}

fn writable_slot(value: SlotState) -> Loaded<SlotState> {
    Loaded {
        value,
        writable: true,
        notices: Vec::new(),
    }
}

fn reward_slots(mut alpha: SlotState, saved_town: bool) -> BTreeMap<u8, Loaded<SlotState>> {
    let bravo = SlotState {
        character_name: "Bravo".into(),
        ..alpha.clone()
    };
    alpha.character_name = "Alpha".into();
    alpha.acquired.push(FIREBALL.into());
    alpha.progress.last_area = saved_town.then(|| "1_1_town".into());
    BTreeMap::from([(1, writable_slot(alpha)), (2, writable_slot(bravo))])
}

fn apply_final_saves(session: &mut Session, files: &mut BTreeMap<u8, Loaded<SlotState>>) {
    for save in session.final_slot_saves() {
        files.insert(
            save.slot,
            writable_slot(serde_json::from_slice(&save.bytes).unwrap()),
        );
    }
}

#[test]
fn exhausted_guide_requires_a_position_on_restart_and_reenable() {
    let (pack, mut guide, mut state) = fixture(Game::Poe1);
    let pages = &mut guide.files[0].sections[0].pages;
    pages.retain(|page| page.steps[0].id.as_str() == "reward");
    pages[0].steps[0].optional = true;
    state.acquired.push(FIREBALL.into());
    let loaded = BTreeMap::from([(1, writable_slot(state.clone()))]);
    assert!(SlotBank::new(loaded.clone(), 1, &pack, &guide).is_err());
    let disabled =
        || SlotBank::new_with_guide_enabled(loaded.clone(), 1, &pack, &guide, false).unwrap();
    let mut settings = Settings::default();
    assert!(Session::new(pack.clone(), guide.clone(), disabled(), &settings).is_err());
    settings.guide.enabled = false;
    let mut s = Session::new(pack.clone(), guide.clone(), disabled(), &settings).unwrap();
    assert!(s.enable_guide(guide).is_err());
    assert!(!s.guide_enabled());
    assert_eq!(s.active_state(), &state);
    assert!(s.take_slot_saves().is_empty());
}

#[test]
fn exhausted_guide_remains_restorable_after_login_rollback() {
    check_exhausted_guide_restart(true);
}

#[test]
fn exhausted_guide_remains_restorable_after_inactive_shutdown() {
    check_exhausted_guide_restart(false);
}

fn check_exhausted_guide_restart(pending_login: bool) {
    let (pack, guide, state) = fixture(Game::Poe1);
    let mut files = reward_slots(state, pending_login);
    let active = if pending_login { 1 } else { 2 };
    let bank = SlotBank::new(files.clone(), active, &pack, &guide).unwrap();
    let mut s = Session::new(pack.clone(), guide.clone(), bank, &Settings::default()).unwrap();
    if pending_login {
        login(&mut s);
        area(&mut s, "1_1_town");
    }
    let mut replacement = guide.clone();
    let pages = &mut replacement.files[0].sections[0].pages;
    pages.retain(|page| page.steps[0].id.as_str() == "reward");
    pages[0].steps[0].optional = true;
    let applied = s.reload_guide(replacement.clone()).is_ok();
    assert_eq!(applied, !pending_login);
    if pending_login {
        level_up(&mut s, "Bravo");
    }
    assert_eq!(s.active_slot(), 2);
    apply_final_saves(&mut s, &mut files);
    assert_eq!(files[&1].value.progress.has_position(), !pending_login);
    let guide = if applied { replacement } else { guide };
    let reopened = SlotBank::new(files, 2, &pack, &guide).unwrap();
    assert_eq!(reopened.get(1).unwrap().state.acquired, [FIREBALL.into()]);
}

#[test]
fn automatic_switch_preserves_graveyard_round_trip() {
    for visit_cave in [false, true] {
        let mut s = three_slots();
        let pages = &mut s.guide.files[0].sections[0].pages;
        for (page, id) in pages.iter_mut().zip(["1_1_8", "1_1_9", "1_1_9a", "1_1_9"]) {
            page.area = id.into();
        }
        login(&mut s);
        let before = s.active_state().clone();
        for id in ["1_1_town", "1_1_8", "1_1_9"] {
            area(&mut s, id);
        }
        if visit_cave {
            area(&mut s, "1_1_9a");
            area(&mut s, "1_1_9");
        }
        level_up(&mut s, "Bravo");
        assert_eq!(s.active_slot(), 2);
        assert_eq!(s.slot_state(1), Some(&before));
        assert_eq!(step(&s, 2), if visit_cave { "last" } else { "reward" });
        assert_eq!(
            s.active_state().progress.max,
            s.active_state().progress.display
        );
    }
}

#[test]
fn unchanged_gem_choice_preserves_login_copy() {
    let mut s = three_slots();
    area(&mut s, "1_1_town");
    login(&mut s);
    let before = s.active_state().clone();
    area(&mut s, "1_1_2");
    assert_eq!(gems(&s, 1), 1);
    s.set_gem_choice(&FIREBALL.into(), None).unwrap();
    level_up(&mut s, "Bravo");
    assert_eq!(s.active_slot(), 2);
    assert_eq!(step(&s, 1), "reward");
    assert_eq!(s.slot_state(1), Some(&before));
}

#[test]
fn a_tracked_character_switches_to_its_slot_and_the_old_slot_is_repaired() {
    for named in [
        LogEvent::LevelUp {
            character: "Bravo".into(),
            level: 7,
        },
        LogEvent::PlayerDeath {
            character: "Bravo".into(),
        },
    ] {
        let mut s = three_slots();
        assert!(s.toggle_campaign_timer(|| "synthetic".into()).unwrap());
        login(&mut s);
        let before = s.slot_state(1).unwrap().clone();
        run_timer(&mut s, 5);
        area(&mut s, "1_1_town");
        area(&mut s, "1_1_2");
        assert_eq!((step(&s, 1), gems(&s, 1)), ("after", 1));
        assert_ne!(
            s.slot_state(1).unwrap().campaign_timer,
            before.campaign_timer
        );
        let other = s.slot_state(3).unwrap().clone();
        s.take_slot_saves();

        s.apply_log(&named, 20_000);

        assert_eq!(s.active_slot(), 2, "{named:?}");
        assert_eq!(s.slot_state(1), Some(&before), "{named:?}");
        assert_eq!(s.slot_state(3), Some(&other));
        assert!(
            !s.bank.get(1).unwrap().build.as_ref().unwrap().gems[&FIREBALL.into()].acquired,
            "계획도 되돌린 젬에 맞춘다"
        );
        assert!(!s.campaign_timer_running());
        assert_eq!(s.last_area(), Some(&AreaId::from("1_1_2")));
        assert_eq!(step(&s, 2), "after");
        assert_eq!(s.active_state().character_name, "Bravo");
        let saved: Vec<_> = s.take_slot_saves().iter().map(|save| save.slot).collect();
        assert_eq!(saved, [1, 2]);
        assert!(
            s.take_notices()
                .iter()
                .any(|notice| notice.key == "slot-switched")
        );
    }
}

#[test]
fn an_unnamed_reward_moves_to_the_character_named_next() {
    let reward = |gained| LogEvent::PermanentReward {
        character: None,
        kind: RewardKind::ColdResistance,
        delta: 10,
        gained,
    };
    let has = |s: &Session, slot| {
        let bonuses = &s.slot_state(slot).unwrap().permanent_bonuses;
        bonuses.contains("beira")
    };
    // 이전 슬롯에 이미 체크된 보상이라 그 슬롯이 바뀌지 않았어도 옮긴다.
    for checked in [false, true] {
        let mut s = session_with(Game::Poe2, &[("Alpha", true), ("Bravo", true)]);
        s.set_permanent_bonus("beira", checked).unwrap();
        login(&mut s);
        area(&mut s, "G1_2");
        s.apply_log(&reward(true), 0);
        level_up(&mut s, "Bravo");
        assert_eq!(
            (s.active_slot(), has(&s, 1), has(&s, 2)),
            (2, checked, true)
        );

        login(&mut s);
        area(&mut s, "G1_2");
        s.apply_log(&reward(true), 0);
        s.apply_log(&reward(false), 1);
        level_up(&mut s, "Alpha");
        assert_eq!((s.active_slot(), has(&s, 1), has(&s, 2)), (1, false, true));
    }
}

#[test]
fn a_named_reward_switches_and_lands_only_in_its_own_slot() {
    let mut s = session_with(Game::Poe2, &[("Alpha", true), ("Bravo", true)]);
    let reward = |character: Option<&str>| LogEvent::PermanentReward {
        character: character.map(str::to_owned),
        kind: RewardKind::MaximumMana,
        delta: 5,
        gained: true,
    };
    login(&mut s);
    area(&mut s, "G4_4_1");
    s.apply_log(&reward(None), 0);
    assert_eq!(s.slot_state(1).unwrap().permanent_bonuses.len(), 1);
    s.apply_log(&reward(Some("Bravo")), 0);
    assert_eq!(s.active_slot(), 2);
    assert!(s.slot_state(1).unwrap().permanent_bonuses.is_empty());
    assert_eq!(s.slot_state(2).unwrap().permanent_bonuses.len(), 1);
}

#[test]
fn an_unregistered_name_never_switches() {
    let mut s = three_slots();
    login(&mut s);
    area(&mut s, "1_1_town");
    level_up(&mut s, "Passerby");
    s.apply_log(
        &LogEvent::PlayerDeath {
            character: "Passerby".into(),
        },
        0,
    );
    assert_eq!((s.active_slot(), step(&s, 1)), (1, "reward"));
    assert_eq!(s.active_state().character_name, "Alpha");
    assert!(
        s.take_notices()
            .iter()
            .any(|notice| notice.key == "different-character")
    );
}

#[test]
fn attaching_after_login_repairs_from_the_attach() {
    let mut s = three_slots();
    area(&mut s, "1_1_town");
    s.reset_log_status();
    area(&mut s, "1_1_2");
    level_up(&mut s, "Bravo");
    assert_eq!((step(&s, 1), gems(&s, 1)), ("reward", 0));
}

#[test]
fn each_login_keeps_what_was_earned_before_it() {
    let mut s = three_slots();
    login(&mut s);
    area(&mut s, "1_1_town");
    area(&mut s, "1_1_2");
    login(&mut s);
    area(&mut s, "1_1_3");
    level_up(&mut s, "Bravo");
    assert_eq!((step(&s, 1), gems(&s, 1)), ("after", 1));
    assert_eq!(step(&s, 2), "last");
}

#[test]
fn resuming_a_paused_log_takes_a_new_copy_and_ignores_the_area_seen_before() {
    let mut s = three_slots();
    login(&mut s);
    area(&mut s, "1_1_town");
    area(&mut s, "1_1_2");
    // 멈춘 동안의 접속 줄은 읽지 않는다.
    pause_and_resume(&mut s);
    level_up(&mut s, "Bravo");
    assert_eq!((s.active_slot(), step(&s, 1), gems(&s, 1)), (2, "after", 1));
    assert_eq!((step(&s, 2), gems(&s, 2)), ("start", 0));
}

/// 로그 읽기를 멈췄다가 다시 켠다. 캐릭터는 그 지역에 그대로 있다.
fn pause_and_resume(session: &mut Session) {
    session.toggle_log_pause(Instant::now(), None);
    session.toggle_log_pause(Instant::now(), None);
}

fn next_step(session: &mut Session) {
    session.apply_action(
        Action {
            key: ActionKey::GuideNext,
            phase: ActionPhase::Short,
        },
        20_000,
    );
}

#[test]
fn a_reward_after_a_log_pause_uses_the_area_seen_before_it() {
    type Step = fn(&mut Session);
    let cases: [(&str, Step, Option<&str>, u8); 6] = [
        ("named", |_| {}, Some("Alpha"), 1),
        ("other slot", |_| {}, Some("Bravo"), 2),
        ("paused twice", pause_and_resume, None, 1),
        ("level up", |s| level_up(s, "Alpha"), None, 1),
        ("step", next_step, None, 1),
        (
            "gem",
            |s| s.set_acquired(&FIREBALL.into(), true).unwrap(),
            None,
            1,
        ),
    ];
    for (label, then, character, slot) in cases {
        let mut s = session_with(Game::Poe2, &[("Alpha", true), ("Bravo", true)]);
        area(&mut s, "G4_4_1");
        pause_and_resume(&mut s);
        then(&mut s);
        s.apply_log(
            &LogEvent::PermanentReward {
                character: character.map(str::to_owned),
                kind: RewardKind::MaximumMana,
                delta: 5,
                gained: true,
            },
            0,
        );
        assert_eq!(s.active_slot(), slot, "{label}");
        for n in 1..=2 {
            assert_eq!(
                s.slot_state(n).unwrap().permanent_bonuses.len(),
                usize::from(n == slot),
                "{label} slot {n}"
            );
        }
    }
}

#[test]
fn a_log_pause_forgets_neither_the_hideout_nor_the_start_instance() {
    let mut s = three_slots();
    area(&mut s, "HideoutSynthetic");
    pause_and_resume(&mut s);
    s.select_slot(2).unwrap();
    assert!(s.in_hideout());

    let mut s = three_slots();
    let start = LogEvent::AreaGenerated {
        area: "1_1_1".into(),
        level: 1,
        seed: Some(7),
    };
    s.apply_log(&start, 0);
    assert!(s.guide_paused());
    s.select_slot(1).unwrap();
    pause_and_resume(&mut s);
    next_step(&mut s);
    s.apply_log(&start, 0);
    assert!(!s.guide_paused(), "같은 인스턴스에 다시 들어왔다");
}

#[test]
fn naming_the_own_character_keeps_its_progress() {
    let mut s = three_slots();
    login(&mut s);
    area(&mut s, "1_1_town");
    area(&mut s, "1_1_2");
    level_up(&mut s, "Alpha");
    level_up(&mut s, "Bravo");
    assert_eq!((s.active_slot(), step(&s, 1), gems(&s, 1)), (2, "after", 1));
}

#[test]
fn a_guide_key_that_moves_nothing_keeps_the_copy() {
    use ActionKey::{GuideNext, GuidePrev};
    use ActionPhase::{Long, Short};

    for (path, key, phase, notice) in [
        (["1_1_town", "1_1_2"], GuideNext, Long, Some("no-target")),
        (["1_1_town", "1_1_3"], GuideNext, Short, Some("end-reached")),
        (["act2", "act3"], GuidePrev, Short, Some("start-reached")),
        (["act2", "act3"], GuidePrev, Long, None),
    ] {
        let mut s = three_slots();
        login(&mut s);
        let before = s.active_state().clone();
        for id in path {
            area(&mut s, id);
        }
        assert_ne!(s.active_state(), &before, "{notice:?}");
        s.apply_action(Action { key, phase }, 20_000);
        let notices = s.take_notices();
        assert!(
            notice.is_none_or(|key| notices.iter().any(|n| n.key == key)),
            "{notice:?}"
        );

        level_up(&mut s, "Bravo");
        assert_eq!(s.active_slot(), 2, "{notice:?}");
        assert_eq!(s.slot_state(1), Some(&before), "{notice:?}");
    }
}

#[test]
fn turning_the_guide_back_on_still_asks_for_the_slot() {
    let mut s = three_slots();
    area(&mut s, "1_1_town");
    let before = s.active_state().clone();
    area(&mut s, "1_1_1");
    assert!(s.take_slot_select_request());
    s.disable_guide();
    area(&mut s, "1_1_town");

    s.enable_guide(s.guide.clone()).unwrap();
    assert!(s.take_slot_select_request());
    area(&mut s, "1_1_2");
    assert_eq!(s.active_state(), &before);

    s.select_slot(1).unwrap();
    area(&mut s, "1_1_2");
    assert_eq!((step(&s, 1), gems(&s, 1)), ("after", 1));
}

#[test]
fn a_manual_edit_drops_the_copy() {
    type Edit = fn(&mut Session);
    let edits: [(&str, Edit); 6] = [
        ("step", next_step),
        ("gem", |s| s.set_acquired(&FIREBALL.into(), true).unwrap()),
        ("purchase", |s| s.toggle_purchase(&FIREBALL.into()).unwrap()),
        ("timer", |s| {
            assert!(s.toggle_campaign_timer(|| "synthetic".into()).unwrap())
        }),
        ("timer reset", |s| {
            assert!(s.reset_campaign_timer(s.view_generation()).unwrap())
        }),
        ("conditions", |s| {
            s.set_conditions(Conditions {
                league_start: !s.active_state().conditions.league_start,
                ..s.active_state().conditions
            })
            .unwrap()
        }),
    ];
    for (label, edit) in edits {
        let mut s = three_slots();
        area(&mut s, "1_1_town");
        login(&mut s);
        area(&mut s, "1_1_2");
        edit(&mut s);
        let edited = s.active_state().clone();
        level_up(&mut s, "Bravo");
        let kept = s.slot_state(1).unwrap();
        assert_eq!(s.active_slot(), 2, "{label}");
        assert_eq!(kept.progress, edited.progress, "{label}");
        assert_eq!(kept.acquired, edited.acquired, "{label}");
        assert_eq!(
            kept.campaign_timer.has_started(),
            edited.campaign_timer.has_started(),
            "{label}"
        );
    }

    let mut s = session_with(Game::Poe2, &[("Alpha", true), ("Bravo", true)]);
    login(&mut s);
    s.set_permanent_bonus("navali", true).unwrap();
    level_up(&mut s, "Bravo");
    assert_eq!(s.slot_state(1).unwrap().permanent_bonuses.len(), 1);
}

#[test]
fn a_manual_slot_change_drops_the_copy() {
    let mut s = three_slots();
    login(&mut s);
    area(&mut s, "1_1_town");
    s.select_slot(3).unwrap();
    s.select_slot(1).unwrap();
    level_up(&mut s, "Bravo");
    assert_eq!((s.active_slot(), step(&s, 1)), (2, "reward"));
}

#[test]
fn automatic_switch_keeps_the_current_area_when_tracking_paused_mid_login() {
    let mut s = three_slots();
    login(&mut s);
    area(&mut s, "1_1_town");
    area(&mut s, "1_1_1");
    assert!(s.guide_paused());
    level_up(&mut s, "Bravo");
    assert_eq!(s.active_slot(), 2);
    assert_eq!(s.last_area().map(AreaId::as_str), Some("1_1_1"));
}

#[test]
fn a_guide_paused_in_the_start_area_resumes_on_the_right_slot() {
    let mut s = three_slots();
    login(&mut s);
    area(&mut s, "1_1_1");
    assert!(s.guide_paused());
    let before = s.slot_state(1).unwrap().clone();
    level_up(&mut s, "Bravo");
    assert!(!s.guide_paused());
    assert_eq!(s.active_slot(), 2);
    assert_eq!(s.slot_state(1), Some(&before));
    area(&mut s, "1_1_town");
    assert_eq!(step(&s, 2), "reward");
}

#[test]
fn a_read_only_slot_is_followed_but_never_saved() {
    let mut s = session_with(Game::Poe1, &[("Alpha", true), ("Bravo", false)]);
    login(&mut s);
    area(&mut s, "1_1_town");
    level_up(&mut s, "Bravo");
    assert_eq!((s.active_slot(), step(&s, 1)), (2, "start"));
    assert_eq!(step(&s, 2), "reward");
    area(&mut s, "MapDunes");
    assert!(s.guide_hidden_by_area());
    assert!(!s.active_state().area_hides_guide);
    assert!(!s.bank.current().dirty);
    let saved: Vec<_> = s.take_slot_saves().iter().map(|save| save.slot).collect();
    assert_eq!(saved, [1]);
}

#[test]
fn read_only_level_up_leaves_character_and_league_untouched() {
    for name in ["", "Alpha"] {
        let mut s = session_with(Game::Poe1, &[(name, false)]);
        s.apply_start_patch(Some("3.27.1.3"));
        level_up(&mut s, "Alpha");
        assert_eq!(s.seen_characters(), ["Alpha"]);
        assert_eq!(s.search_context().level, Some(7));
        assert_eq!(s.active_state().character_name, name);
        assert_eq!(s.active_state().last_league, None);
        assert!(!s.bank.current().dirty);
        assert!(s.take_slot_saves().is_empty());
        assert!(s.final_slot_saves().is_empty());
    }
}

#[test]
fn read_only_follow_leaves_rewards_for_the_writable_login_target() {
    let mut s = session_with(Game::Poe1, &[("Alpha", false), ("Bravo", true)]);
    area(&mut s, "1_1_town");
    area(&mut s, "1_1_2");
    assert_eq!(step(&s, 1), "after");
    assert_eq!(s.area_for_layout(), Some(&"1_1_2".into()));
    assert!(s.active_state().acquired.is_empty());
    assert!(s.active_state().claimed_rewards.is_empty());
    assert!(!s.bank.current().dirty);

    level_up(&mut s, "Bravo");
    assert_eq!(step(&s, 1), "start");
    assert!(!s.bank.get(1).unwrap().dirty);
    assert_eq!((step(&s, 2), gems(&s, 2)), ("after", 1));
    let saved: Vec<_> = s.take_slot_saves().iter().map(|save| save.slot).collect();
    assert_eq!(saved, [2]);
}

#[test]
fn read_only_campaign_does_not_advance_or_queue_a_run() {
    let mut s = three_slots();
    assert!(s.toggle_campaign_timer(|| "synthetic".into()).unwrap());
    s.take_slot_saves();
    s.bank.current_mut().writable = false;
    let before = s.active_state().campaign_timer.clone();
    run_timer(&mut s, 61);
    for act in 2..=11 {
        area(&mut s, &format!("act{act}"));
    }
    s.stop_campaign_timer();
    assert_eq!(s.active_state().campaign_timer, before);
    assert!(!s.bank.current().dirty);
    assert!(s.take_campaign_runs().is_empty());
}

#[test]
fn two_switches_in_a_row_repair_each_slot_from_its_own_login() {
    let mut s = three_slots();
    login(&mut s);
    area(&mut s, "1_1_town");
    level_up(&mut s, "Bravo");
    assert_eq!((step(&s, 1), step(&s, 2)), ("start", "reward"));

    // 접속 줄 없이 이어지면 되돌릴 사본이 없다.
    area(&mut s, "1_1_2");
    level_up(&mut s, "Charlie");
    assert_eq!((s.active_slot(), step(&s, 2)), (3, "after"));

    login(&mut s);
    area(&mut s, "1_1_3");
    level_up(&mut s, "Alpha");
    assert_eq!(s.active_slot(), 1);
    assert_eq!(
        (step(&s, 1), step(&s, 2), step(&s, 3)),
        ("last", "after", "after")
    );
}

#[test]
fn deleting_the_active_slot_after_login_protects_the_next_slot() {
    for area_before_delete in [false, true] {
        let mut s = three_slots();
        login(&mut s);
        if area_before_delete {
            area(&mut s, "1_1_town");
        }
        let before = s.slot_state(2).unwrap().clone();
        s.delete_slot(1).unwrap();
        assert_eq!(s.active_slot(), 2);
        if !area_before_delete {
            area(&mut s, "1_1_town");
            area(&mut s, "1_1_2");
            assert_eq!((step(&s, 2), gems(&s, 2)), ("after", 1));
        }
        level_up(&mut s, "Charlie");
        assert_eq!(s.active_slot(), 3);
        assert_eq!(s.slot_state(2), Some(&before));
        let reached = if area_before_delete {
            "reward"
        } else {
            "after"
        };
        assert_eq!(step(&s, 3), reached, "접속한 뒤 들어간 지역은 이어진다");
    }
}

fn import(session: &mut Session, bandit: &str, gem: &str) -> bool {
    let raw = format!(
        r#"<PathOfBuilding><Build className="Shadow" bandit="{bandit}"/><Skills activeSkillSet="9"><SkillSet id="9"><Skill><Gem nameSpec="{gem}"/></Skill></SkillSet></Skills></PathOfBuilding>"#
    );
    let imported = ImportedPob::parse(raw, session.pack()).unwrap();
    let token = session.begin_import(ImportTarget::Current).unwrap();
    session.finish_import(token, Ok(imported), "fixture")
}

#[test]
fn reimport_must_leave_the_login_copy_restorable() {
    let (pack, mut guide, state) = fixture(Game::Poe1);
    let pages = &mut guide.files[0].sections[0].pages;
    pages.retain(|page| matches!(page.steps[0].id.as_str(), "reward" | "after"));
    pages[0].steps[0].optional = true;
    let mut files = reward_slots(state, true);
    let alpha = files[&1].value.clone();
    let bank = SlotBank::new(files.clone(), 1, &pack, &guide).unwrap();
    let mut s = Session::new(pack.clone(), guide.clone(), bank, &Settings::default()).unwrap();
    login(&mut s);
    area(&mut s, "1_1_town");
    let imported = import(&mut s, "Alira", "Fireball");
    level_up(&mut s, "Bravo");
    assert_eq!(s.active_slot(), 2);
    apply_final_saves(&mut s, &mut files);
    let bank = SlotBank::new(files.clone(), 2, &pack, &guide).unwrap();
    assert!(!imported);
    assert_eq!(files[&1].value, alpha);

    let mut s = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    s.select_slot(1).unwrap();
    login(&mut s);
    area(&mut s, "1_1_town");
    s.disable_guide();
    assert!(import(&mut s, "Alira", "Fireball"));
    assert!(s.enable_guide(s.guide.clone()).is_err());
    assert!(!s.guide_enabled());
    s.select_slot(1).unwrap();
    s.enable_guide(s.guide.clone()).unwrap();
    assert!(import(&mut s, "Alira", "Fireball"));
    assert!(s.displayed().lines.is_empty());
}

/// 되돌린 슬롯은 다시 접속하지 않고, 곧 사본 없이, 같은 PoB를 불러온 슬롯과 같다.
#[test]
fn reimporting_after_login_keeps_the_import_and_repairs_the_rest() {
    for earned in [&[][..], &["1_1_town", "1_1_2"]] {
        for (bandit, gem) in [("None", "Fireball"), ("Alira", "Cleave")] {
            let label = format!("{earned:?} {bandit} {gem}");
            let [mixed, clean] = [true, false].map(|mix| {
                let mut s = three_slots();
                assert!(s.toggle_campaign_timer(|| "synthetic".into()).unwrap());
                for id in earned {
                    area(&mut s, id);
                }
                level_up(&mut s, "Alpha");
                assert!(s.login.is_none());
                if mix {
                    login(&mut s);
                    run_timer(&mut s, 5);
                    for id in ["1_1_town", "1_1_2", "1_1_3"] {
                        area(&mut s, id);
                    }
                    assert_eq!((step(&s, 1), gems(&s, 1)), ("last", 1), "{label}");
                }
                assert!(import(&mut s, bandit, gem));
                level_up(&mut s, "Bravo");
                assert_eq!(s.active_slot(), 2, "{label}");
                s
            });
            assert_eq!(mixed.slot_state(1), clean.slot_state(1), "{label}");
            let [plan, expected] =
                [&mixed, &clean].map(|s| s.bank.get(1).unwrap().build.as_ref().unwrap());
            assert_eq!(plan, expected, "{label}");
            let state = mixed.slot_state(1).unwrap();
            assert!(state.pob.as_ref().unwrap().raw.contains(gem), "{label}");
            assert_eq!(format!("{:?}", state.conditions.bandit), bandit, "{label}");
            assert_eq!(step(&mixed, 2), "last", "{label}");
        }
    }
}

/// 1번 슬롯의 타이머가 마지막 막까지 간 뒤 다시 접속해 엔드게임 지역에 들어간다.
fn finish_campaign_after_login() -> Session {
    let mut s = three_slots();
    assert!(s.toggle_campaign_timer(|| "synthetic".into()).unwrap());
    run_timer(&mut s, 5);
    for act in 2..=10 {
        area(&mut s, &format!("act{act}"));
    }
    login(&mut s);
    area(&mut s, "act11");
    assert!(!s.campaign_timer_running());
    s
}

#[test]
fn a_finished_campaign_is_announced_once_its_slot_is_settled() {
    for (name, expected) in [
        ("Bravo", None),
        ("Alpha", Some("10막 완료 | 0:05 | 새 최고 기록")),
    ] {
        let mut s = finish_campaign_after_login();
        let finish = |s: &mut Session| -> Vec<String> {
            let texts = s.take_notices().into_iter().map(|notice| notice.text);
            texts.filter(|text| text.starts_with("10막 완료")).collect()
        };
        assert!(finish(&mut s).is_empty());
        level_up(&mut s, name);
        assert!(finish(&mut s).iter().eq(expected.iter()), "{name}");
    }
}

#[test]
fn another_characters_endgame_area_records_no_campaign_run() {
    let mut s = finish_campaign_after_login();
    assert_eq!(s.take_campaign_runs().len(), 0);
    level_up(&mut s, "Bravo");
    assert_eq!(s.active_slot(), 2);
    s.final_slot_saves();
    assert_eq!(s.take_campaign_runs().len(), 0);
    assert_eq!(s.campaign_best, None);
}

#[test]
fn a_finished_campaign_is_recorded_once_its_slot_is_settled() {
    type Settle = fn(&mut Session);
    let settles: [(&str, Settle); 7] = [
        ("named", |s| level_up(s, "Alpha")),
        ("next login", login),
        ("slot picked", |s| s.select_slot(2).unwrap()),
        ("same slot picked", |s| s.select_slot(1).unwrap()),
        ("slot deleted", |s| s.delete_slot(1).unwrap()),
        ("timer reset", |s| {
            assert!(s.reset_campaign_timer(s.view_generation()).unwrap())
        }),
        ("quit", |s| {
            s.final_slot_saves();
        }),
    ];
    for (label, settle) in settles {
        let mut s = finish_campaign_after_login();
        settle(&mut s);
        assert_eq!(s.take_campaign_runs().len(), 1, "{label}");
        assert_eq!(s.campaign_best, Some(vec![5; 10]), "{label}");
        level_up(&mut s, "Charlie");
        assert_eq!(s.take_campaign_runs().len(), 0, "{label}");
    }
}

#[test]
fn a_restart_between_login_and_switch_never_mixes_the_slots() {
    let mut s = three_slots();
    login(&mut s);
    area(&mut s, "1_1_town");
    let mut s = restart(&mut s);
    area(&mut s, "1_1_2");
    level_up(&mut s, "Bravo");
    assert_eq!((step(&s, 1), gems(&s, 1)), ("reward", 0));
    assert_eq!((step(&s, 2), gems(&s, 2)), ("after", 1));

    // 전환 직후에 끝나도 두 슬롯은 그대로 이어진다.
    let s = restart(&mut s);
    assert_eq!(s.active_slot(), 2);
    assert_eq!((step(&s, 1), step(&s, 2)), ("reward", "after"));
}

#[test]
fn switched_off_shows_the_notice_as_before() {
    let mut s = three_slots();
    s.set_slot_switch(false);
    login(&mut s);
    area(&mut s, "1_1_town");
    level_up(&mut s, "Bravo");
    assert_eq!((s.active_slot(), step(&s, 1)), (1, "reward"));
    assert!(
        s.take_notices()
            .iter()
            .any(|notice| notice.key == "different-character")
    );
}

#[test]
fn a_tracked_name_belongs_to_one_slot() {
    let mut s = three_slots();
    let error = s.track_character(1, " Bravo ").unwrap_err();
    assert_eq!(error.text, "2번 슬롯에서 추적 중");
    assert_eq!(s.active_state().character_name, "Alpha");

    s.track_character(1, "").unwrap();
    s.set_slot_switch(false);
    area(&mut s, "1_1_1");
    level_up(&mut s, "Bravo");
    assert!(s.active_state().character_name.is_empty());
    level_up(&mut s, "Delta");
    assert_eq!(s.active_state().character_name, "Delta");
    assert_eq!(s.seen_characters(), ["Delta", "Bravo"]);
    level_up(&mut s, "Bravo");
    assert_eq!(s.seen_characters(), ["Bravo", "Delta"]);
}

#[test]
fn two_slots_with_the_same_old_name_do_not_switch() {
    let mut s = session_with(
        Game::Poe1,
        &[("Alpha", true), ("Bravo", true), ("Bravo", true)],
    );
    level_up(&mut s, "Bravo");
    assert_eq!(s.active_slot(), 1);
}

#[test]
fn a_read_only_slot_cannot_track_another_character() {
    let mut s = session_with(Game::Poe1, &[("Alpha", false)]);
    assert!(s.track_character(1, "Delta").is_err());
    assert_eq!(s.active_state().character_name, "Alpha");
}
