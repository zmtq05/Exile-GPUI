use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use exile_app::{dirs::AppDirs, logging::RotatingWriter};

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "exile-app-logging-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn rotates_after_limit() {
    let dir = TestDir::new();
    let path = dir.0.join("app.log");
    let mut writer = RotatingWriter::open(path.clone(), 100).unwrap();
    writer.write_all(&[b'a'; 60]).unwrap();
    writer.write_all(&[b'b'; 60]).unwrap();
    writer.flush().unwrap();
    assert_eq!(fs::read(dir.0.join("app.log.1")).unwrap(), [b'a'; 60]);
    assert_eq!(fs::read(path).unwrap(), [b'b'; 60]);
}

#[test]
fn replaces_old_backup() {
    let dir = TestDir::new();
    let path = dir.0.join("app.log");
    let mut writer = RotatingWriter::open(path.clone(), 100).unwrap();
    for byte in b"abcd" {
        writer.write_all(&[*byte; 60]).unwrap();
    }
    writer.flush().unwrap();
    assert_eq!(fs::read(dir.0.join("app.log.1")).unwrap(), [b'c'; 60]);
    assert_eq!(fs::read(path).unwrap(), [b'd'; 60]);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn appends_existing_file_and_rotates_only_above_limit() {
    let dir = TestDir::new();
    let path = dir.0.join("app.log");
    fs::write(&path, [b'a'; 60]).unwrap();
    let mut writer = RotatingWriter::open(path.clone(), 100).unwrap();
    writer.write_all(&[b'b'; 40]).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len(), 100);
    assert!(!dir.0.join("app.log.1").exists());
    writer.write_all(b"c").unwrap();
    assert_eq!(fs::metadata(dir.0.join("app.log.1")).unwrap().len(), 100);
    assert_eq!(fs::read(path).unwrap(), b"c");
}

#[test]
fn ensure_creates_user_folders_without_overwriting_settings() {
    let dir = TestDir::new();
    let home = dir.0.join("home");
    let dirs = AppDirs {
        state: home.join("state"),
        slots: home.join("state/slots"),
        calibration_file: home.join("state/calibration.json"),
        calibration_dir: home.join("state/calibration"),
        logs: home.join("logs"),
        settings_file: home.join("settings.toml"),
        search_strings_file: home.join("search_strings.toml"),
        user_guide: home.join("guide"),
        guide_copies_file: home.join("state/guide_copies.json"),
        home,
    };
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

#[cfg(windows)]
#[test]
fn rotation_failure_preserves_backup_and_keeps_appending() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TestDir::new();
    let path = dir.0.join("app.log");
    let backup = dir.0.join("app.log.1");
    fs::write(&backup, b"old backup").unwrap();
    let mut writer = RotatingWriter::open(path.clone(), 4).unwrap();
    writer.write_all(b"abcd").unwrap();
    // FILE_SHARE_READ | FILE_SHARE_WRITE, deliberately no FILE_SHARE_DELETE.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&path)
        .unwrap();
    let result = writer.write_all(b"ef");
    assert_eq!(fs::read(&backup).unwrap(), b"old backup");
    assert!(result.is_ok(), "{result:?}");
    drop(held);
    writer.write_all(b"gh").unwrap();
    writer.flush().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"abcdefgh");
}
