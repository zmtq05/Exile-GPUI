use exile_core::patch::*;

fn p(s: &str) -> PatchVersion {
    PatchVersion::parse(s).unwrap()
}

#[test]
fn same_and_minor() {
    assert_eq!(compare(&p("3.29.3.4"), &p("3.29.3.4")), PatchMatch::Same);
    assert_eq!(
        compare(&p("3.29.3.4"), &p("3.28.0")),
        PatchMatch::DifferentMinor
    );
}

#[test]
fn five_part_patch_is_hotfix() {
    assert_eq!(
        compare(&p("3.29.3.4"), &p("3.29.3.1.4")),
        PatchMatch::HotfixOnly
    );
    assert_eq!(p("3.25.3.9.2").league(), (3, 25));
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
