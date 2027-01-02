use std::{
    fs,
    path::{Path, PathBuf},
};

use exile_app::{
    calibration_store::{load_templates, png_bytes, save_template},
    capture_worker::CaptureResult,
    omni::{Fallback, MenuEffect, MenuState, OmniContext, TemplateCache},
};
use exile_core::{
    detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
    input::OmniProfile,
    item_text::NotParsed,
    search_strings::{List, SearchStrings},
    state::{RectJson, calibration::Calibration, load_or_default, save_atomic},
};

struct TempDir(tempfile::TempDir);
impl TempDir {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn state(&self) -> Calibration {
        let loaded = load_or_default(&self.path().join("calibration.json"));
        assert!(loaded.writable);
        assert!(loaded.notices.is_empty());
        loaded.value
    }

    fn pngs(&self) -> Vec<PathBuf> {
        fs::read_dir(self.path().join("calibration"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }
}
fn entry(id: &str) -> CalibrationEntry {
    CalibrationEntry {
        id: id.into(),
        rect: RectJson {
            x: 10,
            y: 20,
            width: 2,
            height: 1,
        },
        context: CaptureContext {
            method: CaptureMethod::GraphicsCapture,
            hdr: false,
            client_size: (1920, 1080),
            scale: 1.5,
        },
        saved_at: "2026-11-17T01:02:03Z".into(),
    }
}

fn image() -> Image {
    Image::new(2, 1, vec![1, 2, 253, 4, 250, 6, 7, 128]).unwrap()
}

#[test]
fn save_then_load_round_trip() {
    let dir = TempDir::new();
    save_template(dir.path(), entry("vendor"), &image()).unwrap();
    let (templates, notices) = load_templates(dir.path());
    assert!(notices.is_empty());
    let template = templates["vendor"][0].as_ref().unwrap();
    assert_eq!(template.entry, entry("vendor"));
    assert_eq!(*template.image, image());
    let png = fs::read(dir.pngs().pop().unwrap()).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let rgba = image::load_from_memory(&png_bytes(&image()).unwrap())
        .unwrap()
        .into_rgba8();
    assert_eq!(rgba.into_raw(), [253, 2, 1, 4, 7, 6, 250, 128]);
}

#[test]
fn png_names_keep_short_ids_and_bound_distinct_legacy_ids() {
    let dir = TempDir::new();
    let prefix = "한".repeat(299);
    let first = format!("{prefix}a");
    let second = format!("{prefix}b");
    for id in ["vendor", &first, &second] {
        save_template(dir.path(), entry(id), &image()).unwrap();
    }
    let state = dir.state();
    let normal = &state.entries["vendor"][0].png;
    assert!(normal.starts_with("vendor-1920x1080-150-sdr-graphics_capture-3fc00000-"));
    let first = &state.entries[&first][0].png;
    let second = &state.entries[&second][0].png;
    let prefix = "한".repeat(10);
    let [first_hash, second_hash] = [first, second].map(|name| {
        assert!(name.len() < 128);
        let (found_prefix, rest) = name.split_once('-').unwrap();
        assert_eq!(found_prefix, prefix);
        let (hash, _) = rest.split_once('-').unwrap();
        assert_eq!(hash.len(), 16);
        assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
        hash
    });
    assert_ne!(first_hash, second_hash);
    assert_eq!(dir.pngs().len(), 3);
}

#[test]
fn round_trip_context_reuses_its_own_png() {
    let dir = TempDir::new();
    let base = entry("vendor");
    let context = &base.context;
    let variants = [
        context.clone(),
        CaptureContext {
            client_size: (2560, 1440),
            ..context.clone()
        },
        CaptureContext {
            hdr: true,
            ..context.clone()
        },
        CaptureContext {
            scale: 1.500_1,
            ..context.clone()
        },
        CaptureContext {
            method: CaptureMethod::BitBlt,
            ..context.clone()
        },
    ];
    let mut saved = Vec::new();
    for (index, context) in variants.into_iter().enumerate() {
        let mut entry = base.clone();
        entry.context = context;
        let image = Image::new(2, 1, vec![index as u8; 8]).unwrap();
        save_template(dir.path(), entry.clone(), &image).unwrap();
        saved.push((entry, image));
    }
    assert_eq!(dir.pngs().len(), 5);
    let before = dir.state();
    assert_eq!(before.entries["vendor"].len(), saved.len());
    saved[0].1 = image();
    save_template(dir.path(), base.clone(), &saved[0].1).unwrap();
    assert_eq!(dir.pngs().len(), 5);
    let after = dir.state();
    assert_eq!(after.entries["vendor"].len(), saved.len());
    assert_ne!(
        before.entries["vendor"][0].png,
        after.entries["vendor"][0].png
    );
    assert_eq!(before.entries["vendor"][1..], after.entries["vendor"][1..]);

    let (templates, notices) = load_templates(dir.path());
    assert!(notices.is_empty());
    let cache = TemplateCache(templates);
    let search = SearchStrings {
        lists: vec![List {
            enabled: true,
            id: base.id.clone(),
            name: "상인".into(),
            entries: Vec::new(),
        }],
    };
    let mut menu = MenuState::default();
    for (entry, image) in saved {
        let template = cache.get_for(&entry.id, &entry.context).unwrap();
        assert_eq!(template.entry, entry);
        assert_eq!(*template.image, image);
        let id = menu.begin_omni(
            0,
            OmniProfile::Immediate,
            0,
            Fallback::Search,
            None,
            Default::default(),
        );
        let targets = menu
            .prepare_detection(Ok(entry.context.clone()), &search, &cache)
            .unwrap_or_else(|| panic!("보정된 맥락에서 감지하지 않았습니다: {:?}", entry.context));
        assert_eq!(targets.len(), 1);
        assert_eq!(*targets[0].template, image);
        assert!(menu.omni_copy(id, 0, None));
        assert!(menu.complete_capture(id, 0, CaptureResult::Detected { list_id: entry.id },));
        assert!(matches!(
            menu.omni_effect(
                OmniContext::new(&Default::default()),
                0,
                |_| Err(NotParsed::NotItem),
                &search,
                || Ok(entry.context),
                &cache
            ),
            MenuEffect::Notice(_)
        ));
        assert!(menu.take_notices().is_empty());
    }
    let unknown = CaptureContext {
        method: CaptureMethod::PrintWindow,
        ..base.context.clone()
    };
    assert!(cache.get_for(&base.id, &unknown).is_none());
    let id = menu.begin_omni(
        0,
        OmniProfile::Immediate,
        0,
        Fallback::Search,
        None,
        Default::default(),
    );
    assert!(
        menu.prepare_detection(Ok(unknown), &search, &cache)
            .is_none()
    );
    assert!(menu.omni_copy(id, 0, None));
    assert!(matches!(
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            0,
            |_| Err(NotParsed::NotItem),
            &search,
            || panic!("캡처가 없으면 맥락을 다시 읽지 않는다"),
            &cache
        ),
        MenuEffect::None
    ));
    assert_eq!(menu.take_notices()[0].text, "다시 보정 필요: 상인");

    let mut menu = MenuState::default();
    let id = menu.begin_omni(
        0,
        OmniProfile::Immediate,
        0,
        Fallback::Search,
        None,
        Default::default(),
    );
    assert!(
        menu.prepare_detection(Ok(base.context.clone()), &search, &cache)
            .is_some()
    );
    assert!(menu.complete_capture(id, 0, CaptureResult::Detected { list_id: base.id },));
    assert!(menu.omni_copy(id, 0, None));
    assert!(matches!(
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            0,
            |_| Err(NotParsed::NotItem),
            &search,
            || Ok(CaptureContext {
                hdr: true,
                ..base.context
            }),
            &cache
        ),
        MenuEffect::None
    ));
    assert!(menu.take_notices().is_empty());
}

