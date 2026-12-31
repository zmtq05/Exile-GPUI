use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use exile_app::{
    session::{NoticeLevel, Session, UiNotice},
    slots::SlotBank,
};
use exile_core::{
    datapack::DataPack,
    guide::{Guide, Icon, Page, Span, SpanKind, guide_files_in, read_guide_files},
    ids::{AreaId, StepId},
    input::{Action, ActionKey, ActionPhase},
    log::LogEvent,
    progress::StepPos,
    settings::Settings,
    state::{Loaded, SlotState, store::load_or_default},
};

use exile_platform::log_reader::LogStatus;
fn text(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

fn fixtures() -> (Arc<DataPack>, Guide) {
    static FIXTURES: OnceLock<(Arc<DataPack>, Guide)> = OnceLock::new();
    FIXTURES
        .get_or_init(|| {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
            let mut pack =
                DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap();
            pack.meta.patch = "3.29.3.4".into();
            let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
            (Arc::new(pack), guide)
        })
        .clone()
}

fn generated(area: impl Into<AreaId>, level: u32) -> LogEvent {
    LogEvent::AreaGenerated {
        level,
        area: area.into(),
        seed: None,
    }
}

fn new_session(
    pack: Arc<DataPack>,
    guide: Guide,
    slot: SlotState,
    writable: bool,
    settings: &Settings,
) -> Result<Session, UiNotice> {
    let bank = SlotBank::new(
        BTreeMap::from([(
            1,
            Loaded {
                value: slot,
                writable,
                notices: Vec::new(),
            },
        )]),
        1,
        &pack,
        &guide,
    )
    .map_err(|text| UiNotice::new("empty-guide", text, NoticeLevel::Error))?;
    Session::new(pack, guide, bank, settings)
}

fn session(writable: bool) -> Session {
    let (pack, guide) = fixtures();
    new_session(
        pack,
        guide,
        SlotState::default(),
        writable,
        &Settings::default(),
    )
    .unwrap()
}

fn action(s: &mut Session, key: ActionKey, phase: ActionPhase) {
    s.apply_action(Action { key, phase }, 100);
}

#[test]
fn n_short_actions_move_n_pages() {
    let mut s = session(true);
    for _ in 0..7 {
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    }
    assert_eq!(s.displayed().step_id, "a1-012");
    assert_eq!(s.max_and_display(), ("a1-012".into(), "a1-012".into()));
}

#[test]
fn page_progress_restarts_per_act_and_updates_after_reload() {
    let mut s = session(true);
    let progress = |s: &Session| {
        let step = s.displayed();
        (step.act, step.page_index, step.page_count)
    };
    assert_eq!(progress(&s), (1, 0, 9));
    for _ in 0..8 {
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    }
    assert_eq!(progress(&s), (1, 8, 9));
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(progress(&s), (2, 0, 3));
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(progress(&s), (2, 1, 3));

    let (_, mut guide) = fixtures();
    guide.files[1].sections[0].pages.pop();
    s.reload_guide(guide).unwrap();
    assert_eq!(progress(&s), (2, 1, 2));
}

#[test]
fn long_actions() {
    let mut s = session(true);
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Long);
    assert_eq!(s.displayed().step_id, "a1-001");
    action(&mut s, ActionKey::GuideNext, ActionPhase::Long);
    assert_eq!(s.displayed().step_id, "a1-001");
    assert_eq!(s.take_notices().len(), 1);
}

#[test]
fn long_next_uses_the_observed_area_in_a_new_slot() {
    let mut s = session(true);
    s.apply_log(&generated("1_1_town", 1), 0);
    s.add_slot().unwrap();
    assert_eq!(s.displayed().step_id, "a1-001");

    action(&mut s, ActionKey::GuideNext, ActionPhase::Long);
    assert_eq!(s.displayed().step_id, "a1-003");
    assert_eq!(s.last_area(), None);
    assert!(s.take_notices().iter().all(|n| n.key != "no-target"));
}

#[test]
fn area_event_moves() {
    let mut s = session(true);
    s.apply_log(&generated("1_1_town", 1), 3000);
    assert_eq!(s.max_and_display(), ("a1-003".into(), "a1-003".into()));
    s.apply_log(&generated("1_1_2", 3), 3001);
    assert_eq!(s.max_and_display(), ("a1-007".into(), "a1-007".into()));
}

#[test]
fn patch_warnings() {
    let mut s = session(true);
    assert!(s.guide_warning().is_none());
    s.apply_start_patch(Some("3.29.3.4"));
    assert!(s.guide_warning().is_none());
    assert!(s.take_notices().is_empty());
    let hotfix = LogEvent::WebRoot {
        patch: "3.29.3.1.4".into(),
    };
    s.apply_log(&hotfix, 0);
    assert!(s.guide_warning().is_none());
    assert!(s.take_notices().is_empty());
    s.apply_log(
        &LogEvent::WebRoot {
            patch: "3.28.0".into(),
        },
        0,
    );
    assert_eq!(s.guide_warning().as_deref(), Some("다른 리그 팩"));
}

#[test]
fn log_health_warning_takes_precedence_until_the_reader_recovers() {
    let mut s = session(true);
    s.apply_start_patch(Some("3.28.0"));
    assert_eq!(s.guide_warning().as_deref(), Some("다른 리그 팩"));
    let path = PathBuf::from("synthetic.log");
    for (kind, label) in [
        (std::io::ErrorKind::NotFound, "파일 없음"),
        (std::io::ErrorKind::PermissionDenied, "읽기 오류"),
    ] {
        s.apply_log_status(LogStatus::Unreadable {
            path: path.clone(),
            kind,
            reason: "합성 오류".into(),
        });
        assert_eq!(s.log_status_label(), label);
        assert_eq!(
            s.guide_warning().as_deref(),
            Some("게임 로그를 읽지 못합니다. 설정 > 고급 설정 > 로그 파일을 확인하세요"),
        );
    }
    s.apply_log_status(LogStatus::Stale { path });
    assert_eq!(s.log_status_label(), "오래된 파일");
    assert_eq!(
        s.guide_warning().as_deref(),
        Some("게임 로그가 갱신되지 않습니다. 설정 > 고급 설정 > 로그 파일을 확인하세요"),
    );
    s.apply_log_status(LogStatus::Healthy);
    assert_eq!(s.log_status_label(), "정상");
    assert_eq!(s.guide_warning().as_deref(), Some("다른 리그 팩"));
    s.apply_start_patch(None);
    assert!(s.guide_warning().is_none());
}

#[test]
fn log_status_messages_omit_the_user_path_and_operating_system_error() {
    use std::cell::RefCell;

    thread_local! {
        static RECORDS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    struct Capture;
    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            RECORDS.with_borrow_mut(|records| records.push(record.args().to_string()));
        }
        fn flush(&self) {}
    }

    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    let mut s = session(true);
    RECORDS.with_borrow_mut(Vec::clear);
    let path = PathBuf::from("private-sentinel-dir").join("Client.txt");
    let reason = "private-sentinel-os-reason (os error 5)";
    for status in [
        LogStatus::Unreadable {
            path: path.clone(),
            kind: std::io::ErrorKind::PermissionDenied,
            reason: reason.into(),
        },
        LogStatus::Stale { path },
    ] {
        assert!(s.apply_log_status(status));
        let warning = s.guide_warning().unwrap();
        assert!(warning.contains("설정 > 고급 설정 > 로그 파일"));
        assert!(!warning.contains("private-sentinel-dir"));
        assert!(!warning.contains("private-sentinel-os-reason"));
    }
    RECORDS.with_borrow(|records| {
        assert_eq!(records.len(), 2);
        for message in records {
            assert!(message.contains("[paths] log_file"));
            assert!(!message.contains("private-sentinel-dir"));
            assert!(!message.contains("private-sentinel-os-reason"));
        }
    });
}

#[test]
fn level_up_sets_character_once() {
    let mut s = session(true);
    s.apply_log(
        &LogEvent::LevelUp {
            character: "가짜".into(),
            level: 2,
        },
        0,
    );
    let bytes = s.take_slot_saves().remove(0).bytes;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    std::fs::write(&path, bytes).unwrap();
    let saved = load_or_default::<SlotState>(&path);
    assert_eq!(saved.value.character_name, "가짜");
    assert_eq!(saved.value.last_level, Some(2));
    s.apply_log(
        &LogEvent::LevelUp {
            character: "가짜".into(),
            level: 3,
        },
        0,
    );
    std::fs::write(&path, s.take_slot_saves().remove(0).bytes).unwrap();
    let saved = load_or_default::<SlotState>(&path);
    assert_eq!(saved.value.character_name, "가짜");
    assert_eq!(saved.value.last_level, Some(3));
    s.apply_log(
        &LogEvent::LevelUp {
            character: "다른가짜".into(),
            level: 2,
        },
        0,
    );
    let notices = s.take_notices();
    assert_eq!(notices.len(), 1);
    assert!(!notices[0].text.contains("가짜"));
    assert!(s.take_slot_saves().is_empty());
}

