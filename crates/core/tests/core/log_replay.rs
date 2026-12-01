use std::path::Path;

use exile_core::datapack::DataPack;
use exile_core::game::Game;
use exile_core::guide::{
    Conditions, Guide, all_combinations, guide_files_in, read_guide_files, visible_steps,
};
use exile_core::log::LogEvent;
use exile_core::progress::{Progress, ProgressNotice};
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
fn far_jump_is_off_route_and_max_stays() {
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
    assert_eq!(
        change.notice,
        Some(ProgressNotice::OffRoute("1_1_4_1".into()))
    );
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
fn walk_town_steps_never_insert_a_trip_to_another_town() {
    let (mut guide, pack) = fixture("progress");
    guide.files[0].sections[0].steps.truncate(1);
    for area in ["1_1_town", "1_2_town"] {
        guide.files[0].sections[0].steps[0].target_area = Some(area.into());
        let view = visible_steps(&guide, &Conditions::default(), None);
        assert_eq!(
            guide_walk(&view, &pack.names.areas, Variant::TownRoundTrip),
            [event(area)]
        );
    }
}

#[test]
fn walk_ignores_no_target_and_missing_same_act_town() {
    let (mut guide, mut pack) = fixture("progress");
    guide.files[0].sections[0].steps[1].target_area = None;
    guide.files[0].sections[0].steps[2].target_area = Some("1_1_1".into());
    pack.names.areas.get_mut(&"1_1_town".into()).unwrap().act = 2;
    let view = visible_steps(&guide, &Conditions::default(), None);
    assert_eq!(
        guide_walk(&view, &pack.names.areas, Variant::TownRoundTrip),
        ["1_1_1", "1_1_town", "1_1_2", "1_1_3", "1_1_town", "1_1_4_1"].map(event)
    );
    assert!(guide_walk(&[], &pack.names.areas, Variant::Plain).is_empty());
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
        event("1_1_1"),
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
            step: "s1".into(),
            area: "unknown".into()
        }]
    );
}

#[test]
fn replay_all_preserves_conditions_variants_and_failures() {
    let (guide, pack) = fixture("progress");
    let failures = replay_all(&guide, &pack, 0);
    for conditions in all_combinations() {
        for variant in VARIANTS {
            assert!(
                failures.iter().any(|(c, failure)| {
                    *c == conditions
                        && failure.variant == variant
                        && failure.step.as_str() == "s1"
                        && failure.area.as_str() == "1_1_2"
                }),
                "누락: {conditions:?}, {variant:?}"
            );
        }
    }
}

#[test]
fn town_round_trip_preserves_unfinished_steps_for_all_variants() {
    let (mut guide, pack) = fixture("progress");
    guide.files[0].sections[0].steps[8].target_area = Some("1_1_2".into());
    let view = visible_steps(&guide, &Conditions::default(), None);
    let events = [event("1_1_2"), event("1_1_town"), event("1_1_2")];
    for variant in VARIANTS {
        assert!(replay(&events, &view, &pack.names.areas, 3, variant).is_empty());
    }
}
