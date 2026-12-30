#[test]
fn unavailable_layouts_back_off_between_requests() {
    let server = serve(BTreeMap::new());
    let build = tempfile::tempdir().unwrap();
    let error = run_or_reuse(&server.base, Game::Poe1, build.path(), None).unwrap_err();
    assert!(error.is::<Unavailable>());

    let requests = server.seen.lock().unwrap();
    assert_eq!(requests.len(), 3);
    for (pair, minimum_ms) in requests.windows(2).zip([500, 1000]) {
        let interval = pair[1].received.duration_since(pair[0].received);
        assert!(
            interval >= Duration::from_millis(minimum_ms),
            "{interval:?}"
        );
    }
}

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
    assert!(
        format!("{cause:#}").contains("explanation.jpg"),
        "{cause:#}"
    );
}
