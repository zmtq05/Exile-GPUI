use std::{fs, path::Path};

use exile_core::{
    DiagnosticKind,
    guide::{
        Bandit, Conditions,
        sources::{SourceDirs, load_guide},
    },
};

use super::mini_pack;

#[test]
fn duplicate_steps_are_a_copy_conflict_only_when_both_acts_are_user_copies() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/guide/duplicate_id");
    let root = tempfile::tempdir().unwrap();
    let mut pack = mini_pack();
    pack.dir = root.path().to_owned();
    let originals = pack.dir.join("guide");
    let copies = root.path().join("copies");
    fs::create_dir(&originals).unwrap();
    fs::create_dir(&copies).unwrap();
    fs::copy(fixture.join("act-1.toml"), originals.join("act-1.toml")).unwrap();
    fs::copy(fixture.join("act-2.toml"), copies.join("act-2.toml")).unwrap();

    let dirs = SourceDirs {
        guide_dir: None,
        user_dir: &copies,
        pack_dir: &pack.dir,
    };
    let conflict = || {
        let errors = load_guide(&dirs, &pack).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].file, copies.join("act-2.toml"));
        errors[0].kind
    };
    assert_eq!(conflict(), DiagnosticKind::DuplicateId);
    fs::copy(originals.join("act-1.toml"), copies.join("act-1.toml")).unwrap();
    assert_eq!(conflict(), DiagnosticKind::ConflictingCopies);
}

#[test]
fn toggling_optional_steps_preserves_progress_unless_the_route_also_changes() {
    let previous = Conditions::default();
    let show_more = Conditions {
        optionals: true,
        ..previous
    };
    assert!(!show_more.requires_progress_reset(previous));
    assert!(!previous.requires_progress_reset(show_more));

    for next in [
        Conditions {
            bandit: Bandit::Oak,
            ..show_more
        },
        Conditions {
            league_start: false,
            ..show_more
        },
        Conditions {
            library: true,
            ..show_more
        },
    ] {
        assert!(next.requires_progress_reset(previous), "{next:?}");
    }
}
