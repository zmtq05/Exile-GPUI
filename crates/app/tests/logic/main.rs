use exile_core::{
    datapack::DataPack,
    guide::{Guide, guide_files_in, read_guide_files},
};
use std::{path::PathBuf, sync::Arc};

#[cfg(windows)]
mod app_update;
mod calibration_store;
mod capture_worker;
mod cli;
mod hotkey_record;
mod invariants;
mod logging;
mod pending_settings;
mod pobbin;
mod save_queue;
mod session;
mod slots;
mod watch;

fn fixtures() -> (Arc<DataPack>, Guide) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(
        DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap(),
    );
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    (pack, guide)
}
