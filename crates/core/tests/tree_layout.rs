use exile_core::datapack::tree_index::Orbits;
use exile_core::tree::data::{Group, Node, NodeKind, TreeData};
use exile_core::tree::layout::{Bounds, LINE_WIDTH, bounds, fit, position};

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
    close(position(&node(2, 4), &d, &o).unwrap(), (262.0, -50.0));
    // 4번 90°는 등분으로도 같은 값이 나오므로 1번(30°)도 확인한다.
    close(position(&node(3, 1), &d, &o).unwrap(), (267.5, -340.1185));
}

#[test]
fn orbit40_uses_table() {
    close(
        position(&node(4, 5), &data(), &orbits()).unwrap(),
        (448.60364, -398.60364),
    );
    close(
        position(&node(4, 1), &data(), &orbits()).unwrap(),
        (185.60855, -535.5102),
    );
}

#[test]
fn other_orbits_divide_evenly() {
    close(
        position(&node(1, 1), &data(), &orbits()).unwrap(),
        (171.01408, -91.0),
    );
}

#[test]
fn orbit0_is_group_center_and_no_group_is_none() {
    let (d, o) = (data(), orbits());
    let mut n = node(0, 0);
    close(position(&n, &d, &o).unwrap(), (100.0, -50.0));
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
    assert_eq!(LINE_WIDTH, 10.0);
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
