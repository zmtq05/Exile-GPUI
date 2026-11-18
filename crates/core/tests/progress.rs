use std::collections::BTreeMap;
use std::path::Path;

use exile_core::datapack::{AreaEntry, DataPack};
use exile_core::guide::{Conditions, Guide, read_guide_files, visible_steps};
use exile_core::ids::AreaId;
use exile_core::progress::{Progress, ProgressChange, ProgressNotice, StepPos};

fn fixture() -> (Guide, BTreeMap<AreaId, AreaEntry>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let guide = read_guide_files(&[root.join("guide/progress/act-1.toml")]).unwrap();
    let pack = DataPack::load(&root.join("datapack-mini")).unwrap();
    (guide, pack.names.areas)
}

fn route_fixture(steps: &[(&str, &str)]) -> (Guide, BTreeMap<AreaId, AreaEntry>) {
    let (mut guide, areas) = fixture();
    let prototype = guide.files[0].sections[0].steps[0].clone();
    guide.files[0].sections[0].steps = steps
        .iter()
        .map(|(id, area)| {
            let mut step = prototype.clone();
            step.id = (*id).into();
            step.target_area = Some((*area).into());
            step
        })
        .collect();
    (guide, areas)
}

fn pos(id: &str) -> StepPos {
    StepPos {
        step: id.into(),
        act: 1,
    }
}

fn at(id: &str) -> Progress {
    Progress {
        max: pos(id),
        display: pos(id),
        last_area: None,
        last_manual_at: None,
    }
}

fn moved() -> ProgressChange {
    ProgressChange {
        max_changed: true,
        display_changed: true,
        notice: None,
    }
}

#[test]
fn reentry_ignored() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    assert_eq!(p, at("s1"));
    assert_eq!(
        p.on_area(&"1_1_1".into(), 0, &view, &areas, 3),
        ProgressChange::default()
    );
    let before = p.clone();
    assert_eq!(
        p.on_area(&"1_1_1".into(), 1, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!(p, before);
}

#[test]
fn forward_skips_same_area_run() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s2");
    assert_eq!(p.on_area(&"1_1_2".into(), 0, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("s6"), pos("s6")));
}

#[test]
fn manual_hold_two_seconds() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    assert_eq!(p.next(&view, 0), moved());
    assert_eq!(p.last_manual_at, Some(0));
    assert_eq!(
        p.on_area(&"1_1_2".into(), 1999, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!((&p.max, &p.display), (&pos("s2"), &pos("s2")));
    assert_eq!(p.last_area, Some("1_1_2".into()));
    assert_eq!(p.on_area(&"1_1_3".into(), 2000, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("s8"), pos("s8")));
}

#[test]
fn manual_hold_wraps_clock_and_deduplicates_held_event() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s1");
    p.next(&view, u32::MAX - 999);
    assert_eq!(
        p.on_area(&"1_1_2".into(), 999, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!(
        p.on_area(&"1_1_2".into(), 1000, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!(p.max, pos("s2"));
    assert_eq!(p.on_area(&"1_1_3".into(), 1000, &view, &areas, 3), moved());
}

#[test]
fn town_rule_only_next_page() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s6");
    assert_eq!(
        p.on_area(&"1_1_town".into(), 0, &view, &areas, 3),
        ProgressChange {
            display_changed: true,
            ..ProgressChange::default()
        }
    );
    assert_eq!((p.max, p.display), (pos("s6"), pos("s2")));
    let mut p = at("s8");
    assert_eq!(p.on_area(&"1_1_town".into(), 0, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("s9"), pos("s9")));
}

#[test]
fn town_page_right_after_multi_step_page_moves_both() {
    let (mut guide, areas) = fixture();
    guide.files[0].sections[0].steps[8].target_area = Some("1_1_2".into());
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s6");
    assert_eq!(p.on_area(&"1_1_town".into(), 0, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("s9"), pos("s9")));
}

#[test]
fn town_passing_page_blocks_forward_match() {
    let (mut guide, areas) = fixture();
    for step in &mut guide.files[0].sections[0].steps[1..6] {
        step.passing = true;
    }
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s1");
    let change = p.on_area(&"1_1_town".into(), 0, &view, &areas, 3);
    assert_eq!(
        change.notice,
        Some(ProgressNotice::OffRoute("1_1_town".into()))
    );
    assert!(!change.max_changed && !change.display_changed);
    assert_eq!(p.max, pos("s1"));
}

#[test]
fn backward_moves_display_only() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s8");
    assert_eq!(
        p.on_area(&"1_1_1".into(), 0, &view, &areas, 3),
        ProgressChange {
            display_changed: true,
            ..ProgressChange::default()
        }
    );
    assert_eq!((p.max, p.display), (pos("s8"), pos("s1")));
}

#[test]
fn off_route_beyond_lookahead() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s1");
    assert_eq!(
        p.on_area(&"1_1_4_1".into(), 0, &view, &areas, 3),
        ProgressChange {
            notice: Some(ProgressNotice::OffRoute("1_1_4_1".into())),
            ..ProgressChange::default()
        }
    );
    assert_eq!((&p.max, &p.display), (&pos("s1"), &pos("s1")));
    assert_eq!(p.last_area, Some("1_1_4_1".into()));
}

#[test]
fn lookahead_boundary_and_zero() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s1");
    assert_eq!(p.on_area(&"1_1_3".into(), 0, &view, &areas, 3), moved());
    assert_eq!(p.max, pos("s8"));
    let mut p = at("s1");
    assert_eq!(
        p.on_area(&"1_1_town".into(), 0, &view, &areas, 0).notice,
        Some(ProgressNotice::OffRoute("1_1_town".into()))
    );
}

