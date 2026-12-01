use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use exile_core::datapack::DataPack;
use exile_core::game::Game;
use exile_core::guide::conditions::Conditions;
use exile_core::guide::parse_file;
use exile_core::guide::placeholder::{
    Piece, SpanKind, TemplateError, parse_template, render_spans,
};
use exile_core::guide::suggest::suggest;
use exile_core::guide::view::{Guide, guide_files_in, read_guide_files, visible_steps};
use exile_core::ids::AreaId;

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn act(n: u8) -> exile_core::guide::GuideFile {
    let path = manifest().join(format!("tests/fixtures/guide/valid/act-{n}.toml"));
    let text = std::fs::read_to_string(&path).unwrap();
    parse_file(&path, &text).unwrap()
}

#[test]
fn hidden_steps_not_listed() {
    let guide = Guide::new(vec![act(1)]);
    let start = Conditions {
        league_start: true,
        ..Conditions::default()
    };
    let later = Conditions {
        league_start: false,
        ..Conditions::default()
    };
    let has = |c: &Conditions| {
        visible_steps(&guide, c, None)
            .iter()
            .any(|v| v.step.id.as_str() == "a1-005")
    };
    assert!(!has(&start));
    assert!(has(&later));
    assert!(
        visible_steps(&guide, &start, None)
            .iter()
            .all(|v| !v.skipped)
    );
}

#[test]
fn order_across_acts() {
    let guide = Guide::new(vec![act(2), act(1)]);
    let steps = visible_steps(&guide, &Conditions::default(), None);
    assert_eq!(steps[0].act, 1);
    assert_eq!(steps[0].step.id.as_str(), "a1-001");
    assert_eq!(steps[0].section_id, "twilight-strand-and-town");
    assert_eq!(steps.last().unwrap().act, 2);
}

#[test]
fn render_applies_particle() {
    let pack =
        DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap();
    let refs = BTreeMap::from([(
        "boss".to_owned(),
        "monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal".to_owned(),
    )]);
    for (text, expected) in [
        ("{boss:을} 처치", "힐록을 처치"),
        ("Kill {boss}", "Kill 힐록"),
    ] {
        let pieces = parse_template(text).unwrap();
        assert_eq!(
            render_spans(&pieces, &refs, &pack)
                .into_iter()
                .map(|s| s.text)
                .collect::<String>(),
            expected
        );
    }
}

