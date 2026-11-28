use exile_core::tree::stage::{StagePair, pair, step};

#[test]
fn pair_uses_previous_selected_spec() {
    let sel = [true, false, true, true];
    assert_eq!(
        pair(2, &sel),
        Some(StagePair {
            prev: Some(0),
            cur: 2,
            position: 1,
            count: 3,
        })
    );
}

#[test]
fn unselected_stage_snaps_forward_then_back() {
    assert_eq!(pair(1, &[true, false, true]).unwrap().cur, 2);
    assert_eq!(pair(2, &[true, false, false]).unwrap().cur, 0);
    assert_eq!(
        pair(u32::MAX, &[false, true]),
        Some(StagePair {
            prev: None,
            cur: 1,
            position: 0,
            count: 1,
        })
    );
}

#[test]
fn none_selected_or_empty_is_none() {
    assert_eq!(pair(0, &[false, false]), None);
    assert_eq!(pair(0, &[]), None);
    assert_eq!(step(0, &[false, false], true), None);
    assert_eq!(step(0, &[], false), None);
}

#[test]
fn step_skips_unselected_and_stops_at_ends() {
    let sel = [true, false, true];
    assert_eq!(step(0, &sel, true), Some(2));
    assert_eq!(step(2, &sel, true), None);
    assert_eq!(step(2, &sel, false), Some(0));
    assert_eq!(step(0, &sel, false), None);
}

#[test]
fn step_moves_from_the_snapped_stage() {
    let sel = [true, false, true, false, true];
    assert_eq!(step(1, &sel, true), Some(4));
    assert_eq!(step(1, &sel, false), Some(0));
    assert_eq!(step(u32::MAX, &sel, false), Some(2));
}
