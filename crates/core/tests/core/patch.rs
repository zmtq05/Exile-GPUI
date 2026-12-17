use exile_core::game::Game::{Poe1, Poe2};
use exile_core::patch::*;

fn p(s: &str) -> PatchVersion {
    PatchVersion::parse(s).unwrap()
}

#[test]
fn same_and_minor() {
    assert_eq!(
        compare(Poe1, &p("3.29.3.4"), &p("3.29.3.4")),
        PatchMatch::Same
    );
    assert_eq!(
        compare(Poe1, &p("3.29.3.4"), &p("3.28.0")),
        PatchMatch::DifferentMinor
    );
}

#[test]
fn five_part_patch_is_hotfix() {
    assert_eq!(
        compare(Poe1, &p("3.29.3.4"), &p("3.29.3.1.4")),
        PatchMatch::HotfixOnly
    );
    assert_eq!(p("3.25.3.9.2").league(), (3, 25));
}

#[test]
fn poe2_hotfixes_share_all_three_release_numbers() {
    let pack = p("1.0.0.3.3");
    assert_eq!(compare(Poe2, &pack, &pack), PatchMatch::Same);
    for version in ["1.0.0", "1.0.0.2", "1.0.0.3.2"] {
        assert_eq!(
            compare(Poe2, &pack, &p(version)),
            PatchMatch::HotfixOnly,
            "{version}"
        );
    }
    for version in ["2.0.0.3.3", "1.1.0.3.3", "1.0.1.3.3"] {
        assert_eq!(
            compare(Poe2, &pack, &p(version)),
            PatchMatch::DifferentMinor,
            "{version}"
        );
    }
    assert_eq!(
        compare(Poe2, &p("0.5.5.10"), &p("4.5.5.4")),
        PatchMatch::DifferentMinor
    );
}

#[test]
fn poe2_short_versions_match_only_when_equal() {
    let short = p("1.0");
    assert_eq!(compare(Poe2, &short, &short), PatchMatch::Same);
    for version in ["4.1", "1.1", "1.0.0"] {
        let other = p(version);
        assert_eq!(compare(Poe2, &short, &other), PatchMatch::DifferentMinor);
        assert_eq!(compare(Poe2, &other, &short), PatchMatch::DifferentMinor);
    }
}

#[test]
fn poe1_still_compares_only_the_first_two_numbers() {
    assert_eq!(
        compare(Poe1, &p("3.29.3.4"), &p("3.29.4.1")),
        PatchMatch::HotfixOnly
    );
    assert_eq!(
        compare(Poe1, &p("3.29.3.4"), &p("4.29.3.4")),
        PatchMatch::DifferentMinor
    );
}

#[test]
fn patch_errors() {
    assert!(matches!(
        PatchVersion::parse("3"),
        Err(PatchError::TooFewParts)
    ));
    assert!(matches!(
        PatchVersion::parse("3.x"),
        Err(PatchError::NotNumber(_))
    ));
}

#[test]
fn display_round_trips() {
    assert_eq!(p("3.29.3.1.4").to_string(), "3.29.3.1.4");
}

#[test]
fn league_label_keeps_the_numbers_that_name_a_league() {
    assert_eq!(p("3.27.1.3").league_label(Poe1), "3.27");
    assert_eq!(p("3.27").league_label(Poe1), "3.27");
    assert_eq!(p("0.4.0.12").league_label(Poe2), "0.4.0");
    assert_eq!(p("0.4").league_label(Poe2), "0.4");
}
