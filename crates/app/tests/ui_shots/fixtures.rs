use std::{path::Path, rc::Rc, sync::Arc};

use anyhow::{Context as _, Result, anyhow};
use exile_app::{
    omni::{PasteState, Purchase},
    paste::PasteOutcome,
    session::Session,
    slots::SlotBank,
    ui::{SessionModel, calibrate::CalibrateView},
};
use exile_core::{
    datapack::{Classes, DataPack},
    detect::Image,
    game::Game,
    geometry::PhysicalPoint,
    guide::{Conditions, guide_files_in, read_guide_files},
    ids::StepId,
    map_info::{MapReport, MatchedMod, ModCategory, ModDanger},
    map_tracker::{
        ActiveMapSnapshot, MAX_RECENT_RUNS, MapHistoryStats, MapRunRecord, MapSessionStats,
        MapTrackerSnapshot,
    },
    progress::StepPos,
    settings::Settings,
    state::{Loaded, PobRaw, SlotState},
};

pub const SEARCH_LIST: &str = r#"
[[list]]
id = "vendor"
name = "상인"

[[list.entry]]
name = "이동 속도"
strings = ["movement speed", '"이동 속도"']

[[list.entry]]
name = "생명력"
strings = ["maximum life"]

[[list.entry]]
name = "저항 n% 이상"
template = "저항 {n}%"
n = { start = 30, min = 10, max = 45 }

[[list.entry]]
name = "임시로 꺼 둠"
strings = [""]

[[list]]
id = "maps"
name = "지도"

[[list.entry]]
name = "위험 모드 제외"
strings = ["exclude", "danger"]

[[list]]
id = "universal"
name = "범용"

[[list.entry]]
name = "자주 쓰는 검색"
strings = ["life"]

[[list]]
id = "flasks"
name = "플라스크"
enabled = false

[[list.entry]]
name = "회복량"
strings = ["recovery"]
"#;

pub const SEARCH_CONDITIONS: &str = r#"
[[list]]
id = "vendor"
name = "상인"

[[list.entry]]
name = "초반 이동 속도"
strings = ['"이동 속도"|"최대 생명력"']

[[list.entry.when]]
town = ["라이온아이 초소"]
level = { min = 1, max = 21 }

[[list.entry.when]]
town = ["숲 야영지"]
previous = ["남쪽 숲", "사라진 야영지"]

[[list.entry]]
name = "저항"
strings = ["저항"]
"#;

pub fn session(fixtures: &Path, settings: &Settings) -> Result<SessionModel> {
    let mut pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1)?;
    pack.quest_rewards.offers.clear();
    let catalog = &mut *pack;
    let vendor = catalog.vendor.as_mut().context("sample vendor data")?;
    vendor.rewards.truncate(3);
    let mut raw = String::from(
        "<PathOfBuilding><Build className=\"Ranger\"/><Skills><SkillSet id=\"1\" title=\"Level 1-12\"><Skill>",
    );
    for offer in &mut vendor.rewards {
        offer.act = 1;
        offer.classes = Classes::All;
        let name = &catalog.names.gems[&offer.gem].en;
        raw.push_str(&format!("<Gem nameSpec=\"{name}\"/>"));
    }
    raw.push_str(
        r#"</Skill></SkillSet></Skills><Tree><Spec classId="2" ascendClassId="0" title="레벨 12-30 초반 트리"/></Tree><Notes>^xE0C070레벨링 요약^7
불꽃 화살로 시작하고 ^2이동 속도^7 장화를 챙긴다.

1막
힐록 전에 ^4화염 저항^7 30%를 맞춘다.
상인에게서 보조 젬을 산다.

액트 2 - 숲
도적은 모두 처치한다.
^1주의:^7 바알 유적은 건너뛴다.

3막
라이온아이 초소에서 다음 트리로 바꾼다.</Notes></PathOfBuilding>"#,
    );
    let pos = StepPos {
        act: 1,
        step: StepId("a1-002".into()),
    };
    let slot = SlotState {
        character_name: "견본 캐릭터".into(),
        pob: Some(PobRaw {
            raw,
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        tree_selection: vec![true],
        last_level: Some(8),
        progress: exile_core::progress::Progress {
            display: pos.clone(),
            max: pos,
            last_area: Some("1_1_1".into()),
            last_manual_at: None,
        },
        ..Default::default()
    };
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid")))
        .map_err(|errors| anyhow!("{errors:?}"))?;
    let second = SlotState {
        character_name: "예비 캐릭터".into(),
        ..slot.clone()
    };
    let loaded = |value| Loaded {
        value,
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new(
        [(1, loaded(slot)), (2, loaded(second))].into(),
        1,
        &pack,
        &guide,
    )
    .map_err(|e| anyhow!(e))?;
    let session = Session::new(Arc::new(pack), guide, bank, settings)
        .map_err(|notice| anyhow!(notice.text))?;
    Ok(SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    })
}

/// PoE2에서만 보이는 설정을 여는 견본. 팩 자료는 PoE1 것을 빌린다.
pub fn poe2_session(fixtures: &Path, settings: &Settings) -> Result<SessionModel> {
    let mut pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1)?;
    pack.meta.game = Game::Poe2;
    let slot = SlotState {
        character_name: "견본 캐릭터".into(),
        last_level: Some(31),
        ..Default::default()
    };
    slot_session(fixtures, settings, pack, slot)
}