#[test]
fn save_only_when_dirty_and_writable() {
    for writable in [true, false] {
        let mut s = session(writable);
        assert!(s.take_slot_saves().is_empty());
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        assert_eq!(!s.take_slot_saves().is_empty(), writable);
        assert!(s.take_slot_saves().is_empty());
    }
}

#[test]
fn displayed_page_groups_area_steps_with_korean_names() {
    let mut s = session(true);
    let page = s.displayed();
    let texts: Vec<_> = page.lines.iter().map(|line| text(&line.text)).collect();
    assert_eq!(
        texts,
        [
            "Kill 힐록 and head for the exit.",
            "Follow the beach to 라이온아이 초소."
        ]
    );
    assert_eq!(page.lines[1].sub.len(), 2);
    assert_eq!(page.area.as_deref(), Some("황혼의 해안"));
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "a1-003");
    assert_eq!(s.displayed().lines.len(), 3);
}

#[test]
fn relocates_saved_positions_before_use() {
    let (pack, guide) = fixtures();
    let missing = StepPos {
        step: StepId("removed".into()),
        act: 2,
    };
    let slot = SlotState {
        progress: exile_core::progress::Progress {
            max: missing.clone(),
            display: missing,
            last_area: None,
            last_manual_at: None,
        },
        ..SlotState::default()
    };
    let mut s = new_session(pack, guide, slot, true, &Settings::default()).unwrap();
    assert_eq!(s.displayed().step_id, "a2-001");
    assert_eq!(
        s.take_notices()[0].text,
        "가이드가 바뀌어 2막 처음으로 옮겼습니다"
    );
    assert!(!s.take_slot_saves().is_empty());
}

#[test]
fn detour_area_keeps_the_page_and_last_area_is_saved() {
    let mut s = session(true);
    let area = AreaId("unrelated".into());
    s.apply_log(&generated(area.clone(), 1), 3000);
    assert_eq!(s.max_and_display(), ("a1-001".into(), "a1-001".into()));
    assert_eq!(s.last_area(), Some(&area));
    assert!(s.take_notices().is_empty());
    assert!(!s.take_slot_saves().is_empty());
    s.apply_log(&generated("1_1_2", 3), 3001);
    assert_eq!(s.max_and_display(), ("a1-007".into(), "a1-007".into()));
}

#[test]
fn empty_guide_is_rejected_without_panicking() {
    let (pack, _) = fixtures();
    let result = std::panic::catch_unwind(|| {
        new_session(
            pack,
            Guide::new(Vec::new()),
            SlotState::default(),
            true,
            &Settings::default(),
        )
    });
    assert!(result.is_ok(), "empty visible view must not panic");
    assert!(result.unwrap().is_err());
}

#[test]
fn unrelated_actions_are_ignored_and_boundaries_notify() {
    let mut s = session(true);
    action(&mut s, ActionKey::GuideNext, ActionPhase::Press);
    action(&mut s, ActionKey::TreeNext, ActionPhase::Short);
    assert!(s.take_slot_saves().is_empty());
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Short);
    assert_eq!(s.take_notices().len(), 1);
    for _ in 0..30 {
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    }
    assert_eq!(s.displayed().step_id, "a2-004");
    assert!(!s.take_notices().is_empty());
}

#[test]
fn reload_replaces_text() {
    let mut s = session(true);
    let (_, mut guide) = fixtures();
    guide.files[0].sections[0].pages[0].steps[0].text = "다시 읽은 단계".into();
    s.reload_guide(guide).unwrap();
    assert_eq!(text(&s.displayed().lines[0].text), "다시 읽은 단계");
    assert!(s.take_slot_saves().is_empty());
}

#[test]
fn reload_with_removed_current_step_relocates() {
    let mut s = session(true);
    let (_, mut guide) = fixtures();
    guide.files[0].sections[0].pages[0].steps.remove(0);
    s.reload_guide(guide).unwrap();
    assert_eq!(s.displayed().step_id, "a1-002");
    assert_eq!(s.max_and_display(), ("a1-002".into(), "a1-002".into()));
    assert!(!s.take_slot_saves().is_empty());
}

#[test]
fn reload_with_no_visible_steps_keeps_old() {
    let mut s = session(true);
    let before = s.displayed();
    let (_, mut guide) = fixtures();
    for file in &mut guide.files {
        for section in &mut file.sections {
            for step in section.pages.iter_mut().flat_map(|page| &mut page.steps) {
                step.when.league_start = Some(!SlotState::default().conditions.league_start);
            }
        }
    }
    let error = s.reload_guide(guide).unwrap_err();
    assert_eq!(error.text, "현재 조건에 보이는 가이드 단계가 없습니다");
    assert_eq!(s.displayed(), before);
    assert!(s.take_slot_saves().is_empty());
}

#[test]
fn slot_v2_choices_and_raw_selection_survive_session_progress_save() {
    use exile_core::{
        ids::GemId,
        state::{GemChoice, PobRaw},
    };

    let (pack, guide) = fixtures();
    let mut slot = SlotState {
        pob: Some(PobRaw {
            raw: " synthetic-export\n ".into(),
            imported_at: "2026-11-17T00:00:00Z".into(),
        }),
        skill_set_selection: vec![false, false],
        ..SlotState::default()
    };
    slot.gem_choices
        .insert(GemId::from("Fireball"), GemChoice::Skip);
    slot.gem_choices
        .insert(GemId::from("Arc"), GemChoice::Act(10));
    let mut s = new_session(pack, guide, slot.clone(), true, &Settings::default()).unwrap();
    assert!(
        s.take_slot_saves().is_empty(),
        "opening a slot must not autosave"
    );
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    std::fs::write(&path, s.take_slot_saves().remove(0).bytes).unwrap();
    let saved = load_or_default::<SlotState>(&path);
    assert!(saved.writable);
    assert!(saved.notices.is_empty());
    assert_eq!(saved.value.format_version, 2);
    assert_eq!(saved.value.pob, slot.pob);
    assert_eq!(saved.value.skill_set_selection, slot.skill_set_selection);
    assert_eq!(saved.value.gem_choices, slot.gem_choices);
    assert!(saved.value.progress.has_position());
}

const FIREBALL: &str = "Metadata/Items/Gems/SkillGemFireball";
const FREEZING: &str = "Metadata/Items/Gems/SkillGemFreezingPulse";
const SURGE: &str = "Metadata/Items/Gems/SupportGemArcaneSurge";

