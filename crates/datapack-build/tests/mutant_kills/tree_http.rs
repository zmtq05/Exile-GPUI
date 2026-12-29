#[test]
fn zero_tree_leagues_does_not_need_a_tag_server() {
    let staging = Staging::new();
    let (report, requests) = with_server(&[], |url| run_fixture(url, &staging, 0));
    assert!(report.unwrap().tags.is_empty());
    assert!(requests.is_empty());
}

#[test]
fn an_empty_token_keeps_requests_anonymous() {
    let staging = Staging::new();
    let (report, requests) = with_server(&[(200, PACK_TAGS), (200, TREE)], |url| {
        run_with(
            url,
            &format!("{url}/tags"),
            Some(""),
            &staging.0,
            (3, 30),
            1,
            0,
        )
    });
    report.unwrap();
    assert_eq!(requests.len(), 2);
    for request in requests {
        assert!(!request.lines().any(|line| {
            line.split_once(':')
                .is_some_and(|(header, _)| header.eq_ignore_ascii_case("authorization"))
        }));
    }
}

#[test]
fn equal_numeric_revisions_keep_the_first_tag_and_its_export_bytes() {
    let staging = Staging::new();
    let tags = r#"[{"name":"3.30.1"},{"name":"3.30.01"}]"#;
    let mut large_tree = TREE.to_owned();
    large_tree.extend(std::iter::repeat_n(' ', 2 * 1024 * 1024));
    let (report, _) = with_server(&[(200, tags), (200, &large_tree)], |url| {
        run_fixture(url, &staging, 1)
    });
    let report = report.unwrap();
    assert_eq!(report.tags, ["3.30.1"]);
    assert_eq!(
        fs::read(staging.0.join("tree/3.30.1/data.json")).unwrap(),
        large_tree.as_bytes()
    );
}

#[test]
fn legacy_changes_include_independent_name_type_and_position_changes() {
    let staging = Staging::new();
    let current = r#"{
        "nodes": {"10":{"name":"New"}, "11":{"isNotable":true}, "12":{"group":1}, "13":{}},
        "groups": {"1":{"x":50,"y":12}},
        "constants": {"orbitRadii":[0], "skillsPerOrbit":[1]}
    }"#;
    let previous = r#"{
        "nodes": {"10":{"name":"Old"}, "11":{}, "12":{"group":1}, "13":{"group":null}},
        "groups": {"1":{"x":45,"y":12}},
        "constants": {"orbitRadii":[0], "skillsPerOrbit":[1]}
    }"#;
    let (result, _) = with_server(
        &[(200, PACK_TAGS), (200, current), (200, previous)],
        |url| run_with(url, &format!("{url}/tags"), None, &staging.0, (3, 30), 1, 1),
    );
    result.unwrap();
    let changes: TreeChanges =
        serde_json::from_slice(&fs::read(staging.0.join("tree/changes.json")).unwrap()).unwrap();
    assert_eq!(
        changes.versions["3_29"].changed,
        BTreeSet::from([10, 11, 12])
    );
}
