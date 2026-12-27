use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use image::RgbaImage;
use serde_json::{Value, json};

const PATCH: &str = "3.29.3.4";
const SOURCE_PATCH: &str = "3.29.3.3";
const CLEAR: [u8; 4] = [248, 4, 16, 0];
const TOP: [u8; 4] = [214, 42, 120, 198];
const BOTTOM: [u8; 4] = [22, 186, 68, 254];
const TAIL: [u8; 4] = [8, 12, 248, 254];
const TIP: [u8; 4] = [32, 200, 60, 254];
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Build(PathBuf);

impl Build {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "exile-assets-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let build = Self(root);
        fs::create_dir_all(build.0.join("tools/datapack")).unwrap();
        fs::write(
            build.0.join("tools/datapack/build.toml"),
            "tree_leagues = 0\nexile_leveling_commit = 'fixture'\nclient_strings = []\n",
        )
        .unwrap();
        fs::create_dir_all(build.raw().join("icons/sheets")).unwrap();
        build.write_manifest(&manifest());
        fs::write(build.raw().join("icons/sheets/test.dds"), dds(98)).unwrap();
        build
    }

    fn raw(&self) -> PathBuf {
        self.0.join("build/raw").join(PATCH)
    }

    fn staging(&self) -> PathBuf {
        self.0.join("build/pack-staging").join(PATCH)
    }

    fn write_manifest(&self, manifest: &Value) {
        fs::write(self.raw().join("icons/manifest.json"), manifest.to_string()).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_datapack-build"))
            .current_dir(&self.0)
            .args(["--patch", PATCH])
            .args(args)
            .output()
            .unwrap()
    }

    fn stage(&self) {
        let output = self.run(&["assets"]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn png(&self, kind: &str) -> RgbaImage {
        image::open(self.staging().join(format!("icons/{kind}.png")))
            .unwrap()
            .into_rgba8()
    }

    fn assert_rejected(&self, input: &str) {
        let output = self.run(&["assets"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(input), "{stderr}");
    }

    fn prepare_pack(&self) {
        let builder = Path::new(env!("CARGO_MANIFEST_DIR"));
        datapack_build::tables::run(
            &builder.join("tests/fixtures/raw-mini"),
            &datapack_build::config::BuildConfig {
                game: exile_core::game::Game::Poe1,
                patch: PATCH.into(),
                tree_leagues: 0,
                tree_legacy_leagues: 0,
                exile_leveling_commit: "fixture".into(),
                client_strings: vec![
                    "ItemDisplayStringClass".into(),
                    "ItemDisplayStringRarity".into(),
                ],
            },
            &Default::default(),
            &self.staging(),
        )
        .unwrap();
        let guide = self.0.join("guide");
        fs::create_dir_all(&guide).unwrap();
        fs::write(guide.join("act-1.toml"), "[meta]\nformat_version=3\nact=1\ndatapack_min='3.29'\n[[section]]\nid='test'\n[[section.page]]\narea='1_1_town'\n[[section.page.step]]\nid='a1-001'\ntext='마을'\n").unwrap();
        fs::write(guide.join("NOTICE-Exile-UI.txt"), "fixture MIT notice").unwrap();
        let license = Path::new("tools/extract/vendor/exile-leveling/LICENSE");
        let dest = self.0.join(license);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(builder.join("../..").join(license), dest).unwrap();
        fs::write(
            self.raw().join("extract-meta.json"),
            r#"{"tool":"synthetic","schema_sha256":"abc","index_sha256":"def"}"#,
        )
        .unwrap();
    }

    fn stage_and_pack(&self) -> PathBuf {
        self.stage();
        let mut cfg = datapack_build::config::load(&self.0, exile_core::game::Game::Poe1).unwrap();
        cfg.patch = PATCH.into();
        datapack_build::pack::run(&self.0.join("build"), &self.0, &cfg).unwrap()
    }

    fn assert_pack_failure(&self, output: Output, published: Option<&Path>) {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        let entries = fs::read_dir(self.0.join("dist"))
            .unwrap()
            .filter(|entry| entry.as_ref().unwrap().file_name() != ".assets-pack.lock");
        if let Some(folder) = published {
            assert!(folder.is_dir());
            assert!(folder.with_added_extension("zip").is_file());
            assert_eq!(entries.count(), 2);
        } else {
            assert_eq!(entries.count(), 0);
        }
    }
}

impl Drop for Build {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn manifest() -> Value {
    let mut icons: Vec<_> = [
        "quest",
        "waypoint",
        "portal",
        "town",
        "area_move",
        "kill",
        "trial",
        "buy",
        "crafting",
        "quest_item",
    ]
    .iter()
    .enumerate()
    .map(|(i, kind)| if i == 0 {
        json!({"kind":kind,"sheet":"sheets/test.dds","x":4,"y":4,"width":8,"height":8})
    } else {
        json!({"kind":kind,"sheet":"sheets/test.dds","x":((i-1)%3)*4,"y":12+((i-1)/3)*4,"width":4,"height":4})
    })
    .collect();
    for kind in ["currency_chaos", "currency_exalted", "currency_divine"] {
        icons.push(json!({
            "kind":kind,"sheet":"sheets/test.dds","x":0,"y":12,"width":4,"height":4
        }));
    }
    for destination in [
        "hideout",
        "kingsmarch",
        "monastery",
        "menagerie",
        "heist",
        "sanctum",
        "delve",
        "guild",
    ] {
        icons.push(json!({
            "kind":format!("travel_{destination}"),"sheet":"sheets/test.dds","x":0,"y":12,"width":4,"height":4
        }));
    }
    icons.push(json!({
        "kind":"direction","sheet":"sheets/test.dds","x":12,"y":0,"width":28,"height":28,"points":90
    }));
    json!({"patch":PATCH,"icons":icons})
}

fn dds(dxgi: u32) -> Vec<u8> {
    let mut bytes = vec![0; 148];
    bytes[..4].copy_from_slice(b"DDS ");
    for (offset, value) in [
        (4, 124_u32),
        (8, 0xA1007),
        (12, 28),
        (16, 40),
        (20, 10 * 7 * 16),
        (28, 2),
        (76, 32),
        (80, 4),
        (108, 0x401008),
        (128, dxgi),
        (132, 3),
        (140, 1),
    ] {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[84..88].copy_from_slice(b"DX10");
    for y in 0..7 {
        for x in 0..10 {
            let color = match (x, y) {
                (0, 1) => TIP,
                (2, 1) => TOP,
                (2, 2) => BOTTOM,
                (5..=7, 3) => TAIL,
                (8, 2..=4) => TIP,
                (0..=2, 3..=5) => [2 * (x + 3 * (y - 3)), 84, 28, 254],
                _ => CLEAR,
            };
            bytes.extend_from_slice(&solid_bc7(color));
        }
    }
    for _ in 0..5 * 4 {
        bytes.extend_from_slice(&solid_bc7(TIP));
    }
    bytes
}

fn solid_bc7(rgba: [u8; 4]) -> [u8; 16] {
    // BC7 mode 6: 7-bit RGBA endpoints with one shared bit per endpoint.
    // Identical, even endpoints and all-zero indices give a constant RGBA block.
    let mut block = 1_u128 << 6;
    for (channel, value) in rgba.into_iter().enumerate() {
        let endpoint = u128::from(value >> 1);
        block |= (endpoint | (endpoint << 7)) << (7 + channel * 14);
    }
    block.to_le_bytes()
}

#[test]
fn each_named_sprite_uses_its_own_source_rect() {
    let build = Build::new();
    build.stage();
    for (index, name) in [
        "waypoint",
        "portal",
        "town",
        "area_move",
        "kill",
        "trial",
        "buy",
        "crafting",
        "quest_item",
    ]
    .into_iter()
    .enumerate()
    {
        let png = build.png(name);
        assert_eq!(png.dimensions(), (4, 4), "{name}");
        assert!(
            png.pixels().all(|p| p.0 == [2 * index as u8, 84, 28, 254]),
            "{name}"
        );
    }
}

#[test]
fn first_mip_is_cropped_and_trimmed_without_changing_rgba() {
    let build = Build::new();
    build.stage();
    let icon = build.png("quest");
    assert_eq!(icon.dimensions(), (4, 8));
    assert!(icon.rows().take(4).flatten().all(|pixel| pixel.0 == TOP));
    assert!(icon.rows().skip(4).flatten().all(|pixel| pixel.0 == BOTTOM));
}

#[test]
fn overlapping_unaligned_bc7_regions_both_use_the_first_mip() {
    let build = Build::new();
    let sheet = "sheets/regions.dds";
    fs::write(build.raw().join("icons").join(sheet), dds(98)).unwrap();
    let mut manifest = manifest();
    manifest["icons"][0] = json!({
        "kind":"quest","sheet":sheet,"x":5,"y":5,"width":6,"height":6
    });
    manifest["icons"][1] = json!({
        "kind":"waypoint","sheet":sheet,"x":9,"y":7,"width":5,"height":3
    });
    build.write_manifest(&manifest);
    build.stage();
    for (kind, height, top) in [("quest", 6, 3), ("waypoint", 3, 1)] {
        let png = build.png(kind);
        assert_eq!(png.dimensions(), (3, height));
        for (_, y, pixel) in png.enumerate_pixels() {
            assert_eq!(pixel.0, if y < top { TOP } else { BOTTOM });
        }
    }
}

#[test]
fn single_mip_bc7_regions_reach_the_partial_bottom_right_block() {
    let build = Build::new();
    let sheet = "sheets/edges.dds";
    let mut bytes = dds(98);
    // 39×27도 10×7 블록이다. 첫 밉만 남기고 오른쪽 아래 세 블록을 구별한다.
    bytes.truncate(148 + 10 * 7 * 16);
    let fields = [(8, 0x81007_u32), (12, 27), (16, 39), (28, 1), (108, 0x1000)];
    for (offset, value) in fields {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (x, y, color) in [(9, 5, TOP), (8, 6, BOTTOM), (9, 6, TIP)] {
        let start = 148 + (y * 10 + x) * 16;
        bytes[start..start + 16].copy_from_slice(&solid_bc7(color));
    }
    fs::write(build.raw().join("icons").join(sheet), bytes).unwrap();
    let mut manifest = manifest();
    manifest["icons"][0] = json!({
        "kind":"quest","sheet":sheet,"x":35,"y":26,"width":4,"height":1
    });
    manifest["icons"][1] = json!({
        "kind":"waypoint","sheet":sheet,"x":38,"y":23,"width":1,"height":4
    });
    build.write_manifest(&manifest);
    build.stage();
    for (kind, size, first) in [("quest", (4, 1), BOTTOM), ("waypoint", (1, 4), TOP)] {
        let png = build.png(kind);
        assert_eq!(png.dimensions(), size);
        let pixels: Vec<_> = png.pixels().map(|p| p.0).collect();
        assert_eq!(pixels, [first, TIP, TIP, TIP]);
    }
}

#[test]
fn sparse_bc7_regions_reject_invalid_crops_and_truncated_sheets() {
    let build = Build::new();
    let sheet = "sheets/partial.dds";
    let path = build.raw().join("icons").join(sheet);
    let bytes = dds(98);
    fs::write(&path, &bytes).unwrap();
    let mut manifest = manifest();
    manifest["icons"][0]["sheet"] = json!(sheet);
    manifest["icons"][0]["width"] = json!(u32::MAX);
    build.write_manifest(&manifest);
    build.assert_rejected("quest");
    manifest["icons"][0]["width"] = json!(4);
    build.write_manifest(&manifest);
    build.assert_rejected("보이는 픽셀이 없습니다");
    manifest["icons"][0]["width"] = json!(8);
    build.write_manifest(&manifest);
    // 아이콘이 있는 줄 뒤에서 첫 밉의 마지막 바이트만 모자라도 거부한다.
    fs::write(path, &bytes[..148 + 10 * 7 * 16 - 1]).unwrap();
    build.assert_rejected("DDS 첫 밉 데이터가 잘렸습니다");
}

#[test]
fn direction_compensates_for_source_angle_and_keeps_transparent_edges() {
    let build = Build::new();
    build.stage();
    for (step, expected) in [
        (0, (0, -1)),
        (1, (1, -1)),
        (2, (1, 0)),
        (3, (1, 1)),
        (4, (0, 1)),
        (5, (-1, 1)),
        (6, (-1, 0)),
        (7, (-1, -1)),
    ] {
        let arrow = build.png(&format!("dir_{step}"));
        let centroid = |channel: usize| {
            let (mut xs, mut ys, mut count) = (0.0, 0.0, 0.0);
            for (x, y, pixel) in arrow.enumerate_pixels() {
                if pixel[3] > 128 && pixel[channel] > 128 {
                    xs += f64::from(x);
                    ys += f64::from(y);
                    count += 1.0;
                }
            }
            assert!(count > 0.0);
            (xs / count, ys / count)
        };
        let (tip_x, tip_y) = centroid(1);
        let (tail_x, tail_y) = centroid(2);
        let direction = |delta: f64| {
            if delta.abs() < 1.0 {
                0
            } else {
                delta.signum() as i32
            }
        };
        assert_eq!(
            (direction(tip_x - tail_x), direction(tip_y - tail_y)),
            expected,
            "dir_{step}"
        );
        assert!(arrow.pixels().any(|pixel| pixel[3] == 0), "dir_{step}");
        assert!(
            arrow.pixels().all(|pixel| pixel[3] == 0 || pixel[0] <= 32),
            "dir_{step}: transparent red must not bleed into visible pixels"
        );
    }
    assert_eq!(build.png("dir_0").dimensions(), (12, 16));
    assert_eq!(build.png("dir_2").dimensions(), (16, 12));
}

/// 게임 아이템 그림(`Art/2DItems/Currency/*.dds`)처럼 압축하지 않은 RGBA DDS.
fn rgba_dds(dx10: bool, pixels: &[[u8; 4]], width: u32) -> Vec<u8> {
    let height = pixels.len() as u32 / width;
    let mut bytes = vec![0; if dx10 { 148 } else { 128 }];
    bytes[..4].copy_from_slice(b"DDS ");
    let mut fields = vec![
        (4, 124_u32),
        (8, 0x100F),
        (12, height),
        (16, width),
        (20, width * 4),
        (28, 1),
        (76, 32),
        (108, 0x1000),
    ];
    if dx10 {
        bytes[84..88].copy_from_slice(b"DX10");
        fields.extend([(80, 4), (128, 28), (132, 3), (140, 1)]);
    } else {
        fields.extend([
            (80, 0x41),
            (88, 32),
            (92, 0x0000_00FF),
            (96, 0x0000_FF00),
            (100, 0x00FF_0000),
            (104, 0xFF00_0000),
        ]);
    }
    for (offset, value) in fields {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes.extend(pixels.iter().flatten());
    bytes
}

#[test]
fn uncompressed_rgba_item_art_is_staged_whole() {
    let pixels = [TOP, BOTTOM, TAIL, TIP, CLEAR, TOP];
    for dx10 in [false, true] {
        let build = Build::new();
        fs::write(
            build.raw().join("icons/sheets/rgba.dds"),
            rgba_dds(dx10, &pixels, 3),
        )
        .unwrap();
        let mut manifest = manifest();
        for icon in manifest["icons"].as_array_mut().unwrap() {
            if icon["kind"] == "currency_chaos" {
                *icon = json!({"kind":"currency_chaos","sheet":"sheets/rgba.dds","x":0,"y":0,"width":3,"height":2});
            }
        }
        build.write_manifest(&manifest);
        build.stage();
        let png = build.png("currency_chaos");
        assert_eq!(png.dimensions(), (3, 2), "dx10={dx10}");
        let got: Vec<_> = png.pixels().map(|p| p.0).collect();
        assert_eq!(got, pixels, "dx10={dx10}");
    }
}

#[test]
fn assets_without_currency_icons_stage_and_drop_stale_ones() {
    let build = Build::new();
    build.stage();
    assert!(build.staging().join("icons/currency_chaos.png").is_file());
    let mut manifest = manifest();
    manifest["icons"]
        .as_array_mut()
        .unwrap()
        .retain(|icon| !icon["kind"].as_str().unwrap().starts_with("currency_"));
    build.write_manifest(&manifest);
    build.stage();
    assert!(!build.staging().join("icons/currency_chaos.png").exists());
    assert!(build.staging().join("icons/quest.png").is_file());
}

/// 앱은 룬이 칸 안 어디에 있는지까지 견주므로, 룬 그림은 투명한 여백도 그대로 둔다.
#[test]
fn rune_icons_keep_their_margins_and_only_go_into_the_poe2_pack() {
    use exile_core::{chat_macros::fast_travel_icon_destinations, game::Game};
    let build = Build::new();
    let pixels = [CLEAR, CLEAR, CLEAR, CLEAR, TOP, CLEAR];
    fs::write(
        build.raw().join("icons/sheets/rune.dds"),
        rgba_dds(true, &pixels, 3),
    )
    .unwrap();
    let mut poe2 = manifest();
    let icons = poe2["icons"].as_array_mut().unwrap();
    icons.retain(|icon| {
        let kind = icon["kind"].as_str().unwrap();
        kind.strip_prefix("travel_")
            .is_none_or(|place| fast_travel_icon_destinations(Game::Poe2).any(|d| d == place))
    });
    let without_runes = poe2.clone();
    poe2["icons"].as_array_mut().unwrap().push(
        json!({"kind":"rune_fire","sheet":"sheets/rune.dds","x":0,"y":0,"width":3,"height":2}),
    );
    fs::write(build.raw().join("icons/sheets/cold.dds"), dds(98)).unwrap();
    poe2["icons"].as_array_mut().unwrap().push(
        json!({"kind":"rune_cold","sheet":"sheets/cold.dds","x":5,"y":5,"width":6,"height":6}),
    );
    let cfg = datapack_build::config::BuildConfig {
        game: Game::Poe2,
        patch: PATCH.into(),
        ..datapack_build::config::load(&build.0, Game::Poe1).unwrap()
    };
    let stage = || datapack_build::assets::run(&build.0.join("build"), &cfg, PATCH);

    build.write_manifest(&poe2);
    build.assert_rejected("rune_fire");
    stage().unwrap();
    let got: Vec<_> = build.png("rune_fire").pixels().map(|p| p.0).collect();
    assert_eq!(got, pixels);
    let cold = build.png("rune_cold");
    assert_eq!(cold.dimensions(), (6, 6));
    assert_eq!(cold.get_pixel(0, 0).0, CLEAR);
    assert_eq!(cold.get_pixel(5, 5).0, BOTTOM);
    // 목록에서 뺀 룬의 그림은 다시 만들 때 사라진다.
    build.write_manifest(&without_runes);
    stage().unwrap();
    assert!(!build.staging().join("icons/rune_fire.png").exists());
    assert!(!build.staging().join("icons/rune_cold.png").exists());
}

#[test]
fn unsupported_dds_format_is_an_error() {
    let build = Build::new();
    fs::write(build.raw().join("icons/sheets/test.dds"), dds(80)).unwrap();
    build.assert_rejected("test.dds");
}

#[test]
fn invalid_crop_is_an_error() {
    let build = Build::new();
    for (x, width) in [(4, 0), (37, 8), (u32::MAX, 8)] {
        let mut manifest = manifest();
        manifest["icons"][0]["x"] = json!(x);
        manifest["icons"][0]["width"] = json!(width);
        build.write_manifest(&manifest);
        build.assert_rejected("quest");
    }
}

#[test]
fn stages_assets_from_an_earlier_patch_under_the_pack_patch() {
    let build = Build::new();
    let mut earlier_manifest = manifest();
    earlier_manifest["patch"] = json!(SOURCE_PATCH);
    build.write_manifest(&earlier_manifest);
    let source = build.raw().with_file_name(SOURCE_PATCH);
    fs::rename(build.raw(), &source).unwrap();

    let output = build.run(&["assets", "--from", SOURCE_PATCH]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(build.png("quest").dimensions(), (4, 8));
    assert_eq!(
        fs::read_to_string(build.staging().join("build-cache/assets_patch.txt")).unwrap(),
        SOURCE_PATCH
    );
    assert!(!build.staging().with_file_name(SOURCE_PATCH).exists());
}

#[test]
fn manifest_must_match_the_source_patch_not_the_pack_patch() {
    let build = Build::new();
    fs::rename(build.raw(), build.raw().with_file_name(SOURCE_PATCH)).unwrap();

    let output = build.run(&["assets", "--from", SOURCE_PATCH]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(&format!(
            "아이콘 manifest 패치 {PATCH} != 원본 패치 {SOURCE_PATCH}"
        )),
        "{stderr}"
    );
}

#[test]
fn source_patch_must_be_a_patch_number() {
    let build = Build::new();
    for source in ["../escape", "latest"] {
        let output = build.run(&["assets", "--from", source]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains("잘못된 에셋 원본 패치 번호"), "{stderr}");
    }
    assert!(!build.staging().exists());
}

#[test]
fn manifest_must_include_required_icons() {
    let build = Build::new();
    let mut missing_icon = manifest();
    missing_icon["icons"].as_array_mut().unwrap().remove(0);
    build.write_manifest(&missing_icon);
    build.assert_rejected("quest");
}

#[test]
fn poe1_packs_need_every_fast_travel_icon() {
    let build = Build::new();
    build.stage();
    assert_eq!(build.png("travel_delve").dimensions(), (4, 4));
    let mut missing_icon = manifest();
    missing_icon["icons"]
        .as_array_mut()
        .unwrap()
        .retain(|icon| icon["kind"] != "travel_delve");
    build.write_manifest(&missing_icon);
    build.assert_rejected("travel_delve");
}

#[test]
fn legacy_staged_gems_cannot_be_published_without_colors() {
    let build = Build::new();
    build.prepare_pack();
    build.stage();
    let old = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../core/tests/fixtures/datapack-mini/game/gems.json");
    fs::copy(old, build.staging().join("game/gems.json")).unwrap();
    let output = build.run(&["pack"]);
    assert!(String::from_utf8_lossy(&output.stderr).contains("color"));
    build.assert_pack_failure(output, None);
}

#[test]
fn competing_asset_or_pack_command_cannot_touch_owned_staging() {
    let build = Build::new();
    build.prepare_pack();
    let published = build.stage_and_pack();
    let lock = build.staging().join(".assets-pack.lock");
    let owner = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock)
        .unwrap();
    owner.try_lock().unwrap();
    fs::remove_file(build.raw().join("icons/sheets/test.dds")).unwrap();
    for command in ["assets", "pack"] {
        let output = build.run(&[command]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(".assets-pack.lock"));
        assert!(published.with_added_extension("zip").is_file());
    }
    owner.unlock().unwrap();
    drop(owner);
    build.assert_rejected("test.dds");
    build.assert_pack_failure(build.run(&["pack"]), Some(&published));
}

#[test]
fn unlocked_staging_lock_file_allows_assets_and_pack() {
    let build = Build::new();
    build.prepare_pack();
    let lock = build.staging().join(".assets-pack.lock");
    assert!(lock.is_file());

    let published = build.stage_and_pack();

    let zip = published.with_added_extension("zip");
    let archive = zip::ZipArchive::new(fs::File::open(zip).unwrap()).unwrap();
    assert!(
        !archive
            .file_names()
            .any(|name| name.unwrap().ends_with(".assets-pack.lock"))
    );
}

#[cfg(windows)]
#[test]
fn assets_rejects_an_icons_junction_without_overwriting_its_target() {
    let build = Build::new();
    let sibling = build.0.join("outside-icons");
    fs::create_dir(&sibling).unwrap();
    let quest = sibling.join("quest.png");
    let original = b"existing sibling icon";
    fs::write(&quest, original).unwrap();
    let staging = build.staging();
    fs::create_dir_all(&staging).unwrap();
    let link = staging.join("icons");
    super::pack::junction(&sibling, &link);

    let output = build.run(&["assets"]);
    fs::remove_dir(&link).unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("심볼릭 링크 또는 재분석 지점"), "{stderr}");
    assert_eq!(fs::read(quest).unwrap(), original);
}

#[test]
fn wiki_cannot_touch_owned_staging() {
    let build = Build::new();
    let staging = build.staging();
    fs::create_dir_all(&staging).unwrap();
    let owner = fs::File::create_new(staging.join(".assets-pack.lock")).unwrap();
    owner.try_lock().unwrap();

    let output = build.run(&["wiki"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(".assets-pack.lock"), "{stderr}");
    assert_eq!(fs::read_dir(staging).unwrap().count(), 1);
    assert!(!build.0.join("build/wiki").exists());
}

#[test]
fn a_failed_asset_rebuild_cannot_publish_stale_or_partial_assets() {
    let build = Build::new();
    build.prepare_pack();
    let published = build.stage_and_pack();

    fs::remove_file(build.raw().join("icons/sheets/test.dds")).unwrap();
    build.assert_rejected("test.dds");
    build.assert_pack_failure(build.run(&["pack"]), Some(&published));

    fs::write(build.raw().join("icons/sheets/test.dds"), dds(98)).unwrap();
    assert_eq!(build.stage_and_pack(), published);

    fs::write(build.raw().join("icons/sheets/z-invalid.dds"), dds(98)).unwrap();
    let mut bad_crop = manifest();
    let direction = bad_crop["icons"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    direction["sheet"] = json!("sheets/z-invalid.dds");
    direction["width"] = json!(41);
    build.write_manifest(&bad_crop);
    build.assert_rejected("direction");
    build.assert_pack_failure(build.run(&["pack"]), Some(&published));
}
