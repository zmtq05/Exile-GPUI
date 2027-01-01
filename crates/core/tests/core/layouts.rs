use exile_core::input::scene::DigitRow;
use exile_core::layouts::{
    LayoutFile, LayoutPick, Orientation, Turning, ZoneFile, parse_file_name, zone_files, zones,
};

const Q: u8 = DigitRow::Q;
const E: u8 = DigitRow::E;
const R: u8 = DigitRow::R;

#[test]
fn file_names_follow_zone_space_variant_jpg() {
    assert_eq!(
        parse_file_name("1_1_2a 1_3.jpg"),
        Some(LayoutFile {
            zone: "1_1_2a",
            variant: "1_3"
        })
    );
    for good in [
        "g1_11 1.jpg",
        "g1_11 x.jpg",
        "g2_4_3 x_x.jpg",
        "g1_15 1_1_1_1.jpg",
    ] {
        assert!(parse_file_name(good).is_some(), "{good}");
    }
    for bad in [
        "explanation.jpg",
        "g1_11 1.png",
        "g1_11  1.jpg",
        "g1_11 a.jpg",
        "g1_11 1_.jpg",
        "g1-11 1.jpg",
        " 1.jpg",
        "../x 1.jpg",
    ] {
        assert_eq!(parse_file_name(bad), None, "{bad}");
    }
}

fn files(variants: &[&str]) -> Vec<ZoneFile> {
    variants
        .iter()
        .map(|variant| ZoneFile {
            variant: (*variant).to_owned(),
            turning: Turning::Free,
            path: format!("z {variant}.jpg").into(),
        })
        .collect()
}

fn shown(files: &[ZoneFile], pick: &LayoutPick) -> (Vec<(String, Option<u8>)>, Vec<String>) {
    let view = pick.view(files);
    (
        view.shown
            .iter()
            .map(|shown| (files[shown.file].variant.clone(), shown.key))
            .collect(),
        view.next
            .iter()
            .map(|shown| files[shown.file].variant.clone())
            .collect(),
    )
}

fn names(list: &[(&str, Option<u8>)]) -> Vec<(String, Option<u8>)> {
    list.iter()
        .map(|(name, key)| ((*name).to_owned(), *key))
        .collect()
}

#[test]
fn zones_list_each_area_with_a_picture_once() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["G1_5 1.jpg", "g1_5 1_1.jpg", "1_1_2 x.jpg", "NOTICE.txt"] {
        std::fs::write(dir.path().join(name), b"").unwrap();
    }
    assert_eq!(
        zones(dir.path()),
        ["g1_5".to_owned(), "1_1_2".to_owned()].into()
    );
    assert!(zones(&dir.path().join("none")).is_empty());
}

#[test]
fn zones_require_a_displayable_top_level_picture() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["1_1_2 1_2.jpg", "1_1_2 x_x.jpg"] {
        std::fs::write(dir.path().join(name), b"").unwrap();
    }
    std::fs::create_dir(dir.path().join("1_1_2 2.jpg")).unwrap();
    for name in ["1_1_2 1.png", "1_1_2 z.jpg", "1_1_2 .jpg"] {
        std::fs::write(dir.path().join(name), b"").unwrap();
    }
    assert!(zones(dir.path()).is_empty());
    assert_eq!(zone_files(dir.path(), "1_1_2").len(), 2);

    std::fs::write(dir.path().join("1_1_2 1.jpg"), b"").unwrap();
    assert!(zones(dir.path()).contains("1_1_2"));
    let files = zone_files(dir.path(), "1_1_2");
    let mut pick = LayoutPick::default();
    assert!(pick.press(&files, 1));
    assert_eq!(
        shown(&files, &pick).0,
        names(&[("1_2", None), ("x_x", None)])
    );
}

