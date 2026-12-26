use exile_core::detect::{
    CalibrationEntry, CaptureContext, CaptureMethod, DetectError, Image, find, find_in,
    search_region, suggested_region,
};
use exile_core::geometry::{PhysicalPoint, PhysicalRect};
use exile_core::search_strings::{PASSIVE_TREE_ID, RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID};
use exile_core::state::app_state::RectJson;

fn solid(width: u32, height: u32, pixel: [u8; 4]) -> Image {
    Image::new(width, height, pixel.repeat((width * height) as usize)).unwrap()
}

fn pattern() -> Image {
    let bgra = (0..20u8)
        .flat_map(|n| [30 + n, 80 + n, 130 + n, 255])
        .collect();
    Image::new(5, 4, bgra).unwrap()
}

fn paste(target: &mut Image, source: &Image, x: u32, y: u32) {
    for row in 0..source.height {
        let start = (((y + row) * target.width + x) * 4) as usize;
        let from = (row * source.width * 4) as usize;
        let length = (source.width * 4) as usize;
        target.bgra[start..start + length].copy_from_slice(&source.bgra[from..from + length]);
    }
}

#[test]
fn exact_match_found_at_offset() {
    let template = pattern();
    let mut haystack = solid(20, 20, [0, 0, 0, 255]);
    paste(&mut haystack, &template, 7, 9);
    assert_eq!(
        find(&template, &haystack, 0),
        Some(PhysicalPoint { x: 7, y: 9 })
    );
}

#[test]
fn near_miss_before_genuine_match_is_skipped() {
    let template = pattern();
    let mut haystack = solid(20, 20, [0, 0, 0, 255]);
    let mut last_pixel = template.clone();
    last_pixel.bgra[19 * 4 + 2] += 1;
    paste(&mut haystack, &last_pixel, 1, 1);
    let mut later_row = template.clone();
    later_row.bgra[10 * 4] += 1;
    paste(&mut haystack, &later_row, 8, 1);
    paste(&mut haystack, &template, 12, 14);
    assert_eq!(
        find(&template, &haystack, 0),
        Some(PhysicalPoint { x: 12, y: 14 })
    );
}

#[test]
fn tolerance_is_inclusive() {
    let template = solid(1, 1, [50, 50, 50, 255]);
    let haystack = solid(1, 1, [50, 65, 50, 255]);
    assert_eq!(
        find(&template, &haystack, 15),
        Some(PhysicalPoint { x: 0, y: 0 })
    );
    assert_eq!(find(&template, &haystack, 14), None);
}

#[test]
fn all_color_channels_are_compared_in_both_directions() {
    let template = solid(1, 1, [100, 100, 100, 255]);
    for channel in 0..3 {
        for value in [84, 116] {
            let mut pixel = [100, 100, 100, 255];
            pixel[channel] = value;
            assert_eq!(find(&template, &solid(1, 1, pixel), 15), None);
        }
    }
}

#[test]
fn alpha_ignored() {
    assert_eq!(
        find(&solid(1, 1, [1, 2, 3, 0]), &solid(1, 1, [1, 2, 3, 255]), 0),
        Some(PhysicalPoint { x: 0, y: 0 })
    );
}

#[test]
fn first_match_is_row_major() {
    let template = pattern();
    let mut haystack = solid(20, 20, [0, 0, 0, 255]);
    paste(&mut haystack, &template, 10, 2);
    paste(&mut haystack, &template, 3, 5);
    assert_eq!(
        find(&template, &haystack, 0),
        Some(PhysicalPoint { x: 10, y: 2 })
    );
}

#[test]
fn match_at_bottom_right_is_found() {
    let template = pattern();
    let mut haystack = solid(20, 20, [0, 0, 0, 255]);
    paste(&mut haystack, &template, 15, 16);
    assert_eq!(
        find(&template, &haystack, 0),
        Some(PhysicalPoint { x: 15, y: 16 })
    );
}

