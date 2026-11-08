use exile_core::datapack::DataPack;
use exile_core::guide::sources::{Origin, load_guide, resolve_all, resolve_file};
use exile_core::{DiagnosticKind, Severity};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exile-sources-{}-{name}", std::process::id()));
        std::fs::create_dir_all(path.join("pack/guide")).unwrap();
        std::fs::create_dir_all(path.join("custom")).unwrap();
        Self(path)
    }
    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn guide_dir_only_when_set() {
    let temp = Temp::new("exclusive");
    temp.put("custom/act-1.toml", "");
    temp.put("pack/guide/act-2.toml", "");
    let files = resolve_all(Some(&temp.0.join("custom")), &temp.0.join("pack"));
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "act-1.toml");
    assert_eq!(files[0].origin, Origin::GuideDir);
    assert_eq!(
        resolve_file(
            "act-2.toml",
            Some(&temp.0.join("custom")),
            &temp.0.join("pack")
        ),
        None
    );
}
#[test]
fn pack_when_unset() {
    let temp = Temp::new("pack");
    for n in [10, 2, 1, 11] {
        temp.put(&format!("pack/guide/act-{n}.toml"), "");
    }
    std::fs::create_dir(temp.0.join("pack/guide/act-3.toml")).unwrap();
    let files = resolve_all(None, &temp.0.join("pack"));
    assert_eq!(
        files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["act-1.toml", "act-2.toml", "act-10.toml"]
    );
    assert!(files.iter().all(|f| f.origin == Origin::Pack));
    assert_eq!(files[0].path, temp.0.join("pack/guide/act-1.toml"));
}
#[test]
fn resolve_follows_creation() {
    let temp = Temp::new("creation");
    temp.put("pack/guide/act-1.toml", "");
    assert_eq!(
        resolve_file("act-1.toml", None, &temp.0.join("pack"))
            .unwrap()
            .origin,
        Origin::Pack
    );
    assert!(
        resolve_file(
            "act-1.toml",
            Some(&temp.0.join("custom")),
            &temp.0.join("pack")
        )
        .is_none()
    );
    temp.put("custom/act-1.toml", "");
    assert_eq!(
        resolve_file(
            "act-1.toml",
            Some(&temp.0.join("custom")),
            &temp.0.join("pack")
        )
        .unwrap()
        .origin,
        Origin::GuideDir
    );
}
#[test]
fn load_guide_rejects_errors() {
    let temp = Temp::new("load");
    let pack = DataPack::load(&fixture("datapack-mini")).unwrap();
    let path = temp.0.join("custom/act-1.toml");
    std::fs::copy(fixture("guide/unknown_id.toml"), &path).unwrap();
    let files = resolve_all(Some(&temp.0.join("custom")), &temp.0.join("pack"));
    assert!(
        load_guide(&files, &pack, &temp.0.join("custom"))
            .unwrap_err()
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnknownId)
    );
    std::fs::copy(fixture("guide/valid/act-1.toml"), &path).unwrap();
    let (guide, diagnostics) = load_guide(&files, &pack, &temp.0.join("custom")).unwrap();
    assert_eq!(guide.files.len(), 1);
    assert!(diagnostics.iter().all(|d| d.severity == Severity::Warning));
    std::fs::remove_file(&path).unwrap();
    assert!(
        load_guide(&files, &pack, &temp.0.join("custom"))
            .unwrap_err()
            .iter()
            .any(|d| d.kind == DiagnosticKind::Parse)
    );
}
#[test]
fn load_guide_collects_parse_and_check_diagnostics() {
    let temp = Temp::new("all-diagnostics");
    temp.put("custom/act-1.toml", "not valid TOML");
    std::fs::copy(
        fixture("guide/unknown_id.toml"),
        temp.0.join("custom/act-2.toml"),
    )
    .unwrap();
    let pack = DataPack::load(&fixture("datapack-mini")).unwrap();
    let diagnostics = load_guide(
        &resolve_all(Some(&temp.0.join("custom")), &temp.0.join("pack")),
        &pack,
        &temp.0.join("custom"),
    )
    .unwrap_err();
    assert!(diagnostics.iter().any(|d| d.kind == DiagnosticKind::Parse));
    assert!(
        diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnknownId)
    );
}

#[test]
fn empty_resolution_is_an_error() {
    let temp = Temp::new("empty");
    let pack = DataPack::load(&fixture("datapack-mini")).unwrap();
    let dir = temp.0.join("custom");
    let diagnostics =
        load_guide(&resolve_all(Some(&dir), &temp.0.join("pack")), &pack, &dir).unwrap_err();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].severity, Severity::Error);
    assert_eq!(diagnostics[0].kind, DiagnosticKind::Parse);
    assert_eq!(diagnostics[0].file, dir);
    assert_eq!(
        diagnostics[0].message,
        format!("가이드 파일이 없습니다: {}", dir.display())
    );
}