fn write_v1_template(dir: &TempDir) -> (&'static [u8], PathBuf) {
    let bytes = br#"{
        "format_version": 1,
        "entries": {
            "vendor": {
                "id": "vendor",
                "rect": { "x": 10, "y": 20, "width": 2, "height": 1 },
                "context": {
                    "method": "graphics_capture", "hdr": false,
                    "client_size": [1920, 1080], "scale": 1.5
                },
                "saved_at": "2026-11-17T01:02:03Z",
                "png": "vendor-20261117010203.png"
            }
        }
    }"#;
    fs::write(dir.path().join("calibration.json"), bytes).unwrap();
    let png = dir.path().join("calibration/vendor-20261117010203.png");
    fs::create_dir_all(png.parent().unwrap()).unwrap();
    fs::write(&png, png_bytes(&image()).unwrap()).unwrap();
    (bytes, png)
}

#[test]
fn v1_png_survives_first_v2_save() {
    let dir = TempDir::new();
    let (bytes, legacy_png) = write_v1_template(&dir);
    let legacy_bytes = fs::read(&legacy_png).unwrap();
    let json = dir.path().join("calibration.json");
    let (templates, notices) = load_templates(dir.path());
    assert!(notices.is_empty());
    let sdr = entry("vendor");
    let cache = TemplateCache(templates);
    assert_eq!(
        *cache.get_for(&sdr.id, &sdr.context).unwrap().image,
        image()
    );
    assert_eq!(fs::read(&json).unwrap(), bytes);

    let mut hdr = sdr.clone();
    hdr.context.hdr = true;
    let newer = Image::new(2, 1, vec![10; 8]).unwrap();
    save_template(dir.path(), hdr.clone(), &newer).unwrap();
    assert_eq!(dir.state().format_version, 2);
    assert_eq!(fs::read(&legacy_png).unwrap(), legacy_bytes);
    let (templates, notices) = load_templates(dir.path());
    assert!(notices.is_empty());
    let cache = TemplateCache(templates);
    assert_eq!(
        *cache.get_for(&sdr.id, &sdr.context).unwrap().image,
        image()
    );
    assert_eq!(*cache.get_for(&hdr.id, &hdr.context).unwrap().image, newer);
}

