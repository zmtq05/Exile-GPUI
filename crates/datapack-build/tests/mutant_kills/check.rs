use std::fs;

use datapack_build::check;
use exile_core::{datapack::DataPack, game::Game, layouts};

use super::{mini_pack, write_guide, write_tables};

#[cfg(unix)]
#[test]
fn reading_guides_from_a_file_reports_a_directory_error() {
    use std::io::{Error, ErrorKind};

    let pack = mini_pack();
    let error = check::read_checked(&pack.dir.join("meta.json"), &pack).unwrap_err();
    assert_eq!(
        error.downcast_ref::<Error>().map(Error::kind),
        Some(ErrorKind::NotADirectory)
    );
}

fn pack_without_trees(game: Game) -> tempfile::TempDir {
    let pack = tempfile::tempdir().unwrap();
    let data = mini_pack();
    write_tables(pack.path(), &data);
    if game == Game::Poe1 {
        write_guide(pack.path());
    }
    let mut meta = data.meta;
    meta.game = game;
    meta.tree_tags.clear();
    meta.files.clear();
    fs::write(
        pack.path().join("meta.json"),
        serde_json::to_vec(&meta).unwrap(),
    )
    .unwrap();
    pack
}

#[test]
fn tree_index_is_required_only_when_the_pack_declares_tags() {
    let pack = pack_without_trees(Game::Poe1);
    check::run(pack.path(), Game::Poe1).unwrap();

    let mut meta = DataPack::load(pack.path(), Game::Poe1).unwrap().meta;
    meta.tree_tags.push("3.29.1".into());
    fs::write(
        pack.path().join("meta.json"),
        serde_json::to_vec(&meta).unwrap(),
    )
    .unwrap();
    assert!(check::run(pack.path(), Game::Poe1).is_err());
}

#[test]
fn layouts_can_be_absent_but_a_file_cannot_replace_the_directory() {
    let pack = pack_without_trees(Game::Poe2);
    check::run(pack.path(), Game::Poe2).unwrap();

    fs::write(pack.path().join(layouts::DIR), b"invalid").unwrap();
    let error = check::run(pack.path(), Game::Poe2).unwrap_err();
    assert!(error.is::<std::io::Error>(), "{error:#}");
}

#[test]
fn optional_runeshape_table_must_parse_when_present() {
    use exile_core::datapack::NameEntry;
    use exile_core::rune_ninja::{RUNESHAPES_FILE, listed_rewards};

    let root = pack_without_trees(Game::Poe2);
    let mut pack = DataPack::load(root.path(), Game::Poe2).unwrap();
    pack.items.uniques = listed_rewards()
        .map(|name| NameEntry {
            en: format!("{name} (en)"),
            ko: name.into(),
        })
        .collect();
    check::rune_rewards(&pack).unwrap();

    fs::write(root.path().join(RUNESHAPES_FILE), b"[").unwrap();
    let error = check::rune_rewards(&pack).unwrap_err();
    assert!(error.is::<serde_json::Error>(), "{error:#}");
}