fn acquisition_fixture() -> (Arc<DataPack>, Guide, SlotState) {
    use exile_core::{
        datapack::{Choice, Classes, VendorReward},
        state::PobRaw,
    };
    let (pack, mut guide) = fixtures();
    let mut pack = (*pack).clone();
    pack.quest_rewards
        .offers
        .retain(|id, _| id.as_str() == "a1q1");
    pack.quest_rewards
        .offers
        .get_mut(&"a1q1".into())
        .unwrap()
        .choices = vec![Choice {
        gem: FIREBALL.into(),
        classes: vec!["Metadata/Characters/DexInt/DexInt".into()],
    }];
    let vendor = pack.vendor.as_mut().unwrap();
    vendor.rewards = [FREEZING, SURGE]
        .into_iter()
        .map(|gem| VendorReward {
            gem: gem.into(),
            quest: "a1q1".into(),
            npc: "Metadata/NPC/Act1/Nessa".into(),
            act: 1,
            classes: Classes::All,
        })
        .collect();
    vendor.unresolved.clear();
    guide.files.truncate(1);
    guide.files[0].sections.truncate(1);
    let template = guide.files[0].sections[0].pages[0].steps[0].clone();
    guide.files[0].sections[0].pages = ["start", "reward", "after"]
        .into_iter()
        .zip(["1_1_1", "1_1_town", "1_1_2"])
        .enumerate()
        .map(|(i, (id, area))| {
            let mut step = template.clone();
            step.id = id.into();
            step.reward_offers = if i == 1 {
                vec!["a1q1".into()]
            } else {
                Vec::new()
            };
            step.optional = i == 1;
            step.sub = vec!["기존 도움말".into()];
            Page {
                area: area.into(),
                steps: vec![step],
            }
        })
        .collect();
    let slot = SlotState {
        pob: Some(PobRaw {
            raw: r#"<PathOfBuilding><Build className="Shadow"/><Skills activeSkillSet="9"><SkillSet id="9"><Skill><Gem nameSpec="Fireball"/><Gem nameSpec="Freezing Pulse"/><Gem nameSpec="Arcane Surge Support"/></Skill></SkillSet></Skills></PathOfBuilding>"#.into(),
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        ..SlotState::default()
    };
    (Arc::new(pack), guide, slot)
}

fn keep_only_reward(guide: &mut Guide) {
    guide.files[0].sections[0]
        .pages
        .retain(|page| page.steps[0].id.as_str() == "reward");
}

fn acquisition_session() -> Session {
    let (pack, guide, slot) = acquisition_fixture();
    new_session(pack, guide, slot, true, &Settings::default()).unwrap()
}

#[test]
fn reload_warns_once_when_the_active_build_hides_the_separator_page() {
    let (pack, mut guide, mut slot) = acquisition_fixture();
    let pages = &mut guide.files[0].sections[0].pages;
    pages[2].area = pages[0].area.clone();
    for index in [0, 2] {
        pages[index].steps[0].sub = vec!["help".into(); 4];
    }
    slot.skill_set_selection[0] = false;
    let mut s = new_session(
        Arc::clone(&pack),
        guide.clone(),
        slot,
        true,
        &Settings::default(),
    )
    .unwrap();
    let page_warnings = |s: &mut Session| {
        s.take_notices()
            .into_iter()
            .filter(|notice| notice.key == "guide-page-too-long")
            .collect::<Vec<_>>()
    };

    assert_eq!(page_warnings(&mut s).len(), 1);
    s.reload_guide(guide.clone()).unwrap();
    s.reload_guide(guide.clone()).unwrap();
    assert_eq!(s.displayed().lines.len(), 2);
    let warnings = page_warnings(&mut s);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].text.contains("10줄"));

    s.reload_guide(guide.clone()).unwrap();
    s.set_skill_selected(0, true).unwrap();
    assert_eq!(s.displayed().lines.len(), 1);
    assert!(page_warnings(&mut s).is_empty());

    s.set_skill_selected(0, false).unwrap();
    assert_eq!(s.displayed().lines.len(), 2);
    assert_eq!(page_warnings(&mut s).len(), 1);
    s.set_skill_selected(0, true).unwrap();
    assert_eq!(s.displayed().lines.len(), 1);
    assert!(page_warnings(&mut s).is_empty());

    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "reward");

    guide.files[0].sections[0].pages[0].steps[0].sub = vec!["help".into(); 8];
    assert!(
        exile_core::guide::check(&guide, &pack)
            .iter()
            .any(|diagnostic| diagnostic.kind == exile_core::DiagnosticKind::PageTooLong)
    );
    s.reload_guide(guide).unwrap();
    assert!(page_warnings(&mut s).is_empty());
}

#[test]
fn reload_accepts_an_exhausted_acquisition_view() {
    let (pack, mut guide, mut slot) = acquisition_fixture();
    slot.acquired = [FIREBALL, FREEZING, SURGE].map(Into::into).to_vec();
    let pos = StepPos {
        step: "after".into(),
        act: 1,
    };
    slot.progress = exile_core::progress::Progress {
        max: pos.clone(),
        display: pos,
        last_area: None,
        last_manual_at: None,
    };
    let mut s = new_session(pack, guide.clone(), slot, true, &Settings::default()).unwrap();
    assert!(!s.displayed().lines.is_empty());
    s.take_notices();
    keep_only_reward(&mut guide);

    s.reload_guide(guide).unwrap();

    assert!(s.displayed().lines.is_empty());
    assert_eq!(s.max_and_display(), ("after".into(), "after".into()));
    assert!(s.take_slot_saves().is_empty());
    assert!(s.take_notices().contains(&UiNotice::new(
        "acquire-update",
        "현재 조건에 보이는 가이드 단계가 없습니다",
        NoticeLevel::Error,
    )));
}

#[test]
fn exhausted_guide_cannot_keep_a_temporary_start_position() {
    let (pack, mut guide, mut slot) = acquisition_fixture();
    slot.acquired = [FIREBALL, FREEZING, SURGE].map(Into::into).to_vec();
    slot.progress.last_area = Some("1_1_town".into());
    let mut s = new_session(pack, guide.clone(), slot, true, &Settings::default()).unwrap();
    let before = s.displayed();
    keep_only_reward(&mut guide);
    assert!(s.reload_guide(guide.clone()).is_err());
    assert_eq!(s.displayed(), before);
    assert!(s.take_slot_saves().is_empty());

    s.apply_log(&generated("1_1_town", 1), 3000);
    s.reload_guide(guide).unwrap();
    assert!(s.displayed().lines.is_empty());
}

#[test]
fn repeated_visible_offer_shows_its_reward_only_once_on_the_page() {
    let (pack, mut guide, slot) = acquisition_fixture();
    let page = &mut guide.files[0].sections[0].pages[1];
    let mut second = page.steps[0].clone();
    second.id = "second".into();
    page.steps.push(second);
    let mut s = new_session(pack, guide, slot, true, &Settings::default()).unwrap();
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    let displayed = s.displayed();
    assert_eq!(
        displayed
            .lines
            .iter()
            .filter(|line| text(&line.text).contains("→ 화염구"))
            .count(),
        1
    );
}

#[test]
fn inline_rewards_and_single_purchase_marker_follow_the_anchor() {
    use exile_core::{datapack::GemColor, settings::Hotkey};
    let (mut pack, mut guide, slot) = acquisition_fixture();
    let pack_mut = Arc::make_mut(&mut pack);
    let offers = &mut pack_mut.quest_rewards.offers;
    let mut second = offers[&"a1q1".into()].clone();
    second.choices[0].gem = FREEZING.into();
    offers.insert("second".into(), second);
    pack_mut.gems.get_mut(&FIREBALL.into()).unwrap().color = GemColor::Int;
    pack_mut.gems.get_mut(&FREEZING.into()).unwrap().color = GemColor::Dex;
    let page = &mut guide.files[0].sections[0].pages[1];
    page.steps[0].reward_offers.push("second".into());
    page.steps[0].sub = vec!["참고: {boss}".into()];
    let mut extra = page.steps[0].clone();
    extra.id = "after-anchor".into();
    extra.reward_offers.clear();
    extra.text = "이동".into();
    page.steps.push(extra);
    let mut settings = Settings::default();
    settings.hotkeys.omni = Hotkey::parse("`").unwrap();
    let mut s = new_session(pack, guide, slot, true, &settings).unwrap();
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    let page = s.displayed();
    assert_eq!(page.step_id, "reward");
    assert_eq!(page.lines.len(), 3);
    let line = &page.lines[0];
    assert!(!line.skipped);
    assert_eq!(line.sub.len(), 1);
    assert_eq!(line.sub[0][0].kind, SpanKind::Plain);
    assert_eq!(line.sub[0][1].kind, SpanKind::Monster);
    assert!(text(&line.text).ends_with(" → 화염구, 동결 파동"));
    assert_eq!(
        line.text[line.text.len() - 3].kind,
        SpanKind::Gem(GemColor::Int)
    );
    assert_eq!(line.text.last().unwrap().kind, SpanKind::Gem(GemColor::Dex));
    let buy = &page.lines[1];
    assert_eq!(
        buy.text
            .iter()
            .map(|s| (s.kind, s.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (SpanKind::Icon(Icon::Buy), ""),
            (SpanKind::Buy, "젬 구매"),
            (SpanKind::HoldKey(settings.hotkeys.omni), "`"),
            (SpanKind::Muted, "길게")
        ]
    );
    assert_eq!(text(&page.lines[2].text), "이동");
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "after");
}