#[test]
fn replacing_one_entry_preserves_png_shared_with_another() {
    let dir = TempDir::new();
    save_template(dir.path(), entry("vendor"), &image()).unwrap();
    let mut state = dir.state();
    let mut shared = state.entries["vendor"][0].clone();
    let shared_png = dir.path().join("calibration").join(&shared.png);
    shared.entry.context.hdr = true;
    state
        .entries
        .get_mut("vendor")
        .unwrap()
        .push(shared.clone());
    shared.entry.id = "stash".into();
    shared.png.make_ascii_uppercase();
    let alias = dir.path().join("calibration").join(&shared.png);
    let same_file = alias.try_exists().unwrap();
    if !same_file {
        fs::copy(&shared_png, &alias).unwrap();
    }
    state.entries.insert("stash".into(), vec![shared]);
    save_atomic(&dir.path().join("calibration.json"), &state).unwrap();
    let newer = Image::new(2, 1, vec![10; 8]).unwrap();
    save_template(dir.path(), entry("vendor"), &newer).unwrap();
    assert!(shared_png.is_file());
    let (templates, notices) = load_templates(dir.path());
    assert!(notices.is_empty());
    assert_eq!(*templates["stash"][0].as_ref().unwrap().image, image());
    assert_eq!(*templates["vendor"][0].as_ref().unwrap().image, newer);
    assert_eq!(*templates["vendor"][1].as_ref().unwrap().image, image());
    let mut hdr = entry("vendor");
    hdr.context.hdr = true;
    save_template(dir.path(), hdr, &newer).unwrap();
    assert_eq!(shared_png.exists(), same_file);
    assert!(alias.is_file());

    save_template(dir.path(), entry("stash"), &newer).unwrap();
    assert!(alias.is_file(), "stash HDR still references its filename");
    let mut hdr = entry("stash");
    hdr.context.hdr = true;
    save_template(dir.path(), hdr, &newer).unwrap();
    assert!(!shared_png.exists());
    assert!(!alias.exists());
}

