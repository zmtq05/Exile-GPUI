mod anonymize;
mod check;
mod pack;

use std::fs;
use std::path::Path;

use exile_core::{datapack::DataPack, game::Game};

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