#[test]
fn purchase_marker_explains_when_to_release_multiple_modifiers() {
    let (pack, guide, slot) = acquisition_fixture();
    let mut settings = Settings::default();
    settings.hotkeys.omni = exile_core::settings::Hotkey::parse("Shift+Ctrl+NumAdd").unwrap();
    let mut s = new_session(pack, guide, slot, true, &settings).unwrap();
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    let page = s.displayed();
    let buy = &page.lines[1].text;
    assert_eq!(
        buy[2..]
            .iter()
            .map(|s| (s.kind, s.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (SpanKind::Key, "Ctrl+Shift+NumAdd"),
            (SpanKind::Muted, "누른 뒤"),
            (SpanKind::Key, "Ctrl+Shift"),
            (SpanKind::Muted, "만 바로 떼고"),
            (SpanKind::HoldKey(settings.hotkeys.omni), "NumAdd"),
            (SpanKind::Muted, "길게"),
        ]
    );
}

#[test]
fn purchase_line_does_not_change_page_or_lookahead_count() {
    let (pack, guide, slot) = acquisition_fixture();
    let mut settings = Settings::default();
    settings.progress.lookahead_steps = 2;
    let mut s = new_session(pack, guide, slot, true, &settings).unwrap();
    s.apply_log(&generated("1_1_2", 3), 3000);
    assert_eq!(s.max_and_display(), ("after".into(), "after".into()));
    assert_eq!(s.active_state().acquired, [FIREBALL.into()]);
    assert_eq!(
        s.active_plan().unwrap().vendor_targets(1),
        [FREEZING.into(), SURGE.into()]
    );
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "reward");
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "after");
}

fn reward_route(from: &str, last_area: Option<&str>) -> Session {
    let (mut pack, mut guide, mut slot) = acquisition_fixture();
    let pack_mut = Arc::make_mut(&mut pack);
    pack_mut.vendor.as_mut().unwrap().rewards.clear();
    let offers = &mut pack_mut.quest_rewards.offers;
    let first = offers[&"a1q1".into()].clone();
    for (offer_id, gem) in [("middle-offer", FREEZING), ("last-offer", SURGE)] {
        let mut offer = first.clone();
        offer.choices[0].gem = gem.into();
        offers.insert(offer_id.into(), offer);
    }
    let pages = &mut guide.files[0].sections[0].pages;
    pages[2].steps[0].optional = true;
    pages[2].steps[0].reward_offers.push("middle-offer".into());
    let mut last = pages[2].steps[0].clone();
    last.id = "last".into();
    last.reward_offers = vec!["last-offer".into()];
    pages.push(Page {
        area: "1_1_3".into(),
        steps: vec![last],
    });
    let pos = StepPos {
        step: from.into(),
        act: 1,
    };
    slot.progress = exile_core::progress::Progress {
        max: pos.clone(),
        display: pos,
        last_area: last_area.map(AreaId::from),
        last_manual_at: None,
    };
    let mut settings = Settings::default();
    settings.progress.lookahead_steps = 3;
    new_session(pack, guide, slot, true, &settings).unwrap()
}

#[test]
fn reward_navigation_rejects_only_the_superseded_import() {
    use exile_app::slots::{ImportTarget, ImportedPob};
    for automatic in [false, true] {
        let mut s = reward_route("reward", None);
        let current = s.begin_import(ImportTarget::Current).unwrap();
        let new = s.begin_import(ImportTarget::New).unwrap();
        let (pack, _, slot) = acquisition_fixture();
        let imported = || {
            let raw = slot.pob.as_ref().unwrap().raw.clone();
            ImportedPob::parse(raw, &pack).unwrap()
        };
        if automatic {
            s.apply_log(&generated("1_1_2", 4), 3000);
        } else {
            action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        }
        assert!(!s.finish_import(current, Ok(imported()), "synthetic"));
        assert!(s.finish_import(new, Ok(imported()), "synthetic"));
        assert_eq!(s.active_state().acquired, [FIREBALL.into()]);
        let save = s
            .take_slot_saves()
            .into_iter()
            .find(|save| save.slot == 1)
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot.json");
        std::fs::write(&path, save.bytes).unwrap();
        let saved = load_or_default::<SlotState>(&path).value;
        let (_, guide, _) = acquisition_fixture();
        let reopened = new_session(pack.clone(), guide, saved, true, &Settings::default()).unwrap();
        assert_eq!(reopened.active_state().acquired, [FIREBALL.into()]);
        let mut s = reward_route("start", None);
        let current = s.begin_import(ImportTarget::Current).unwrap();
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        assert!(s.finish_import(current, Ok(imported()), "synthetic"));
    }
}

