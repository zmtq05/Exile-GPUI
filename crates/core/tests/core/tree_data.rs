use std::path::{Path, PathBuf};

use exile_core::tree::data::{NodeKind, TreeData, TreeDataError, is_cluster};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn parses_fixture_nodes_groups_constants() {
    let d = TreeData::load(&fixture("tree/data-3.29.1.json")).unwrap();
    assert_eq!(d.skills_per_orbit, vec![1, 6, 16, 16, 40, 72, 72]);
    assert_eq!(
        d.orbit_radii,
        vec![0.0, 82.0, 162.0, 335.0, 493.0, 662.0, 846.0]
    );
    assert!(!d.nodes.contains_key(&0));
    assert!(d.nodes.values().all(|n| !n.is_free_allocate));
    let node = &d.nodes[&861];
    assert_eq!(node.id, 861);
    assert_eq!(node.kind, NodeKind::Notable);
    assert_eq!(node.group, Some(128));
    assert_eq!(node.out, [48813, 16810]);
    assert!((d.groups[&128].x - (-7670.75)).abs() < 1e-3);
    assert!((d.groups[&128].y - 4000.99).abs() < 1e-3);
}

#[test]
fn cluster_rule_covers_dynamic_ids_and_expansion_parent() {
    let d = TreeData::load(&fixture("tree/data-3.29.1.json")).unwrap();
    assert!(is_cluster(65536, &d));
    assert!(is_cluster(36931, &d));
    assert!(d.nodes.contains_key(&2491));
    assert!(!is_cluster(2491, &d));
}

#[test]
fn rejects_missing_constants_and_bad_node_key() {
    for json in [
        r#"{"groups":{},"nodes":{}}"#,
        r#"{"groups":{},"nodes":{"bad":{}},"constants":{"skillsPerOrbit":[],"orbitRadii":[]}}"#,
    ] {
        let result: Result<TreeData, TreeDataError> = TreeData::from_json(json.as_bytes());
        assert!(result.is_err(), "{json}");
    }
}

#[test]
fn node_kind_priority_and_ascendancy_flags() {
    let d = TreeData::from_json(
        br#"{
            "groups": {},
            "nodes": {
                "1": {"classStartIndex": 0, "isMastery": true, "isKeystone": true, "isNotable": true},
                "2": {"isMastery": true, "isKeystone": true, "isNotable": true},
                "3": {"isKeystone": true, "isNotable": true},
                "4": {"isNotable": true},
                "5": {"isNotable": false, "ascendancyName": "Champion", "isBloodline": true,
                      "isMultipleChoiceOption": true, "isFreeAllocate": true, "isAscendancyStart": true}
            },
            "constants": {"skillsPerOrbit": [], "orbitRadii": []}
        }"#,
    )
    .unwrap();
    for (id, kind, radius) in [
        (1, NodeKind::ClassStart, 200.0),
        (2, NodeKind::Mastery, 100.0),
        (3, NodeKind::Keystone, 100.0),
        (4, NodeKind::Notable, 60.0),
        (5, NodeKind::Normal, 40.0),
    ] {
        assert_eq!(d.nodes[&id].kind, kind);
        assert_eq!(d.nodes[&id].kind.radius(), radius);
    }
    let node = &d.nodes[&5];
    assert_eq!(node.ascendancy.as_deref(), Some("Champion"));
    assert!(node.is_bloodline);
    assert!(node.is_multiple_choice_option);
    assert!(node.is_free_allocate);
    assert!(node.is_ascendancy_start);
    assert_eq!(node.group, None);
    assert!(node.out.is_empty());
}

#[test]
fn node_ids_reject_literal_and_normalized_duplicates() {
    for (step, key) in ["1", "01", "+1"].into_iter().enumerate() {
        let json = format!(
            r#"{{"nodes":{{"1":{{}},"{key}":{{}}}},"groups":{{}},
            "constants":{{"orbitRadii":[0],"skillsPerOrbit":[1]}}}}"#
        );
        let error = TreeData::from_json(json.as_bytes()).unwrap_err();
        assert!(
            error.to_string().contains("트리 노드 ID 중복: 1"),
            "step={step}: {error}"
        );
    }
}

#[test]
fn shuffling_nodes_and_normalizing_edge_ids_preserves_id_pairs() {
    use std::collections::BTreeSet;

    let expected = BTreeSet::from([(1, 2), (1, 3), (2, 3), (3, 1), (4, 2)]);
    let nodes = [
        r#""01":{"out":["2","3"]}"#,
        r#""2":{"out":["03"]}"#,
        r#""3":{"out":["1"]}"#,
        r#""4":{"out":["02"]}"#,
    ];
    for seed in [0x5EED_2026, 0xC0DE_0001] {
        let mut rng = seed;
        let mut order = nodes;
        for step in 0..48 {
            for index in (1..order.len()).rev() {
                order.swap(
                    index,
                    (super::xorshift64(&mut rng) % (index + 1) as u64) as usize,
                );
            }
            let json = format!(
                r#"{{"nodes":{{{}}},"groups":{{}},"constants":{{"orbitRadii":[0],"skillsPerOrbit":[1]}}}}"#,
                order.join(",")
            );
            let tree = TreeData::from_json(json.as_bytes())
                .unwrap_or_else(|error| panic!("seed={seed:#x} step={step}: {error}"));
            let pairs = tree
                .nodes
                .iter()
                .flat_map(|(&from, node)| node.out.iter().map(move |&to| (from, to)))
                .collect::<BTreeSet<_>>();
            assert_eq!(pairs, expected, "seed={seed:#x} step={step}");
            assert!(
                pairs.iter().all(|(_, to)| tree.nodes.contains_key(to)),
                "seed={seed:#x} step={step}"
            );
        }
    }
}
