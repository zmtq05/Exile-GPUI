use exile_core::geometry::{PhysicalPoint, PhysicalRect, PhysicalSize, clamp_into};

#[test]
fn panel_geometry_at_the_bottom_of_a_second_monitor() {
    let client = PhysicalRect {
        x: -1920,
        y: -180,
        width: 1920,
        height: 1080,
    };
    let panel = PhysicalRect {
        x: -313,
        y: 890,
        width: 301,
        height: 121,
    };

    let placed = clamp_into(panel, client);
    assert_eq!((placed.x, placed.y), (-313, 779));
    assert_eq!(placed.center(), PhysicalPoint { x: -163, y: 839 });
    assert!(placed.contains(PhysicalPoint { x: -163, y: 899 }));
    assert!(!placed.contains(PhysicalPoint { x: -163, y: 900 }));
    assert_eq!(
        placed.size(),
        PhysicalSize {
            width: 301,
            height: 121,
        }
    );
}