#[test]
fn replacing_one_entry_preserves_non_ascii_png_alias() {
    let dir = TempDir::new();
    save_template(dir.path(), entry("vendor"), &image()).unwrap();
    let mut state = dir.state();
    let old = &mut state.entries.get_mut("vendor").unwrap()[0];
    let directory = dir.path().join("calibration");
    let png = directory.join("É.png");
    fs::rename(directory.join(&old.png), &png).unwrap();
    let alias = directory.join("é.png");
    let same_file = alias.try_exists().unwrap();
    if !same_file {
        fs::copy(&png, &alias).unwrap();
    }
    old.png = "É.png".into();
    let mut shared = old.clone();
    shared.entry.context.hdr = true;
    shared.png = "é.png".into();
    state.entries.get_mut("vendor").unwrap().push(shared);
    save_atomic(&dir.path().join("calibration.json"), &state).unwrap();

    let newer = Image::new(2, 1, vec![10; 8]).unwrap();
    save_template(dir.path(), entry("vendor"), &newer).unwrap();
    assert_eq!(png.exists(), same_file);
    assert_eq!(fs::read(alias).unwrap(), png_bytes(&image()).unwrap());
    let (templates, _) = load_templates(dir.path());
    let cache = TemplateCache(templates);
    let mut hdr = entry("vendor").context;
    hdr.hdr = true;
    assert_eq!(*cache.get_for("vendor", &hdr).unwrap().image, image());
}

fn write_duplicate_contexts(dir: &TempDir) {
    let bytes = br#"{
        "format_version": 2,
        "entries": {
            "vendor": [
                {
                    "id": "vendor",
                    "rect": { "x": 10, "y": 20, "width": 2, "height": 1 },
                    "context": {
                        "method": "graphics_capture", "hdr": false,
                        "client_size": [1920, 1080], "scale": 1.5
                    },
                    "saved_at": "2026-11-17T01:00:00Z", "png": "first.png"
                },
                {
                    "id": "vendor",
                    "rect": { "x": 10, "y": 20, "width": 2, "height": 1 },
                    "context": {
                        "method": "graphics_capture", "hdr": false,
                        "client_size": [1920, 1080], "scale": 1.5
                    },
                    "saved_at": "2026-11-17T03:00:00Z", "png": "latest.png"
                },
                {
                    "id": "vendor",
                    "rect": { "x": 10, "y": 20, "width": 2, "height": 1 },
                    "context": {
                        "method": "graphics_capture", "hdr": false,
                        "client_size": [1920, 1080], "scale": 1.5
                    },
                    "saved_at": "2026-11-17T02:00:00Z", "png": "middle.png"
                },
                {
                    "id": "vendor",
                    "rect": { "x": 10, "y": 20, "width": 2, "height": 1 },
                    "context": {
                        "method": "graphics_capture", "hdr": true,
                        "client_size": [1920, 1080], "scale": 1.5
                    },
                    "saved_at": "2026-11-17T01:00:00Z", "png": "hdr.png"
                }
            ]
        }
    }"#;
    fs::write(dir.path().join("calibration.json"), bytes).unwrap();
    let directory = dir.path().join("calibration");
    fs::create_dir_all(&directory).unwrap();
    for (name, pixel) in [
        ("first.png", 1),
        ("latest.png", 3),
        ("middle.png", 2),
        ("hdr.png", 4),
    ] {
        let image = Image::new(2, 1, vec![pixel; 8]).unwrap();
        fs::write(directory.join(name), png_bytes(&image).unwrap()).unwrap();
    }
}

#[test]
fn duplicate_context_lookup_uses_latest_readable_png() {
    let dir = TempDir::new();
    write_duplicate_contexts(&dir);
    let sdr = entry("vendor").context;
    let (templates, notices) = load_templates(dir.path());
    assert!(notices.is_empty());
    assert_eq!(templates["vendor"].len(), 2);
    let cache = TemplateCache(templates);
    let selected = cache.get_for("vendor", &sdr).unwrap();
    assert_eq!(*selected.image, Image::new(2, 1, vec![3; 8]).unwrap());

    let directory = dir.path().join("calibration");
    fs::remove_file(directory.join("latest.png")).unwrap();
    let (templates, _) = load_templates(dir.path());
    assert_eq!(templates["vendor"].len(), 2);
    let cache = TemplateCache(templates);
    let selected = cache.get_for("vendor", &sdr).unwrap();
    assert_eq!(*selected.image, Image::new(2, 1, vec![2; 8]).unwrap());

    fs::write(directory.join("middle.png"), b"not PNG").unwrap();
    let (templates, _) = load_templates(dir.path());
    let cache = TemplateCache(templates);
    let selected = cache.get_for("vendor", &sdr).unwrap();
    assert_eq!(*selected.image, Image::new(2, 1, vec![1; 8]).unwrap());
}