#[test]
fn starter_gems_stay_out_of_purchase_without_losing_saved_records() {
    use exile_app::{omni::PasteState, paste::PasteOutcome};
    use exile_core::{regex::vendor_regex, state::GemChoice};

    let (mut pack, guide, mut slot) = acquisition_fixture();
    let raw = &mut slot.pob.as_mut().unwrap().raw;
    *raw = raw.replace(r#"className="Shadow""#, r#"className="Witch""#);
    slot.gem_choices.insert(FIREBALL.into(), GemChoice::Act(1));
    slot.acquired.push(SURGE.into());
    let rewards = &mut Arc::make_mut(&mut pack).vendor.as_mut().unwrap().rewards;
    let mut fireball = rewards[0].clone();
    fireball.gem = FIREBALL.into();
    rewards.push(fireball);
    let expected = vendor_regex(&[FREEZING.into()], &pack).unwrap();

    let mut session = new_session(pack, guide, slot.clone(), true, &Settings::default()).unwrap();
    let mut paste = PasteState::default();
    let request = paste.purchase(&session).unwrap();
    assert_eq!(request.text, expected[0]);
    let id = request.id;
    paste.complete(PasteOutcome::Done { id, restored: true }, &session, true);
    let [row] = paste.popup.as_ref().unwrap().rows.as_slice() else {
        panic!("only Freezing Pulse should appear in the purchase popup");
    };
    assert_eq!(row.gem.as_str(), FREEZING);

    action(&mut session, ActionKey::GuideNext, ActionPhase::Short);
    let saved = session.take_slot_saves().pop().unwrap();
    let mut original_records = session.active_state().clone();
    original_records.gem_choices = slot.gem_choices;
    original_records.acquired = slot.acquired;
    assert_eq!(
        saved.bytes,
        exile_core::state::to_json_bytes(&original_records)
    );
}

#[test]
fn disabled_guide_blocks_gem_purchase_in_town_and_hideout() {
    use exile_app::omni::PasteState;

    let (pack, guide, slot) = acquisition_fixture();
    let mut settings = Settings::default();
    settings.guide.enabled = false;
    let mut session = new_session(pack, guide, slot, true, &settings).unwrap();
    let mut paste = PasteState::default();
    for area in ["1_1_town", "HideoutFelled"] {
        session.apply_log(&generated(area, 1), 3000);
        assert!(matches!(paste.purchase(&session), Err(None)), "{area}");
        assert!(paste.pending_id().is_none());
        assert!(paste.popup.is_none());
        assert!(paste.wheel.is_none());
    }
}

#[test]
fn hideout_purchase_lists_every_remaining_build_gem_for_lilly() {
    use exile_app::{
        omni::{PasteState, ShownPurchase},
        paste::PasteOutcome,
    };
    use exile_core::regex::vendor_regex;

    let (mut pack, guide, slot) = acquisition_fixture();
    // Freezing Pulse is sold in a later act; Fireball is only a quest reward.
    let rewards = &mut Arc::make_mut(&mut pack).vendor.as_mut().unwrap().rewards;
    rewards
        .iter_mut()
        .find(|row| row.gem.as_str() == FREEZING)
        .unwrap()
        .act = 5;
    let settings = Settings::default();
    let mut session = new_session(pack.clone(), guide.clone(), slot, true, &settings).unwrap();
    let mut paste = PasteState::default();
    let town = paste.purchase(&session).unwrap();
    assert_eq!(town.text, vendor_regex(&[SURGE.into()], &pack).unwrap()[0]);

    session.apply_log(&generated("HideoutFelled", 1), 3000);
    let request = paste.purchase(&session).unwrap();
    assert_eq!(
        request.text,
        vendor_regex(&[FREEZING.into(), SURGE.into()], &pack).unwrap()[0]
    );
    // 은신처에서 앱만 다시 켜도 같은 목록이 나온다.
    let saved = serde_json::from_slice(&session.take_slot_saves()[0].bytes).unwrap();
    let reopened = new_session(pack.clone(), guide, saved, true, &settings).unwrap();
    assert_eq!(
        PasteState::default().purchase(&reopened).unwrap().text,
        request.text
    );
    let id = request.id;
    paste.complete(PasteOutcome::Done { id, restored: true }, &session, true);
    let popup = paste.popup.clone().unwrap();
    assert!(popup.lilly && !popup.auto_acquire());
    assert_eq!(popup.rows.len(), 2);
    // Showing the popup records nothing: only ticked rows count as bought.
    assert!(
        !paste
            .popup_shown(
                &mut session,
                ShownPurchase::present(id, || true, |visible| visible).unwrap(),
            )
            .unwrap()
    );
    assert!(session.active_state().acquired.is_empty());
    for i in 0..2 {
        assert!(paste.toggle(&mut session, id, i).unwrap());
    }
    let acquired = &session.active_state().acquired;
    assert!(acquired.contains(&FREEZING.into()) && acquired.contains(&SURGE.into()));
    let notice = paste.purchase(&session).err().flatten().unwrap();
    assert_eq!(notice.text, "릴리에게 살 젬이 없습니다");
}

#[test]
fn hideout_lilly_list_over_several_regex_pages_marks_nothing_on_show() {
    use exile_app::{
        omni::{PasteState, ShownPurchase},
        paste::PasteOutcome,
    };
    use exile_core::{
        datapack::{GemEntry, NameEntry, VendorReward},
        regex::vendor_regex,
    };

    let (mut pack, guide, mut slot) = acquisition_fixture();
    let data = Arc::make_mut(&mut pack);
    let template = data.vendor.as_ref().unwrap().rewards[0].clone();
    let mut gems = String::new();
    for i in 0..40 {
        let id = format!("Metadata/Items/Gems/SkillGemLongLillyName{i:02}");
        let en = format!("Long Lilly Test Gem Name Number {i:02}");
        data.names.gems.insert(
            id.as_str().into(),
            NameEntry {
                en: en.clone(),
                ko: format!("릴리 시험 젬 {i:02}"),
            },
        );
        let mut entry: GemEntry = data.gems.values().next().unwrap().clone();
        entry.support = false;
        entry.vaal = false;
        data.gems.insert(id.as_str().into(), entry);
        data.vendor.as_mut().unwrap().rewards.push(VendorReward {
            gem: id.as_str().into(),
            ..template.clone()
        });
        gems.push_str(&format!(r#"<Gem nameSpec="{en}" gemId="{id}"/>"#));
    }
    let raw = &mut slot.pob.as_mut().unwrap().raw;
    *raw = raw.replace("</Skill>", &format!("{gems}</Skill>"));
    let mut session = new_session(pack.clone(), guide, slot, true, &Settings::default()).unwrap();
    session.apply_log(&generated("HideoutFelled", 1), 3000);
    let targets = session.active_plan().unwrap().lilly_targets(&pack);
    let pages = vendor_regex(&targets, &pack).unwrap();
    assert!(
        pages.len() > 1,
        "the build list should need several regex pages"
    );
    let mut paste = PasteState::default();
    let request = paste.purchase(&session).unwrap();
    assert_eq!(request.text, pages[0]);
    let id = request.id;
    paste.complete(PasteOutcome::Done { id, restored: true }, &session, true);
    assert!(paste.popup.as_ref().unwrap().rows.len() > 40);
    paste
        .popup_shown(
            &mut session,
            ShownPurchase::present(id, || true, |visible| visible).unwrap(),
        )
        .unwrap();
    assert!(session.active_state().acquired.is_empty());
}

#[test]
fn final_purchase_before_first_area_can_reopen_the_saved_slot() {
    use exile_app::{
        omni::{PasteState, ShownPurchase},
        paste::PasteOutcome,
    };
    let (pack, mut guide, mut slot) = acquisition_fixture();
    keep_only_reward(&mut guide);
    slot.acquired = vec![FIREBALL.into(), FREEZING.into()];
    slot.progress.last_area = Some("1_1_town".into());
    let settings = Settings::default();
    let mut s = new_session(pack.clone(), guide.clone(), slot, true, &settings).unwrap();
    let mut paste = PasteState::default();
    let id = paste.purchase(&s).unwrap().id;
    paste.complete(PasteOutcome::Done { id, restored: true }, &s, true);
    let popup = paste.popup.as_ref().unwrap();
    assert_eq!(popup.rows.len(), 1);
    assert_eq!(popup.rows[0].gem.as_str(), SURGE);
    let shown = ShownPurchase::present(id, || true, |visible| visible).unwrap();
    assert!(!paste.popup_shown(&mut s, shown).unwrap());
    assert!(paste.toggle(&mut s, id, 0).unwrap());
    let saved = serde_json::from_slice(&s.take_slot_saves()[0].bytes).unwrap();
    let reopened = new_session(pack, guide, saved, true, &settings).unwrap();
    assert!(reopened.active_state().acquired.contains(&SURGE.into()));
    assert!(reopened.displayed().lines.is_empty());
}

#[test]
fn final_purchase_persists_even_when_it_hides_the_whole_guide() {
    use exile_app::{
        omni::{PasteState, ShownPurchase},
        paste::PasteOutcome,
    };
    for act in [1, 2] {
        let (mut pack, mut guide, slot) = acquisition_fixture();
        let data = Arc::make_mut(&mut pack);
        data.quest_rewards
            .offers
            .values_mut()
            .next()
            .unwrap()
            .choices
            .clear();
        for reward in &mut data.vendor.as_mut().unwrap().rewards {
            reward.act = act;
        }
        let file = &mut guide.files[0];
        file.meta.act = act;
        file.sections[0].pages.retain(|page| page.steps[0].optional);
        let mut session = new_session(
            pack.clone(),
            guide.clone(),
            slot,
            true,
            &Settings::default(),
        )
        .unwrap();
        let mut paste = PasteState::default();
        let id = paste.purchase(&session).unwrap().id;
        paste.complete(PasteOutcome::Done { id, restored: true }, &session, true);
        paste
            .popup_shown(
                &mut session,
                ShownPurchase::present(id, || true, |visible| visible).unwrap(),
            )
            .unwrap();
        if act == 1 {
            for i in 0..2 {
                assert!(paste.toggle(&mut session, id, i).unwrap());
            }
        }
        assert!(session.displayed().lines.is_empty());
        assert_eq!(session.active_state().acquired.len(), 2);
        let save = session.take_slot_saves().pop().unwrap();
        assert_eq!(
            save.bytes,
            exile_core::state::to_json_bytes(session.active_state())
        );
        let reopened = new_session(
            pack,
            guide,
            session.active_state().clone(),
            true,
            &Settings::default(),
        )
        .unwrap();
        assert!(reopened.displayed().lines.is_empty());
    }
}

#[test]
fn forward_move_marks_only_departed_rewards() {
    let mut s = reward_route("start", None);
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "reward");
    assert!(s.active_state().acquired.is_empty());
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.max_and_display(), ("after".into(), "after".into()));
    assert_eq!(s.active_state().acquired, [FIREBALL.into()]);
    assert!(s.active_plan().unwrap().gems[&FIREBALL.into()].acquired);
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Short);
    assert_eq!(
        s.displayed().step_id,
        "start",
        "departed optional reward is now hidden"
    );
    assert_eq!(s.active_state().acquired, [FIREBALL.into()]);

    for automatic in [false, true] {
        let mut s = reward_route("reward", (!automatic).then_some("1_1_3"));
        if automatic {
            s.apply_log(&generated("1_1_3", 4), 3000);
        } else {
            action(&mut s, ActionKey::GuideNext, ActionPhase::Long);
        }
        assert_eq!(s.max_and_display(), ("last".into(), "last".into()));
        assert_eq!(
            s.active_state().acquired,
            [FIREBALL.into(), FREEZING.into()]
        );
        let plan = s.active_plan().unwrap();
        assert!(plan.gems[&FIREBALL.into()].acquired);
        assert!(plan.gems[&FREEZING.into()].acquired);
        assert!(!plan.gems[&SURGE.into()].acquired);

        let mut saves = s.take_slot_saves();
        assert_eq!(saves.len(), 1);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot.json");
        std::fs::write(&path, saves.remove(0).bytes).unwrap();
        let saved = load_or_default::<SlotState>(&path).value;
        assert_eq!(saved.acquired, [FIREBALL.into(), FREEZING.into()]);
        let saved = saved.progress;
        assert_eq!(saved.display.step.as_str(), "last");
        assert_eq!(saved.max.step.as_str(), "last");

        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        assert!(s.take_slot_saves().is_empty());
        assert_eq!(
            s.active_state().acquired,
            [FIREBALL.into(), FREEZING.into()]
        );
    }
}

