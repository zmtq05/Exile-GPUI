use std::{fs, path::Path, process::Command};

use datapack_build::check;
use exile_core::{
    datapack::{DATAPACK_FORMAT, DataPack, NameEntry},
    game::Game,
    layouts,
    rune_ninja::{RUNESHAPES_FILE, listed_rewards},
};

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
    let mut data = mini_pack();
    if game == Game::Poe2 {
        data.meta.format_version = DATAPACK_FORMAT;
        data.items.uniques = listed_rewards()
            .map(|name| NameEntry {
                en: format!("{name} (en)"),
                ko: name.into(),
            })
            .collect();
    }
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

fn check_report(path: &Path, game: Game) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .args(["--game", game.token(), "check", "--pack"])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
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
fn check_reports_each_unknown_zone_once_across_layout_variants() {
    let pack = pack_without_trees(Game::Poe1);
    let dir = pack.path().join(layouts::DIR);
    fs::create_dir(&dir).unwrap();
    fs::write(pack.path().join(layouts::NOTICE), "fixture").unwrap();
    for name in ["1_1_2A 1.jpg", "NewZone 1.jpg", "newzone 2.jpg"] {
        image::RgbImage::new(2, 2).save(dir.join(name)).unwrap();
    }

    let report = check_report(pack.path(), Game::Poe1).to_ascii_lowercase();
    assert!(!report.contains("1_1_2a"), "{report}");
    assert_eq!(report.matches("newzone").count(), 1, "{report}");
}

#[test]
fn check_identifies_only_missing_rune_icons_without_rejecting_the_pack() {
    let pack = pack_without_trees(Game::Poe2);
    let shapes = serde_json::json!([{
        "runes": ["Fire", "Cold"], "count": 1, "reward": "Orb"
    }]);
    fs::write(pack.path().join(RUNESHAPES_FILE), shapes.to_string()).unwrap();
    let icons = pack.path().join("icons");
    fs::create_dir(&icons).unwrap();
    let icon = image::RgbImage::new(2, 2);
    icon.save(icons.join("rune_fire.png")).unwrap();
    let report = check_report(pack.path(), Game::Poe2);
    assert!(report.contains("rune_cold"), "{report}");
    assert!(!report.contains("rune_fire"), "{report}");

    icon.save(icons.join("rune_cold.png")).unwrap();
    assert!(!check_report(pack.path(), Game::Poe2).contains("rune_cold"));
}

#[test]
fn optional_runeshape_table_must_parse_when_present() {
    let root = pack_without_trees(Game::Poe2);
    let pack = DataPack::load(root.path(), Game::Poe2).unwrap();
    check::rune_rewards(&pack).unwrap();

    fs::write(root.path().join(RUNESHAPES_FILE), b"[").unwrap();
    let error = check::rune_rewards(&pack).unwrap_err();
    assert!(error.is::<serde_json::Error>(), "{error:#}");
}
