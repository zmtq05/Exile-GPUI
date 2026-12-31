use std::collections::BTreeMap;
use std::path::Path;

use exile_core::datapack::{AreaEntry, DataPack};
use exile_core::game::Game;
use exile_core::guide::{Conditions, Guide, Page, read_guide_files, visible_steps};
use exile_core::ids::AreaId;
use exile_core::progress::{Progress, ProgressChange, ProgressNotice, StepPos};

fn fixture() -> (Guide, BTreeMap<AreaId, AreaEntry>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let guide = read_guide_files(&[root.join("guide/progress/act-1.toml")]).unwrap();
    let mut pack = DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    (guide, std::mem::take(&mut pack.names.areas))
}

fn route_fixture(pages: &[(&str, &[&str])]) -> (Guide, BTreeMap<AreaId, AreaEntry>) {
    let (mut guide, areas) = fixture();
    let prototype = guide.files[0].sections[0].pages[0].steps[0].clone();
    guide.files[0].sections[0].pages = pages
        .iter()
        .map(|(area, ids)| Page {
            area: (*area).into(),
            steps: ids
                .iter()
                .map(|id| {
                    let mut step = prototype.clone();
                    step.id = (*id).into();
                    step
                })
                .collect(),
        })
        .collect();
    (guide, areas)
}

