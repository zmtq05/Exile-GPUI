use exile_core::paths::is_link_or_reparse;

#[test]
fn link_metadata_distinguishes_the_link_from_the_directory_it_names() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    let link = root.path().join("link");
    std::fs::create_dir(&target).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(is_link_or_reparse(&link.symlink_metadata().unwrap()));
    assert!(!is_link_or_reparse(&link.metadata().unwrap()));
}
