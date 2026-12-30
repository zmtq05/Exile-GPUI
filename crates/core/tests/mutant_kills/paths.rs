#[test]
fn windows_directory_and_archive_flags_are_independent_of_reparse_points() {
    for attributes in [0, 0x10, 0x20, 0x21] {
        assert!(!super::has_reparse_attribute(attributes));
        assert!(super::has_reparse_attribute(attributes | 0x400));
    }
}

#[cfg(unix)]
#[test]
fn link_metadata_distinguishes_the_link_from_the_directory_it_names() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    let link = root.path().join("link");
    std::fs::create_dir(&target).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(super::is_link_or_reparse(&link.symlink_metadata().unwrap()));
    assert!(!super::is_link_or_reparse(&link.metadata().unwrap()));
}
