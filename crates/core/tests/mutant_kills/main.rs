mod acquire;
mod gem_cut;
mod geometry;
mod guide;
mod map_tracker;
mod permanent_bonuses;
mod progress;
mod timer;

use std::path::Path;

use exile_core::{datapack::DataPack, game::Game};

fn mini_pack() -> DataPack {
    DataPack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini"),
        Game::Poe1,
    )
    .unwrap()
}
