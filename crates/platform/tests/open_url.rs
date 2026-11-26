use exile_platform::instance::open_url;

#[test]
fn rejects_non_https() {
    for url in ["http://x", "file:///C:/", ""] {
        assert!(open_url(url).is_err(), "{url:?}");
    }
}
