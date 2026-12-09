use std::sync::Arc;

use exile_app::ui::calibrate::{CalibrateState, mask_color, outside_mask, validate_context};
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
fn selection_size_uses_clamped_capture_pixels_during_and_after_drag() {
    let mut state = state();
    assert_eq!(state.selection(), None);
    state.begin_drag(PhysicalPoint { x: 40, y: 20 });
    state.drag_to(PhysicalPoint { x: 12, y: -3 });
    let size = |state: &CalibrateState| state.selection().map(|rect| (rect.width, rect.height));
    assert_eq!(size(&state), Some((20, 20)));
    state.end_drag();
    assert_eq!(size(&state), Some((20, 20)));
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

fn bounds() -> PhysicalRect {
    PhysicalRect {
        x: 0,
        y: 0,
        width: 32,
        height: 24,
    }
}
fn assert_mask_is_exact(selected: Option<PhysicalRect>, expected_len: usize) {
    let mask = outside_mask(bounds(), selected);
    assert_eq!(mask.len(), expected_len, "{selected:?} -> {mask:?}");
    assert!(mask.len() <= 4);
    let inside = |rect: &PhysicalRect, x: i32, y: i32| {
        x >= rect.x
            && y >= rect.y
            && x < rect.x + rect.width as i32
            && y < rect.y + rect.height as i32
    };
    let selected = selected.filter(|rect| rect.width > 0 && rect.height > 0);
    for y in 0..24 {
        for x in 0..32 {
            let covered = mask.iter().filter(|rect| inside(rect, x, y)).count();
            let expected = usize::from(!selected.is_some_and(|rect| inside(&rect, x, y)));
            assert_eq!(covered, expected, "({x}, {y}) {selected:?}");
        }
    }
}
#[test]
fn mask_covers_the_whole_screen_before_a_region_exists() {
    assert_mask_is_exact(None, 1);
    assert_mask_is_exact(
        Some(PhysicalRect {
            x: 5,
            y: 5,
            width: 0,
            height: 9,
        }),
        1,
    );
    assert_eq!(outside_mask(bounds(), None), [bounds()]);
}
#[test]
fn mask_leaves_the_selection_bright_and_covers_every_other_pixel_once() {
    for (rect, parts) in [
        ((3, 2, 17, 16), 4),
        ((0, 2, 17, 16), 3),
        ((3, 0, 17, 24), 2),
        ((0, 0, 32, 10), 1),
        ((0, 0, 32, 24), 0),
        ((-4, 5, 44, 30), 1),
        ((40, 30, 5, 5), 1),
    ] {
        assert_mask_is_exact(
            Some(PhysicalRect {
                x: rect.0,
                y: rect.1,
                width: rect.2,
                height: rect.3,
            }),
            parts,
        );
    }
}
#[test]
fn mask_follows_reversed_and_clamped_drags() {
    for (start, end, parts) in [
        ((20, 18), (3, 2), 4),
        ((40, 30), (-5, -5), 0),
        ((31, 23), (8, 8), 4),
    ] {
        let mut state = state();
        select(&mut state, start, end);
        assert_mask_is_exact(state.rect, parts);
    }
}
#[test]
fn saved_pixels_come_from_the_original_not_the_mask() {
    let mut state = state();
    select(&mut state, (3, 2), (11, 10));
    let selected = state.rect.unwrap();
    let before = state.image.crop(selected).unwrap();
    let _ = outside_mask(bounds(), state.rect);
    assert_eq!(state.template().unwrap(), before);
    assert!(
        state.template().unwrap().bgra.iter().any(|&byte| byte != 0),
        "검정 막이 섞이지 않았다"
    );
}

mod view {
    use std::{cell::RefCell, rc::Rc};

    use exile_app::{
        omni::CalibrationTarget,
        ui::{
            calibrate::{CalibrateEvent, CalibrateView},
            theme::Theme,
        },
    };
    use gpui::{Modifiers, MouseButton, TestAppContext, point, px};

    use super::*;

    #[test]
    fn controls_show_the_target_and_save_only_with_a_region() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
            })
        });
        let (view, cx) = app.add_window_view(|_, _| CalibrateView::default());
        let events = Rc::new(RefCell::new(Vec::new()));
        let received = events.clone();
        let _subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, event: &CalibrateEvent, _| {
                received.borrow_mut().push(match event {
                    CalibrateEvent::Save => "save",
                    CalibrateEvent::Cancel => "cancel",
                })
            })
        });
        let source = (0..64 * 48 * 4)
            .map(|n| (n % 251 + 1) as u8)
            .collect::<Vec<_>>();
        view.update_in(cx, |view, _, cx| {
            view.set_image(
                Image::new(64, 48, source.clone()).unwrap(),
                &CalibrationTarget {
                    id: "vendor".into(),
                    name: "상인".into(),
                },
                cx,
            )
        });
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |view, _| view.target_name().to_owned()),
            "상인"
        );
        for selector in ["calibrate-save", "calibrate-close"] {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
        let save = cx.debug_bounds("calibrate-save").unwrap().center();
        cx.simulate_click(save, Modifiers::default());
        assert!(events.borrow().is_empty(), "영역이 없으면 저장은 꺼져 있다");
        let scale = cx.update(|window, _| window.scale_factor());
        let at = |x: f32, y: f32| point(px(x / scale), px(y / scale));
        cx.simulate_mouse_down(at(8., 8.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(at(30., 30.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(at(48., 48.), MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let (rect, template) = view.read_with(cx, |view, _| {
            let state = view.state.as_ref().unwrap();
            (state.rect, state.template().unwrap())
        });
        assert_eq!(
            rect,
            Some(PhysicalRect {
                x: 8,
                y: 8,
                width: 40,
                height: 40
            })
        );
        let original = Image::new(64, 48, source)
            .unwrap()
            .crop(rect.unwrap())
            .unwrap();
        assert_eq!(template, original);
        let save = cx.debug_bounds("calibrate-save").unwrap().center();
        cx.simulate_click(save, Modifiers::default());
        let close = cx.debug_bounds("calibrate-close").unwrap().center();
        cx.simulate_click(close, Modifiers::default());
        assert_eq!(*events.borrow(), ["save", "cancel"]);
    }

    #[test]
    fn controls_move_off_the_selection_and_align_the_header_buttons() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
            })
        });
        let (view, cx) = app.add_window_view(|_, _| CalibrateView::default());
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(gpui::size(px(640.), px(480.)));
        view.update_in(cx, |view, _, cx| {
            view.set_image(
                Image::new(640, 480, vec![0; 640 * 480 * 4]).unwrap(),
                &CalibrationTarget {
                    id: "vendor".into(),
                    name: "상인".into(),
                },
                cx,
            );
        });
        cx.run_until_parked();
        let original = cx.debug_bounds("calibrate-controls").unwrap();
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(point(px(320.), px(140.)), MouseButton::Left, modifiers);
        cx.simulate_mouse_move(point(px(635.), px(8.)), MouseButton::Left, modifiers);
        cx.run_until_parked();

        let selection = cx.debug_bounds("calibrate-selection").unwrap();
        assert!(original.intersects(&selection));
        let assert_controls_clear = |cx: &mut gpui::VisualTestContext| {
            let controls = cx.debug_bounds("calibrate-controls").unwrap();
            assert!(!controls.intersects(&selection));
            let close = cx.debug_bounds("calibrate-close").unwrap();
            let move_button = cx.debug_bounds("calibrate-move").unwrap();
            assert!((close.center().y - move_button.center().y).as_f32().abs() <= 1.);
            assert!(close.right() < controls.right() && close.top() > controls.top());
        };
        assert_controls_clear(cx);
        cx.simulate_mouse_up(point(px(635.), px(8.)), MouseButton::Left, modifiers);
        cx.run_until_parked();
        assert_controls_clear(cx);
    }

    #[test]
    fn dragging_outside_the_window_updates_and_finishes_the_selection() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
            })
        });
        let (view, cx) = app.add_window_view(|_, _| CalibrateView::default());
        view.update_in(cx, |view, _, cx| {
            view.set_image(
                Image::new(64, 48, vec![0; 64 * 48 * 4]).unwrap(),
                &CalibrationTarget {
                    id: "vendor".into(),
                    name: "상인".into(),
                },
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(240.), px(160.)));
        cx.run_until_parked();
        let scale = cx.update(|window, _| window.scale_factor());
        let at = |x: f32, y: f32| point(px(x / scale), px(y / scale));
        let outside = point(px(300.), px(200.));
        cx.simulate_mouse_down(at(8., 8.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(at(30., 30.), MouseButton::Left, Modifiers::default());
        let preview = cx.debug_bounds("calibrate-selection").unwrap();
        cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::default());
        let selected = PhysicalRect {
            x: 8,
            y: 8,
            width: 56,
            height: 40,
        };
        view.read_with(cx, |view, _| {
            let state = view.state.as_ref().unwrap();
            assert!(state.drag.is_some());
            assert_eq!(state.selection(), Some(selected));
        });
        let expanded = cx.debug_bounds("calibrate-selection").unwrap();
        assert_eq!(expanded.origin, preview.origin);
        assert_eq!(expanded.size, gpui::size(px(56. / scale), px(40. / scale)));

        cx.simulate_mouse_move(point(px(-10.), px(-10.)), None, Modifiers::default());
        view.read_with(cx, |view, _| {
            let state = view.state.as_ref().unwrap();
            assert!(state.drag.is_none());
            assert_eq!(state.rect, Some(selected));
        });
    }

    #[test]
    fn releasing_outside_the_window_commits_clamped_selection() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
            })
        });
        let (view, cx) = app.add_window_view(|_, _| CalibrateView::default());
        view.update_in(cx, |view, _, cx| {
            view.set_image(
                Image::new(64, 48, vec![0; 64 * 48 * 4]).unwrap(),
                &CalibrationTarget {
                    id: "vendor".into(),
                    name: "상인".into(),
                },
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(240.), px(160.)));
        cx.run_until_parked();
        let scale = cx.update(|window, _| window.scale_factor());
        let at = |x: f32, y: f32| point(px(x / scale), px(y / scale));
        cx.simulate_mouse_down(at(8., 8.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(at(30., 30.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(
            point(px(300.), px(200.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        view.read_with(cx, |view, _| {
            let state = view.state.as_ref().unwrap();
            assert!(state.drag.is_none());
            assert_eq!(
                state.rect,
                Some(PhysicalRect {
                    x: 8,
                    y: 8,
                    width: 56,
                    height: 40,
                })
            );
        });
    }

    fn mask(index: usize) -> &'static str {
        Box::leak(format!("calibrate-mask-{index}").into_boxed_str())
    }

    #[test]
    fn the_screen_is_dimmed_outside_the_region_and_the_region_gets_an_accent_frame() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
            })
        });
        let (view, cx) = app.add_window_view(|_, _| CalibrateView::default());
        let source = (0..64 * 48 * 4)
            .map(|n| (n % 251 + 1) as u8)
            .collect::<Vec<_>>();
        view.update_in(cx, |view, _, cx| {
            view.set_image(
                Image::new(64, 48, source).unwrap(),
                &CalibrationTarget {
                    id: "vendor".into(),
                    name: "상인".into(),
                },
                cx,
            )
        });
        cx.run_until_parked();
        let scale = cx.update(|window, _| window.scale_factor());
        let logical = |rect: PhysicalRect| {
            [
                rect.x as f32 / scale,
                rect.y as f32 / scale,
                rect.width as f32 / scale,
                rect.height as f32 / scale,
            ]
        };
        let measured = |bounds: gpui::Bounds<gpui::Pixels>| {
            [
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            ]
        };
        let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
        let image = PhysicalRect {
            x: 0,
            y: 0,
            width: 64,
            height: 48,
        };
        assert!(close(
            measured(cx.debug_bounds(mask(0)).unwrap()),
            logical(image)
        ));
        assert!(cx.debug_bounds(mask(1)).is_none());
        assert!(cx.debug_bounds("calibrate-selection").is_none());

        let at = |x: f32, y: f32| point(px(x / scale), px(y / scale));
        cx.simulate_mouse_down(at(8., 8.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(at(40., 30.), MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let check = |cx: &mut gpui::VisualTestContext, selected: PhysicalRect| {
            let expected = outside_mask(image, Some(selected));
            assert_eq!(expected.len(), 4);
            let frame = measured(cx.debug_bounds("calibrate-selection").unwrap());
            assert!(close(frame, logical(selected)), "{frame:?}");
            for (index, rect) in expected.iter().enumerate() {
                let bounds = measured(cx.debug_bounds(mask(index)).unwrap());
                assert!(close(bounds, logical(*rect)), "mask {index}: {bounds:?}");
                let overlap_w =
                    (bounds[0] + bounds[2]).min(frame[0] + frame[2]) - bounds[0].max(frame[0]);
                let overlap_h =
                    (bounds[1] + bounds[3]).min(frame[1] + frame[3]) - bounds[1].max(frame[1]);
                assert!(
                    overlap_w <= 0.01 || overlap_h <= 0.01,
                    "mask {index} overlaps"
                );
            }
            assert!(cx.debug_bounds(mask(expected.len())).is_none());
        };
        let dragging = PhysicalRect {
            x: 8,
            y: 8,
            width: 32,
            height: 22,
        };
        check(cx, dragging);
        cx.simulate_mouse_move(at(50., 44.), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(at(50., 44.), MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        check(
            cx,
            PhysicalRect {
                x: 8,
                y: 8,
                width: 42,
                height: 36,
            },
        );
    }

    #[test]
    fn the_mask_is_black_at_55_percent() {
        let color = mask_color();
        assert_eq!((color.r, color.g, color.b, color.a), (0., 0., 0., 0.55));
    }
}
