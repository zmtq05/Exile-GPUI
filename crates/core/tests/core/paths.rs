use exile_core::game::Game;
use exile_core::paths::{app_home, datapack_dir, game_home, log_file};
use exile_core::settings::Paths;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[test]
fn app_home_priority() {
    assert_eq!(
        app_home(Some(OsStr::new("override")), Some(OsStr::new("roaming"))),
        Some(PathBuf::from("override"))
    );
    assert_eq!(
        app_home(None, Some(OsStr::new("roaming"))),
        Some(Path::new("roaming").join("Exile-GPUI"))
    );
    assert_eq!(app_home(None, None), None);
}
#[test]
fn datapack_priority() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let exe = root.join("exe");
    let home = root.join("home");
    std::fs::create_dir_all(&exe).unwrap();
    for (game, directory) in [(Game::Poe1, "datapack"), (Game::Poe2, "datapack-poe2")] {
        assert_eq!(datapack_dir(&exe, &home, game), home.join(directory));
        std::fs::create_dir(exe.join(directory)).unwrap();
        assert_eq!(datapack_dir(&exe, &home, game), exe.join(directory));
    }
}

#[test]
fn game_state_home_is_separate_for_each_game() {
    let home = Path::new("user-home");
    assert_eq!(game_home(home, Game::Poe1), home.join("poe1"));
    assert_eq!(game_home(home, Game::Poe2), home.join("poe2"));
}

#[test]
fn guesses_game_from_install_directory_name() {
    for (name, game) in [
        ("Path of Exile", Game::Poe1),
        ("Path of Exile2", Game::Poe2),
        ("Path of Exile 2", Game::Poe2),
        ("PathOfExileII", Game::Poe2),
    ] {
        assert_eq!(Game::guess_from_install_dir(name), game, "{name}");
    }
}

#[test]
fn log_file_priority() {
    let exe = Path::new("detected").join("game.exe");
    let mut paths = Paths::default();
    assert_eq!(
        log_file(&paths, &exe, Game::Poe1, |_, _, _| unreachable!()),
        Path::new("detected").join("logs/KakaoClient.txt")
    );
    paths.game_dir = "configured".into();
    assert_eq!(
        log_file(&paths, &exe, Game::Poe1, |_, _, _| unreachable!()),
        Path::new("configured").join("logs/KakaoClient.txt")
    );
    paths.log_file = "selected.txt".into();
    assert_eq!(
        log_file(&paths, &exe, Game::Poe1, |_, _, _| unreachable!()),
        PathBuf::from("selected.txt")
    );
}

#[test]
fn log_path_rejects_overrides_for_a_different_game() {
    let exe = Path::new("Path of Exile II/game.exe");
    let mut paths = Paths {
        log_file: "Path of Exile/LOGS/old.txt".into(),
        game_dir: "Path of Exile".into(),
        ..Paths::default()
    };
    let mut warnings = Vec::new();
    assert_eq!(
        log_file(&paths, exe, Game::Poe2, |key, path, game| {
            warnings.push((key.to_owned(), path.to_path_buf(), game));
        }),
        exe.parent().unwrap().join("logs/KakaoClient.txt")
    );
    assert_eq!(
        warnings,
        [
            (
                "log_file".into(),
                PathBuf::from(&paths.log_file),
                Game::Poe1
            ),
            (
                "game_dir".into(),
                PathBuf::from(&paths.game_dir),
                Game::Poe1
            ),
        ]
    );
    paths.log_file = "Path of Exile 2/logs/chosen.txt".into();
    assert_eq!(
        log_file(&paths, exe, Game::Poe2, |_, _, _| unreachable!()),
        PathBuf::from(&paths.log_file)
    );
}
