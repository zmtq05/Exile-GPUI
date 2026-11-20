use exile_core::geometry::*;

#[test]
fn scale_150_roundtrip() {
    assert_eq!(physical_to_logical(300.0, 1.5), 200.0);
    let p = PhysicalRect {
        x: 300,
        y: 150,
        width: 960,
        height: 720,
    };
    let l = to_logical(p, 1.5);
    assert_eq!(
        l,
        LogicalRect {
            x: 200.0,
            y: 100.0,
            width: 640.0,
            height: 480.0
        }
    );
    assert_eq!(to_physical(l, 1.5), p);
}

#[test]
fn negative_monitor_coords_survive() {
    let p = PhysicalRect {
        x: -1920,
        y: -200,
        width: 640,
        height: 240,
    };
    assert_eq!(to_physical(to_logical(p, 1.25), 1.25), p);
}

#[test]
fn clamp_shrinks_then_moves_inside() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 3840,
        height: 2160,
    };
    assert_eq!(
        clamp_into(
            PhysicalRect {
                x: 3500,
                y: -10,
                width: 640,
                height: 240
            },
            client
        ),
        PhysicalRect {
            x: 3200,
            y: 0,
            width: 640,
            height: 240
        }
    );
    assert_eq!(
        clamp_into(
            PhysicalRect {
                x: 0,
                y: 0,
                width: 5000,
                height: 100
            },
            client
        ),
        PhysicalRect {
            x: 0,
            y: 0,
            width: 3840,
            height: 100
        }
    );
}
