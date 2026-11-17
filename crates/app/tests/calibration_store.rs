use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use exile_app::calibration_store::{load_templates, png_bytes, save_template};
use exile_core::{
    detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
    state::{RectJson, calibration::Calibration, load_or_default, save_atomic},
};

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "exile-calibration-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn state(&self) -> Calibration {
        let loaded = load_or_default(&self.0.join("calibration.json"));
        assert!(loaded.writable);
        assert!(loaded.notices.is_empty());
        loaded.value
    }

    fn pngs(&self) -> Vec<PathBuf> {
        fs::read_dir(self.0.join("calibration"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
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
    save_template(&dir.0, entry("vendor"), &image()).unwrap();
    let (templates, notices) = load_templates(&dir.0);
    assert!(notices.is_empty());
    let template = templates["vendor"].as_ref().unwrap();
    assert_eq!(template.entry, entry("vendor"));
    assert_eq!(template.image, image());
    let png = fs::read(dir.pngs().pop().unwrap()).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let rgba = image::load_from_memory(&png_bytes(&image()))
        .unwrap()
        .into_rgba8();
    assert_eq!(rgba.into_raw(), [253, 2, 1, 4, 7, 6, 250, 128]);
}

#[test]
fn resave_replaces_png_and_removes_old() {
    let dir = TempDir::new();
    save_template(&dir.0, entry("vendor"), &image()).unwrap();
    save_template(&dir.0, entry("stash"), &image()).unwrap();
    let old = dir
        .0
        .join("calibration")
        .join(&dir.state().entries["vendor"].png);
    let newer = Image::new(2, 1, vec![20; 8]).unwrap();
    save_template(&dir.0, entry("vendor"), &newer).unwrap();
    let new = dir
        .0
        .join("calibration")
        .join(&dir.state().entries["vendor"].png);
    assert_ne!(new, old);
    assert!(!old.exists());
    assert!(new.exists());
    assert_eq!(dir.pngs().len(), 2);
    let (templates, _) = load_templates(&dir.0);
    assert_eq!(templates["vendor"].as_ref().unwrap().image, newer);
    assert!(templates["stash"].is_ok());
}

#[test]
fn json_failure_keeps_old_png_referenced() {
    let dir = TempDir::new();
    save_template(&dir.0, entry("vendor"), &image()).unwrap();
    let json = dir.0.join("calibration.json");
    let before = fs::read(&json).unwrap();
    let old = dir
        .0
        .join("calibration")
        .join(&dir.state().entries["vendor"].png);
    let old_bytes = fs::read(&old).unwrap();
    let mut permissions = fs::metadata(&json).unwrap().permissions();
    let original_permissions = permissions.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&json, permissions).unwrap();
    // 읽기 전용 속성이 실제로 교체를 막는지 먼저 확인한다.
    let probe = dir.0.join("probe.json");
    fs::write(&probe, &before).unwrap();
    let readonly_blocks_rename = fs::rename(&probe, &json).is_err();
    eprintln!("읽기 전용 JSON이 rename 교체를 막음: {readonly_blocks_rename}");
    fs::set_permissions(&json, original_permissions.clone()).unwrap();
    if probe.exists() {
        fs::remove_file(&probe).unwrap();
    }

    // rename을 막지 않는 환경에서는 JSON 임시 파일을 디렉터리로 막는다.
    let blocker = json.with_extension("json.tmp");
    if readonly_blocks_rename {
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        fs::set_permissions(&json, permissions).unwrap();
    } else {
        fs::create_dir(&blocker).unwrap();
    }
    let result = save_template(
        &dir.0,
        entry("vendor"),
        &Image::new(2, 1, vec![90; 8]).unwrap(),
    );
    fs::set_permissions(&json, original_permissions).unwrap();
    if !readonly_blocks_rename {
        fs::remove_dir(&blocker).unwrap();
    }
    assert!(result.is_err(), "JSON 저장 단계가 실제로 실패해야 합니다");
    assert_eq!(fs::read(&json).unwrap(), before);
    assert_eq!(fs::read(&old).unwrap(), old_bytes);
    assert_eq!(dir.pngs(), vec![old]);
}

#[test]
fn missing_png_marks_entry_invalid() {
    let dir = TempDir::new();
    save_template(&dir.0, entry("vendor"), &image()).unwrap();
    save_template(&dir.0, entry("stash"), &image()).unwrap();
    fs::remove_file(
        dir.0
            .join("calibration")
            .join(&dir.state().entries["vendor"].png),
    )
    .unwrap();
    let (templates, notices) = load_templates(&dir.0);
    assert!(templates["vendor"].as_ref().unwrap_err().contains("PNG"));
    assert!(templates["stash"].is_ok());
    assert!(notices.is_empty());
}

#[test]
fn png_size_mismatch_marks_entry_invalid() {
    let dir = TempDir::new();
    save_template(&dir.0, entry("vendor"), &image()).unwrap();
    let mut state = dir.state();
    state.entries.get_mut("vendor").unwrap().entry.rect.width = 3;
    save_atomic(&dir.0.join("calibration.json"), &state).unwrap();
    let (templates, _) = load_templates(&dir.0);
    assert!(templates["vendor"].as_ref().unwrap_err().contains("크기"));
}

#[test]
fn invalid_rect_marks_only_its_entry_invalid() {
    let dir = TempDir::new();
    save_template(&dir.0, entry("vendor"), &image()).unwrap();
    save_template(&dir.0, entry("stash"), &image()).unwrap();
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
        state.entries.get_mut("vendor").unwrap().entry.rect = RectJson {
            x,
            y,
            width,
            height,
        };
        save_atomic(&dir.0.join("calibration.json"), &state).unwrap();
        let (templates, notices) = load_templates(&dir.0);
        let reason = templates["vendor"].as_ref().unwrap_err();
        assert!(reason.contains("보정 영역"), "{reason}");
        assert!(templates["stash"].is_ok());
        assert!(notices.is_empty());
    }
}

