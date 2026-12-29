use std::fs;
use std::path::Path;

use clap::Parser;

use super::{Cli, run};

fn cli(repo: &Path, args: &[&str]) -> Cli {
    Cli {
        repo: repo.into(),
        build_dir: repo.join("build"),
        ..Cli::parse_from(std::iter::once("datapack-build").chain(args.iter().copied()))
    }
}

#[test]
fn latest_and_omitted_patch_use_the_server_version_but_a_pin_wins() {
    for (args, patch) in [
        (&["tree"][..], "3.29.3.4"),
        (&["--patch", "latest", "tree"], "3.29.3.4"),
        (&["--patch", "3.28.1.2", "tree"], "3.28.1.2"),
    ] {
        let repo = tempfile::tempdir().unwrap();
        let config = repo.path().join("tools/datapack");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("build.toml"),
            "tree_leagues = 0\nclient_strings = []\n",
        )
        .unwrap();
        run(cli(repo.path(), args), |_| Ok("3.29.3.4".into())).unwrap();
        assert!(
            repo.path()
                .join("build/pack-staging")
                .join(patch)
                .join("tree/index.json")
                .is_file(),
            "{args:?}"
        );
    }
}

#[test]
fn poe2_rejects_unsupported_commands_before_creating_build_outputs() {
    let repo = tempfile::tempdir().unwrap();
    let config = repo.path().join("tools/datapack");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("build-poe2.toml"), "client_strings = []\n").unwrap();
    fs::write(config.join("exceptions.toml"), "").unwrap();
    for command in ["wiki", "convert-route", "tree"] {
        let args = ["--game", "poe2", "--patch", "1.0.0.1", command];
        assert!(
            run(cli(repo.path(), &args), |_| Ok("1.0.0.1".into())).is_err(),
            "{command}"
        );
        assert!(!repo.path().join("build").exists(), "{command}");
    }
}