#[test]
fn n_shorts_move_n_pages() {
    let (guide, _) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    assert_eq!(view.len(), 10);
    let mut p = Progress::start(&view);
    for now in 0..3 {
        assert_eq!(p.next(&view, now), moved());
    }
    assert_eq!((&p.max, &p.display), (&pos("s8"), &pos("s8")));
    assert_eq!(p.prev(&view, 10), moved());
    assert_eq!((p.max, p.display), (pos("s6"), pos("s6")));
    assert_eq!(p.last_manual_at, Some(10));
}

#[test]
fn mid_page_position_acts_as_its_page() {
    let (guide, _) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s4");
    assert_eq!(p.next(&view, 0), moved());
    assert_eq!(p.display, pos("s6"));
    let mut p = at("s4");
    assert_eq!(p.prev(&view, 0), moved());
    assert_eq!(p.display, pos("s1"));
}

#[test]
fn edges_notify() {
    let (guide, _) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    for (id, next, notice) in [
        ("s1", false, ProgressNotice::StartReached),
        ("s10", true, ProgressNotice::EndReached),
    ] {
        let mut p = at(id);
        let before = p.clone();
        let change = if next {
            p.next(&view, 9)
        } else {
            p.prev(&view, 9)
        };
        assert_eq!(
            change,
            ProgressChange {
                notice: Some(notice),
                ..ProgressChange::default()
            }
        );
        assert_eq!(p, before);
    }
}

#[test]
fn manual_moves_from_display_not_max() {
    let (guide, _) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s8");
    p.display = pos("s1");
    assert_eq!(p.next(&view, 0), moved());
    assert_eq!((p.max, p.display), (pos("s2"), pos("s2")));
}

#[test]
fn fast_forward_rules() {
    let (guide, _) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s1");
    p.last_area = Some("1_1_3".into());
    p.last_manual_at = Some(1);
    assert_eq!(p.fast_forward(&view), moved());
    assert_eq!((&p.max, &p.display), (&pos("s8"), &pos("s8")));
    assert_eq!(p.last_manual_at, None);
    for area in [Some("1_1_1".into()), None] {
        p.last_area = area;
        p.last_manual_at = Some(5);
        let before = p.clone();
        assert_eq!(
            p.fast_forward(&view),
            ProgressChange {
                notice: Some(ProgressNotice::NoTarget),
                ..ProgressChange::default()
            }
        );
        assert_eq!(p, before);
    }
    p.last_area = Some("1_1_town".into());
    p.display = pos("s1");
    assert_eq!(p.fast_forward(&view), moved());
    assert_eq!((p.max, p.display), (pos("s2"), pos("s2")));
}

#[test]
fn reset_and_relocate() {
    let (guide, _) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s8");
    p.last_manual_at = Some(1);
    p.last_area = Some("1_1_3".into());
    assert_eq!(p.reset(&view), moved());
    assert_eq!((&p.max, &p.display), (&pos("s1"), &pos("s1")));
    assert_eq!(p.last_manual_at, None);
    assert_eq!(p.last_area, Some("1_1_3".into()));
    assert_eq!(p.reset(&view), ProgressChange::default());
    p.max = pos("missing");
    p.display = StepPos {
        step: "also-missing".into(),
        act: 2,
    };
    assert_eq!(
        p.relocate(&view),
        ProgressChange {
            notice: Some(ProgressNotice::Relocated),
            ..moved()
        }
    );
    assert_eq!((&p.max, &p.display), (&pos("s1"), &pos("s1")));
    let before = p.clone();
    assert_eq!(p.relocate(&view), ProgressChange::default());
    assert_eq!(p, before);
}

