use std::sync::Arc;

use exile_app::ui::calibrate::{CalibrateState, validate_context};
use exile_core::{
    detect::{CaptureContext, CaptureMethod, Image},
    geometry::{PhysicalPoint, PhysicalRect},
};

fn state() -> CalibrateState {
    CalibrateState {
        image: Arc::new(
            Image::new(32, 24, (0..32 * 24 * 4).map(|n| (n % 251) as u8).collect()).unwrap(),
        ),
        drag: None,
        rect: None,
        target: None,
    }
}
fn select(state: &mut CalibrateState, start: (i32, i32), end: (i32, i32)) {
    state.begin_drag(PhysicalPoint {
        x: start.0,
        y: start.1,
    });
    state.drag_to(PhysicalPoint { x: end.0, y: end.1 });
    state.end_drag();
}
#[test]
fn drag_normalizes_reversed_points() {
    let mut state = state();
    select(&mut state, (20, 18), (3, 2));
    assert_eq!(
        state.rect,
        Some(PhysicalRect {
            x: 3,
            y: 2,
            width: 17,
            height: 16
        })
    );
    assert!(state.drag.is_none());
}
#[test]
fn drag_clamped_to_image() {
    let mut state = state();
    select(&mut state, (-4, 5), (40, 30));
    assert_eq!(
        state.rect,
        Some(PhysicalRect {
            x: 0,
            y: 5,
            width: 32,
            height: 19
        })
    );
    select(&mut state, (40, 30), (38, 28));
    assert!(!state.can_save());
}
#[test]
fn tiny_rect_not_saveable() {
    let mut state = state();
    state.target = Some("vendor".into());
    for (end, expected) in [
        ((7, 20), false),
        ((20, 7), false),
        ((8, 8), true),
        ((0, 0), false),
    ] {
        select(&mut state, (0, 0), end);
        assert_eq!(state.can_save(), expected);
    }
}
#[test]
fn save_requires_target() {
    let mut state = state();
    select(&mut state, (0, 0), (8, 8));
    assert!(!state.can_save());
    state.target = Some("passive_tree".into());
    assert!(state.can_save());
    state.begin_drag(PhysicalPoint { x: 1, y: 1 });
    assert!(!state.can_save());
}
#[test]
fn template_crops_selected_rect() {
    let mut state = state();
    assert!(state.template().is_none());
    select(&mut state, (3, 2), (11, 10));
    let image = state.template().unwrap();
    assert_eq!((image.width, image.height), (8, 8));
    assert_eq!(&image.bgra[..4], &[17, 18, 19, 20]);
    assert_eq!(&image.bgra[28..32], &[45, 46, 47, 48]);
    assert_eq!(&image.bgra[32..36], &[145, 146, 147, 148]);
}
fn context() -> CaptureContext {
    CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (32, 24),
        scale: 1.5,
    }
}
#[test]
fn mismatched_or_unknown_context_rejects_saving() {
    let captured = context();
    assert!(validate_context(&Ok(captured.clone()), &Ok(context()), (32, 24)).is_ok());
    let mut changes = vec![context(); 4];
    changes[0].hdr = true;
    changes[1].scale = 1.0;
    changes[2].client_size = (33, 24);
    changes[3].method = CaptureMethod::BitBlt;
    for changed in changes {
        assert!(validate_context(&Ok(captured.clone()), &Ok(changed), (32, 24)).is_err());
    }
    assert!(
        validate_context(
            &Ok(captured.clone()),
            &Err("HDR 조회 실패".into()),
            (32, 24)
        )
        .is_err()
    );
    assert!(validate_context(&Err("HDR 조회 실패".into()), &Ok(context()), (32, 24)).is_err());
    assert!(validate_context(&Ok(captured), &Ok(context()), (31, 24)).is_err());
}
