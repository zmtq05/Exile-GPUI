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
fn poe2_patch_compares_league_across_regional_version_numbers() {
    let pack = p("0.5.5.10");
    assert_eq!(compare(Poe2, &pack, &pack), PatchMatch::Same);
    assert_eq!(compare(Poe2, &pack, &p("4.5.5.4")), PatchMatch::HotfixOnly);
    assert_eq!(
        compare(Poe2, &pack, &p("4.6.0.1")),
        PatchMatch::DifferentMinor
    );
    // 셋째 숫자가 다르면 다른 업데이트다.
    assert_eq!(
        compare(Poe2, &pack, &p("4.5.6.1")),
        PatchMatch::DifferentMinor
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