#[test]
fn relocate_each_position_to_its_own_act() {
    let (mut guide, _) = fixture();
    let mut act2 = guide.files[0].clone();
    act2.meta.act = 2;
    for step in &mut act2.sections[0].steps {
        step.id = format!("act2-{}", step.id).as_str().into();
    }
    guide.files.push(act2);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s8");
    p.display = StepPos {
        step: "missing".into(),
        act: 2,
    };
    assert_eq!(
        p.relocate(&view),
        ProgressChange {
            display_changed: true,
            notice: Some(ProgressNotice::Relocated),
            ..ProgressChange::default()
        }
    );
    assert_eq!(p.max, pos("s8"));
    assert_eq!(
        p.display,
        StepPos {
            step: "act2-s1".into(),
            act: 2
        }
    );
}

#[test]
fn step_pos_serialization_preserves_identity() {
    let position = pos("s8");
    let json = serde_json::to_string(&position).unwrap();
    assert_eq!(json, r#"{"step":"s8","act":1}"#);
    assert_eq!(serde_json::from_str::<StepPos>(&json).unwrap(), position);
}

#[test]
fn route_town_return_shows_unfinished_page() {
    let (guide, areas) = route_fixture(&[
        ("H1", "1_1_2"),
        ("H2", "1_1_2"),
        ("H3", "1_1_2"),
        ("T", "1_1_town"),
        ("Y", "1_1_3"),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    p.on_area(&"1_1_2".into(), 0, &view, &areas, 3);
    assert_eq!(
        p.on_area(&"1_1_town".into(), 10_000, &view, &areas, 3),
        moved()
    );
    let change = p.on_area(&"1_1_2".into(), 20_000, &view, &areas, 3);
    assert!(!change.max_changed && change.display_changed && change.notice.is_none());
    assert_eq!((&p.max, &p.display), (&pos("T"), &pos("H1")));
    assert_eq!(
        p.on_area(&"1_1_3".into(), 30_000, &view, &areas, 3),
        moved()
    );
    assert_eq!((p.max, p.display), (pos("Y"), pos("Y")));
}

#[test]
fn route_town_chain_searches_from_display_ahead_of_max() {
    let (guide, areas) = route_fixture(&[
        ("R1", "1_1_2"),
        ("T6", "1_1_town"),
        ("T7", "1_2_town"),
        ("Z", "1_1_3"),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    // Positions saved independently (e.g. relocated per act) can leave display ahead of max.
    let mut p = at("R1");
    p.display = pos("T6");
    let change = p.on_area(&"1_2_town".into(), 0, &view, &areas, 3);
    assert!(!change.max_changed && change.display_changed && change.notice.is_none());
    assert_eq!((&p.max, &p.display), (&pos("R1"), &pos("T7")));
    assert_eq!(
        p.on_area(&"1_1_3".into(), 10_000, &view, &areas, 3),
        moved()
    );
    assert_eq!((p.max, p.display), (pos("Z"), pos("Z")));
}

#[test]
fn route_natural_town_round_trip_advances_to_next_area_occurrence() {
    let (guide, areas) = route_fixture(&[
        ("A1", "1_1_2"),
        ("A-run", "1_1_2"),
        ("T", "1_1_town"),
        ("A2", "1_1_2"),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    p.on_area(&"1_1_2".into(), 0, &view, &areas, 3);
    p.on_area(&"1_1_town".into(), 10_000, &view, &areas, 3);
    assert_eq!((&p.max, &p.display), (&pos("T"), &pos("T")));
    assert_eq!(
        p.on_area(&"1_1_2".into(), 20_000, &view, &areas, 3),
        moved()
    );
    assert_eq!((p.max, p.display), (pos("A2"), pos("A2")));
}

#[test]
fn route_backward_town_visit_does_not_jump_to_later_revisit() {
    let (guide, areas) = route_fixture(&[
        ("T", "1_1_town"),
        ("A1", "1_1_2"),
        ("B", "1_1_3"),
        ("C", "1_1_4_1"),
        ("A2", "1_1_2"),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("A1");
    p.on_area(&"1_1_town".into(), 0, &view, &areas, 3);
    assert_eq!((&p.max, &p.display), (&pos("A1"), &pos("T")));
    let change = p.on_area(&"1_1_2".into(), 10_000, &view, &areas, 3);
    assert!(!change.max_changed && change.display_changed && change.notice.is_none());
    assert_eq!((p.max, p.display), (pos("A1"), pos("A1")));
}