/// 패시브 트리를 여러 단계로 짠 PoB를 담은 견본.
pub fn tree_session(fixtures: &Path, settings: &Settings) -> Result<SessionModel> {
    use exile_core::datapack::{Orbits, TreeIndex, TreeIndexEntry};

    let mut pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1)?;
    pack.dir = fixtures.to_owned();
    pack.tree_index = Some(TreeIndex {
        versions: [(
            "3_29".into(),
            TreeIndexEntry {
                tag: "3.29.1".into(),
                file: "data-3.29.1.json".into(),
            },
        )]
        .into(),
    });
    let evenly = |slots: u16| (0..slots).map(|slot| 360. * f32::from(slot) / f32::from(slots));
    pack.orbits = Some(Orbits {
        o16: evenly(16).collect(),
        o40: evenly(40).collect(),
    });
    let raw = std::fs::read_to_string(fixtures.join("pob/fixed_build.xml"))?;
    let pob = exile_core::pob::parse(&raw, &pack).map_err(|error| anyhow!("{error}"))?;
    let slot = SlotState {
        skill_set_selection: exile_core::state::initial_skill_selection(&pob),
        tree_selection: exile_core::state::initial_tree_selection(&pob),
        tree_stage: 4,
        pob: Some(PobRaw {
            raw,
            imported_at: "synthetic".into(),
        }),
        ..Default::default()
    };
    slot_session(fixtures, settings, pack, slot)
}

fn slot_session(
    fixtures: &Path,
    settings: &Settings,
    pack: DataPack,
    slot: SlotState,
) -> Result<SessionModel> {
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid")))
        .map_err(|errors| anyhow!("{errors:?}"))?;
    let slots = [(
        1,
        Loaded {
            value: slot,
            writable: true,
            notices: Vec::new(),
        },
    )]
    .into();
    let bank = SlotBank::new(slots, 1, &pack, &guide).map_err(|e| anyhow!(e))?;
    let session = Session::new(Arc::new(pack), guide, bank, settings)
        .map_err(|notice| anyhow!(notice.text))?;
    Ok(SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    })
}

/// 보조 설명이 있는 단계와 선택 단계를 지나는 세로선을 함께 확인한다.
pub fn timeline_guide(fixtures: &Path, settings: &Settings) -> Result<SessionModel> {
    let mut model = session(fixtures, settings)?;
    let mut guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid")))
        .map_err(|errors| anyhow!("{errors:?}"))?;
    let steps = &mut guide.files[0].sections[0].pages[0].steps;
    steps[0].text = "해안을 따라 이동".into();
    steps[1].text = "무기와 젬 장착".into();
    steps[1].sub = vec!["장비의 홈 색상을 확인하세요.".into()];
    for (id, text, optional) in [
        ("coast", "해변에서 상자 열기", true),
        ("boss", "{@kill}{boss} 처치", false),
        ("town", "마을 입구로 이동", false),
    ] {
        let mut step = steps[0].clone();
        step.id = StepId(id.into());
        step.text = text.into();
        step.when.optionals = optional.then_some(true);
        steps.push(step);
    }
    model
        .session
        .set_conditions(Conditions {
            optionals: true,
            ..Default::default()
        })
        .and_then(|()| model.session.reload_guide(guide))
        .map_err(|notice| anyhow!(notice.text))?;
    Ok(model)
}

