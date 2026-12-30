use std::{fs, process::Command};

#[test]
fn a_pinned_patch_selects_the_tree_output_directory() {
    let repo = tempfile::tempdir().unwrap();
    let config = repo.path().join("tools/datapack");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("build.toml"),
        "tree_leagues = 0\nclient_strings = []\n",
    )
    .unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .current_dir(repo.path())
        .args(["--patch", "3.28.1.2", "tree"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        repo.path()
            .join("build/pack-staging/3.28.1.2/tree/index.json")
            .is_file()
    );
}

#[test]
fn poe2_rejects_unsupported_commands_before_loading_configuration() {
    let repo = tempfile::tempdir().unwrap();
    for command in ["wiki", "convert-route", "tree"] {
        let result = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
            .current_dir(repo.path())
            .args(["--game", "poe2", command])
            .output()
            .unwrap();
        let reason = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(1), "{command}: {reason}");
        assert!(reason.contains("PoE2"), "{command}: {reason}");
    }
    assert!(!repo.path().join("build").exists());
}