#[test]
fn claimed_reward_stays_spent_after_reopening_and_revisiting() {
    use exile_core::state::PobRaw;

    const KINETIC: &str = "Metadata/Items/Gems/SkillGemKineticBolt";
    let (pack, guide) = fixtures();
    let slot = SlotState {
        pob: Some(PobRaw {
            raw: r#"<PathOfBuilding><Build className="Witch"/><Skills><SkillSet id="1"><Skill><Gem nameSpec="Freezing Pulse"/><Gem nameSpec="Kinetic Bolt"/></Skill></SkillSet></Skills></PathOfBuilding>"#.into(),
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        ..SlotState::default()
    };
    let settings = Settings::default();
    let mut s = new_session(pack.clone(), guide.clone(), slot, true, &settings).unwrap();
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "a1-003");
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.active_state().acquired, [FREEZING.into()]);
    assert_eq!(s.active_plan().unwrap().vendor_targets(1), [KINETIC.into()]);

    let save = s.take_slot_saves().pop().unwrap();
    let saved = serde_json::from_slice(&save.bytes).unwrap();
    let mut s = new_session(pack, guide, saved, true, &settings).unwrap();
    assert_eq!(s.active_plan().unwrap().vendor_targets(1), [KINETIC.into()]);
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "a1-003");
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.active_state().acquired, [FREEZING.into()]);

    use exile_core::acquire::Source;
    let claims = s.active_state().claimed_rewards.clone();
    s.set_acquired(&KINETIC.into(), true).unwrap();
    let gems = &s.active_plan().unwrap().gems;
    assert_eq!(
        gems[&KINETIC.into()].selected.as_ref().unwrap().source,
        Source::Vendor
    );
    assert_eq!(
        gems[&FREEZING.into()].selected.as_ref().unwrap().source,
        Source::Quest
    );
    assert_eq!(s.active_state().claimed_rewards, claims);
}

#[test]
fn duplicated_and_reset_slots_can_claim_the_reward_again() {
    let mut s = reward_route("reward", None);
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    let copy = s.duplicate_slot(1).unwrap();
    s.reset_progress(1).unwrap();

    for slot in [copy, 1] {
        s.select_slot(slot).unwrap();
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        assert_eq!(s.displayed().step_id, "reward");
    }
}

fn last_reward_fixture() -> (Arc<DataPack>, Guide, SlotState) {
    let (mut pack, mut guide, slot) = acquisition_fixture();
    Arc::make_mut(&mut pack)
        .vendor
        .as_mut()
        .unwrap()
        .rewards
        .clear();
    let pages = &mut guide.files[0].sections[0].pages;
    pages[2].steps[0].optional = true;
    pages[2].steps[0].reward_offers.push("a1q1".into());
    pages.remove(0);
    (pack, guide, slot)
}

#[test]
fn passed_reward_survives_an_empty_view_and_reopening() {
    let (pack, guide, slot) = last_reward_fixture();
    let settings = Settings::default();
    let mut s = new_session(pack.clone(), guide.clone(), slot, true, &settings).unwrap();

    assert_eq!(s.displayed().step_id, "reward");
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert!(s.active_plan().unwrap().gems[&FIREBALL.into()].acquired);
    assert_eq!(s.displayed().step_id, "after");
    assert!(s.displayed().lines.is_empty());
    assert_eq!(s.max_and_display(), ("after".into(), "after".into()));
    assert!(
        s.take_notices()
            .iter()
            .any(|notice| notice.key == "acquire-update")
    );
    let mut saves = s.take_slot_saves();
    assert_eq!(saves.len(), 1);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    std::fs::write(&path, saves.remove(0).bytes).unwrap();
    let saved = load_or_default::<SlotState>(&path).value;
    assert_eq!(saved.acquired, [FIREBALL.into()]);
    assert_eq!(saved.progress.display.step.as_str(), "after");

    let mut reopened = new_session(pack, guide, saved, true, &settings).unwrap();
    assert!(reopened.active_plan().unwrap().gems[&FIREBALL.into()].acquired);
    for key in [ActionKey::GuidePrev, ActionKey::GuideNext] {
        for phase in [ActionPhase::Short, ActionPhase::Long] {
            action(&mut reopened, key, phase);
        }
    }
    reopened.apply_log(&generated("1_1_town", 1), 3000);
    assert_eq!(reopened.max_and_display(), ("after".into(), "after".into()));
    assert_eq!(reopened.last_area(), Some(&AreaId::from("1_1_town")));
    assert!(reopened.displayed().lines.is_empty());
    assert_eq!(reopened.active_state().acquired, [FIREBALL.into()]);
}

#[test]
fn empty_view_reloads_with_runtime_progress_before_first_save() {
    let (pack, guide, slot) = last_reward_fixture();
    let mut s = new_session(pack, guide.clone(), slot, true, &Settings::default()).unwrap();
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.active_state().progress.display.step.as_str(), "after");
    assert!(s.displayed().lines.is_empty());

    s.reload_guide(guide).unwrap();
    assert_eq!(s.take_slot_saves().len(), 1);
    assert_eq!(s.max_and_display(), ("after".into(), "after".into()));
    assert!(s.displayed().lines.is_empty());
    assert_eq!(s.active_state().acquired, [FIREBALL.into()]);
}

#[test]
fn backward_and_unmatched_navigation_do_not_collect_rewards() {
    let area = |area: &str| LogEvent::AreaGenerated {
        level: 3,
        area: area.into(),
        seed: None,
    };
    let mut s = reward_route("reward", None);
    action(&mut s, ActionKey::GuideNext, ActionPhase::Long);
    assert_eq!(s.displayed().step_id, "reward");
    assert!(s.take_slot_saves().is_empty());
    s.apply_log(&area("unrelated"), 3000);
    assert_eq!(s.displayed().step_id, "reward");
    assert!(s.active_state().acquired.is_empty());

    let mut s = reward_route("last", None);
    s.apply_log(&area("1_1_2"), 3000);
    assert_eq!(s.max_and_display(), ("last".into(), "last".into()));
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "after");
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "reward");
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Long);
    assert_eq!(s.displayed().step_id, "start");
    assert!(s.active_state().acquired.is_empty());
}

#[test]
fn acquired_change_relocates_hidden_current_step() {
    let mut s = acquisition_session();
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    for gem in [FIREBALL, FREEZING, SURGE] {
        s.set_acquired(&gem.into(), true).unwrap();
    }
    assert_eq!(s.max_and_display(), ("start".into(), "start".into()));
    assert_eq!(s.active_plan().unwrap().gems.len(), 3);
    assert!(s.active_plan().unwrap().lines_by_offer.is_empty());
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "after");
    for gem in [FIREBALL, FREEZING, SURGE] {
        s.set_acquired(&gem.into(), false).unwrap();
    }
    action(&mut s, ActionKey::GuidePrev, ActionPhase::Short);
    assert_eq!(s.displayed().step_id, "reward");
}

#[test]
fn choice_change_skips_nonoptional_reward_and_retains_unknown_plan() {
    use exile_core::state::GemChoice;
    let (pack, mut guide, slot) = acquisition_fixture();
    guide.files[0].sections[0].pages[1].steps[0].optional = false;
    let mut later = guide.files[0].clone();
    later.meta.act = 10;
    later.sections.clear();
    guide.files.push(later);
    let mut s = new_session(pack, guide, slot, true, &Settings::default()).unwrap();
    for gem in [FIREBALL, FREEZING, SURGE] {
        s.set_gem_choice(&gem.into(), Some(GemChoice::Act(10)))
            .unwrap();
    }
    assert_eq!(s.active_plan().unwrap().gems.len(), 3);
    assert!(
        s.active_plan()
            .unwrap()
            .gems
            .values()
            .all(|g| g.availability == exile_core::acquire::Availability::Unknown)
    );
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    assert!(s.displayed().lines[0].skipped);
}

#[test]
fn reload_recomputes_plan_and_rejects_empty_visible_guide() {
    let mut s = acquisition_session();
    for gem in [FIREBALL, FREEZING, SURGE] {
        s.set_acquired(&gem.into(), true).unwrap();
    }
    let (_, mut guide, _) = acquisition_fixture();
    keep_only_reward(&mut guide);
    guide.files[0].sections[0].pages[0].steps[0]
        .when
        .league_start = Some(!s.active_state().conditions.league_start);
    let before = s.displayed();
    assert!(s.reload_guide(guide).is_err());
    assert_eq!(s.displayed(), before);
    assert!(s.active_plan().unwrap().lines_by_offer.is_empty());
    let (_, mut guide, _) = acquisition_fixture();
    guide.files[0].sections[0].pages[0].steps[0].text = "새 본문".into();
    s.reload_guide(guide).unwrap();
    assert_eq!(text(&s.displayed().lines[0].text), "새 본문");
    assert!(s.active_plan().unwrap().lines_by_offer.is_empty());
}