pub fn optional_guide(fixtures: &Path, settings: &Settings) -> Result<SessionModel> {
    let mut model = session(fixtures, settings)?;
    let mut guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid")))
        .map_err(|errors| anyhow!("{errors:?}"))?;
    let steps = &mut guide.files[0].sections[0].pages[0].steps;
    steps.retain(|step| step.id.0 == "a1-002");
    let line = steps.first_mut().context("선택 단계 견본")?;
    line.text = "해안을 따라 {area}까지 이동합니다.".into();
    line.sub.clear();
    line.when.optionals = Some(true);
    model
        .session
        .set_conditions(Conditions {
            optionals: true,
            ..Default::default()
        })
        .and_then(|()| model.session.reload_guide(guide))
        .map_err(|notice| anyhow!(notice.text))?;
    Ok(model)
}

pub fn purchase(model: &SessionModel) -> Result<Rc<Purchase>> {
    let mut paste = PasteState::default();
    let id = paste
        .purchase(&model.session)
        .map_err(|notice| {
            anyhow!(notice.map_or_else(|| "액트 가이드 꺼짐".to_owned(), |n| n.text))
        })?
        .id;
    paste.complete(
        PasteOutcome::Done { id, restored: true },
        &model.session,
        true,
    );
    paste.popup.context("sample purchase did not open")
}

pub fn map_report() -> MapReport {
    let mods = [
        (
            "reflect",
            "원소 피해 반사",
            ModCategory::Monsters,
            ModDanger::Critical,
            "몬스터가 원소 피해의 18%를 반사",
        ),
        (
            "regen",
            "생명력 및 마나 재생 불가",
            ModCategory::Player,
            ModDanger::Warn,
            "플레이어는 생명력, 마나 또는 에너지 보호막 재생 불가",
        ),
        (
            "boss",
            "고유 보스 추가",
            ModCategory::Bosses,
            ModDanger::Info,
            "지역에 고유 보스 2마리",
        ),
    ]
    .map(|(id, label, category, danger, raw_line)| MatchedMod {
        id,
        label,
        category,
        danger,
        raw_line: raw_line.into(),
    });
    MapReport {
        title: "견본 지도".into(),
        item_rarity: Some(exile_core::item_text::Rarity::Rare),
        tier: Some(16),
        quantity: Some(72),
        rarity: Some(15),
        pack_size: Some(24),
        waystone: None,
        atlas_loot: Some(15),
        unidentified: false,
        corrupted: true,
        explicit_lines: 6,
        mods: mods.to_vec(),
        unknown_mods: Vec::new(),
    }
}

pub fn uncertain_map_report() -> MapReport {
    let mut report = map_report();
    report.title = "메아리치는 안개 속에 가려진 가시덤불 숲의 오래된 지하 사원 지도".into();
    report.mods[0].label = "몬스터가 플레이어가 주는 원소 피해의 일부를 반사";
    report
        .unknown_mods
        .push("견본 지역에 정체불명의 안개가 깔림".into());
    report
}

