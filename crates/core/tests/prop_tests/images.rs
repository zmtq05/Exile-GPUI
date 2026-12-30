use super::harness::check;
use super::mini_pack;
use super::ocr::rect;
use exile_core::detect::{DetectError, Image};
use exile_core::game::Game;
use exile_core::geometry::PhysicalRect;
use exile_core::rune_ninja::{PriceIndex, RewardNames, RuneBook, scan_rows, upscale_2x};
use std::collections::BTreeMap;

#[test]
fn scaling_and_cropping_commute_on_integer_pixel_boundaries() {
    check(0x8e01, |rng| {
        let w = 1 + rng.below(8) as u32;
        let h = 1 + rng.below(7) as u32;
        let pixels = (0..w * h * 4).map(|_| rng.next() as u8).collect();
        let image = Image::new(w, h, pixels).unwrap();
        let area = rect(rng, &image);
        let sx = 1 + rng.below(4) as u32;
        let sy = 1 + rng.below(4) as u32;
        let scaled = image.resize_nearest(w * sx, h * sy).unwrap();
        let large = PhysicalRect {
            x: area.x * sx as i32,
            y: area.y * sy as i32,
            width: area.width * sx,
            height: area.height * sy,
        };
        let tile = image.crop(area).unwrap();
        let after = scaled.crop(large).unwrap();
        assert_eq!(
            tile.resize_nearest(large.width, large.height).unwrap(),
            after
        );
        assert_eq!(after.resize_nearest(area.width, area.height).unwrap(), tile);
    });
}

fn rotate_half_turn(frame: &Image) -> Image {
    let pixels = frame
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .rev()
        .flatten()
        .copied()
        .collect();
    Image::new(frame.width, frame.height, pixels).unwrap()
}

fn assert_bilinear(source: &Image, doubled: &Image) {
    // Map output pixel centers back to the source and round only the final channel.
    let axis = |i: u32, size: u32| {
        let pos = (i as f32 * 0.5 - 0.25).clamp(0., (size - 1) as f32);
        let lo = pos as u32;
        (lo, (lo + 1).min(size - 1), pos.fract())
    };
    for y in 0..doubled.height {
        let (top, bottom, dy) = axis(y, source.height);
        for x in 0..doubled.width {
            let (left, right, dx) = axis(x, source.width);
            for c in 0..4 {
                let at = |x, y| f32::from(source.bgra[((y * source.width + x) * 4 + c) as usize]);
                let row = |y| at(left, y) * (1. - dx) + at(right, y) * dx;
                let value = row(top) * (1. - dy) + row(bottom) * dy;
                let actual = doubled.bgra[((y * doubled.width + x) * 4 + c) as usize];
                assert_eq!(actual, value.round() as u8, "({x}, {y}) channel {c}");
            }
        }
    }
}

#[test]
fn ocr_interpolation_preserves_corners_and_is_symmetric_in_all_channels() {
    check(0x8e02, |rng| {
        let w = 1 + rng.below(5) as u32;
        let h = 1 + rng.below(5) as u32;
        let pixels = (0..w * h * 4).map(|_| rng.next() as u8).collect();
        let image = Image::new(w, h, pixels).unwrap();
        let doubled = upscale_2x(&image);
        assert_eq!((doubled.width, doubled.height), (2 * w, 2 * h));
        assert_eq!(doubled.bgra.len(), image.bgra.len() * 4);
        assert_bilinear(&image, &doubled);
        assert_eq!(
            upscale_2x(&rotate_half_turn(&image)),
            rotate_half_turn(&doubled)
        );
        for (x, dx) in [(0, 0), (w - 1, 2 * w - 1)] {
            for (y, dy) in [(0, 0), (h - 1, 2 * h - 1)] {
                let a = ((y * w + x) * 4) as usize;
                let b = ((dy * doubled.width + dx) * 4) as usize;
                assert_eq!(image.bgra[a..a + 4], doubled.bgra[b..b + 4]);
            }
        }
    });
}

#[test]
fn malformed_captures_cannot_reach_the_ocr_callback_or_debug_strip() {
    let index = PriceIndex::new(&BTreeMap::new(), &mini_pack(Game::Poe2));
    let names = RewardNames {
        runes: &RuneBook::default(),
        index: &index,
        rules: &[],
    };
    let check_frame = |width, height, len, client| {
        let frame = Image {
            width,
            height,
            bgra: vec![0; len],
        };
        assert!(matches!(frame.resize_nearest(2, 2), Err(DetectError::Size)));
        let mut debug = Vec::new();
        for controller in [true, false] {
            let scanned = scan_rows(&frame, client, controller, Some(&mut debug), names, |_| {
                Err(1)
            })
            .unwrap();
            assert!(scanned.rows.is_empty());
            assert_eq!(scanned.first_row, None);
            assert!(debug.is_empty());
        }
        assert!(upscale_2x(&frame).bgra.is_empty());
    };
    check_frame(1, 1, 3, 540);
    check_frame(u32::MAX, u32::MAX, 4, 1080);
    check(0x8e03, |rng| {
        let width = 1 + rng.below(6) as u32;
        let height = 1 + rng.below(6) as u32;
        let len = (width * height * 4) as usize;
        let actual = rng.pick(&[0, len - 1, len + 1, len + 4]);
        let client = rng.pick(&[0, 1, 540, 1080, u32::MAX]);
        check_frame(width, height, actual, client);
    });
}

#[test]
fn incomplete_or_unrepresentable_debug_strips_produce_an_empty_image() {
    for frame in [
        Image {
            width: 1,
            height: 1,
            bgra: vec![1; 3],
        },
        Image {
            width: 1,
            height: 1,
            bgra: vec![1; 5],
        },
        Image::new(u32::MAX, 0, Vec::new()).unwrap(),
        Image::new(0, u32::MAX, Vec::new()).unwrap(),
    ] {
        assert_eq!(upscale_2x(&frame), Image::new(0, 0, Vec::new()).unwrap());
    }
}
