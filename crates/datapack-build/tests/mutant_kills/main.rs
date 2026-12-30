mod anonymize;
mod assets;
mod check;
mod cli;
mod content;
mod convert_route;
mod exceptions;
mod pack;
mod replay_log;
mod tables;
mod wiki;

use std::fs;
use std::path::{Path, PathBuf};

use datapack_build::config::BuildConfig;
use exile_core::{chat_macros::fast_travel_icon_destinations, datapack::DataPack, game::Game};

const PATCH: &str = "3.29.3.4";

fn staging(root: &Path) -> PathBuf {
    root.join("build/pack-staging").join(PATCH)
}

fn config() -> BuildConfig {
    BuildConfig {
        game: Game::Poe1,
        patch: PATCH.into(),
        tree_leagues: 0,
        tree_legacy_leagues: 0,
        exile_leveling_commit: String::new(),
        client_strings: vec![],
    }
}

fn mini_pack() -> DataPack {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    DataPack::load(&dir, Game::Poe1).unwrap()
}

fn write_tables(root: &Path, pack: &DataPack) {
    let dir = root.join("game");
    fs::create_dir_all(&dir).unwrap();
    for (file, data) in [
        ("names.json", serde_json::to_vec(&pack.names)),
        ("gems.json", serde_json::to_vec(&pack.gems)),
        ("items.json", serde_json::to_vec(&pack.items)),
        (
            "quest_rewards.json",
            serde_json::to_vec(&pack.quest_rewards),
        ),
    ] {
        fs::write(dir.join(file), data.unwrap()).unwrap();
    }
}

fn write_guide(root: &Path) {
    let dir = root.join("guide");
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("act-1.toml"),
        include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml"),
    )
    .unwrap();
}

fn required_icons() -> impl Iterator<Item = String> {
    let required = [
        "quest",
        "quest_item",
        "waypoint",
        "portal",
        "town",
        "area_move",
        "kill",
        "trial",
        "buy",
        "crafting",
    ];
    required
        .into_iter()
        .map(str::to_owned)
        .chain(fast_travel_icon_destinations(Game::Poe1).map(|name| format!("travel_{name}")))
}

#[cfg(target_os = "linux")]
fn denied_when_read_only(dir: &Path, attempt: impl FnOnce() -> anyhow::Result<()>) -> bool {
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::PermissionsExt;

    let permissions = fs::metadata(dir).unwrap().permissions();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
    // root 등 디렉터리 권한을 우회하는 환경에서는 거부를 재현할 수 없다.
    let blocked = match tempfile::NamedTempFile::new_in(dir) {
        Ok(_) => false,
        Err(error) if error.kind() == ErrorKind::PermissionDenied => true,
        Err(error) => panic!("{error}"),
    };
    let result = blocked.then(attempt);
    fs::set_permissions(dir, permissions).unwrap();
    if let Some(result) = result {
        let error = result.unwrap_err();
        assert_eq!(
            error.downcast_ref::<Error>().map(Error::kind),
            Some(ErrorKind::PermissionDenied),
            "{error:#}"
        );
    }
    blocked
}