#[test]
fn invalid_saved_selection_and_raw_disable_plan_without_reset() {
    for invalid_raw in [true, false] {
        let (pack, guide, mut slot) = acquisition_fixture();
        if invalid_raw {
            slot.pob.as_mut().unwrap().raw = "synthetic invalid export".into();
        } else {
            slot.skill_set_selection = vec![true, false];
        }
        let mut s = new_session(pack, guide, slot.clone(), true, &Settings::default()).unwrap();
        assert!(s.active_plan().is_none());
        let notices = s.take_notices();
        assert!(notices.iter().any(|n| n.key
            == if invalid_raw {
                "pob-parse"
            } else {
                "pob-selection"
            }));
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        assert_eq!(s.displayed().step_id, "reward");
        assert_eq!(
            s.displayed().lines[0]
                .sub
                .iter()
                .map(|s| text(s))
                .collect::<Vec<_>>(),
            ["기존 도움말"]
        );
        assert!(!s.displayed().lines[0].skipped);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot.json");
        std::fs::write(&path, s.final_slot_saves().remove(0).bytes).unwrap();
        let saved = load_or_default::<SlotState>(&path).value;
        assert_eq!(saved.pob, slot.pob);
        assert_eq!(saved.skill_set_selection, slot.skill_set_selection);
    }
}

