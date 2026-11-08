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
    let view = visible_steps(&guide, &Conditions::default());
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
    let view = visible_steps(&guide, &Conditions::default());
    let mut p = at("s2");
    assert_eq!(p.on_area(&"1_1_2".into(), 0, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("s6"), pos("s6")));
}

#[test]
fn manual_hold_two_seconds() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default());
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
    let view = visible_steps(&guide, &Conditions::default());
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
fn town_rule_only_next_segment() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default());
    let mut p = at("s6");
    assert_eq!(
        p.on_area(&"1_1_town".into(), 0, &view, &areas, 3),
        ProgressChange {
            display_changed: true,
            ..ProgressChange::default()
        }
    );
    assert_eq!((p.max, p.display), (pos("s6"), pos("s5")));
    let mut p = at("s8");
    assert_eq!(p.on_area(&"1_1_town".into(), 0, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("s9"), pos("s9")));
}

#[test]
fn town_passing_first_step_blocks_forward_match() {
    let (mut guide, areas) = fixture();
    guide.files[0].sections[0].steps[1].passing = true;
    let view = visible_steps(&guide, &Conditions::default());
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
    let view = visible_steps(&guide, &Conditions::default());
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
    let view = visible_steps(&guide, &Conditions::default());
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
    let view = visible_steps(&guide, &Conditions::default());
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
fn n_shorts_move_n_visible_steps() {
    let (guide, _) = fixture();
    let view = visible_steps(&guide, &Conditions::default());
    assert_eq!(view.len(), 10);
    let mut p = Progress::start(&view);
    for now in 0..5 {
        assert_eq!(p.next(&view, now), moved());
    }
    assert_eq!((&p.max, &p.display), (&pos("s6"), &pos("s6")));
    assert_eq!(p.prev(&view, 10), moved());
    assert_eq!((p.max, p.display), (pos("s5"), pos("s5")));
    assert_eq!(p.last_manual_at, Some(10));
}

#[test]
fn edges_notify() {
    let (guide, _) = fixture();
    let view = visible_steps(&guide, &Conditions::default());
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
    let view = visible_steps(&guide, &Conditions::default());
    let mut p = at("s8");
    p.display = pos("s1");
    assert_eq!(p.next(&view, 0), moved());
    assert_eq!((p.max, p.display), (pos("s2"), pos("s2")));
}

#[test]
fn fast_forward_rules() {
    let (guide, _) = fixture();
    let view = visible_steps(&guide, &Conditions::default());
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
    let view = visible_steps(&guide, &Conditions::default());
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
    let view = visible_steps(&guide, &Conditions::default());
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
