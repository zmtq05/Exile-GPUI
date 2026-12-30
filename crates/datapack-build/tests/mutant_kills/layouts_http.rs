#[test]
fn reuse_warning_identifies_the_picture_that_failed_to_download() {
    let mut files = branch(7, &NAMES, &jpeg());
    files.remove("/layouts/zones/explanation.jpg");
    let server = serve(files);
    let root = tempfile::tempdir().unwrap();
    let published = published_pack(root.path(), &NAMES[..2]);
    let build = root.path().join("build");

    let outcome = run_or_reuse(&server.base, Game::Poe1, &build, Some(&published)).unwrap();
    let Outcome::Reused { cause, .. } = outcome else {
        panic!("누락된 그림이 있는데 동기화에 성공했습니다");
    };
    let seen = server.seen.lock().unwrap();
    assert_eq!(
        seen.iter()
            .filter(|path| path.ends_with("explanation.jpg"))
            .count(),
        3
    );
    assert!(
        format!("{cause:#}").contains("explanation.jpg"),
        "{cause:#}"
    );
}
