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