#[test]
fn refresh_preserves_saved_document_selection_instead_of_active_set() {
    use exile_core::{
        pob,
        state::{PobRaw, initial_skill_selection},
    };
    let (pack, guide) = fixtures();
    let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
    let pob = pob::parse(raw, &pack).unwrap();
    assert_eq!(initial_skill_selection(&pob), [true; 9]);
    let selection = vec![true, false, false, false, false, false, false, false, false];
    let slot = SlotState {
        pob: Some(PobRaw {
            raw: raw.into(),
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: selection.clone(),
        ..SlotState::default()
    };
    let mut s = new_session(pack, guide.clone(), slot, true, &Settings::default()).unwrap();
    assert_eq!(s.active_plan().unwrap().gems.len(), 11);
    s.reload_guide(guide).unwrap();
    assert_eq!(s.active_plan().unwrap().gems.len(), 11);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slot.json");
    std::fs::write(&path, s.final_slot_saves().remove(0).bytes).unwrap();
    let saved = load_or_default::<SlotState>(&path).value;
    assert_eq!(saved.skill_set_selection, selection);
}

#[test]
fn invalid_tree_selections_do_not_replace_saved_gem_choices() {
    let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
    for trees in [vec![true], vec![false; 9]] {
        let (pack, guide) = fixtures();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("slot.json");
        let state = SlotState {
            pob: Some(exile_core::state::PobRaw {
                raw: raw.into(),
                imported_at: "synthetic".into(),
            }),
            skill_set_selection: vec![true, false, false, false, false, false, false, false, false],
            tree_selection: trees.clone(),
            ..Default::default()
        };
        std::fs::write(&path, exile_core::state::to_json_bytes(&state)).unwrap();
        let slot = load_or_default::<SlotState>(&path).value;
        let mut s = new_session(pack, guide, slot, true, &Settings::default()).unwrap();
        assert!(s.take_slot_saves().is_empty());
        assert_eq!(s.active_plan().unwrap().gems.len(), 11);
        assert_eq!(&s.active_state().pob.as_ref().unwrap().raw, raw);
        assert_eq!(s.active_state().tree_selection, trees);
        let invalid = trees.len() != 9;
        assert_eq!(
            s.take_notices()
                .iter()
                .any(|n| n.key == "pob-tree-selection"),
            invalid
        );
        assert_eq!(s.set_tree_selected(5, false).is_err(), invalid);
        if !invalid {
            std::fs::write(&path, &s.final_slot_saves()[0].bytes).unwrap();
            let saved = load_or_default::<SlotState>(&path).value;
            assert!(!saved.tree_selection[5]);
            assert!(saved.skill_set_selection[0]);
        }
    }
}

#[test]
fn session_reports_missing_anchor_using_game_ids_only() {
    let (pack, mut guide, slot) = acquisition_fixture();
    guide.files[0].sections[0].pages[1].steps[0]
        .reward_offers
        .clear();
    let mut s = new_session(pack, guide, slot, true, &Settings::default()).unwrap();
    let notices = s.take_notices();
    let notice = notices.iter().find(|n| n.key == "acquire-anchor").unwrap();
    assert!(notice.text.contains("a1q1"));
    assert!(!notice.text.contains("화염구") && !notice.text.contains("네사"));
}

#[test]
fn individual_acquisition_edits_keep_still_visible_positions() {
    use exile_core::state::GemChoice;

    for edit in 0..3 {
        let mut s = acquisition_session();
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        s.take_slot_saves();
        match edit {
            0 => s.set_skill_selected(0, false).unwrap(),
            1 => s
                .set_gem_choice(&FIREBALL.into(), Some(GemChoice::Skip))
                .unwrap(),
            _ => s.set_acquired(&FIREBALL.into(), true).unwrap(),
        }
        assert_eq!(s.max_and_display(), ("after".into(), "after".into()));
        assert_eq!(
            s.active_plan().unwrap().gems.len(),
            if edit == 0 { 0 } else { 3 }
        );
        assert_eq!(s.take_slot_saves().len(), 1);
    }
}

#[test]
fn individual_acquisition_edits_relocate_missing_positions() {
    use exile_core::state::GemChoice;

    for edit in 0..3 {
        let (pack, guide, mut slot) = acquisition_fixture();
        slot.acquired = vec![FREEZING.into(), SURGE.into()];
        let mut s = new_session(pack, guide, slot, true, &Settings::default()).unwrap();
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        assert_eq!(s.displayed().step_id, "reward");
        match edit {
            0 => s.set_skill_selected(0, false).unwrap(),
            1 => s
                .set_gem_choice(&FIREBALL.into(), Some(GemChoice::Skip))
                .unwrap(),
            _ => s.set_acquired(&FIREBALL.into(), true).unwrap(),
        }
        assert_eq!(s.max_and_display(), ("start".into(), "start".into()));
        assert!(s.active_plan().unwrap().lines_by_offer.is_empty());
        action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
        assert_eq!(s.displayed().step_id, "after");
    }
}

#[test]
fn rejected_individual_acquisition_edits_keep_state_plan_and_import() {
    use exile_app::slots::ImportTarget;
    use exile_core::{pob::PobError, state::GemChoice};

    for edit in 0..3 {
        let (pack, mut guide, mut slot) = acquisition_fixture();
        slot.acquired = vec![FREEZING.into(), SURGE.into()];
        keep_only_reward(&mut guide);
        let mut s = new_session(pack, guide, slot.clone(), true, &Settings::default()).unwrap();
        s.take_notices();
        let before = s.displayed();
        let generation = s.view_generation();
        let token = s.begin_import(ImportTarget::Current).unwrap();
        let result = match edit {
            0 => s.set_skill_selected(0, false),
            1 => s.set_gem_choice(&FIREBALL.into(), Some(GemChoice::Skip)),
            _ => s.set_acquired(&FIREBALL.into(), true),
        };
        assert!(result.is_err());
        let reward = exile_core::progress::StepPos {
            step: "reward".into(),
            act: 1,
        };
        slot.progress.max = reward.clone();
        slot.progress.display = reward;
        assert_eq!(s.slot_state(1).unwrap(), &slot);
        assert_eq!(s.displayed(), before);
        assert_eq!(s.max_and_display(), ("reward".into(), "reward".into()));
        assert_eq!(s.view_generation(), generation);
        assert_eq!(s.active_plan().unwrap().gems.len(), 3);
        assert_eq!(s.active_plan().unwrap().lines_by_offer.len(), 1);
        assert!(s.take_slot_saves().is_empty());
        assert!(!s.finish_import(token, Err(PobError::Empty), "synthetic-failure"));
        assert_eq!(
            s.take_notices()
                .iter()
                .filter(|notice| notice.key == "pob-import")
                .count(),
            1,
            "a rejected edit must leave the import request current"
        );
    }
}

#[test]
fn reset_progress_clears_slot_progress_and_keeps_build_settings() {
    use exile_app::slots::ImportTarget;
    use exile_core::{
        guide::{Bandit, Conditions},
        state::GemChoice,
    };

    let (pack, guide, mut slot) = acquisition_fixture();
    slot.permanent_bonuses.insert("doryani".into());
    slot.character_name = "TestHero".into();
    slot.conditions = Conditions {
        bandit: Bandit::Alira,
        league_start: false,
        library: true,
        optionals: true,
    };
    slot.tree_selection = vec![true, false];
    slot.tree_stage = 3;
    slot.gem_choices.insert(FIREBALL.into(), GemChoice::Act(2));
    slot.acquired = vec![FIREBALL.into(), FREEZING.into()];
    let mut s = new_session(pack, guide, slot, true, &Settings::default()).unwrap();
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    s.apply_log(&generated("1_1_town", 2), 3000);
    s.take_slot_saves();
    let generation = s.view_generation();
    let token = s.begin_import(ImportTarget::Current).unwrap();

    s.reset_progress(s.active_slot()).unwrap();

    let state = s.slot_state(1).unwrap();
    assert!(state.permanent_bonuses.is_empty());
    assert_eq!(s.max_and_display(), ("start".into(), "start".into()));
    assert_eq!(s.last_area(), None);
    assert!(state.acquired.is_empty());
    assert!(state.character_name.is_empty());
    assert_eq!(state.tree_stage, 0);
    assert!(state.pob.is_some());
    assert_eq!(
        state.conditions,
        Conditions {
            bandit: Bandit::Alira,
            league_start: false,
            library: true,
            optionals: true,
        }
    );
    assert_eq!(state.skill_set_selection, vec![true]);
    assert_eq!(state.tree_selection, vec![true, false]);
    assert_eq!(
        state.gem_choices.get(&FIREBALL.into()),
        Some(&GemChoice::Act(2))
    );
    assert!(
        !s.active_plan().unwrap().gems[&FIREBALL.into()].acquired,
        "build plan must reflect cleared acquisitions"
    );
    assert!(s.view_generation() > generation);
    assert_eq!(s.take_slot_saves().len(), 1);
    assert!(
        !s.finish_import(
            token,
            Err(exile_core::pob::PobError::Empty),
            "stale-after-reset"
        ),
        "reset must invalidate in-flight imports for the active slot"
    );
}

#[test]
fn reset_progress_rejects_read_only_slot() {
    let (pack, guide, mut slot) = acquisition_fixture();
    slot.permanent_bonuses.insert("doryani".into());
    slot.character_name = "Locked".into();
    slot.acquired = vec![FIREBALL.into()];
    slot.tree_stage = 2;
    let mut s = new_session(pack, guide, slot, false, &Settings::default()).unwrap();
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    let generation = s.view_generation();

    assert!(s.reset_progress(s.active_slot()).is_err());

    let state = s.slot_state(1).unwrap();
    assert!(state.permanent_bonuses.contains("doryani"));
    assert_eq!(state.character_name, "Locked");
    assert_eq!(state.acquired, vec![FIREBALL.into()]);
    assert_eq!(state.tree_stage, 2);
    assert_eq!(s.view_generation(), generation);
}

#[test]
fn duplicate_slot_copies_the_build_into_a_fresh_run() {
    use exile_core::{
        guide::{Bandit, Conditions},
        state::GemChoice,
    };

    let (pack, guide, mut slot) = acquisition_fixture();
    slot.guide_name = "Synthetic Build".into();
    slot.character_name = "Synthetic Main".into();
    slot.last_level = Some(40);
    slot.last_league = Some("3.27".into());
    slot.permanent_bonuses.insert("doryani".into());
    slot.conditions = Conditions {
        bandit: Bandit::Alira,
        league_start: false,
        library: true,
        optionals: true,
    };
    slot.tree_selection = vec![true, false];
    slot.tree_stage = 3;
    slot.gem_cut_only_eligible = true;
    slot.gem_choices.insert(FIREBALL.into(), GemChoice::Act(2));
    slot.acquired = vec![FIREBALL.into(), FREEZING.into()];
    let mut s = new_session(pack, guide, slot, true, &Settings::default()).unwrap();
    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    s.take_slot_saves();
    let original = s.slot_state(1).unwrap().clone();

    assert_eq!(s.duplicate_slot(s.active_slot()).unwrap(), 2);

    assert_eq!(s.active_slot(), 2);
    assert_eq!(s.max_and_display(), ("start".into(), "start".into()));
    let copy = s.slot_state(2).unwrap();
    assert_eq!(copy.guide_name, "Synthetic Build");
    assert_eq!(copy.pob, original.pob);
    assert_eq!(copy.conditions, original.conditions);
    assert_eq!(copy.skill_set_selection, original.skill_set_selection);
    assert_eq!(copy.tree_selection, vec![true, false]);
    assert!(copy.gem_cut_only_eligible);
    assert_eq!(copy.gem_choices, original.gem_choices);
    assert_eq!(copy.last_league, None);
    assert!(copy.character_name.is_empty());
    assert_eq!(copy.last_level, None);
    assert!(copy.acquired.is_empty());
    assert!(copy.permanent_bonuses.is_empty());
    assert_eq!(copy.tree_stage, 0);
    assert!(
        !s.active_plan().unwrap().gems[&FIREBALL.into()].acquired,
        "the copy starts with no acquired gems"
    );
    assert_eq!(
        s.slot_state(1).unwrap(),
        &original,
        "the source slot stays as it was"
    );
    let saves = s.take_slot_saves();
    assert!(saves.iter().any(|save| save.slot == 2));

    s.reset_progress(1).unwrap();
    assert_eq!(s.slot_state(1), s.slot_state(2));

    for expected in 3..=9 {
        assert_eq!(s.duplicate_slot(s.active_slot()).unwrap(), expected);
    }
    assert_eq!(
        s.duplicate_slot(s.active_slot()).unwrap_err().text,
        "슬롯 9개가 모두 차 있습니다"
    );
    assert_eq!(s.active_slot(), 9);
}

#[test]
fn duplicate_slot_rejects_a_read_only_slot() {
    let (pack, guide, slot) = acquisition_fixture();
    let mut s = new_session(pack, guide, slot, false, &Settings::default()).unwrap();

    assert!(s.duplicate_slot(s.active_slot()).is_err());

    assert_eq!(s.active_slot(), 1);
    assert!(s.slot_state(2).is_none());
}

fn poe2_session() -> Session {
    let (pack, _) = fixtures();
    let mut pack = Arc::unwrap_or_clone(pack);
    pack.meta.game = exile_core::game::Game::Poe2;
    new_session(
        Arc::new(pack),
        Guide::new(Vec::new()),
        SlotState::default(),
        true,
        &Settings::default(),
    )
    .unwrap()
}

#[test]
fn poe2_without_guide_runs_with_an_empty_page_and_no_saved_progress() {
    let mut s = poe2_session();
    assert_eq!(s.game(), exile_core::game::Game::Poe2);
    assert!(s.displayed().lines.is_empty());
    assert!(s.active_plan().is_none());

    action(&mut s, ActionKey::GuideNext, ActionPhase::Short);
    s.apply_log(&generated("G1_1", 1), 200);
    assert!(s.displayed().lines.is_empty());
    assert!(
        s.set_gem_choice(&"Gem".into(), Some(exile_core::state::GemChoice::Act(1)))
            .is_err()
    );
    assert!(s.set_skill_sets_all(true).is_err());
    assert!(!s.slot_state(1).unwrap().progress.has_position());
    let saves = s.final_slot_saves();
    assert_eq!(saves.len(), 1);
    assert!(!s.slot_state(1).unwrap().progress.has_position());
    assert_eq!(
        saves[0].bytes,
        exile_core::state::to_json_bytes(s.slot_state(1).unwrap())
    );
}

#[test]
fn gem_choice_acts_come_from_the_loaded_guide() {
    let mut s = session(true);
    let gem = exile_core::ids::GemId::from("Gem");
    assert!(
        s.set_gem_choice(&gem, Some(exile_core::state::GemChoice::Act(2)))
            .is_ok()
    );
    assert!(
        s.set_gem_choice(&gem, Some(exile_core::state::GemChoice::Act(3)))
            .is_err()
    );
}
