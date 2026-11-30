use exile_core::datapack::tree_index::Orbits;
use exile_core::tree::data::{Group, Node, NodeKind, TreeData};
use exile_core::tree::layout::{Bounds, OrbitArc, bounds, edge_geometry, fit, position};

fn data() -> TreeData {
    TreeData {
        nodes: Default::default(),
        groups: [(1, Group { x: 100.0, y: -50.0 })].into(),
        orbit_radii: vec![0.0, 82.0, 162.0, 335.0, 493.0, 662.0, 846.0],
        skills_per_orbit: vec![1, 6, 16, 16, 40, 72, 72],
    }
}

fn orbits() -> Orbits {
    let mut o40: Vec<f32> = (0..36).map(|i| (i * 10) as f32).collect();
    o40.extend([45.0, 135.0, 225.0, 315.0]);
    o40.sort_by(f32::total_cmp);
    Orbits {
        o16: vec![
            0.0, 30.0, 45.0, 60.0, 90.0, 120.0, 135.0, 150.0, 180.0, 210.0, 225.0, 240.0, 270.0,
            300.0, 315.0, 330.0,
        ],
        o40,
    }
}

fn node(orbit: u32, orbit_index: u32) -> Node {
    Node {
        id: 1,
        group: Some(1),
        orbit,
        orbit_index,
        out: vec![],
        kind: NodeKind::Normal,
        mastery_effects: vec![],
        ascendancy: None,
        is_bloodline: false,
        is_multiple_choice_option: false,
        is_free_allocate: false,
        is_ascendancy_start: false,
        cluster_child: false,
    }
}