/// 카카오 1.0 경로석 글의 형식(등급 줄 없음)을 따른 견본이다.
pub fn waystone_report() -> MapReport {
    let item = exile_core::item_text::ItemText {
        class: "Map".into(),
        rarity: Some(exile_core::item_text::Rarity::Rare),
        name: "견본 경로석".into(),
        gem: None,
        base: Some("경로석 (15등급)".into()),
        unidentified: Some(false),
        required_level: None,
        item_level: Some(79),
        sockets: 0,
        map_reward: None,
        unique_modifier: false,
    };
    let clip = "아이템 종류: 경로석
아이템 희귀도: 희귀
견본 경로석
경로석 (15등급)
--------
몬스터 레벨: 79
부활 횟수: 0
아이템 희귀도: +41% (augmented)
무리 규모: +16% (augmented)
몬스터 희귀도: +46% (augmented)
몬스터 효율: +29% (augmented)
경로석 출현 확률: +170% (augmented)
--------
아이템 레벨: 79
--------
몬스터가 피해의 22%를 추가 화염 피해로 줌
플레이어 저항 최대치 -8%
지역이 시간의 사슬 저주에 걸림
몬스터 피해가 12%의 원소 저항 관통
몬스터의 정확도 35% 증가
몬스터의 생명력 22% 증폭
--------
지도 장치에서 사용하면 지도 안으로 이동할 수 있습니다. 경로석은 한 번만 사용할 수 있습니다.";
    exile_core::map_info::parse_waystone(
        &item,
        clip,
        &exile_core::map_info::MapInfoSettings::default(),
    )
    .expect("견본 경로석")
}

pub fn map_tracker() -> MapTrackerSnapshot {
    MapTrackerSnapshot {
        current: Some(ActiveMapSnapshot {
            generation: 1,
            area_id: "sample-current".into(),
            name: "견본 사원".into(),
            level: 83,
            elapsed_secs: 73,
            deaths: 0,
            portals: 2,
            mechanics: vec![
                exile_core::map_tracker::LeagueMechanic::Blight,
                exile_core::map_tracker::LeagueMechanic::Expedition,
            ],
            active: true,
        }),
        stats: MapSessionStats {
            completed_runs: 8,
            total_secs: 1_840,
            avg_secs: 230,
            total_deaths: 2,
            total_portals: 11,
        },
        recent_runs: [
            ("sample-forest", "견본 숲", 254, 1, 2),
            ("sample-current", "견본 사원", 281, 0, 1),
            ("sample-strand", "견본 해안", 198, 0, 1),
            ("sample-cells", "견본 감옥", 312, 1, 3),
            ("sample-strand", "견본 해안", 176, 0, 1),
            ("sample-forest", "견본 숲", 240, 0, 1),
            ("sample-strand", "견본 해안", 189, 0, 1),
            ("sample-strand", "견본 해안", 190, 0, 1),
        ]
        .into_iter()
        .map(
            |(area_id, name, elapsed_secs, deaths, portals)| MapRunRecord {
                started_at: "2000-01-01T00:02:00Z".into(),
                area_id: area_id.into(),
                name: name.into(),
                level: 82,
                elapsed_secs,
                deaths,
                portals,
                mechanics: vec![exile_core::map_tracker::LeagueMechanic::Bestiary],
                note: "보스 처치".into(),
            },
        )
        .collect(),
        history: MapHistoryStats::from_oldest_first(
            &[
                ("sample-temple", "견본 사원", 312, 0),
                ("sample-forest", "견본 숲", 254, 1),
                ("sample-temple", "견본 사원", 281, 0),
                ("sample-strand", "견본 해안", 198, 0),
                ("sample-temple", "견본 사원", 365, 2),
                ("sample-forest", "견본 숲", 240, 0),
                ("sample-strand", "견본 해안", 176, 0),
                ("sample-cells", "견본 감옥", 420, 1),
                ("sample-temple", "견본 사원", 297, 0),
                ("sample-strand", "견본 해안", 205, 0),
                ("sample-forest", "견본 숲", 268, 0),
                ("sample-strand", "견본 해안", 189, 1),
            ]
            .map(|(area_id, name, elapsed_secs, deaths)| MapRunRecord {
                started_at: "2000-01-01T00:00:00Z".into(),
                area_id: area_id.into(),
                name: name.into(),
                level: 82,
                elapsed_secs,
                deaths,
                portals: 1,
                mechanics: Vec::new(),
                note: String::new(),
            }),
        ),
        notes_revision: 0,
        notes: vec![
            exile_core::map_tracker::MapNote {
                text: "북쪽 제단 확인".into(),
                runs_left: None,
            },
            exile_core::map_tracker::MapNote {
                text: "보스 처치".into(),
                runs_left: Some(1),
            },
        ],
    }
}

