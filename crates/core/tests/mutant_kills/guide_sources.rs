use std::fs;

use exile_core::guide::{
    sources::guide_acts_in,
    view::{try_guide_acts_in, try_guide_files_in},
};

#[test]
fn available_acts_are_numbered_files_in_numeric_order() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "act-10.toml",
        "act-2.toml",
        "act-03.toml",
        "act-0.toml",
        "act-7.toml.bak",
    ] {
        fs::write(dir.path().join(name), "").unwrap();
    }
    fs::create_dir(dir.path().join("act-1.toml")).unwrap();

    assert_eq!(guide_acts_in(dir.path()).collect::<Vec<_>>(), [2, 10]);
    assert_eq!(
        try_guide_files_in(dir.path()).unwrap(),
        [
            dir.path().join("act-2.toml"),
            dir.path().join("act-10.toml")
        ]
    );
    let mut acts = try_guide_acts_in(dir.path()).unwrap();
    acts.sort_unstable();
    assert_eq!(acts, [2, 10]);
}

#[cfg(unix)]
#[test]
fn copying_never_replaces_a_dangling_link_or_claims_it_as_a_managed_copy() {
    use exile_core::guide::sources::{CopyOutcome, copy_act};
    use std::{os::unix::fs::symlink, path::Path};

    let dir = tempfile::tempdir().unwrap();
    let pack = dir.path();
    fs::create_dir(pack.join("guide")).unwrap();
    fs::write(pack.join("guide/act-1.toml"), "original").unwrap();
    let destination = pack.join("act-1.toml");
    let metadata = pack.join("copies.json");
    symlink("missing", &destination).unwrap();

    assert_eq!(
        copy_act(1, pack, pack, &metadata, "3.29"),
        Ok(CopyOutcome::SkippedExists)
    );
    assert_eq!(fs::read_link(destination).unwrap(), Path::new("missing"));
    assert!(!pack.join("missing").exists());
    assert!(!metadata.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn copying_to_an_overlong_destination_reports_an_error() {
    use exile_core::guide::sources::copy_act;

    let dir = tempfile::tempdir().unwrap();
    let pack = dir.path();
    fs::create_dir(pack.join("guide")).unwrap();
    fs::write(pack.join("guide/act-255.toml"), "original").unwrap();
    let metadata = pack.join("copies.json");

    const MAX_PARENT_BYTES: usize = 4096 - "/act-255.toml".len();
    let mut user = pack.join("copies");
    while MAX_PARENT_BYTES - user.as_os_str().len() > 240 {
        user.push("a".repeat(199));
    }
    user.push("b".repeat(MAX_PARENT_BYTES - user.as_os_str().len() - 1));
    fs::create_dir_all(&user).unwrap();
    assert!(user.join("act-255.toml").try_exists().is_err());

    assert!(copy_act(255, &user, pack, &metadata, "3.29").is_err());
    assert!(!metadata.exists());
    assert!(fs::read_dir(user).unwrap().next().is_none());
}

#[test]
fn guide_diagnostics_distinguish_invalid_utf8_from_missing_files() {
    use exile_core::{DiagnosticKind, guide::read_guide_files};

    let dir = tempfile::tempdir().unwrap();
    let invalid = dir.path().join("act-1.toml");
    let missing = dir.path().join("act-2.toml");
    fs::write(&invalid, [0xff]).unwrap();
    let diagnostics = read_guide_files(&[invalid.clone(), missing.clone()]).unwrap_err();
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| (&d.file, d.kind))
            .collect::<Vec<_>>(),
        [
            (&invalid, DiagnosticKind::Parse),
            (&missing, DiagnosticKind::ReadBlocked)
        ]
    );
}
