mod acquire;
mod chat_macros;
mod cheatsheets;
mod gem_cut;
mod geometry;
mod guide;
mod guide_sources;
mod guide_suggest;
mod item_menu;
mod layouts;
mod map_events;
mod map_tracker;
mod notepad;
mod patch;
#[cfg(unix)]
mod paths;
mod permanent_bonuses;
mod progress;
mod settings;
mod stash_ninja;
mod stash_view;
mod state;
mod state_store;
mod timer;
mod tree;

use std::path::Path;

use exile_core::{
    datapack::DataPack,
    game::Game,
    guide::{GuideFile, parse_file},
};

fn mini_pack() -> DataPack {
    DataPack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini"),
        Game::Poe1,
    )
    .unwrap()
}

fn first_act() -> GuideFile {
    parse_file(
        Path::new("act-1.toml"),
        include_str!("../fixtures/guide/valid/act-1.toml"),
    )
    .unwrap()
}
