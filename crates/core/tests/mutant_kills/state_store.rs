use std::{fs, path::PathBuf};

use exile_core::state::{
    StoreError,
    store::{ConditionalSave, save_atomic_if_matches},
};

fn settings_files() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let backup = dir.path().join("settings.toml.saving-backup");
    (dir, path, backup)
}

#[test]
fn stale_save_preserves_the_current_file_and_the_previous_backup() {
    let (_dir, path, backup) = settings_files();
    fs::write(&path, b"external").unwrap();
    fs::write(&backup, b"previous").unwrap();

    assert_eq!(
        save_atomic_if_matches(&path, Some(b"loaded"), b"draft").unwrap(),
        ConditionalSave::Stale
    );
    assert_eq!(fs::read(path).unwrap(), b"external");
    assert_eq!(fs::read(backup).unwrap(), b"previous");
}

#[test]
fn a_directory_blocking_the_read_or_backup_is_an_io_error() {
    let (_dir, path, backup) = settings_files();
    let save = || save_atomic_if_matches(&path, Some(b"loaded"), b"draft");
    fs::create_dir(&path).unwrap();
    assert!(matches!(save(), Err(StoreError::Io(_))));

    fs::remove_dir(&path).unwrap();
    fs::write(&path, b"loaded").unwrap();
    fs::create_dir(&backup).unwrap();
    assert!(matches!(save(), Err(StoreError::Io(_))));
    assert_eq!(fs::read(path).unwrap(), b"loaded");
    assert!(backup.is_dir());
}

#[cfg(unix)]
#[test]
fn recovery_never_installs_a_symlink_as_the_settings_file() {
    use exile_core::state::store::recover_backup_if_missing;

    let (dir, path, backup) = settings_files();
    let target = dir.path().join("other.toml");
    fs::write(&target, b"keep").unwrap();
    std::os::unix::fs::symlink(&target, &backup).unwrap();

    let error = recover_backup_if_missing(&path).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(!path.exists());
    assert_eq!(fs::read_link(backup).unwrap(), target);
    assert_eq!(fs::read(target).unwrap(), b"keep");
}