pub fn full_map_tracker() -> MapTrackerSnapshot {
    let mut snapshot = map_tracker();
    let runs = &mut snapshot.recent_runs;
    *runs = runs
        .iter()
        .cycle()
        .take(MAX_RECENT_RUNS)
        .cloned()
        .zip((0..MAX_RECENT_RUNS).rev())
        .map(|(mut run, index)| {
            run.started_at = format!("2000-01-01T{:02}:{:02}:00Z", index / 10, index % 10 * 6);
            run
        })
        .collect();
    let total_secs = runs.iter().map(|run| run.elapsed_secs).sum::<u64>();
    snapshot.stats = MapSessionStats {
        completed_runs: runs.len() as u32,
        total_secs,
        avg_secs: total_secs / runs.len() as u64,
        total_deaths: runs.iter().map(|run| run.deaths).sum(),
        total_portals: runs.iter().map(|run| run.portals).sum(),
    };
    snapshot.history = MapHistoryStats::from_oldest_first(runs.iter().rev());
    snapshot
}

pub fn calibrate(_: &mut gpui::Window, cx: &mut gpui::Context<CalibrateView>) -> CalibrateView {
    let mut view = calibrate_view((640, 360), "vendor", "상인", cx);
    if let Some(state) = &mut view.state {
        state.begin_drag(PhysicalPoint { x: 208, y: 115 });
        state.drag_to(PhysicalPoint { x: 432, y: 245 });
        state.end_drag();
    }
    view
}

pub fn calibrate_view(
    (width, height): (u32, u32),
    id: &str,
    name: &str,
    cx: &mut gpui::Context<CalibrateView>,
) -> CalibrateView {
    let mut bgra = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let tile = if (x / 32 + y / 32) % 2 == 0 { 64 } else { 80 };
            bgra.extend_from_slice(&[tile + 16, tile + 8, tile, 255]);
        }
    }
    let mut view = CalibrateView::default();
    view.set_image(
        Image::new(width, height, bgra).expect("sample image has one pixel per tile position"),
        &exile_app::omni::CalibrationTarget {
            id: id.into(),
            name: name.into(),
        },
        cx,
    );
    view
}

pub fn calibration_templates(
    id: &str,
) -> (
    exile_app::omni::TemplateCache,
    exile_core::detect::CaptureContext,
) {
    use exile_app::calibration_store::Template;
    use exile_core::detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image};
    use exile_core::state::RectJson;
    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.,
    };
    let entry = CalibrationEntry {
        id: id.into(),
        rect: RectJson {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        },
        context: context.clone(),
        saved_at: String::new(),
    };
    let image = Image::new(8, 8, vec![0; 8 * 8 * 4]).unwrap();
    let templates = exile_app::omni::TemplateCache(
        [(
            id.to_owned(),
            vec![Ok(Template {
                entry,
                image: image.into(),
            })],
        )]
        .into(),
    );
    (templates, context)
}

/// 이름과 메모가 창보다 긴 맵 기록.
pub fn long_map_tracker() -> MapTrackerSnapshot {
    let mut snapshot = map_tracker();
    let long = "메아리치는 안개 속에 가려진 가시덤불 요새";
    if let Some(current) = &mut snapshot.current {
        current.name = long.into();
        current.elapsed_secs = 5_025;
        current.deaths = 12;
        current.mechanics = exile_core::map_tracker::LeagueMechanic::ALL.to_vec();
    }
    for run in &mut snapshot.recent_runs {
        run.name = long.into();
        run.elapsed_secs += 3_600;
        run.note = "북쪽 제단부터 돌고 보스는 마지막에 잡기, 남은 보관함도 확인".into();
    }
    snapshot.history = MapHistoryStats::from_oldest_first(snapshot.recent_runs.iter().rev());
    snapshot
}
