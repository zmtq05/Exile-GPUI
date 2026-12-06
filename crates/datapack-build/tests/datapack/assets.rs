use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use image::RgbaImage;
use serde_json::{Value, json};

const PATCH: &str = "3.29.3.4";
const SOURCE_PATCH: &str = "3.29.3.3";
const FONT: &str = "fonts/spoqahansansneo-regular-poe.ttf";
const FAMILY: &str = "Spoqa Han Sans Neo";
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
        fs::create_dir_all(build.raw().join("fonts")).unwrap();
        build.write_manifest(&manifest());
        fs::write(build.raw().join("icons/sheets/test.dds"), dds(98)).unwrap();
        fs::write(build.raw().join(FONT), ttf(FAMILY)).unwrap();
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

fn ttf(family: &str) -> Vec<u8> {
    let mut head = [0_u8; 54];
    head[18..20].copy_from_slice(&1000_u16.to_be_bytes());
    let hhea = [0_u8; 36];
    let maxp = [0, 1, 0, 0, 0, 1];
    let text: Vec<_> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut name: Vec<_> = [0_u16, 1, 18, 3, 1, 0x0409, 1, text.len() as u16, 0]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    name.extend(text);
    let tables: [(&[u8; 4], &[u8]); 4] = [
        (b"head", &head),
        (b"hhea", &hhea),
        (b"maxp", &maxp),
        (b"name", &name),
    ];
    let mut bytes = vec![0, 1, 0, 0, 0, 4, 0, 64, 0, 2, 0, 0];
    let mut offset = 12 + 16 * tables.len() as u32;
    for (tag, data) in tables {
        bytes.extend_from_slice(tag);
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&offset.to_be_bytes());
        bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len().next_multiple_of(4) as u32;
    }
    for (_, data) in tables {
        bytes.extend_from_slice(data);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
    }
    bytes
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
        fs::read(build.staging().join(FONT)).unwrap(),
        fs::read(source.join(FONT)).unwrap()
    );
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
fn stages_only_the_expected_font_family_without_rewriting_it() {
    let build = Build::new();
    build.stage();
    assert_eq!(
        fs::read(build.staging().join(FONT)).unwrap(),
        fs::read(build.raw().join(FONT)).unwrap()
    );
    fs::write(build.raw().join(FONT), ttf("Not the Korean game font")).unwrap();
    build.assert_rejected("Not the Korean game font");
    fs::remove_file(build.raw().join(FONT)).unwrap();
    build.assert_rejected("spoqahansansneo-regular-poe.ttf");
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
    fs::remove_file(build.raw().join(FONT)).unwrap();
    for command in ["assets", "pack"] {
        let output = build.run(&[command]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(".assets-pack.lock"));
        assert!(published.with_added_extension("zip").is_file());
    }
    owner.unlock().unwrap();
    drop(owner);
    build.assert_rejected("spoqahansansneo-regular-poe.ttf");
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

    fs::remove_file(build.raw().join(FONT)).unwrap();
    build.assert_rejected("spoqahansansneo-regular-poe.ttf");
    build.assert_pack_failure(build.run(&["pack"]), Some(&published));

    fs::write(build.raw().join(FONT), ttf(FAMILY)).unwrap();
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

#[cfg(windows)]
#[test]
fn read_only_staged_font_cannot_bypass_a_failed_asset_rebuild() {
    use std::os::windows::fs::OpenOptionsExt;

    let build = Build::new();
    build.prepare_pack();
    let published = build.stage_and_pack();

    let staged_font = build.staging().join(FONT);
    let original_permissions = fs::metadata(&staged_font).unwrap().permissions();
    let mut read_only = original_permissions.clone();
    read_only.set_readonly(true);
    fs::remove_file(build.raw().join(FONT)).unwrap();
    fs::set_permissions(&staged_font, read_only).unwrap();
    // A read-only attribute alone does not prevent unlinking on every Windows filesystem.
    let deny_delete = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2) // FILE_SHARE_READ | FILE_SHARE_WRITE, without FILE_SHARE_DELETE.
        .open(&staged_font)
        .unwrap();
    let assets = build.run(&["assets"]);
    let pack = build.run(&["pack"]);
    drop(deny_delete);
    fs::set_permissions(&staged_font, original_permissions).unwrap();

    assert_eq!(
        assets.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&assets.stderr)
    );
    build.assert_pack_failure(pack, Some(&published));
}
