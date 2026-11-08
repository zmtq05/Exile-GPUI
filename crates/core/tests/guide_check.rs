use std::path::{Path, PathBuf};

use exile_core::datapack::DataPack;
use exile_core::guide::check::check;
use exile_core::guide::view::{Guide, guide_files_in, read_guide_files};
use exile_core::{Diagnostic, DiagnosticKind};

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn pack() -> DataPack {
    DataPack::load(&manifest().join("tests/fixtures/datapack-mini")).unwrap()
}

fn guide_of(paths: &[PathBuf]) -> Guide {
    read_guide_files(paths).unwrap()
}

fn fixture(rel: &str) -> (PathBuf, String) {
    let path = manifest().join("tests/fixtures/guide").join(rel);
    let text = std::fs::read_to_string(&path).unwrap();
    (path, text)
}

fn line_containing(text: &str, needle: &str) -> u32 {
    text.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1
}

fn check_one(rel: &str) -> (Vec<Diagnostic>, String) {
    let (path, text) = fixture(rel);
    (check(&guide_of(&[path]), &pack()), text)
}

#[test]
fn valid_guide_has_no_diagnostics() {
    let files = guide_files_in(&manifest().join("tests/fixtures/guide/valid"));
    assert_eq!(files.len(), 2);
    assert_eq!(check(&guide_of(&files), &pack()), Vec::new());
}

#[test]
fn empty_section() {
    let (d, text) = check_one("empty_section.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::EmptySection);
    assert_eq!(d[0].line, line_containing(&text, "id = \"empty-section\""));
}

#[test]
fn unknown_id_with_suggestion() {
    let (d, text) = check_one("unknown_id.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::UnknownId);
    assert_eq!(
        d[0].line,
        line_containing(&text, "target_area = \"1_1_31\"")
    );
    assert!(d[0].suggestions.contains(&"1_1_3".to_owned()));
}

#[test]
fn duplicate_id_across_files() {
    let dir = manifest().join("tests/fixtures/guide/duplicate_id");
    let (d, text) = {
        let files = guide_files_in(&dir);
        let text = std::fs::read_to_string(dir.join("act-2.toml")).unwrap();
        (check(&guide_of(&files), &pack()), text)
    };
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::DuplicateId);
    assert!(d[0].file.ends_with("act-2.toml"));
    assert_eq!(d[0].line, line_containing(&text, "id = \"a1-007\""));
    assert!(d[0].message.contains("act-1.toml:"), "{}", d[0].message);
}

#[test]
fn duplicate_act_number() {
    let (path, _) = fixture("valid/act-1.toml");
    let copy = std::env::temp_dir().join(format!("dup-act-{}.toml", std::process::id()));
    std::fs::copy(&path, &copy).unwrap();
    let d = check(&guide_of(&[path, copy.clone()]), &pack());
    std::fs::remove_file(&copy).unwrap();
    assert!(
        d.iter()
            .any(|d| d.kind == DiagnosticKind::DuplicateId && d.file == copy && d.line == 3)
    );
}

#[test]
fn missing_placeholder() {
    let (d, text) = check_one("missing_placeholder.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::MissingPlaceholder);
    assert_eq!(d[0].line, line_containing(&text, "{place}"));
    assert!(d[0].message.contains("place"));
}

#[test]
fn kind_mismatch() {
    let (d, text) = check_one("kind_mismatch.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::KindMismatch);
    assert_eq!(d[0].line, line_containing(&text, "item:x"));
}

#[test]
fn datapack_too_old() {
    let (d, text) = check_one("datapack_too_old.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::Parse);
    assert_eq!(d[0].line, line_containing(&text, "datapack_min"));
    assert!(d[0].message.contains("3.30") && d[0].message.contains("3.29"));
}