#[test]
fn template_larger_than_haystack_is_none() {
    let haystack = solid(5, 4, [0; 4]);
    assert_eq!(find(&solid(6, 4, [0; 4]), &haystack, 0), None);
    assert_eq!(find(&solid(5, 5, [0; 4]), &haystack, 0), None);
}

#[test]
fn find_in_respects_stride_bounds_tolerance_and_row_order() {
    let template = pattern();
    let mut haystack = solid(20, 16, [0; 4]);
    paste(&mut haystack, &template, 1, 0); // 영역 밖의 더 빠른 일치
    let mut near = template.clone();
    near.bgra[2] += 1;
    near.bgra[3] = 0;
    paste(&mut haystack, &near, 12, 5);
    paste(&mut haystack, &template, 4, 12);

    let region = rectangle((4, 5, 16, 11));
    for (region, tolerance, expected) in [
        (region, 1, PhysicalPoint { x: 8, y: 0 }),
        (region, 0, PhysicalPoint { x: 0, y: 7 }),
        (rectangle((4, 5, 12, 11)), 1, PhysicalPoint { x: 0, y: 7 }),
    ] {
        assert_eq!(
            find_in(&template, &haystack, region, tolerance).unwrap(),
            Some(expected)
        );
    }
}

#[test]
fn find_in_handles_empty_regions_and_rejects_out_of_bounds() {
    let frame = solid(3, 2, [0; 4]);
    let empty = solid(0, 0, [0; 4]);
    let pixel = solid(1, 1, [0; 4]);
    for rect in [(3, 0, 0, 2), (0, 2, 3, 0), (3, 2, 0, 0)] {
        let rect = rectangle(rect);
        assert_eq!(
            frame.crop(rect).unwrap(),
            solid(rect.width, rect.height, [0; 4])
        );
        assert_eq!(
            find_in(&empty, &frame, rect, 0).unwrap(),
            Some(PhysicalPoint { x: 0, y: 0 })
        );
        assert_eq!(find_in(&pixel, &frame, rect, 0).unwrap(), None);
    }
    for rect in [
        (-1, 0, 1, 1),
        (0, -1, 1, 1),
        (0, 1, 1, 2),
        (3, 0, 1, 1),
        (1, 0, u32::MAX, 1),
        (4, 2, 0, 0),
    ] {
        assert!(matches!(
            find_in(&empty, &frame, rectangle(rect), 0),
            Err(DetectError::OutOfBounds)
        ));
    }
}

#[test]
fn empty_image_with_maximum_width_needs_no_byte_stride() {
    let frame = solid(u32::MAX, 0, [0; 4]);
    let region = rectangle((0, 0, u32::MAX, 0));
    let empty = solid(0, 0, [0; 4]);
    let origin = Some(PhysicalPoint { x: 0, y: 0 });

    assert_eq!(frame.crop(region).unwrap(), frame);
    assert_eq!(find(&empty, &frame, 0), origin);
    assert_eq!(find_in(&empty, &frame, region, 0).unwrap(), origin);
}

#[test]
fn search_region_expands_and_clamps() {
    for (rect, expected) in [
        ((4, 4, 10, 10), (0, 0, 22, 22)),
        ((90, 90, 10, 10), (82, 82, 18, 18)),
        ((20, 30, 10, 10), (12, 22, 26, 26)),
        ((-20, -20, 2, 2), (0, 0, 0, 0)),
        ((120, 120, 2, 2), (100, 100, 0, 0)),
    ] {
        assert_eq!(
            search_region(rectangle(rect), (100, 100)),
            rectangle(expected)
        );
    }
    assert_eq!(
        search_region(
            rectangle((i32::MAX, i32::MAX, u32::MAX, u32::MAX)),
            (100, 100)
        ),
        rectangle((100, 100, 0, 0))
    );
}

