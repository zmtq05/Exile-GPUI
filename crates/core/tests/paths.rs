use exile_core::paths::{app_home, datapack_dir, log_file};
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
    let root = std::env::temp_dir().join(format!("exile-paths-{}", std::process::id()));
    let exe = root.join("exe");
    let home = root.join("home");
    std::fs::create_dir_all(&exe).unwrap();
    assert_eq!(datapack_dir("chosen", &exe, &home), PathBuf::from("chosen"));
    assert_eq!(datapack_dir("", &exe, &home), home.join("datapack"));
    std::fs::create_dir(exe.join("datapack")).unwrap();
    assert_eq!(datapack_dir("", &exe, &home), exe.join("datapack"));
    assert_eq!(datapack_dir("chosen", &exe, &home), PathBuf::from("chosen"));
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn log_file_priority() {
    let exe = Path::new("detected").join("game.exe");
    let mut paths = Paths::default();
    assert_eq!(
        log_file(&paths, &exe),
        Path::new("detected").join("logs/KakaoClient.txt")
    );
    paths.game_dir = "configured".into();
    assert_eq!(
        log_file(&paths, &exe),
        Path::new("configured").join("logs/KakaoClient.txt")
    );
    paths.log_file = "selected.txt".into();
    assert_eq!(log_file(&paths, &exe), PathBuf::from("selected.txt"));
}
