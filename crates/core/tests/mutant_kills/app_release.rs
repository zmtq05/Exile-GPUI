#[test]
fn manifest_allows_a_256_mib_download_and_rejects_one_byte_more() {
    let limit = 256 * 1024 * 1024;
    assert_eq!(manifest(|m| m["size"] = limit.into()).unwrap().size, limit);
    assert_eq!(
        manifest(|m| m["size"] = (limit + 1).into()),
        Err(InvalidRelease)
    );
}

#[test]
fn an_empty_executable_cannot_leave_a_pending_update() {
    let app = Install::new();
    let update = app.folder.begin().unwrap();
    fs::write(update.exe(), []).unwrap();
    assert_eq!(
        update.finish("2.0").unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert!(!app.dir.path().join(STAGED_DIR).exists());
    assert_eq!(fs::read(app.folder.exe()).unwrap(), b"old");
}

#[test]
fn discarding_a_completed_download_prevents_the_next_swap() {
    let app = Install::new();
    app.stage("2.0");
    app.folder.discard_staged().unwrap();
    assert!(!app.dir.path().join(STAGED_DIR).exists());
    assert!(app.folder.apply_staged("1.0").unwrap().is_none());
    assert_eq!(fs::read(app.folder.exe()).unwrap(), b"old");
    assert_eq!(app.read("mine.txt"), "mine");
}

fn installed_update() -> Install {
    let app = Install::new();
    app.stage("2.0");
    app.folder
        .apply_staged("1.0")
        .unwrap()
        .unwrap()
        .finish()
        .unwrap();
    assert!(app.folder.was_updated());
    app
}

#[test]
fn manually_restoring_the_executable_clears_only_the_obsolete_marker() {
    let app = installed_update();
    let previous = app.folder.previous();
    let marker = previous.with_extension(ROLLBACK_MARKER);
    fs::copy(&previous, app.folder.exe()).unwrap();
    assert!(!app.folder.was_updated());
    fs::remove_file(&previous).unwrap();
    app.folder.discard_previous().unwrap();
    assert!(!marker.exists());
    assert_eq!(fs::read(app.folder.exe()).unwrap(), b"old");
}

#[test]
fn a_directory_replacing_a_recorded_backup_is_left_alone() {
    let app = installed_update();
    let previous = app.folder.previous();
    fs::remove_file(&previous).unwrap();
    fs::create_dir(&previous).unwrap();
    app.folder.discard_previous().unwrap();
    assert!(previous.is_dir());
    assert!(previous.with_extension(ROLLBACK_MARKER).is_file());
}

#[cfg(unix)]
#[test]
fn a_link_to_a_valid_rollback_marker_cannot_authorize_deleting_the_backup() {
    let app = installed_update();
    let previous = app.folder.previous();
    let marker = previous.with_extension(ROLLBACK_MARKER);
    let saved = app.dir.path().join("saved-marker");
    fs::rename(&marker, &saved).unwrap();
    std::os::unix::fs::symlink(&saved, &marker).unwrap();

    assert!(!app.folder.was_updated());
    app.folder.discard_previous().unwrap();
    assert_eq!(fs::read(previous).unwrap(), b"old");
    assert!(marker.is_symlink());
    assert!(saved.is_file());
}

#[cfg(unix)]
#[test]
fn a_symlink_to_the_original_bytes_is_not_owned_by_the_updater() {
    let app = installed_update();
    let previous = app.folder.previous();
    let other = app.dir.path().join("other");
    fs::rename(&previous, &other).unwrap();
    std::os::unix::fs::symlink(&other, &previous).unwrap();
    assert!(!app.folder.was_updated());
    app.folder.discard_previous().unwrap();
    assert!(previous.is_symlink());
    assert_eq!(fs::read(&other).unwrap(), b"old");
}

#[test]
fn staging_path_collisions_are_distinct_from_a_missing_update() {
    let app = Install::new();
    let staging = app.dir.path().join(STAGED_DIR);
    fs::write(&staging, b"keep").unwrap();
    assert_eq!(
        app.folder.apply_staged("1.0").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&staging).unwrap(), b"keep");

    let blocked = AppFolder::new(staging.join(EXE));
    assert!(blocked.apply_staged("1.0").is_err());
}

#[test]
fn a_directory_in_place_of_a_marker_blocks_apply_and_cleanup() {
    let app = Install::new();
    let marker = app.dir.path().join(STAGED_DIR).join(VERSION);
    fs::create_dir_all(&marker).unwrap();
    assert_eq!(
        app.folder.apply_staged("1.0").unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert!(app.folder.discard_staged().is_err());
    assert!(marker.is_dir());
}

#[cfg(unix)]
#[test]
fn cleanup_reports_a_blocked_directory_removal() {
    use std::os::unix::fs::PermissionsExt;

    let app = Install::new();
    let root = app.dir.path();
    let staging = root.join(STAGED_DIR);
    fs::create_dir(&staging).unwrap();
    let permissions = fs::metadata(root).unwrap().permissions();
    fs::set_permissions(root, fs::Permissions::from_mode(0o555)).unwrap();
    let removed = app.folder.discard_staged();
    fs::set_permissions(root, permissions).unwrap();

    if staging.exists() {
        assert_eq!(removed.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    } else {
        removed.unwrap();
    }
}

#[test]
fn an_update_allows_empty_notices_but_requires_an_executable() {
    for exe in [b"new".as_slice(), b""] {
        let app = Install::new();
        let update = app.folder.begin().unwrap();
        let mut zip = zip::ZipWriter::new(File::create(update.zip()).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(EXE, options).unwrap();
        zip.write_all(exe).unwrap();
        for name in NOTICES {
            zip.start_file(name, options).unwrap();
        }
        zip.finish().unwrap();

        if exe.is_empty() {
            assert_eq!(update.unpack(), Err(UnpackError::Archive));
            assert!(!update.exe().exists());
        } else {
            update.unpack().unwrap();
            assert_eq!(fs::read(update.exe()).unwrap(), exe);
        }
    }
}