#[test]
fn zone_files_include_sub_pictures_in_number_order() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "g1_5 1_10.jpg",
        "g1_5 1_2.jpg",
        "g1_5 x_x.jpg",
        "g1_5 1.jpg",
        "g1_5 1_1_1.jpg",
        "g1_5 1_1.jpg",
        "g1_50 1.jpg",
        "g1_5 2.png",
        "explanation.jpg",
    ] {
        std::fs::write(dir.path().join(name), b"").unwrap();
    }
    let found: Vec<_> = zone_files(dir.path(), "G1_5")
        .into_iter()
        .map(|file| file.variant)
        .collect();
    assert_eq!(found, ["1", "1_1", "1_1_1", "1_2", "1_10", "x_x"]);
    assert_eq!(
        zone_files(dir.path(), "g1_5")[0].path,
        dir.path().join("g1_5 1.jpg")
    );
    assert!(zone_files(dir.path(), "g9_9").is_empty());
    assert!(zone_files(&dir.path().join("none"), "g1_5").is_empty());
}

#[test]
fn clues_show_two_at_a_time_and_three_pages_to_the_next_two() {
    let files = files(&[
        "1", "1_1", "2", "2_1", "3", "3_1", "4", "4_1", "4_2", "5", "5_1", "x",
    ]);
    let mut pick = LayoutPick::default();
    assert_eq!(
        shown(&files, &pick),
        (
            names(&[("1", Some(1)), ("2", Some(2)), ("x", None)]),
            vec!["3".to_owned(), "4".to_owned(), "5".to_owned()]
        )
    );
    assert_eq!(
        pick.view(&files).keys(),
        DigitRow::from_iter([1, 2, 3, E, R])
    );
    assert!(!pick.view(&files).changed);

    assert!(pick.press(&files, 3));
    assert_eq!(
        shown(&files, &pick),
        (
            names(&[("3", Some(1)), ("4", Some(2)), ("x", None)]),
            vec!["5".to_owned()]
        )
    );
    assert!(pick.press(&files, 3));
    assert_eq!(
        shown(&files, &pick),
        (names(&[("5", Some(1)), ("x", None)]), vec![])
    );
    assert_eq!(pick.view(&files).keys(), DigitRow::from_iter([1, E, R, Q]));
    assert!(!pick.press(&files, 3));

    let mut pick = LayoutPick::default();
    pick.press(&files, 3);
    assert!(pick.press(&files, 2));
    assert_eq!(
        shown(&files, &pick),
        (names(&[("4_1", Some(1)), ("4_2", Some(2))]), vec![])
    );
    assert!(pick.press(&files, 2));
    assert_eq!(shown(&files, &pick), (names(&[("4_2", None)]), vec![]));
    assert_eq!(pick.view(&files).keys(), DigitRow::from_iter([E, R, Q]));
    assert!(pick.view(&files).changed);
    assert!(!pick.press(&files, 1));
}

#[test]
fn a_clue_with_one_full_layout_shows_it_and_deeper_floors_are_picked_again() {
    let files = files(&["1", "1_1", "1_1_1", "1_1_1_1", "2", "2_1", "x_x"]);
    let mut pick = LayoutPick::default();
    assert!(pick.press(&files, 1));
    assert_eq!(
        shown(&files, &pick),
        (names(&[("1_1", Some(1)), ("x_x", None)]), vec![])
    );
    assert!(pick.press(&files, 1));
    assert_eq!(shown(&files, &pick), (names(&[("1_1_1", Some(1))]), vec![]));
    assert!(pick.press(&files, 1));
    assert_eq!(shown(&files, &pick), (names(&[("1_1_1_1", None)]), vec![]));
}

#[test]
fn zones_without_sub_pictures_pick_one_layout_by_number() {
    let files = files(&["1", "2", "3", "x"]);
    let mut pick = LayoutPick::default();
    assert_eq!(
        shown(&files, &pick).0,
        names(&[("1", Some(1)), ("2", Some(2)), ("3", Some(3)), ("x", None)])
    );
    assert!(!pick.press(&files, 4));
    assert!(pick.press(&files, 3));
    assert_eq!(shown(&files, &pick).0, names(&[("3", None), ("x", None)]));

    let single = self::files(&["1"]);
    assert_eq!(
        LayoutPick::default().view(&single).keys(),
        DigitRow::from_iter([E, R])
    );
}

