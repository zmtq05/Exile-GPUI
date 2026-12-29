use super::*;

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

#[test]
fn a_change_after_the_initial_read_cancels_displacement() {
    let (_dir, path, backup) = settings_files();
    fs::write(&path, b"replacement").unwrap();
    assert!(!displace_if_matches(&path, &backup, b"loaded").unwrap());
    assert_eq!(fs::read(&path).unwrap(), b"replacement");
    assert!(!backup.exists());

    fs::remove_file(&path).unwrap();
    assert!(!displace_if_matches(&path, &backup, b"loaded").unwrap());
    assert!(!path.exists());
    assert!(!backup.exists());
}

#[test]
fn a_link_collision_stops_recovery_even_if_the_new_file_disappears() {
    let (_dir, path, backup) = settings_files();
    fs::write(&backup, b"old").unwrap();
    let collision = Err(io::ErrorKind::AlreadyExists.into());
    assert!(!finish_restore(&backup, &path, collision).unwrap());
    assert!(!path.exists());
    assert_eq!(fs::read(backup).unwrap(), b"old");
}

#[test]
fn recovery_without_hard_links_preserves_new_arrivals_and_retries_safely() {
    let (dir, path, backup) = settings_files();
    fs::write(&backup, b"original").unwrap();
    let restore =
        |target: &Path| finish_restore(&backup, target, Err(io::ErrorKind::Unsupported.into()));
    assert!(restore(&dir.path().join("missing/settings.toml")).is_err());
    assert_eq!(fs::read(&backup).unwrap(), b"original");

    fs::write(&path, b"new").unwrap();
    assert!(!restore(&path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), b"new");
    assert_eq!(fs::read(&backup).unwrap(), b"original");

    fs::remove_file(&path).unwrap();
    assert!(restore(&path).unwrap());
    assert_eq!(fs::read(path).unwrap(), b"original");
    assert!(!backup.exists());
}

#[cfg(unix)]
#[test]
fn publishing_to_a_directory_only_path_reports_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing/");
    assert!(matches!(
        save_atomic_if_matches(&path, None, b"draft"),
        Err(StoreError::Io(_))
    ));
    assert!(!path.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn an_overlong_backup_name_is_a_recovery_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x".repeat(250));
    assert!(!path.try_exists().unwrap());
    assert!(recover_backup_if_missing(&path).is_err());
}