fn close(actual: (f32, f32), expected: (f32, f32)) {
    assert!(
        (actual.0 - expected.0).abs() < 1e-3 && (actual.1 - expected.1).abs() < 1e-3,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn orbit16_uses_table() {
    let (d, o) = (data(), orbits());
    close(position(&node(2, 4), &d, &o).unwrap().point, (262.0, -50.0));
    // 4번 90°는 등분으로도 같은 값이 나오므로 1번(30°)도 확인한다.
    close(
        position(&node(3, 1), &d, &o).unwrap().point,
        (267.5, -340.1185),
    );
}

#[test]
fn orbit40_uses_table() {
    close(
        position(&node(4, 5), &data(), &orbits()).unwrap().point,
        (448.60364, -398.60364),
    );
    close(
        position(&node(4, 1), &data(), &orbits()).unwrap().point,
        (185.60855, -535.5102),
    );
}

#[test]
fn other_orbits_divide_evenly() {
    close(
        position(&node(1, 1), &data(), &orbits()).unwrap().point,
        (171.01408, -91.0),
    );
}

#[test]
fn orbit0_is_group_center_and_no_group_is_none() {
    let (d, o) = (data(), orbits());
    let mut n = node(0, 0);
    close(position(&n, &d, &o).unwrap().point, (100.0, -50.0));
    n.group = None;
    assert_eq!(position(&n, &d, &o), None);
    n.group = Some(2);
    assert_eq!(position(&n, &d, &o), None);
}

#[test]
fn out_of_range_orbit_and_index_have_no_position() {
    let (d, o) = (data(), orbits());
    assert_eq!(position(&node(7, 0), &d, &o), None);
    assert_eq!(position(&node(1, 6), &d, &o), None);
    assert_eq!(position(&node(2, 16), &d, &o), None);
}

#[test]
fn same_nonzero_orbit_in_a_group_uses_the_orbit_circle() {
    let (d, o) = (data(), orbits());
    let start = position(&node(2, 1), &d, &o).unwrap();
    let end = position(&node(2, 4), &d, &o).unwrap();
    let edge = edge_geometry(&start, &end);
    close(edge.start, (181.0, -190.2961));
    close(edge.end, (262.0, -50.0));
    assert_eq!(
        edge.arc,
        Some(OrbitArc {
            center: (100.0, -50.0),
            radius: 162.0,
            clockwise: true,
        })
    );
}

#[test]
fn disparate_groups_or_orbits_and_orbit_zero_use_straight_edges() {
    let (mut d, o) = (data(), orbits());
    d.groups.insert(2, Group { x: 260.0, y: 180.0 });
    let mut other_group = node(2, 4);
    other_group.group = Some(2);
    for (start, end, expected_start, expected_end) in [
        (node(2, 0), other_group, (100.0, -212.0), (422.0, 180.0)),
        (node(2, 0), node(3, 0), (100.0, -212.0), (100.0, -385.0)),
        (node(0, 0), node(0, 0), (100.0, -50.0), (100.0, -50.0)),
    ] {
        let start = position(&start, &d, &o).unwrap();
        let end = position(&end, &d, &o).unwrap();
        let edge = edge_geometry(&start, &end);
        assert!(edge.arc.is_none());
        close(edge.start, expected_start);
        close(edge.end, expected_end);
    }
}

#[test]
fn arc_takes_short_side_across_zero_in_both_directions() {
    let (d, o) = (data(), orbits());
    let a = position(&node(3, 15), &d, &o).unwrap(); // 330°
    let b = position(&node(3, 1), &d, &o).unwrap(); // 30°
    let clockwise = edge_geometry(&a, &b);
    let counterclockwise = edge_geometry(&b, &a);
    assert!(clockwise.arc.unwrap().clockwise);
    assert!(!counterclockwise.arc.unwrap().clockwise);
    for edge in [clockwise, counterclockwise] {
        let [top_left, bottom_right] = edge.arc_extent().unwrap();
        close(top_left, (-72.5, -390.0));
        close(bottom_right, (272.5, -335.1185));
    }
}

#[test]
fn half_circle_uses_same_side_when_endpoints_are_reversed() {
    let (d, o) = (data(), orbits());
    let right = position(&node(2, 4), &d, &o).unwrap();
    let left = position(&node(2, 12), &d, &o).unwrap();
    let forward = edge_geometry(&left, &right);
    let reverse = edge_geometry(&right, &left);
    assert!(forward.arc.unwrap().clockwise);
    assert!(!reverse.arc.unwrap().clockwise);
    assert_eq!(forward.arc_extent(), reverse.arc_extent());
}

#[test]
fn actual_link_in_3291_crosses_zero_on_its_group_orbit() {
    let data = TreeData::from_json(include_bytes!("../fixtures/tree/data-3.29.1.json")).unwrap();
    let orbits = orbits();
    let (a, b) = (&data.nodes[&5296], &data.nodes[&33310]);
    assert!(a.out.contains(&b.id) || b.out.contains(&a.id));
    let edge = edge_geometry(
        &position(a, &data, &orbits).unwrap(),
        &position(b, &data, &orbits).unwrap(),
    );
    let arc = edge.arc.unwrap();
    let group = data.groups[&553];
    assert_eq!(arc.center, (group.x, group.y));
    assert_eq!(arc.radius, 846.0);
    assert!(arc.clockwise);
}

#[test]
fn bounds_cover_all_points_and_empty_is_none() {
    assert!(bounds([]).is_none());
    let b = bounds([(10.0, -2.0), (-6.0, 9.0), (3.0, -8.0)]).unwrap();
    close((b.min_x, b.min_y), (-6.0, -8.0));
    close((b.max_x, b.max_y), (10.0, 9.0));
}

#[test]
fn fit_preserves_aspect_and_centers() {
    let f = fit(
        Bounds {
            min_x: 0.0,
            min_y: 0.0,
            max_x: 200.0,
            max_y: 100.0,
        },
        400.0,
        400.0,
        0.0,
    );
    assert_eq!(f.scale, 2.0);
    assert_eq!(f.offset_y, 100.0);
}

#[test]
fn fit_respects_margin_and_nonzero_origin() {
    let b = bounds([(-100.0, 20.0), (100.0, 120.0)]).unwrap();
    let f = fit(b, 400.0, 400.0, 20.0);
    close((f.scale, f.offset_x), (1.8, 200.0));
    close((f.offset_y, 0.0), (74.0, 0.0));
}

#[test]
fn fit_centers_a_point_with_finite_scale() {
    let b = bounds([(100.0, -50.0)]).unwrap();
    let f = fit(b, 400.0, 200.0, 20.0);
    close(
        (100.0 * f.scale + f.offset_x, -50.0 * f.scale + f.offset_y),
        (200.0, 100.0),
    );
}