#[test]
fn saving_duplicate_context_replaces_all_its_entries_and_pngs() {
    let dir = TempDir::new();
    write_duplicate_contexts(&dir);
    let replacement = entry("vendor");
    let before = dir.state();
    save_template(dir.path(), replacement.clone(), &image()).unwrap();
    let after = dir.state();
    assert_eq!(after.entries["vendor"].len(), 2);
    assert_eq!(after.entries["vendor"][0].entry, replacement);
    assert_eq!(after.entries["vendor"][1], before.entries["vendor"][3]);
    let directory = dir.path().join("calibration");
    for name in ["first.png", "latest.png", "middle.png"] {
        assert!(!directory.join(name).exists(), "{name}");
    }
    assert_eq!(dir.pngs().len(), 2);
    assert!(directory.join("hdr.png").is_file());
}

#[test]
fn escaped_png_is_neither_loaded_nor_deleted() {
    let dir = TempDir::new();
    let (bytes, legacy_png) = write_v1_template(&dir);
    let outside = dir.path().join("outside.png");
    fs::rename(legacy_png, &outside).unwrap();
    let json = std::str::from_utf8(bytes)
        .unwrap()
        .replace("vendor-20261117010203.png", "../outside.png");
    fs::write(dir.path().join("calibration.json"), json).unwrap();
    let (templates, notices) = load_templates(dir.path());
    assert!(notices.is_empty());
    assert!(templates["vendor"][0].is_err());
    let newer = Image::new(2, 1, vec![10; 8]).unwrap();
    save_template(dir.path(), entry("vendor"), &newer).unwrap();
    assert_eq!(fs::read(outside).unwrap(), png_bytes(&image()).unwrap());
}

#[test]
fn resave_replaces_png_and_removes_old() {
    let dir = TempDir::new();
    save_template(dir.path(), entry("vendor"), &image()).unwrap();
    save_template(dir.path(), entry("stash"), &image()).unwrap();
    let old = dir
        .path()
        .join("calibration")
        .join(&dir.state().entries["vendor"][0].png);
    let newer = Image::new(2, 1, vec![20; 8]).unwrap();
    save_template(dir.path(), entry("vendor"), &newer).unwrap();
    let new = dir
        .path()
        .join("calibration")
        .join(&dir.state().entries["vendor"][0].png);
    assert_ne!(new, old);
    assert!(!old.exists());
    assert!(new.exists());
    assert_eq!(dir.pngs().len(), 2);
    let (templates, _) = load_templates(dir.path());
    assert_eq!(*templates["vendor"][0].as_ref().unwrap().image, newer);
    assert!(templates["stash"][0].is_ok());
}

#[test]
fn json_failure_keeps_old_png_referenced() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = TempDir::new();
    save_template(dir.path(), entry("vendor"), &image()).unwrap();
    let json = dir.path().join("calibration.json");
    let before = fs::read(&json).unwrap();
    let old = dir
        .path()
        .join("calibration")
        .join(&dir.state().entries["vendor"][0].png);
    let old_bytes = fs::read(&old).unwrap();
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&json)
        .unwrap();
    let result = save_template(
        dir.path(),
        entry("vendor"),
        &Image::new(2, 1, vec![90; 8]).unwrap(),
    );
    drop(locked);
    assert!(result.is_err(), "JSON 저장 단계가 실제로 실패해야 합니다");
    assert_eq!(fs::read(&json).unwrap(), before);
    assert_eq!(fs::read(&old).unwrap(), old_bytes);
    assert_eq!(dir.pngs(), vec![old]);
}

