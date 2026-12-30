use std::fs;

use datapack_build::assets;
use dds::{Format, header::Header};
use image::{Rgba, RgbaImage};
use serde_json::json;

use super::{PATCH, config, required_icons, staging};

fn sprite_repo(source: &RgbaImage, points: u16) -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let build = repo.path().join("build");
    let icons = build.join("raw").join(PATCH).join("icons");
    fs::create_dir_all(&icons).unwrap();
    let (width, height) = source.dimensions();
    let mut sheet = Vec::new();
    Header::new_image(width, height, Format::R8G8B8A8_UNORM)
        .write(&mut sheet)
        .unwrap();
    sheet.extend_from_slice(source.as_raw());
    fs::write(icons.join("sheet.dds"), sheet).unwrap();
    let mut sprites: Vec<_> = required_icons()
        .map(|kind| {
            json!({
                "kind": kind, "sheet": "sheet.dds", "x": 0, "y": 0, "width": 1, "height": 1
            })
        })
        .collect();
    sprites.push(json!({
        "kind": "direction", "sheet": "sheet.dds", "x": 0, "y": 0,
        "width": width, "height": height, "points": points
    }));
    fs::write(
        icons.join("manifest.json"),
        json!({"patch": PATCH, "icons": sprites}).to_string(),
    )
    .unwrap();
    repo
}

fn directions(source: &RgbaImage, points: u16) -> [RgbaImage; 8] {
    let repo = sprite_repo(source, points);
    assets::run(&repo.path().join("build"), &config(), PATCH).unwrap();
    let output = staging(repo.path()).join("icons");
    std::array::from_fn(|step| {
        image::open(output.join(format!("dir_{step}.png")))
            .unwrap()
            .into_rgba8()
    })
}

#[test]
fn an_overflowing_vertical_crop_is_rejected_and_can_be_corrected() {
    let pixel = Rgba([25, 42, 87, 255]);
    let repo = sprite_repo(&RgbaImage::from_pixel(1, 1, pixel), 0);
    let build = repo.path().join("build");
    let path = build.join("raw").join(PATCH).join("icons/manifest.json");
    let original = fs::read(&path).unwrap();
    let mut invalid: serde_json::Value = serde_json::from_slice(&original).unwrap();
    invalid["icons"][0]["y"] = json!(u32::MAX);
    fs::write(&path, invalid.to_string()).unwrap();
    assert!(assets::run(&build, &config(), PATCH).is_err());

    fs::write(path, original).unwrap();
    assets::run(&build, &config(), PATCH).unwrap();
    let quest = image::open(staging(repo.path()).join("icons/quest.png")).unwrap();
    assert_eq!(quest.into_rgba8(), RgbaImage::from_pixel(1, 1, pixel));
}

#[test]
fn quarter_turns_keep_each_original_pixel_without_blending() {
    let a = Rgba([20, 50, 60, 80]);
    let b = Rgba([120, 12, 210, 255]);
    for width in [2, 4] {
        let source = RgbaImage::from_fn(width, 1, |x, _| if x == 0 { a } else { b });
        let images = directions(&source, 0);
        for (step, size, tip) in [
            (0, (width, 1), (0, 0)),
            (2, (1, width), (0, 0)),
            (4, (width, 1), (width - 1, 0)),
            (6, (1, width), (0, width - 1)),
        ] {
            assert_eq!(images[step].dimensions(), size, "dir_{step}");
            for (x, y, pixel) in images[step].enumerate_pixels() {
                assert_eq!(*pixel, if (x, y) == tip { a } else { b }, "dir_{step}");
            }
        }
    }
}

#[test]
fn diagonal_rotation_preserves_colour_and_softens_only_the_edges_of_a_dot() {
    let ink = Rgba([17, 91, 191, 128]);
    let images = directions(&RgbaImage::from_pixel(1, 1, ink), 0);
    let diagonal = &images[1];
    assert_eq!(diagonal.dimensions(), (3, 3));
    assert_eq!(*diagonal.get_pixel(1, 1), ink);
    let edge_coverage = (1.0 - std::f64::consts::FRAC_1_SQRT_2).powi(2);
    let edge_alpha = (f64::from(ink[3]) * edge_coverage).round() as u8;
    for (x, y) in [(0, 1), (1, 0), (1, 2), (2, 1)] {
        assert_eq!(diagonal.get_pixel(x, y).0, [17, 91, 191, edge_alpha]);
    }
    for (x, y) in [(0, 0), (0, 2), (2, 0), (2, 2)] {
        assert_eq!(diagonal.get_pixel(x, y).0, [0; 4]);
    }
}

#[test]
fn rotated_square_is_trimmed_to_its_visible_edges() {
    let images = directions(&RgbaImage::from_pixel(3, 3, Rgba([5, 25, 150, 255])), 0);
    let diamond = &images[1];
    let (width, height) = diamond.dimensions();
    assert_eq!(width, height);
    for i in [0, width - 1] {
        assert!((0..width).any(|j| diamond.get_pixel(i, j)[3] != 0));
        assert!((0..height).any(|j| diamond.get_pixel(j, i)[3] != 0));
    }
}

#[test]
fn a_rectangular_sprite_with_an_oblique_source_angle_turns_consistently() {
    let source = RgbaImage::from_fn(4, 7, |x, y| Rgba([(x * 50) as u8, (y * 35) as u8, 93, 220]));
    let images = directions(&source, 17);
    for i in 0..6 {
        assert_eq!(
            images[i + 2],
            image::imageops::rotate90(&images[i]),
            "dir_{i}"
        );
    }
}

#[test]
fn transparent_colour_does_not_tint_a_blend_of_visible_pixels() {
    let source = RgbaImage::from_fn(2, 2, |x, y| match (x, y) {
        (0, 0) => Rgba([255, 0, 0, 255]),
        (0, 1) => Rgba([0, 255, 0, 255]),
        (1, 0) => Rgba([0, 0, 255, 255]),
        _ => Rgba([255, 255, 0, 0]),
    });
    let images = directions(&source, 0);
    let [red, green, blue, alpha] = images[1].get_pixel(2, 2).0;
    assert_eq!([red, green, blue], [255 / 3; 3]);
    assert_eq!(u16::from(alpha), 3 * 255 / 4);
}

#[cfg(target_os = "linux")]
#[test]
fn a_read_only_rebuild_leaves_the_previous_icons_intact() {
    let pixel = Rgba([25, 42, 87, 255]);
    let repo = sprite_repo(&RgbaImage::from_pixel(1, 1, pixel), 0);
    let build = repo.path().join("build");
    let dir = staging(repo.path());
    let rebuild = || assets::run(&build, &config(), PATCH);
    rebuild().unwrap();

    if super::denied_when_read_only(&dir, rebuild) {
        let quest = image::open(dir.join("icons/quest.png")).unwrap();
        assert_eq!(quest.into_rgba8(), RgbaImage::from_pixel(1, 1, pixel));
        rebuild().unwrap();
    }
}
