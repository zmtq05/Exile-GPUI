use exile_core::layouts::{LayoutPick, Orientation, Turning, ZoneFile};

#[test]
fn a_full_rotation_only_restores_the_original_view_without_a_mirror() {
    let mut orientation = Orientation::default();
    assert!(orientation.is_identity());
    for _ in 0..3 {
        orientation = orientation.rotated();
        assert!(!orientation.is_identity());
    }
    let full_turn = orientation.rotated();
    assert!(full_turn.is_identity());
    assert!(!full_turn.mirrored().is_identity());
    assert!(full_turn.mirrored().mirrored().is_identity());
}

#[test]
fn a_large_flat_layout_list_assigns_number_keys_only_to_the_first_three() {
    let files: Vec<_> = (1..=256)
        .map(|n| ZoneFile {
            variant: n.to_string(),
            turning: Turning::Fixed,
            path: format!("G1_2 {n}.jpg").into(),
        })
        .collect();
    let mut pick = LayoutPick::default();
    let view = pick.view(&files);
    assert_eq!(view.shown.len(), files.len());
    assert_eq!(
        view.shown
            .iter()
            .filter_map(|shown| shown.key)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(!pick.press(&files, 4));
    assert!(pick.press(&files, 3));
    assert_eq!(pick.view(&files).shown[0].file, 2);
}
