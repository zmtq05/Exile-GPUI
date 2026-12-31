use std::path::Path;

use exile_core::datapack::DataPack;
use exile_core::game::Game;
use exile_core::guide::{
    Conditions, Guide, all_combinations, guide_files_in, read_guide_files, visible_steps,
};
use exile_core::log::LogEvent;
use exile_core::progress::{Progress, ProgressChange};
use exile_core::replay::{ReplayFailure, Variant, guide_walk, replay, replay_all};

const VARIANTS: [Variant; 3] = [Variant::Plain, Variant::TownRoundTrip, Variant::Reentry];

fn fixture(directory: &str) -> (Guide, DataPack) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let guide = read_guide_files(&guide_files_in(&root.join("guide").join(directory))).unwrap();
    let pack = DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    (guide, pack)
}

fn event(area: &str) -> LogEvent {
    LogEvent::AreaGenerated {
        level: 1,
        area: area.into(),
        seed: None,
    }
}

#[test]
fn fixture_guide_replays_clean() {
    let (guide, pack) = fixture("valid");
    let failures = replay_all(&guide, &pack, 3);
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn progress_fixture_replays_clean() {
    let (guide, pack) = fixture("progress");
    let view = visible_steps(&guide, &Conditions::default(), None);
    for variant in VARIANTS {
        let events = guide_walk(&view, &pack.names.areas, variant);
        let failures = replay(&events, &view, &pack.names.areas, 3, variant);
        assert!(failures.is_empty(), "{failures:#?}");
    }
}

#[test]
fn far_jump_changes_nothing_and_max_stays() {
    let (guide, pack) = fixture("progress");
    let view = visible_steps(&guide, &Conditions::default(), None);
    let events = [event("1_1_1"), event("1_1_4_1")];
    assert_eq!(
        replay(&events, &view, &pack.names.areas, 3, Variant::Plain),
        [ReplayFailure {
            variant: Variant::Plain,
            step: "s1".into(),
            area: "1_1_4_1".into(),
        }]
    );
    let mut progress = Progress::start(&view);
    progress.on_area(&"1_1_1".into(), 10_000, &view, &pack.names.areas, 3);
    let change = progress.on_area(&"1_1_4_1".into(), 20_000, &view, &pack.names.areas, 3);
    assert_eq!(progress.max.step.as_str(), "s1");
    assert_eq!(change, ProgressChange::default());
}

#[test]
fn walk_shapes() {
    let (guide, pack) = fixture("progress");
    let view = visible_steps(&guide, &Conditions::default(), None);
    let plain = ["1_1_1", "1_1_town", "1_1_2", "1_1_3", "1_1_town", "1_1_4_1"];
    assert_eq!(
        guide_walk(&view, &pack.names.areas, Variant::Plain),
        plain.map(event)
    );
    assert_eq!(
        guide_walk(&view, &pack.names.areas, Variant::Reentry),
        plain
            .into_iter()
            .flat_map(|area| [event(area), event(area)])
            .collect::<Vec<_>>()
    );
    assert_eq!(
        guide_walk(&view, &pack.names.areas, Variant::TownRoundTrip),
        [
            "1_1_1", "1_1_town", "1_1_1", "1_1_town", "1_1_2", "1_1_town", "1_1_2", "1_1_3",
            "1_1_town", "1_1_3", "1_1_town", "1_1_4_1", "1_1_town", "1_1_4_1",
        ]
        .map(event)
    );
}

#[test]
fn walk_town_pages_never_insert_a_trip_to_another_town() {
    let (mut guide, pack) = fixture("progress");
    guide.files[0].sections[0].pages.truncate(1);
    for area in ["1_1_town", "1_2_town"] {
        guide.files[0].sections[0].pages[0].area = area.into();
        let view = visible_steps(&guide, &Conditions::default(), None);
        assert_eq!(
            guide_walk(&view, &pack.names.areas, Variant::TownRoundTrip),
            [event(area)]
        );
    }
}

#[test]
fn walk_skips_trip_without_same_act_town() {
    let (guide, mut pack) = fixture("progress");
    pack.names.areas.get_mut(&"1_1_town".into()).unwrap().act = 2;
    let view = visible_steps(&guide, &Conditions::default(), None);
    assert_eq!(
        guide_walk(&view, &pack.names.areas, Variant::TownRoundTrip),
        ["1_1_1", "1_1_town", "1_1_2", "1_1_3", "1_1_town", "1_1_4_1"].map(event)
    );
    assert!(guide_walk(&[], &pack.names.areas, Variant::Plain).is_empty());
}

#[test]
fn walk_uses_first_town_in_area_id_order_until_act_changes() {
    let (mut guide, mut pack) = fixture("progress");
    guide.files[0].sections[0].pages.truncate(1);
    let mut second = guide.files[0].clone();
    second.meta.act = 2;
    second.sections[0].pages[0].area = "1_2_1".into();
    second.sections[0].pages[0].steps[0].id = "act2".into();
    guide.files.push(second);
    pack.names.areas.get_mut(&"1_2_town".into()).unwrap().act = 1;
    let view = visible_steps(&guide, &Conditions::default(), None);
    assert_eq!(
        guide_walk(&view, &pack.names.areas, Variant::TownRoundTrip),
        ["1_1_1", "1_1_town", "1_1_1", "1_2_1"].map(event)
    );
}

#[test]
fn replay_matches_full_view_progress_with_hidden_and_duplicate_ids() {
    let (mut guide, pack) = fixture("progress");
    let pages = &mut guide.files[0].sections[0].pages;
    pages[1].steps[1].when.optionals = Some(true);
    pages[2].steps[0].id = "s3".into();
    pages[1].steps[0]
        .refs
        .insert("next".into(), "area:1_1_3".into());
    let areas = &pack.names.areas;
    for lookahead in [0, 1, 3] {
        let mut expected = Vec::new();
        for conditions in all_combinations() {
            let view = visible_steps(&guide, &conditions, None);
            for variant in VARIANTS {
                let events = guide_walk(&view, areas, variant);
                let mut progress = Progress::start(&view);
                let mut now = 0;
                let mut failures = Vec::new();
                for event in &events {
                    let LogEvent::AreaGenerated { area, .. } = event else {
                        panic!("지역 생성 이벤트여야 합니다");
                    };
                    now += 10_000;
                    progress.on_area(area, now, &view, areas, lookahead);
                    let step = &progress.display.step;
                    let i = view.iter().position(|v| &v.step.id == step).unwrap();
                    let detour = variant == Variant::TownRoundTrip
                        && (areas[area].is_town || view[..=i].iter().any(|v| &v.page.area == area));
                    if &view[i].page.area != area && !detour {
                        failures.push(ReplayFailure {
                            variant,
                            step: step.clone(),
                            area: area.clone(),
                        });
                    }
                }
                assert_eq!(replay(&events, &view, areas, lookahead, variant), failures);
                expected.extend(failures.into_iter().map(|failure| (conditions, failure)));
            }
        }
        assert!(!expected.is_empty());
        assert_eq!(replay_all(&guide, &pack, lookahead), expected);
    }
}

#[test]
fn replay_ignores_non_area_events_and_reports_display_step() {
    let (guide, pack) = fixture("progress");
    let view = visible_steps(&guide, &Conditions::default(), None);
    let events = [
        LogEvent::WebRoot {
            patch: "3.29.3.4".into(),
        },
        event("1_1_2"),
        LogEvent::AreaEntered {
            name: "가상의 회랑".into(),
        },
        LogEvent::LevelUp {
            character: "Anonymous".into(),
            level: 2,
        },
        event("unknown"),
    ];
    assert_eq!(
        replay(&events, &view, &pack.names.areas, 3, Variant::Reentry),
        [ReplayFailure {
            variant: Variant::Reentry,
            step: "s6".into(),
            area: "unknown".into()
        }]
    );
}

#[test]
fn replay_all_preserves_conditions_variants_and_failures() {
    let (mut guide, pack) = fixture("progress");
    for uses_optionals in [false, true] {
        guide.files[0].sections[0].pages[1].steps[1].when.optionals =
            uses_optionals.then_some(true);
        let failures = replay_all(&guide, &pack, 0);
        for conditions in all_combinations() {
            for variant in VARIANTS {
                assert_eq!(
                    failures.iter().any(|(c, failure)| {
                        *c == conditions
                            && failure.variant == variant
                            && failure.step.as_str() == "s1"
                            && failure.area.as_str() == "1_1_2"
                    }),
                    uses_optionals || !conditions.optionals,
                    "{conditions:?}, {variant:?}"
                );
            }
        }
    }
}

#[test]
fn poe2_replays_only_league_start_and_used_optionals() {
    let (mut guide, mut pack) = fixture("progress");
    pack.meta.game = Game::Poe2;
    let expected = [(true, false), (false, false), (true, true), (false, true)].map(
        |(league_start, optionals)| Conditions {
            league_start,
            optionals,
            ..Conditions::default()
        },
    );
    for (uses_optionals, count) in [(false, 2), (true, 4)] {
        guide.files[0].sections[0].pages[1].steps[1].when.optionals =
            uses_optionals.then_some(true);
        let conditions: Vec<_> = replay_all(&guide, &pack, 0)
            .into_iter()
            .filter(|(_, failure)| {
                failure.variant == Variant::Plain && failure.area.as_str() == "1_1_2"
            })
            .map(|(conditions, _)| conditions)
            .collect();
        assert_eq!(conditions, &expected[..count]);
    }
}

#[test]
fn town_round_trip_is_a_detour_when_the_town_page_is_not_next() {
    let (guide, pack) = fixture("progress");
    let view = visible_steps(&guide, &Conditions::default(), None);
    let events = [event("1_1_2"), event("1_1_town"), event("1_1_2")];
    assert!(replay(&events, &view, &pack.names.areas, 3, Variant::TownRoundTrip).is_empty());

    let mut progress = Progress::start(&view);
    for (i, event) in ["1_1_2", "1_1_town", "1_1_2"].into_iter().enumerate() {
        progress.on_area(
            &event.into(),
            (i as u32 + 1) * 10_000,
            &view,
            &pack.names.areas,
            3,
        );
    }
    assert_eq!(progress.max.step.as_str(), "s6");
    assert_eq!(progress.display.step.as_str(), "s6");
}
