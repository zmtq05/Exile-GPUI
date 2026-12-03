use std::{fs, io::Write};

use exile_app::{dirs::AppDirs, logging::RotatingWriter};
use exile_core::game::Game;

#[test]
fn rotates_after_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.log");
    let mut writer = RotatingWriter::open(path.clone(), 100).unwrap();
    writer.write_all(&[b'a'; 60]).unwrap();
    writer.write_all(&[b'b'; 60]).unwrap();
    writer.flush().unwrap();
    assert_eq!(fs::read(dir.path().join("app.log.1")).unwrap(), [b'a'; 60]);
    assert_eq!(fs::read(path).unwrap(), [b'b'; 60]);
}

#[test]
fn replaces_old_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.log");
    let mut writer = RotatingWriter::open(path.clone(), 100).unwrap();
    for byte in b"abcd" {
        writer.write_all(&[*byte; 60]).unwrap();
    }
    writer.flush().unwrap();
    assert_eq!(fs::read(dir.path().join("app.log.1")).unwrap(), [b'c'; 60]);
    assert_eq!(fs::read(path).unwrap(), [b'd'; 60]);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn appends_existing_file_and_rotates_only_above_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.log");
    fs::write(&path, [b'a'; 60]).unwrap();
    let mut writer = RotatingWriter::open(path.clone(), 100).unwrap();
    writer.write_all(&[b'b'; 40]).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len(), 100);
    assert!(!dir.path().join("app.log.1").exists());
    writer.write_all(b"c").unwrap();
    assert_eq!(
        fs::metadata(dir.path().join("app.log.1")).unwrap().len(),
        100
    );
    assert_eq!(fs::read(path).unwrap(), b"c");
}

#[test]
fn ensure_creates_user_folders_without_overwriting_settings() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let dirs = AppDirs::new(home, Game::Poe1);
    dirs.ensure().unwrap();
    fs::write(&dirs.settings_file, "user settings").unwrap();
    dirs.ensure().unwrap();
    assert!(dirs.slots.is_dir());
    assert!(dirs.logs.is_dir());
    assert!(dirs.user_guide.is_dir());
    assert_eq!(
        fs::read_to_string(&dirs.settings_file).unwrap(),
        "user settings"
    );
}

#[test]
fn poe2_storage_keeps_all_game_state_under_a_separate_home() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let poe1 = AppDirs::new(home.to_path_buf(), Game::Poe1);
    let poe2 = AppDirs::new(home.to_path_buf(), Game::Poe2);
    assert_eq!(poe1.settings_file, poe2.settings_file);
    assert_eq!(poe1.logs, poe2.logs);
    assert_eq!(poe1.state, home.join("poe1/state"));
    assert_eq!(
        poe1.search_strings_file,
        home.join("poe1/search_strings.toml")
    );
    assert_eq!(poe2.state, home.join("poe2/state"));
    assert_eq!(poe2.slots, home.join("poe2/state/slots"));
    assert_eq!(
        poe2.calibration_file,
        home.join("poe2/state/calibration.json")
    );
    assert_eq!(poe2.calibration_dir, home.join("poe2/state/calibration"));
    assert_eq!(
        poe2.search_strings_file,
        home.join("poe2/search_strings.toml")
    );
    assert_eq!(poe2.user_guide, home.join("poe2/guide"));
    assert_eq!(
        poe2.guide_copies_file,
        home.join("poe2/state/guide_copies.json")
    );

    poe2.ensure().unwrap();
    assert!(poe2.slots.is_dir() && poe2.calibration_dir.is_dir() && poe2.user_guide.is_dir());
    assert!(!poe1.state.exists() && !poe1.user_guide.exists());
}

#[cfg(windows)]
#[test]
fn sharing_violation_keeps_appending_and_rotation_recovers() {
    use std::{os::windows::fs::OpenOptionsExt, thread, time::Duration};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.log");
    let backup = dir.path().join("app.log.1");
    fs::write(&backup, b"old backup").unwrap();
    let mut writer = RotatingWriter::open(path.clone(), 4).unwrap();
    writer.write_all(b"abcd").unwrap();
    // FILE_SHARE_READ | FILE_SHARE_WRITE, deliberately no FILE_SHARE_DELETE.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&path)
        .unwrap();
    writer.write_all(b"ef").unwrap();
    writer.write_all(b"gh").unwrap();
    writer.flush().unwrap();
    assert_eq!(fs::read(&backup).unwrap(), b"old backup");
    assert_eq!(fs::read(&path).unwrap(), b"abcdefgh");
    drop(held);

    // Allow the 250 ms retry cooldown to elapse after the handle closes.
    thread::sleep(Duration::from_millis(300));
    writer.write_all(b"ij").unwrap();
    writer.flush().unwrap();
    assert_eq!(fs::read(&backup).unwrap(), b"abcdefgh");
    assert_eq!(fs::read(&path).unwrap(), b"ij");
}