#[test]
fn rect_touching_client_edges_remains_valid() {
    let dir = TempDir::new();
    let mut entry = entry("vendor");
    entry.rect.x = 1918;
    entry.rect.y = 1079;
    save_template(&dir.0, entry.clone(), &image()).unwrap();
    let (templates, _) = load_templates(&dir.0);
    assert_eq!(templates["vendor"].as_ref().unwrap().entry, entry);
}

#[test]
fn korean_id_file_name_kept() {
    let dir = TempDir::new();
    save_template(&dir.0, entry("상인"), &image()).unwrap();
    let state = dir.state();
    let filename = &state.entries["상인"].png;
    let stamp = filename
        .strip_prefix("상인-")
        .unwrap()
        .strip_suffix(".png")
        .unwrap();
    assert_eq!(stamp.len(), 14);
    assert!(stamp.bytes().all(|b| b.is_ascii_digit()));
    assert!(dir.0.join("calibration").join(filename).is_file());
}

#[test]
fn newer_json_save_preserves_file_and_removes_new_png() {
    let dir = TempDir::new();
    let bytes = b"{\"format_version\":2,\"future\":true}";
    fs::write(dir.0.join("calibration.json"), bytes).unwrap();
    assert!(save_template(&dir.0, entry("vendor"), &image()).is_err());
    assert_eq!(fs::read(dir.0.join("calibration.json")).unwrap(), bytes);
    assert!(dir.pngs().is_empty());
    let (templates, notices) = load_templates(&dir.0);
    assert!(templates.is_empty());
    assert_eq!(notices.len(), 1);
}

#[test]
fn unreadable_png_marks_only_its_entry_invalid() {
    let dir = TempDir::new();
    save_template(&dir.0, entry("vendor"), &image()).unwrap();
    save_template(&dir.0, entry("stash"), &image()).unwrap();
    fs::write(
        dir.0
            .join("calibration")
            .join(&dir.state().entries["vendor"].png),
        b"not PNG",
    )
    .unwrap();
    let (templates, _) = load_templates(&dir.0);
    assert!(templates["vendor"].is_err());
    assert!(templates["stash"].is_ok());
}