fn rectangle((x, y, width, height): (i32, i32, u32, u32)) -> PhysicalRect {
    PhysicalRect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn crop_copies_rows_in_image_coordinates() {
    let image = Image::new(3, 2, (0..24).collect()).unwrap();
    assert_eq!(
        image.crop(rectangle((1, 0, 2, 2))).unwrap(),
        Image::new(
            2,
            2,
            vec![4, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20, 21, 22, 23]
        )
        .unwrap()
    );
    assert_eq!(image.crop(rectangle((0, 0, 3, 2))).unwrap(), image);
}

#[test]
fn crop_out_of_bounds_errors() {
    let image = solid(3, 2, [0; 4]);
    for rect in [
        (-1, 0, 1, 1),
        (0, -1, 1, 1),
        (2, 0, 2, 1),
        (0, 1, 1, 2),
        (1, 0, u32::MAX, 1),
    ] {
        assert!(matches!(
            image.crop(rectangle(rect)),
            Err(DetectError::OutOfBounds)
        ));
    }
}

#[test]
fn new_rejects_wrong_length() {
    assert!(matches!(
        Image::new(2, 3, vec![0; 23]),
        Err(DetectError::Size)
    ));
    assert!(matches!(
        Image::new(2, 3, vec![0; 25]),
        Err(DetectError::Size)
    ));
    assert!(matches!(
        Image::new(u32::MAX, u32::MAX, vec![]),
        Err(DetectError::Size)
    ));
}

fn context() -> CaptureContext {
    CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (3840, 2160),
        scale: 1.5,
    }
}

#[test]
fn calibration_invalid_when_any_context_field_differs() {
    let entry = CalibrationEntry {
        id: "stash".into(),
        rect: RectJson {
            x: 7,
            y: 9,
            width: 5,
            height: 4,
        },
        context: context(),
        saved_at: "2026-11-09T00:00:00Z".into(),
    };
    assert!(entry.is_valid(&context()));
    for current in [
        CaptureContext {
            method: CaptureMethod::PrintWindow,
            ..context()
        },
        CaptureContext {
            hdr: true,
            ..context()
        },
        CaptureContext {
            client_size: (1920, 1080),
            ..context()
        },
        CaptureContext {
            scale: 1.0,
            ..context()
        },
        CaptureContext {
            scale: f32::from_bits(1.5f32.to_bits() + 1),
            ..context()
        },
    ] {
        assert!(!entry.is_valid(&current));
    }
    let value = serde_json::to_value(&entry).unwrap();
    assert_eq!(
        serde_json::from_value::<CalibrationEntry>(value).unwrap(),
        entry
    );
}

#[test]
fn known_screens_suggest_a_region_scaled_by_the_client_height() {
    let rect = |x, y, width, height| {
        Some(PhysicalRect {
            x,
            y,
            width,
            height,
        })
    };
    for (id, size, expected) in [
        (PASSIVE_TREE_ID, (1920, 1080), rect(926, 58, 68, 22)),
        (PASSIVE_TREE_ID, (3840, 2160), rect(1853, 117, 135, 43)),
        (RUNESHAPING_ID, (1920, 1080), rect(203, 120, 176, 23)),
        (RUNESHAPING_ID, (3840, 2160), rect(405, 240, 351, 45)),
        (
            RUNESHAPING_CONTROLLER_ID,
            (3840, 2160),
            rect(405, 459, 351, 45),
        ),
        (
            RUNESHAPING_CONTROLLER_ID,
            (1920, 1080),
            rect(203, 230, 176, 23),
        ),
        // 32:9에서는 왼쪽 검은 띠 624픽셀을 건너뛴다.
        (RUNESHAPING_ID, (3840, 1080), rect(827, 120, 176, 23)),
        ("vendor", (1920, 1080), rect(0, 43, 666, 76)),
        ("custom", (1920, 1080), None),
        // 왼쪽 기준 영역이 들어가지 않는 좁은 창.
        (RUNESHAPING_ID, (300, 1080), None),
    ] {
        assert_eq!(suggested_region(id, size), expected, "{id} {size:?}");
    }
}
