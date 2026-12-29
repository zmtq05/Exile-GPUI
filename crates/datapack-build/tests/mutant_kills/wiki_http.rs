#[test]
fn a_multi_megabyte_cargo_page_can_publish_vendor_rewards() {
    let (temp, build, vendor, cfg) = publication_fixture();
    let mut page = include_str!("../fixtures/cargo_page.json").to_owned();
    page.extend(std::iter::repeat_n(' ', 2 * 1024 * 1024));
    let (result, _, _, diagnostics) = with_server(
        vec![
            (200, r#"{"cargoquery":[{"title":{"n":"1"}}]}"#.into()),
            (200, page),
            (200, r#"{"cargoquery":[]}"#.into()),
        ],
        &Mutex::new(Vec::new()),
        |url| {
            run_with(
                &build,
                &temp.0,
                &cfg,
                url,
                "2026-01-01T00:00:00Z",
                &mut |_| {},
            )
        },
    );
    let report = expect_fixture_ok(result, &diagnostics);
    assert_eq!(report.rows, 1);
    let file = std::fs::read(vendor.join("vendor_rewards.ko.json")).unwrap();
    let published: VendorRewards = serde_json::from_slice(&file).unwrap();
    assert_eq!(
        published.rewards[0].gem.as_str(),
        "Metadata/Items/Gems/FixtureA"
    );
}