#[test]
fn missing_png_marks_entry_invalid() {
    let dir = TempDir::new();
    save_template(dir.path(), entry("vendor"), &image()).unwrap();
    save_template(dir.path(), entry("stash"), &image()).unwrap();
    fs::remove_file(
        dir.path()
            .join("calibration")
            .join(&dir.state().entries["vendor"][0].png),
    )
    .unwrap();
    let (templates, notices) = load_templates(dir.path());
    assert!(templates["vendor"][0].is_err());
    assert!(templates["stash"][0].is_ok());
    assert!(notices.is_empty());
}

#[test]
fn corrupt_png_is_not_missing() {
    use exile_app::omni::CalibrationNeed;
    let dir = TempDir::new();
    let vendor = entry("vendor");
    save_template(dir.path(), vendor.clone(), &image()).unwrap();
    fs::write(&dir.pngs()[0], b"broken").unwrap();
    let cache = TemplateCache(load_templates(dir.path()).0);
    assert_eq!(
        cache.calibration_need("vendor", &vendor.context),
        CalibrationNeed::InvalidCalibration
    );
}

#[test]
fn missing_png_is_not_hidden_by_another_hdr_mode() {
    use exile_app::omni::CalibrationNeed;
    let dir = TempDir::new();
    let mut vendor = entry("vendor");
    save_template(dir.path(), vendor.clone(), &image()).unwrap();
    fs::remove_file(&dir.pngs()[0]).unwrap();
    vendor.context.hdr = true;
    save_template(dir.path(), vendor.clone(), &image()).unwrap();
    let cache = TemplateCache(load_templates(dir.path()).0);
    assert_eq!(
        cache.calibration_need("vendor", &vendor.context),
        CalibrationNeed::Ready
    );
    vendor.context.hdr = false;
    assert_eq!(
        cache.calibration_need("vendor", &vendor.context),
        CalibrationNeed::FileMissing
    );
}

#[test]
fn png_size_mismatch_marks_entry_invalid() {
    let dir = TempDir::new();
    save_template(dir.path(), entry("vendor"), &image()).unwrap();
    let mut state = dir.state();
    state.entries.get_mut("vendor").unwrap()[0].entry.rect.width = 3;
    save_atomic(&dir.path().join("calibration.json"), &state).unwrap();
    let (templates, _) = load_templates(dir.path());
    assert_eq!(
        templates["vendor"][0].as_ref().unwrap_err().message,
        "PNG 크기와 보정 영역 크기가 다릅니다"
    );
}

#[test]
fn invalid_rect_marks_only_its_entry_invalid() {
    let dir = TempDir::new();
    save_template(dir.path(), entry("vendor"), &image()).unwrap();
    save_template(dir.path(), entry("stash"), &image()).unwrap();
    for (x, y, width, height) in [
        (2000, 0, 2, 1),
        (1919, 0, 2, 1),
        (0, 1080, 2, 1),
        (-1, 0, 2, 1),
        (0, -1, 2, 1),
        (0, 0, 0, 1),
        (0, 0, 2, 0),
        (i32::MAX, 0, u32::MAX, 1),
    ] {
        let mut state = dir.state();
        state.entries.get_mut("vendor").unwrap()[0].entry.rect = RectJson {
            x,
            y,
            width,
            height,
        };
        save_atomic(&dir.path().join("calibration.json"), &state).unwrap();
        let (templates, notices) = load_templates(dir.path());
        assert_eq!(
            templates["vendor"][0].as_ref().unwrap_err().message,
            "보정 영역은 클라이언트 내부의 양수 크기여야 합니다"
        );
        assert!(templates["stash"][0].is_ok());
        assert!(notices.is_empty());
    }
}

#[test]
fn rect_touching_client_edges_remains_valid() {
    let dir = TempDir::new();
    let mut entry = entry("vendor");
    entry.rect.x = 1918;
    entry.rect.y = 1079;
    save_template(dir.path(), entry.clone(), &image()).unwrap();
    let (templates, _) = load_templates(dir.path());
    assert_eq!(templates["vendor"][0].as_ref().unwrap().entry, entry);
}

