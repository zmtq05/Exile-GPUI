use exile_core::{
    datapack::tree_index::Orbits,
    tree::{
        data::TreeData,
        layout::{EdgeGeometry, OrbitArc, bounds, fit, position},
    },
};

#[test]
fn the_opposite_node_on_a_six_slot_orbit_is_directly_below_the_center() {
    let data = TreeData::from_json(
        br#"{
            "nodes":{"7":{"group":1,"orbit":1,"orbitIndex":3}},
            "groups":{"1":{"x":50,"y":100}},
            "constants":{"orbitRadii":[0,10],"skillsPerOrbit":[1,6]}
        }"#,
    )
    .unwrap();
    let orbits = Orbits {
        o16: vec![],
        o40: vec![],
    };
    let (x, y) = position(&data.nodes[&7], &data, &orbits).unwrap().point;
    assert!(
        (x - 50.).abs() < 1e-4 && (y - 110.).abs() < 1e-4,
        "({x}, {y})"
    );
}

#[test]
fn arc_bounds_include_the_stroke_at_each_extreme_between_endpoints() {
    let arc = OrbitArc {
        center: (50., 100.),
        radius: 10.,
        clockwise: true,
    };
    for (start, end, corners) in [
        ((42., 106.), (42., 94.), [(35., 89.), (47., 111.)]),
        ((58., 94.), (58., 106.), [(53., 89.), (65., 111.)]),
        ((56., 108.), (44., 108.), [(39., 103.), (61., 115.)]),
        ((44., 92.), (56., 92.), [(39., 85.), (61., 97.)]),
    ] {
        let edge = EdgeGeometry {
            start,
            end,
            arc: Some(arc),
        };
        assert_eq!(edge.arc_extent(), Some(corners), "{edge:?}");
    }
}

#[test]
fn a_vertical_tree_fits_between_both_margins_and_stays_centered() {
    let top = (30., -30.);
    let bottom = (30., 170.);
    let frame = fit(bounds([top, bottom]).unwrap(), 400., 440., 20.);
    let screen = |(x, y)| {
        (
            x * frame.scale + frame.offset_x,
            y * frame.scale + frame.offset_y,
        )
    };
    assert_eq!(screen(top), (200., 20.));
    assert_eq!(screen(bottom), (200., 420.));
}