#[test]
fn render_keeps_inline_icon_between_text_spans() {
    use exile_core::guide::Icon;

    let pack =
        DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap();
    let pieces = parse_template("우박 갈퀴를 찾아 처치, {@quest_item}약품 상자 획득").unwrap();
    let spans = render_spans(&pieces, &BTreeMap::new(), &pack);
    assert_eq!(
        spans
            .iter()
            .map(|span| (span.kind, span.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (SpanKind::Plain, "우박 갈퀴를 찾아 처치, "),
            (SpanKind::Icon(Icon::QuestItem), ""),
            (SpanKind::Plain, "약품 상자 획득"),
        ]
    );
}

#[test]
fn quest_item_label_renders_icon_then_colored_name() {
    use exile_core::guide::Icon;

    let pack =
        DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap();
    let pieces = parse_template("{@quest_item:상형 문자} 3").unwrap();
    assert_eq!(
        pieces,
        [
            Piece::QuestItem("상형 문자".to_owned()),
            Piece::Text(" 3".to_owned()),
        ]
    );
    let spans = render_spans(&pieces, &BTreeMap::new(), &pack);
    assert_eq!(
        spans
            .iter()
            .map(|span| (span.kind, span.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (SpanKind::Icon(Icon::QuestItem), ""),
            (SpanKind::QuestItem, "상형 문자"),
            (SpanKind::Plain, " 3"),
        ]
    );
    assert_eq!(
        parse_template("앞{@quest_item:}"),
        Err(TemplateError::EmptyQuestItem { at: "앞".len() })
    );
}

#[test]
fn render_splits_each_direction_from_surrounding_plain_text() {
    use SpanKind::{Direction, Plain};

    let pack =
        DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap();
    let refs = BTreeMap::new();
    for (text, expected) in [
        (
            "← 방향으로 이동",
            &[(Direction, "←"), (Plain, " 방향으로 이동")][..],
        ),
        (
            "방향 ↑↗→↘↓↙←↖",
            &[
                (Plain, "방향 "),
                (Direction, "↑"),
                (Direction, "↗"),
                (Direction, "→"),
                (Direction, "↘"),
                (Direction, "↓"),
                (Direction, "↙"),
                (Direction, "←"),
                (Direction, "↖"),
            ],
        ),
    ] {
        let pieces = parse_template(text).unwrap();
        let spans = render_spans(&pieces, &refs, &pack);
        assert_eq!(
            spans
                .iter()
                .map(|span| (span.kind, span.text.as_str()))
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn render_splits_direction_after_area_but_not_travel_prefix() {
    let mut pack =
        DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap();
    pack.names.areas.get_mut(&AreaId::from("1_1_1")).unwrap().ko = "황혼의 해안 ↙".to_owned();
    let refs = BTreeMap::from([("area".to_owned(), "area:1_1_1".to_owned())]);

    let pieces = parse_template("{area} 쪽 ↗ 방향").unwrap();
    let spans = render_spans(&pieces, &refs, &pack);
    assert_eq!(
        spans
            .iter()
            .map(|span| (span.kind, span.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (SpanKind::Area, "황혼의 해안 ↙"),
            (SpanKind::Plain, " 쪽 "),
            (SpanKind::Direction, "↗"),
            (SpanKind::Plain, " 방향"),
        ]
    );

    let pieces = parse_template("➞ {area}").unwrap();
    let spans = render_spans(&pieces, &refs, &pack);
    assert_eq!(
        spans
            .iter()
            .map(|span| (span.kind, span.text.as_str()))
            .collect::<Vec<_>>(),
        [(SpanKind::Plain, "➞ "), (SpanKind::Area, "황혼의 해안 ↙")]
    );
}

#[test]
fn missing_name_keeps_slot_without_particle() {
    let pack =
        DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap();
    let pieces = parse_template("{boss:을} 처치").unwrap();
    for refs in [
        BTreeMap::new(),
        BTreeMap::from([("boss".to_owned(), "monster:missing".to_owned())]),
        BTreeMap::from([("boss".to_owned(), "invalid".to_owned())]),
    ] {
        assert_eq!(
            render_spans(&pieces, &refs, &pack)
                .into_iter()
                .map(|s| s.text)
                .collect::<String>(),
            "{boss} 처치"
        );
    }
}

#[test]
fn template_errors() {
    assert_eq!(parse_template("{a"), Err(TemplateError::Unclosed { at: 0 }));
    assert_eq!(
        parse_template("x{}"),
        Err(TemplateError::EmptyName { at: 1 })
    );
    assert_eq!(
        parse_template("{a:의}"),
        Err(TemplateError::UnknownParticle {
            at: 0,
            text: "의".to_owned()
        })
    );
    assert_eq!(
        parse_template("}"),
        Err(TemplateError::StrayClose { at: 0 })
    );
    assert_eq!(
        parse_template("{{x}}"),
        Ok(vec![Piece::Text("{x}".to_owned())])
    );
}

#[test]
fn template_reads_icons_by_serde_name() {
    use exile_core::guide::Icon;

    assert_eq!(
        parse_template("{@quest_item}{@waypoint}{@dir_3}{@kill}{@area_move}{@buy}").unwrap(),
        [
            Piece::Icon(Icon::QuestItem),
            Piece::Icon(Icon::Waypoint),
            Piece::Icon(Icon::Dir3),
            Piece::Icon(Icon::Kill),
            Piece::Icon(Icon::AreaMove),
            Piece::Icon(Icon::Buy),
        ]
    );
    assert_eq!(
        parse_template("{{@x}}").unwrap(),
        [Piece::Text("{@x}".to_owned())]
    );
}

#[test]
fn template_rejects_invalid_icon_names_at_the_opening_brace() {
    for name in ["x", "", "kill:을"] {
        assert_eq!(
            parse_template(&format!("앞{{@{name}}}")),
            Err(TemplateError::UnknownIcon {
                at: "앞".len(),
                name: name.to_owned(),
            })
        );
    }
}

#[test]
fn particles_accept_either_form() {
    let a = parse_template("{x:을}").unwrap();
    let b = parse_template("{x:를}").unwrap();
    assert_eq!(a, b);
    assert_eq!(
        parse_template("{x:으로}").unwrap(),
        parse_template("{x:로}").unwrap()
    );
}

#[test]
fn suggest_ranks_and_limits() {
    let rows = [
        ("1_1_3", "The Mud Flats", "갯벌"),
        ("1_1_3a", "The Fetid Pool", "웅덩이"),
        ("9_9_9_9_9", "Far", "먼"),
    ];
    let got = suggest("1_1_31", rows.into_iter());
    assert_eq!(got, vec!["1_1_3".to_owned(), "1_1_3a".to_owned()]);
}

#[test]
fn guide_files_sorted_by_number() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "act-10.toml",
        "act-2.toml",
        "act-1.toml",
        "notes.toml",
        "act-x.toml",
    ] {
        std::fs::write(dir.path().join(name), "").unwrap();
    }
    let names: Vec<String> = guide_files_in(dir.path())
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["act-1.toml", "act-2.toml", "act-10.toml"]);
    assert!(guide_files_in(&dir.path().join("missing")).is_empty());
}

#[test]
fn read_guide_files_collects_diagnostics() {
    let valid = manifest().join("tests/fixtures/guide/valid");
    let ok = read_guide_files(&guide_files_in(&valid)).unwrap();
    assert_eq!(ok.files.len(), 2);

    let bad = manifest().join("tests/fixtures/guide/unknown_field.toml");
    let gone = manifest().join("tests/fixtures/guide/does-not-exist.toml");
    let err = read_guide_files(&[bad, gone.clone()]).unwrap_err();
    assert_eq!(err.len(), 2);
    assert_eq!(err[1].file, gone);
    assert_eq!(err[1].line, 1);
}

#[test]
fn empty_name_wins_over_particle() {
    assert_eq!(
        parse_template("{:의}"),
        Err(TemplateError::EmptyName { at: 0 })
    );
}

fn reward_guide(optional: bool) -> Guide {
    let mut file = act(1);
    file.sections.truncate(1);
    file.sections[0].steps.truncate(1);
    let step = &mut file.sections[0].steps[0];
    step.optional = optional;
    step.reward_offers = vec!["second".into(), "first".into()];
    Guide::new(vec![file])
}

#[test]
fn acquisition_lines_do_not_create_steps() {
    use exile_core::acquire::{AcquireLine, BuildPlan, Source};
    let guide = reward_guide(false);
    let line = |gem: &str| AcquireLine {
        gem: gem.into(),
        source: Source::Vendor,
        npc: "Npc".into(),
    };
    let build = BuildPlan {
        lines_by_offer: BTreeMap::from([
            ("first".into(), vec![line("A")]),
            ("second".into(), vec![line("B"), line("C")]),
        ]),
        ..BuildPlan::default()
    };
    let view = visible_steps(&guide, &Conditions::default(), Some(&build));
    assert_eq!(view.len(), 1);
    let copy = view[0];
    assert!(std::ptr::eq(
        copy.step,
        &guide.files[0].sections[0].steps[0]
    ));
    assert_eq!(copy.step.id.as_str(), "a1-001");
    assert_eq!(
        copy.acquisition_lines()
            .map(|line| line.gem.as_str())
            .collect::<Vec<_>>(),
        ["B", "C", "A"]
    );
    assert!(!copy.skipped);
}

#[test]
fn optional_reward_without_targets_is_hidden() {
    let guide = reward_guide(true);
    let build = exile_core::acquire::BuildPlan::default();
    assert!(visible_steps(&guide, &Conditions::default(), Some(&build)).is_empty());
}

#[test]
fn nonoptional_reward_without_targets_is_skipped() {
    let guide = reward_guide(false);
    let build = exile_core::acquire::BuildPlan::default();
    let view = visible_steps(&guide, &Conditions::default(), Some(&build));
    assert_eq!(view.len(), 1);
    assert!(view[0].skipped);
}

#[test]
fn non_reward_optional_step_is_not_hidden() {
    let mut guide = reward_guide(true);
    guide.files[0].sections[0].steps[0].reward_offers.clear();
    let build = exile_core::acquire::BuildPlan::default();
    let view = visible_steps(&guide, &Conditions::default(), Some(&build));
    assert_eq!(view.len(), 1);
    assert!(!view[0].skipped);
}

#[test]
fn no_pob_preserves_old_view() {
    let guide = Guide::new(vec![act(1), act(2)]);
    for conditions in exile_core::guide::all_combinations() {
        let expected: Vec<_> = guide
            .files
            .iter()
            .flat_map(|f| &f.sections)
            .flat_map(|s| &s.steps)
            .filter(|s| s.when.matches(&conditions))
            .map(|s| &s.id)
            .collect();
        let view = visible_steps(&guide, &conditions, None);
        assert_eq!(
            view.iter().map(|v| &v.step.id).collect::<Vec<_>>(),
            expected
        );
        assert!(
            view.iter()
                .all(|v| !v.skipped && v.acquisition_lines().next().is_none())
        );
    }
}

#[test]
fn purchase_marker_uses_first_anchor_or_town_fallback() {
    use exile_core::{
        acquire,
        datapack::{Classes, VendorReward},
        guide::{When, purchase_marker},
        ids::GemId,
        pob,
        state::SlotState,
    };

    let mut pack =
        DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap();
    let pob = pob::parse(
        r#"<PathOfBuilding><Build className="Shadow"/><Skills><SkillSet id="1"><Skill><Gem nameSpec="Fireball"/></Skill></SkillSet></Skills></PathOfBuilding>"#,
        &pack,
    )
    .unwrap();
    let slot = SlotState {
        skill_set_selection: vec![true],
        ..SlotState::default()
    };
    let gem = GemId::from("Metadata/Items/Gems/SkillGemFireball");
    let offer = pack.quest_rewards.offers[&"a1q1".into()].clone();
    let quest = offer.quest.clone();
    pack.quest_rewards.offers.clear();
    pack.quest_rewards.offers.insert(
        "shop-offer".into(),
        exile_core::datapack::Offer {
            choices: Vec::new(),
            ..offer
        },
    );
    let vendor = |quest, act| VendorReward {
        gem: gem.clone(),
        quest,
        npc: "Metadata/NPC/Act1/Nessa".into(),
        act,
        classes: Classes::All,
    };
    let conditions = Conditions::default();
    for carry in [false, true] {
        let mut file = act(2);
        let steps = &mut file.sections[0].steps;
        let mut first = steps[3].clone();
        first.id = "field-start".into();
        steps.insert(0, first);
        let mut second = steps[0].clone();
        second.id = "field-end".into();
        steps.insert(1, second);
        steps[4].reward_offers.push("shop-offer".into());
        // These non-optional offer steps stay visible even with no currently selected line.
        steps[5].reward_offers.push("shop-offer".into());
        let mut guide = Guide::new(vec![act(1), file]);

        let rewards = &mut pack.vendor.as_mut().unwrap().rewards;
        *rewards = vec![vendor(quest.clone(), 2)];
        if carry {
            rewards.push(vendor("early-shop".into(), 1));
        }
        let build = acquire::plan(&slot, &pob, &pack);
        let marker = |guide: &Guide, pack: &DataPack, build: &acquire::BuildPlan| {
            let view = visible_steps(guide, &conditions, Some(build));
            purchase_marker(&view, build, &pack.names.areas, 2)
                .map(|i| view[i].step.id.as_str().to_owned())
        };
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("a2-003"));

        let steps = &mut guide.files[1].sections[0].steps;
        steps[4].when = When {
            league_start: Some(!conditions.league_start),
            ..When::default()
        };
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("a2-004"));

        let steps = &mut guide.files[1].sections[0].steps;
        steps[4].reward_offers.clear();
        steps[5].reward_offers.clear();
        steps[5].quest = Some("offerless-shop".into());
        pack.vendor.as_mut().unwrap().rewards[0].quest = "offerless-shop".into();
        let build = acquire::plan(&slot, &pob, &pack);
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("a2-004"));

        guide.files[1].sections[0].steps[5].quest = None;
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("a2-002"));
        let town = "1_2_town".into();
        pack.names.areas.get_mut(&town).unwrap().is_town = false;
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("field-end"));
        pack.names.areas.get_mut(&town).unwrap().is_town = true;

        let mut acquired = slot.clone();
        acquired.acquired.push(gem.clone());
        let build = acquire::plan(&acquired, &pob, &pack);
        assert_eq!(marker(&guide, &pack, &build), None);
    }
}
