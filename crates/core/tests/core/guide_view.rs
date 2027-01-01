use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use exile_core::datapack::DataPack;
use exile_core::game::Game;
use exile_core::guide::conditions::Conditions;
use exile_core::guide::placeholder::{
    Direction, Piece, SpanKind, TemplateError, parse_template, render_spans,
};
use exile_core::guide::suggest::suggest;
use exile_core::guide::view::{Guide, guide_files_in, read_guide_files, visible_steps};
use exile_core::guide::{Page, Section, parse_file};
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
fn optionals_filter_visible_steps_and_combine_with_league_start() {
    let mut file = act(1);
    let steps = &mut file.sections[0].pages[1].steps;
    steps[1].when.optionals = Some(true);
    steps[2].when.optionals = Some(true);
    steps[3].when.optionals = Some(false);
    let guide = Guide::new(vec![file]);

    for (optionals, league_start, expected) in [
        (false, true, &["a1-003", "a1-006"][..]),
        (false, false, &["a1-003", "a1-006"]),
        (true, true, &["a1-003", "a1-004"]),
        (true, false, &["a1-003", "a1-004", "a1-005"]),
    ] {
        let conditions = Conditions {
            optionals,
            league_start,
            ..Conditions::default()
        };
        let steps = visible_steps(&guide, &conditions, None);
        assert_eq!(
            steps
                .iter()
                .filter(|v| v.page.area.as_str() == "1_1_town")
                .map(|v| v.step.id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn optional_predicates_are_found_in_later_acts_even_when_hidden() {
    let mut guide = Guide::new(vec![act(1), act(2)]);
    assert!(!guide.uses_optionals());
    let step = &mut guide.files[1].sections[0].pages[0].steps[0];
    step.when.optionals = Some(false);
    assert!(guide.uses_optionals());
}

#[test]
fn picture_hint_is_first_visible_one_on_the_whole_current_page() {
    use exile_core::guide::view::{first_picture_hint, page};

    let mut file = act(1);
    file.sections[0].pages[0].steps[1].hint = Some("previous-page".into());
    let steps = &mut file.sections[0].pages[1].steps;
    steps[1].hint = Some("optional".into());
    steps[1].when.optionals = Some(true);
    steps[3].hint = Some("last-in-town".into());
    let guide = Guide::new(vec![file]);
    for (optionals, expected) in [(false, "last-in-town"), (true, "optional")] {
        let c = Conditions {
            optionals,
            ..Conditions::default()
        };
        let view = visible_steps(&guide, &c, None);
        let town = view
            .iter()
            .position(|v| v.step.id.as_str() == "a1-006")
            .unwrap();
        assert_eq!(first_picture_hint(&view[page(&view, town)]), Some(expected));
        assert_eq!(first_picture_hint(&view[page(&view, town + 1)]), None);
    }
}

#[test]
fn order_across_acts() {
    let guide = Guide::new(vec![act(2), act(1)]);
    let steps = visible_steps(&guide, &Conditions::default(), None);
    assert_eq!(steps[0].act, 1);
    assert_eq!(steps[0].step.id.as_str(), "a1-001");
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
fn hint_emphasis_colors_only_its_label() {
    let pack =
        DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap();
    let pieces = parse_template("앞 {@hint:갈림길}에서").unwrap();
    let spans = render_spans(&pieces, &BTreeMap::new(), &pack);
    assert_eq!(
        spans
            .iter()
            .map(|s| (s.kind, s.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (SpanKind::Plain, "앞 "),
            (SpanKind::Hint, "갈림길"),
            (SpanKind::Plain, "에서")
        ]
    );
    assert_eq!(
        parse_template("{@hint: }"),
        Err(TemplateError::EmptyHint { at: 0 })
    );
}

#[test]
fn route_direction_indices_follow_clockwise_arrows() {
    for (index, arrow) in "↑↗→↘↓↙←↖".chars().enumerate() {
        assert_eq!(Direction::arrow_at(index as u64), Some(arrow));
    }
    assert_eq!(Direction::arrow_at(8), None);
    assert_eq!(Direction::arrow_at(u64::MAX), None);
}

#[test]
fn render_splits_each_direction_from_surrounding_plain_text() {
    use SpanKind::{Direction as Arrow, Plain};

    let pack =
        DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap();
    let refs = BTreeMap::new();
    for (text, expected) in [
        (
            "← 방향으로 이동",
            &[(Arrow(Direction::Left), "←"), (Plain, " 방향으로 이동")][..],
        ),
        (
            "방향 ↑↗→↘↓↙←↖",
            &[
                (Plain, "방향 "),
                (Arrow(Direction::Up), "↑"),
                (Arrow(Direction::UpRight), "↗"),
                (Arrow(Direction::Right), "→"),
                (Arrow(Direction::DownRight), "↘"),
                (Arrow(Direction::Down), "↓"),
                (Arrow(Direction::DownLeft), "↙"),
                (Arrow(Direction::Left), "←"),
                (Arrow(Direction::UpLeft), "↖"),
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
            (SpanKind::Direction(Direction::UpRight), "↗"),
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

fn nth_step(section: &mut exile_core::guide::Section, n: usize) -> &mut exile_core::guide::Step {
    section
        .pages
        .iter_mut()
        .flat_map(|page| page.steps.iter_mut())
        .nth(n)
        .unwrap()
}

fn reward_guide(optional: bool) -> Guide {
    let mut file = act(1);
    file.sections.truncate(1);
    file.sections[0].pages.truncate(1);
    file.sections[0].pages[0].steps.truncate(1);
    let step = &mut file.sections[0].pages[0].steps[0];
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
        &guide.files[0].sections[0].pages[0].steps[0]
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
    guide.files[0].sections[0].pages[0].steps[0]
        .reward_offers
        .clear();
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
            .flat_map(|s| &s.pages)
            .flat_map(|p| &p.steps)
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
        state::{GemChoice, SlotState},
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
        let mut first = file.sections[0].pages[2].steps[0].clone();
        first.id = "field-start".into();
        let mut second = first.clone();
        second.id = "field-end".into();
        let area = file.sections[0].pages[2].area.clone();
        file.sections[0].pages.insert(
            0,
            Page {
                area,
                steps: vec![first, second],
            },
        );
        nth_step(&mut file.sections[0], 4)
            .reward_offers
            .push("shop-offer".into());
        let shop = nth_step(&mut file.sections[0], 5);
        shop.reward_offers.push("shop-offer".into());
        shop.optional = true;
        let mut guide = Guide::new(vec![act(1), file]);

        let rewards = &mut pack.vendor.as_mut().unwrap().rewards;
        *rewards = vec![vendor(quest.clone(), 2)];
        if carry {
            rewards.push(vendor("early-shop".into(), 1));
        }
        let build = acquire::plan(&slot, &pob, &pack);
        let marker = |guide: &Guide, pack: &DataPack, build: &acquire::BuildPlan| {
            let view = visible_steps(guide, &conditions, Some(build));
            let i = purchase_marker(&view, build, &pack.names.areas, 2)?;
            let id = view[i].step.id.as_str();
            assert!(!view[i].skipped, "{id} 단계 건너뜀 (이월={carry})");
            Some(id.to_owned())
        };
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("a2-003"));

        nth_step(&mut guide.files[1].sections[0], 4).when = When {
            league_start: Some(!conditions.league_start),
            ..When::default()
        };
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("a2-004"));

        let mut acquired = slot.clone();
        acquired.acquired.push(gem.clone());
        let mut skipped = slot.clone();
        skipped.gem_choices.insert(gem.clone(), GemChoice::Skip);
        for excluded in [&acquired, &skipped] {
            let build = acquire::plan(excluded, &pob, &pack);
            let view = visible_steps(&guide, &conditions, Some(&build));
            assert!(!view.iter().any(|v| v.step.id.as_str() == "a2-004"));
        }

        nth_step(&mut guide.files[1].sections[0], 4)
            .reward_offers
            .clear();
        let offerless = nth_step(&mut guide.files[1].sections[0], 5);
        offerless.reward_offers.clear();
        offerless.quest = Some("offerless-shop".into());
        pack.vendor.as_mut().unwrap().rewards[0].quest = "offerless-shop".into();
        let build = acquire::plan(&slot, &pob, &pack);
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("a2-004"));

        nth_step(&mut guide.files[1].sections[0], 5).quest = None;
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("a2-002"));
        let town = "1_2_town".into();
        pack.names.areas.get_mut(&town).unwrap().is_town = false;
        assert_eq!(marker(&guide, &pack, &build).as_deref(), Some("field-end"));
        pack.names.areas.get_mut(&town).unwrap().is_town = true;

        let build = acquire::plan(&acquired, &pob, &pack);
        assert_eq!(marker(&guide, &pack, &build), None);
    }
}

fn pages_guide(sections: &[&[(&str, &str, bool)]]) -> Guide {
    let mut file = act(1);
    let prototype = file.sections[0].pages[0].steps[0].clone();
    file.sections = sections
        .iter()
        .enumerate()
        .map(|(n, pages)| Section {
            id: format!("s{n}"),
            pages: pages
                .iter()
                .map(|(id, area, league_start_only)| {
                    let mut step = prototype.clone();
                    step.id = (*id).into();
                    step.when.league_start = league_start_only.then_some(true);
                    Page {
                        area: (*area).into(),
                        steps: vec![step],
                    }
                })
                .collect(),
        })
        .collect();
    Guide::new(vec![file])
}

fn page_ids(guide: &Guide, league_start: bool) -> Vec<Vec<String>> {
    use exile_core::guide::view::page;

    let conditions = Conditions {
        league_start,
        ..Conditions::default()
    };
    let view = visible_steps(guide, &conditions, None);
    let mut pages = Vec::new();
    let mut next = 0;
    while next < view.len() {
        let range = page(&view, next);
        next = range.end;
        pages.push(
            view[range]
                .iter()
                .map(|v| v.step.id.as_str().to_owned())
                .collect(),
        );
    }
    pages
}

#[test]
fn same_area_pages_split_by_a_hidden_page_are_one_page() {
    let guide = pages_guide(&[&[
        ("a", "1_1_2", false),
        ("hidden", "1_1_town", true),
        ("c", "1_1_2", false),
        ("d", "1_1_3", false),
    ]]);
    assert_eq!(page_ids(&guide, false), [vec!["a", "c"], vec!["d"]]);
    assert_eq!(
        page_ids(&guide, true),
        [vec!["a"], vec!["hidden"], vec!["c"], vec!["d"]]
    );
}

#[test]
fn adjacent_same_area_pages_without_a_hidden_page_stay_separate() {
    let guide = pages_guide(&[&[
        ("a", "1_1_2", false),
        ("b", "1_1_2", false),
        ("c", "1_1_3", false),
    ]]);
    assert_eq!(page_ids(&guide, false), [vec!["a"], vec!["b"], vec!["c"]]);
}

#[test]
fn hidden_pages_only_merge_within_a_section() {
    let guide = pages_guide(&[
        &[("a", "1_1_2", false)],
        &[("hidden", "1_1_town", true)],
        &[("c", "1_1_2", false)],
    ]);
    assert_eq!(page_ids(&guide, false), [vec!["a"], vec!["c"]]);
    let guide = pages_guide(&[
        &[("hidden", "1_1_town", true), ("a", "1_1_2", false)],
        &[("c", "1_1_2", false)],
    ]);
    assert_eq!(page_ids(&guide, false), [vec!["a"], vec!["c"]]);
}

#[test]
fn merged_pages_run_together_with_two_hidden_pages_between() {
    let guide = pages_guide(&[&[
        ("a", "1_1_2", false),
        ("h1", "1_1_town", true),
        ("h2", "1_1_3", true),
        ("c", "1_1_2", false),
    ]]);
    assert_eq!(page_ids(&guide, false), [vec!["a", "c"]]);
}

#[test]
fn campaign_reward_hand_ins_explain_how_to_change_choices() {
    for (act, id) in [(3, "a3.G3_town.servi"), (4, "a4.G4_11_1a.kaimana")] {
        let path = manifest().join(format!("../../guide-poe2/act-{act}.toml"));
        let guide = read_guide_files(&[path]).unwrap();
        let view = visible_steps(&guide, &Conditions::default(), None);
        let hand_in = view.iter().find(|v| v.step.id.as_str() == id).unwrap();
        let detail = hand_in.step.sub.join(" ");
        assert!(
            detail.contains("패시브 스킬 화면") && detail.contains("변경 가능"),
            "{detail}"
        );
    }
}

#[test]
fn whakapanu_shows_shark_fin_before_hand_in() {
    let guide = read_guide_files(&[manifest().join("../../guide-poe2/act-4.toml")]).unwrap();
    let fin = Piece::QuestItem("상어 지느러미".into());
    for conditions in exile_core::guide::all_combinations() {
        let view = visible_steps(&guide, &conditions, None);
        let hand_in = view
            .iter()
            .position(|v| {
                v.page.area.as_str() == "G4_11_1a" && v.step.text.contains("상어 지느러미 전달")
            })
            .unwrap();
        let pickup = view[..hand_in]
            .iter()
            .filter(|v| v.page.area.as_str() == "G4_3_1")
            .flat_map(|v| std::iter::once(&v.step.text).chain(&v.step.sub))
            .any(|line| parse_template(line).unwrap().contains(&fin));
        assert!(pickup, "{conditions:?}");
    }
}

#[test]
fn blackjaw_explains_flame_core_use() {
    use exile_core::guide::Icon;

    let guide = read_guide_files(&[manifest().join("../../guide-poe2/act-3.toml")]).unwrap();
    for conditions in exile_core::guide::all_combinations() {
        let view = visible_steps(&guide, &conditions, None);
        let sanctum = view
            .iter()
            .position(|v| v.step.id.as_str() == "a3.G3_6_1.sanctum")
            .unwrap();
        let boss = view[..sanctum]
            .iter()
            .find(|v| v.step.id.as_str() == "a3.G3_6_1.blackjaw")
            .unwrap();
        let kill = boss.step.sub.iter().any(|line| {
            let pieces = parse_template(line).unwrap();
            pieces.contains(&Piece::Icon(Icon::Kill))
                && pieces.windows(2).any(|pair| {
                    matches!(pair, [Piece::QuestItem(item), Piece::Text(text)]
                        if item == "화염 핵" && text.contains("우클릭") && text.contains("화염 저항 +10%"))
                })
        });
        assert!(kill, "{conditions:?}");
    }
}

#[test]
fn act_three_waypoint_shares_exit_page_only_without_league_start() {
    use exile_core::guide::view::page;

    let root = manifest().join("../../guide");
    let guide = read_guide_files(&guide_files_in(&root)).unwrap();
    for (league_start, waypoint, same_page) in [
        (true, "a3.1_3_15.d89dd0", false),
        (false, "a3.1_3_15.35ab8d", true),
    ] {
        let conditions = Conditions {
            league_start,
            ..Conditions::default()
        };
        let view = visible_steps(&guide, &conditions, None);
        let at = |id: &str| view.iter().position(|v| v.step.id.as_str() == id).unwrap();
        assert_eq!(
            page(&view, at(waypoint)) == page(&view, at("a3.1_3_15.3c7b71")),
            same_page
        );
    }
}

#[test]
fn display_ranges_partition_visible_steps_for_each_condition_combination() {
    use exile_core::guide::{When, all_combinations, page};

    let mut file = act(1);
    let template = file.sections[0].pages[0].steps[0].clone();
    let step = |id: String, when| {
        let mut step = template.clone();
        step.id = exile_core::ids::StepId(id);
        step.when = when;
        step
    };
    let combinations = all_combinations();
    let gated = combinations
        .iter()
        .enumerate()
        .map(|(index, c)| {
            step(
                format!("match-{index}"),
                When {
                    bandit: Some(vec![c.bandit]),
                    league_start: Some(c.league_start),
                    library: Some(c.library),
                    optionals: Some(c.optionals),
                },
            )
        })
        .collect();
    file.sections.truncate(1);
    file.sections[0].pages = vec![
        Page {
            area: "synthetic-a".into(),
            steps: vec![step("first".into(), When::default())],
        },
        Page {
            area: "synthetic-b".into(),
            steps: vec![step(
                "optional".into(),
                When {
                    optionals: Some(true),
                    ..When::default()
                },
            )],
        },
        Page {
            area: "synthetic-a".into(),
            steps: gated,
        },
        Page {
            area: "synthetic-c".into(),
            steps: vec![step("last".into(), When::default())],
        },
    ];
    let guide = Guide::new(vec![file]);
    for (step, c) in combinations.iter().enumerate() {
        let view = visible_steps(&guide, c, None);
        let matched = format!("match-{step}");
        let (expected_ids, ranges) = if c.optionals {
            (
                vec!["first", "optional", matched.as_str(), "last"],
                vec![0..1, 1..2, 2..3, 3..4],
            )
        } else {
            (vec!["first", matched.as_str(), "last"], vec![0..2, 2..3])
        };
        assert_eq!(
            view.iter().map(|v| v.step.id.as_str()).collect::<Vec<_>>(),
            expected_ids,
            "step={step} {c:?}"
        );
        let mut cursor = 0;
        for range in ranges {
            assert_eq!(range.start, cursor, "step={step}");
            for index in range.clone() {
                assert_eq!(page(&view, index), range, "step={step} index={index}");
            }
            cursor = range.end;
        }
        assert_eq!(cursor, view.len(), "step={step}");
    }
}