fn refs_area(guide: &mut Guide, id: &str, area: &str) {
    let step = guide.files[0].sections[0]
        .pages
        .iter_mut()
        .flat_map(|page| page.steps.iter_mut())
        .find(|step| step.id.as_str() == id)
        .unwrap();
    step.refs.insert("area".into(), format!("area:{area}"));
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
fn town_moves_only_when_it_is_the_next_page() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s6");
    assert_eq!(
        p.on_area(&"1_1_town".into(), 0, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!((p.max, p.display), (pos("s6"), pos("s6")));
    let mut p = at("s8");
    assert_eq!(p.on_area(&"1_1_town".into(), 0, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("s9"), pos("s9")));
}

#[test]
fn reentering_a_previous_area_keeps_the_display() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s8");
    assert_eq!(
        p.on_area(&"1_1_1".into(), 0, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!((p.max, p.display), (pos("s8"), pos("s8")));
    assert_eq!(p.last_area, Some("1_1_1".into()));
}

#[test]
fn area_beyond_lookahead_changes_nothing() {
    let (guide, areas) = fixture();
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("s1");
    assert_eq!(
        p.on_area(&"1_1_4_1".into(), 0, &view, &areas, 3),
        ProgressChange::default()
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
    for steps in [0, 2] {
        let mut p = at("s1");
        assert_eq!(
            p.on_area(&"1_1_3".into(), 0, &view, &areas, steps),
            ProgressChange::default()
        );
        assert_eq!((p.max, p.display), (pos("s1"), pos("s1")));
    }
    let mut p = at("s1");
    assert_eq!(
        p.on_area(&"1_1_town".into(), 0, &view, &areas, 0),
        ProgressChange::default()
    );
    assert_eq!(p.max, pos("s1"));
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
fn display_page_uses_the_first_visible_match_even_mid_page() {
    let (guide, _) = route_fixture(&[
        ("1_1_1", &["a", "duplicate"]),
        ("1_1_2", &["duplicate", "b"]),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    assert_eq!(pos("duplicate").page(&view), 0..2);
    assert_eq!(pos("b").page(&view), 2..4);
    assert_eq!(pos("duplicate").page(&[]), 0..0);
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
    p.last_area = Some("1_1_town".into());
    p.last_manual_at = Some(1);
    assert_eq!(p.fast_forward(&view, Some(&"1_1_3".into())), moved());
    assert_eq!((&p.max, &p.display), (&pos("s8"), &pos("s8")));
    assert_eq!(p.last_area, Some("1_1_town".into()));
    assert_eq!(p.last_manual_at, None);
    for area in [Some("1_1_1".into()), None] {
        p.last_manual_at = Some(5);
        let before = p.clone();
        assert_eq!(
            p.fast_forward(&view, area.as_ref()),
            ProgressChange {
                notice: Some(ProgressNotice::NoTarget),
                ..ProgressChange::default()
            }
        );
        assert_eq!(p, before);
    }
    p.display = pos("s1");
    assert_eq!(p.fast_forward(&view, Some(&"1_1_town".into())), moved());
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
fn relocate_updates_the_act_when_a_step_keeps_its_id() {
    let (mut guide, _) = fixture();
    let mut p = at("s8");
    guide.files[0].meta.act = 2;
    let view = visible_steps(&guide, &Conditions::default(), None);
    let change = p.relocate(&view);
    assert_eq!((p.max.act, p.display.act), (2, 2));
    assert_eq!(p.display.step.as_str(), "s8");
    assert!(change.max_changed && change.display_changed);
    assert_eq!(change.notice, None);
    assert_eq!(p.relocate(&view), ProgressChange::default());
}

#[test]
fn relocate_each_position_to_its_own_act() {
    let (mut guide, _) = fixture();
    let mut act2 = guide.files[0].clone();
    act2.meta.act = 2;
    for step in act2.sections[0]
        .pages
        .iter_mut()
        .flat_map(|page| page.steps.iter_mut())
    {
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
fn route_returning_to_an_earlier_area_keeps_the_display() {
    let (guide, areas) = route_fixture(&[
        ("1_1_2", &["H1", "H2", "H3"]),
        ("1_1_town", &["T"]),
        ("1_1_3", &["Y"]),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    p.on_area(&"1_1_2".into(), 0, &view, &areas, 3);
    assert_eq!(
        p.on_area(&"1_1_town".into(), 10_000, &view, &areas, 3),
        moved()
    );
    assert_eq!(
        p.on_area(&"1_1_2".into(), 20_000, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!((&p.max, &p.display), (&pos("T"), &pos("T")));
    assert_eq!(
        p.on_area(&"1_1_3".into(), 30_000, &view, &areas, 3),
        moved()
    );
    assert_eq!((p.max, p.display), (pos("Y"), pos("Y")));
}

#[test]
fn route_next_page_is_searched_from_display_ahead_of_max() {
    let (guide, areas) = route_fixture(&[
        ("1_1_2", &["R1"]),
        ("1_1_town", &["T6"]),
        ("1_2_town", &["T7"]),
        ("1_1_3", &["Z"]),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("R1");
    p.display = pos("T6");
    assert_eq!(p.on_area(&"1_2_town".into(), 0, &view, &areas, 3), moved());
    assert_eq!((&p.max, &p.display), (&pos("T7"), &pos("T7")));
    assert_eq!(
        p.on_area(&"1_1_3".into(), 10_000, &view, &areas, 3),
        moved()
    );
    assert_eq!((p.max, p.display), (pos("Z"), pos("Z")));
}

#[test]
fn route_natural_town_round_trip_advances_to_next_area_occurrence() {
    let (guide, areas) = route_fixture(&[
        ("1_1_2", &["A1", "A-run"]),
        ("1_1_town", &["T"]),
        ("1_1_2", &["A2"]),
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
        ("1_1_town", &["T"]),
        ("1_1_2", &["A1"]),
        ("1_1_3", &["B"]),
        ("1_1_4_1", &["C"]),
        ("1_1_2", &["A2"]),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = at("A1");
    p.on_area(&"1_1_town".into(), 0, &view, &areas, 3);
    assert_eq!((&p.max, &p.display), (&pos("A1"), &pos("A1")));
    assert_eq!(
        p.on_area(&"1_1_2".into(), 10_000, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!((p.max, p.display), (pos("A1"), pos("A1")));
}

#[test]
fn detour_area_inside_a_page_does_not_change_the_page() {
    let (mut guide, areas) = route_fixture(&[
        ("1_1_1", &["A", "A-detour"]),
        ("1_1_2", &["B"]),
        ("1_1_3", &["C"]),
    ]);
    refs_area(&mut guide, "A-detour", "1_1_3");
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    p.on_area(&"1_1_1".into(), 0, &view, &areas, 3);
    assert_eq!(
        p.on_area(&"1_1_3".into(), 10_000, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!((&p.max, &p.display), (&pos("A"), &pos("A")));
    assert_eq!(
        p.on_area(&"1_1_1".into(), 20_000, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!(
        p.on_area(&"1_1_2".into(), 30_000, &view, &areas, 3),
        moved()
    );
    assert_eq!((p.max, p.display), (pos("B"), pos("B")));

    let (guide, areas) = route_fixture(&[
        ("1_1_1", &["A", "A-detour"]),
        ("1_1_2", &["B"]),
        ("1_1_3", &["C"]),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    assert_eq!(p.on_area(&"1_1_3".into(), 0, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("C"), pos("C")));
}

#[test]
fn page_area_next_page_wins_over_a_detour_reference() {
    let (mut guide, areas) = route_fixture(&[("1_1_1", &["A"]), ("1_1_2", &["B"])]);
    refs_area(&mut guide, "A", "1_1_2");
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    assert_eq!(p.on_area(&"1_1_2".into(), 0, &view, &areas, 3), moved());
    assert_eq!(p.display, pos("B"));
}

#[test]
fn catches_up_to_the_first_matching_page_ahead() {
    let (guide, areas) = route_fixture(&[
        ("1_1_1", &["A"]),
        ("1_1_2", &["B"]),
        ("1_1_3", &["C1"]),
        ("1_1_3", &["C2"]),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    assert_eq!(p.on_area(&"1_1_3".into(), 0, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("C1"), pos("C1")));
}

#[test]
fn pages_hidden_by_conditions_are_skipped() {
    let (mut guide, areas) = route_fixture(&[
        ("1_1_2", &["A"]),
        ("1_1_3", &["Hidden"]),
        ("1_1_town", &["T"]),
    ]);
    guide.files[0].sections[0].pages[1].steps[0]
        .when
        .league_start = Some(false);
    for (league_start, moves) in [(true, true), (false, false)] {
        let conditions = Conditions {
            league_start,
            ..Conditions::default()
        };
        let view = visible_steps(&guide, &conditions, None);
        let mut p = Progress::start(&view);
        let change = p.on_area(&"1_1_town".into(), 0, &view, &areas, 3);
        assert_eq!(change.max_changed, moves);
        assert_eq!(p.max, if moves { pos("T") } else { pos("A") });
    }
}

#[test]
fn town_after_same_area_continuation_pages_is_still_the_next_page() {
    let (guide, areas) = route_fixture(&[
        ("1_1_2", &["A"]),
        ("1_1_2", &["A-next-act"]),
        ("1_1_town", &["T"]),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    assert_eq!(p.on_area(&"1_1_town".into(), 0, &view, &areas, 3), moved());
    assert_eq!((p.max, p.display), (pos("T"), pos("T")));

    let (guide, areas) =
        route_fixture(&[("1_1_2", &["A"]), ("1_1_3", &["B"]), ("1_1_town", &["T"])]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    assert_eq!(
        p.on_area(&"1_1_town".into(), 0, &view, &areas, 3),
        ProgressChange::default()
    );
    assert_eq!(p.max, pos("A"));
}

#[test]
fn lookahead_does_not_count_pages_continuing_the_current_area() {
    let (guide, areas) = route_fixture(&[
        ("1_1_1", &["A"]),
        ("1_1_1", &["A-next-act"]),
        ("1_1_2", &["B"]),
    ]);
    let view = visible_steps(&guide, &Conditions::default(), None);
    let mut p = Progress::start(&view);
    assert_eq!(p.on_area(&"1_1_2".into(), 0, &view, &areas, 1), moved());
    assert_eq!((p.max, p.display), (pos("B"), pos("B")));
}

fn hide_at_league_start(guide: &mut Guide, ids: &[&str]) {
    for step in guide.files[0].sections[0]
        .pages
        .iter_mut()
        .flat_map(|page| page.steps.iter_mut())
        .filter(|step| ids.contains(&step.id.as_str()))
    {
        step.when.league_start = Some(false);
    }
}

fn relocated(guide: &Guide, from: &str) -> Progress {
    let view = visible_steps(guide, &Conditions::default(), None);
    let mut p = at(from);
    p.relocate_after_filter(guide, &view);
    p
}

#[test]
fn filter_relocation_prefers_the_same_page_when_its_first_step_hides() {
    let (mut guide, _) = route_fixture(&[
        ("1_1_1", &["Q"]),
        ("1_1_2", &["P1", "P2"]),
        ("1_1_3", &["R"]),
    ]);
    hide_at_league_start(&mut guide, &["P1"]);
    let p = relocated(&guide, "P1");
    assert_eq!((p.max, p.display), (pos("P2"), pos("P2")));
}

#[test]
fn filter_relocation_moves_to_the_next_page_when_the_whole_page_hides() {
    let (mut guide, _) = route_fixture(&[
        ("1_1_1", &["Q"]),
        ("1_1_2", &["P1", "P2"]),
        ("1_1_3", &["R"]),
    ]);
    hide_at_league_start(&mut guide, &["P1", "P2"]);
    let p = relocated(&guide, "P2");
    assert_eq!((p.max, p.display), (pos("R"), pos("R")));
}

#[test]
fn filter_relocation_falls_back_to_the_previous_page_at_the_end() {
    let (mut guide, _) = route_fixture(&[("1_1_1", &["Q"]), ("1_1_2", &["Z1", "Z2"])]);
    hide_at_league_start(&mut guide, &["Z1", "Z2"]);
    let p = relocated(&guide, "Z1");
    assert_eq!((p.max, p.display), (pos("Q"), pos("Q")));
}

#[test]
fn automatic_progress_is_monotonic_from_valid_positions_after_filter_changes() {
    use exile_core::guide::{all_combinations, page};

    let (mut guide, areas) = route_fixture(&[
        ("1_1_1", &["first", "optional"]),
        ("1_1_2", &["second"]),
        ("1_1_3", &["third"]),
        ("1_1_town", &["town"]),
        ("1_1_4_1", &["last"]),
    ]);
    guide.files[0].sections[0].pages[0].steps[1].when.optionals = Some(true);
    let area_ids: [AreaId; 6] =
        ["1_1_1", "1_1_2", "1_1_3", "1_1_town", "1_1_4_1", "unknown"].map(Into::into);
    for seed in [0x5EED_2026, 0xC0DE_0001] {
        let mut rng = seed;
        for (case, conditions) in all_combinations().iter().enumerate() {
            let view = visible_steps(&guide, conditions, None);
            let mut progress = at("optional");
            progress.relocate_after_filter(&guide, &view);
            let rank = |pos: &StepPos| {
                view.iter()
                    .position(|v| v.step.id == pos.step && v.act == pos.act)
            };
            assert_eq!(
                progress.max.step.as_str(),
                if conditions.optionals {
                    "optional"
                } else {
                    "first"
                },
                "seed={seed:#x} case={case} step=0"
            );
            for step in 0..128 {
                let context = format!("seed={seed:#x} case={case} step={step}");
                let before = [
                    rank(&progress.max).expect(&context),
                    rank(&progress.display).expect(&context),
                ];
                let area = if step == 0 {
                    &area_ids[1]
                } else {
                    &area_ids[(super::xorshift64(&mut rng) % 6) as usize]
                };
                let change = progress.on_area(area, step * 2100, &view, &areas, 3);
                let after = [
                    rank(&progress.max).expect(&context),
                    rank(&progress.display).expect(&context),
                ];
                for (old, new) in before.into_iter().zip(after) {
                    assert!(new >= old, "{context}");
                }
                if change.max_changed {
                    assert_eq!(page(&view, after[0]).start, after[0], "{context}");
                    assert_eq!(&view[after[0]].page.area, area, "{context}");
                }
                if step == 0 {
                    assert!(change.max_changed && change.display_changed, "{context}");
                }
            }
        }
    }
}