#[test]
fn korean_id_file_name_kept() {
    let dir = TempDir::new();
    save_template(dir.path(), entry("상인"), &image()).unwrap();
    let state = dir.state();
    let filename = &state.entries["상인"][0].png;
    let stamp = filename
        .strip_prefix("상인-1920x1080-150-sdr-graphics_capture-3fc00000-")
        .unwrap()
        .strip_suffix(".png")
        .unwrap();
    assert_eq!(stamp.len(), 14);
    assert!(stamp.bytes().all(|b| b.is_ascii_digit()));
    assert!(dir.path().join("calibration").join(filename).is_file());
}

#[test]
fn newer_json_save_preserves_file_without_leaving_png() {
    let dir = TempDir::new();
    let bytes = b"{\"format_version\":3,\"future\":true}";
    fs::write(dir.path().join("calibration.json"), bytes).unwrap();
    assert!(save_template(dir.path(), entry("vendor"), &image()).is_err());
    assert_eq!(
        fs::read(dir.path().join("calibration.json")).unwrap(),
        bytes
    );
    assert!(dir.pngs().is_empty());
    let (templates, notices) = load_templates(dir.path());
    assert!(templates.is_empty());
    assert_eq!(notices.len(), 1);
}

#[test]
fn calibration_recovery_notice_and_png_errors_omit_the_private_directory() {
    let dir = TempDir::new();
    let state_dir = dir.path().join("private-dir-xyz");
    fs::create_dir(&state_dir).unwrap();
    fs::write(state_dir.join("calibration.json"), b"invalid JSON").unwrap();
    let (_, notices) = load_templates(&state_dir);
    let [notice] = notices.as_slice() else {
        panic!("{notices:?}");
    };
    let backup = fs::read_dir(&state_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let backup = backup.to_str().unwrap();
    assert!(backup.starts_with("calibration.json.broken-"));
    assert_eq!(notice.key, "state-calibration");
    assert!(notice.text.contains(backup));
    assert!(!notice.text.contains("private-dir-xyz"));

    save_template(&state_dir, entry("vendor"), &image()).unwrap();
    let state = load_or_default::<Calibration>(&state_dir.join("calibration.json")).value;
    let png = state_dir
        .join("calibration")
        .join(&state.entries["vendor"][0].png);
    fs::remove_file(png).unwrap();
    let (templates, _) = load_templates(&state_dir);
    let error = &templates["vendor"][0].as_ref().unwrap_err().message;
    assert_eq!(error, "보정 PNG 읽기 실패 (파일 없음)");
    assert!(!error.contains("private-dir-xyz"));

    fs::remove_dir(state_dir.join("calibration")).unwrap();
    fs::write(
        state_dir.join("calibration"),
        b"file blocks directory creation",
    )
    .unwrap();
    let error = save_template(&state_dir, entry("vendor"), &image()).unwrap_err();
    assert!(error.starts_with("보정 폴더 생성 실패"));
    assert!(!error.contains("private-dir-xyz"));
}

#[test]
fn unreadable_png_marks_only_its_entry_invalid() {
    let dir = TempDir::new();
    let sdr = entry("vendor");
    let mut hdr = sdr.clone();
    hdr.context.hdr = true;
    save_template(dir.path(), sdr.clone(), &image()).unwrap();
    save_template(dir.path(), hdr.clone(), &image()).unwrap();
    fs::write(
        dir.path()
            .join("calibration")
            .join(&dir.state().entries["vendor"][0].png),
        b"not PNG",
    )
    .unwrap();
    let (templates, _) = load_templates(dir.path());
    let cache = TemplateCache(templates);
    assert!(cache.get_for(&sdr.id, &sdr.context).is_none());
    assert_eq!(
        cache.calibration_need(&sdr.id, &sdr.context),
        exile_app::omni::CalibrationNeed::InvalidCalibration
    );
    assert_eq!(
        *cache.get_for(&hdr.id, &hdr.context).unwrap().image,
        image()
    );
}