#[test]
fn orientation_composes_and_children_inherit_the_clue_turn() {
    let turn = Orientation::default().rotated();
    assert_eq!(turn.quarter_turns, 1);
    assert_eq!(turn.rotated().rotated().rotated(), Orientation::default());
    assert_eq!(
        turn.mirrored(),
        Orientation {
            quarter_turns: 3,
            mirrored: true
        }
    );
    assert_eq!(turn.mirrored().mirrored(), turn);
    assert!((0..4).fold(turn, |o, _| o.rotated()) == turn);
}

#[test]
fn keys_turn_every_shown_layout_and_the_picked_one_keeps_the_turn() {
    let files = files(&["1", "1_1", "1_2", "2", "2_1", "3", "3_1", "x", "x_x"]);
    let turned = Orientation::default().rotated().mirrored();
    let mut pick = LayoutPick::default();
    assert!(!pick.press(&files, Q));
    assert!(pick.press(&files, R));
    assert!(pick.press(&files, E));
    let check = |pick: &LayoutPick| {
        let view = pick.view(&files);
        assert!(view.changed);
        for shown in view.shown.iter().chain(&view.next) {
            let expected = if shown.extra {
                Orientation::default()
            } else {
                turned
            };
            assert_eq!(shown.orientation, expected, "{shown:?}");
        }
    };
    check(&pick);
    assert!(pick.press(&files, 1));
    check(&pick);
    assert!(pick.press(&files, 2));
    check(&pick);
    assert!(pick.press(&files, Q));
    assert_eq!(pick, LayoutPick::default());
}

#[test]
fn a_clue_that_never_turns_does_not_hand_another_clues_turn_to_its_layout() {
    let mut files = files(&["1", "1_1", "2", "2_1"]);
    files[0].turning = Turning::Fixed;
    let turned = |clue| {
        let mut pick = LayoutPick::default();
        assert!(pick.press(&files, R));
        assert!(pick.press(&files, clue));
        pick.view(&files).shown[0].orientation
    };
    assert_eq!(turned(1), Orientation::default());
    assert_eq!(turned(2), Orientation::default().rotated());
}

#[test]
fn a_zone_with_only_extra_pictures_has_nothing_to_turn() {
    let files = files(&["x"]);
    let mut pick = LayoutPick::default();
    for key in 1..=R {
        assert!(!pick.press(&files, key), "{key}");
    }
}

#[test]
fn only_layouts_that_come_turned_in_the_game_take_turn_keys() {
    let dir = tempfile::tempdir().unwrap();
    for (zone, variant, turns) in [
        ("1_2_6_2", "1", &[][..]),
        ("2_7_4", "1", &[]),
        ("1_1_2a", "1", &[R]),
        ("g1_5", "1", &[E, R]),
        ("p3_1", "1", &[E, R]),
        ("g1_2", "1", &[]),
        ("g1_8", "1", &[]),
        ("G1_8", "2", &[E, R]),
        ("g2_4_3", "4", &[]),
        ("g2_4_3", "5", &[E, R]),
    ] {
        let path = dir.path().join(format!("{zone} {variant}.jpg"));
        std::fs::write(&path, b"").unwrap();
        let files = zone_files(dir.path(), zone);
        std::fs::remove_file(path).unwrap();
        let mut pick = LayoutPick::default();
        assert_eq!(
            pick.view(&files).keys(),
            turns.iter().copied().collect(),
            "{zone} {variant}"
        );
        for key in [4, 5, E, R] {
            assert_eq!(
                pick.press(&files, key),
                turns.contains(&key),
                "{zone} {key}"
            );
        }
    }
}
