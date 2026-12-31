use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use exile_core::datapack::{DataPack, LoadError};
use exile_core::game::Game;
use exile_core::tree::version::{TreeVersionError, changed_nodes, league_label, resolve};
use serde_json::json;

const INDEX: &str = r#"{
    "3_30": {"tag":"3.30.0", "file":"3.30.0/data.json"},
    "3_29": {"tag":"3.29.1", "file":"3.29.1/data.json"}
}"#;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            fs::copy(e.path(), dest).unwrap();
        }
    }
}

struct Temp(tempfile::TempDir);

impl Temp {
    fn new(index: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        copy_dir(&fixture(), dir.path());
        let t = Self(dir);
        t.write_index(index);
        t
    }

    fn with_changes() -> Self {
        let t = Self::new(INDEX);
        fs::write(
            t.0.path().join("tree/changes.json"),
            r#"{"target":"3_30","versions":{"3_28":{"tag":"3.28.0","changed":[123,456]}}}"#,
        )
        .unwrap();
        t
    }

    fn write_index(&self, index: &str) {
        let tree = self.0.path().join("tree");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join("index.json"), index).unwrap();
    }
}

#[test]
fn league_labels_replace_only_the_first_separator() {
    assert_eq!(league_label("3_30_alternate").to_string(), "3.30_alternate");
    assert_eq!(league_label("3.30").to_string(), "3.30");
}

#[test]
fn resolves_league_version() {
    let t = Temp::with_changes();
    let pack = DataPack::load(t.0.path(), Game::Poe1).unwrap();
    let tree = resolve("3_29", &pack).unwrap();
    assert_eq!(tree.version, "3_29");
    assert_eq!(tree.tag, "3.29.1");
    assert_eq!(tree.path, t.0.path().join("tree").join("3.29.1/data.json"));
    assert_eq!(tree.legacy, None);
    assert_eq!(changed_nodes(&tree, &pack), None);
}

#[test]
fn resolves_legacy_version_to_target_with_changed_nodes() {
    let t = Temp::with_changes();
    let pack = DataPack::load(t.0.path(), Game::Poe1).unwrap();
    let tree = resolve("3_28", &pack).unwrap();
    assert_eq!(tree.version, "3_30");
    assert_eq!(tree.tag, "3.30.0");
    assert_eq!(tree.path, t.0.path().join("tree").join("3.30.0/data.json"));
    assert_eq!(tree.legacy.as_deref(), Some("3_28"));
    assert_eq!(
        changed_nodes(&tree, &pack),
        Some(&BTreeSet::from([123, 456]))
    );
}

#[test]
fn rejects_variants() {
    let t = Temp::with_changes();
    let pack = DataPack::load(t.0.path(), Game::Poe1).unwrap();
    for v in [
        "3_29_ruthless",
        "3_28_ruthless",
        "3_25_alternate",
        "3_25_ruthless_alternate",
    ] {
        assert!(matches!(
            resolve(v, &pack),
            Err(TreeVersionError::UnsupportedVariant(_))
        ));
    }
}

#[test]
fn missing_version_lists_available_newest_first() {
    let t = Temp::with_changes();
    let pack = DataPack::load(t.0.path(), Game::Poe1).unwrap();
    let e = resolve("3_27", &pack).unwrap_err();
    assert!(matches!(
        &e,
        TreeVersionError::Missing { available, .. } if available == &["3_30", "3_29"]
    ));
    assert_eq!(
        e.to_string(),
        "트리 버전 3.27이 데이터 팩에 없음(있는 버전: 3.30, 3.29)"
    );

    let t = Temp::new(
        r#"{
            "3_9": {"tag":"3.9.0", "file":"3.9.0/data.json"},
            "3_10": {"tag":"3.10.0", "file":"3.10.0/data.json"},
            "10_1": {"tag":"10.1.0", "file":"10.1.0/data.json"}
        }"#,
    );
    let pack = DataPack::load(t.0.path(), Game::Poe1).unwrap();
    assert_eq!(
        resolve("3_27", &pack).unwrap_err().to_string(),
        "트리 버전 3.27이 데이터 팩에 없음(있는 버전: 10.1, 3.10, 3.9)"
    );
}

#[test]
fn missing_index_has_no_available_versions() {
    let pack = DataPack::load(&fixture(), Game::Poe1).unwrap();
    assert!(matches!(
        resolve("3_29", &pack),
        Err(TreeVersionError::Missing { available, .. }) if available.is_empty()
    ));
}

#[test]
fn malformed_and_escaping_paths_are_errors() {
    let t = Temp::new(INDEX);
    let mut pack = DataPack::load(t.0.path(), Game::Poe1).unwrap();
    for version in ["abc", "3_29_", "3_29_alternate_ruthless", "3.29", "3_29\n"] {
        assert!(matches!(
            resolve(version, &pack),
            Err(TreeVersionError::Malformed(_))
        ));
    }
    for file in [
        "../x.json",
        r"3.29.1\..\x.json",
        "/x.json",
        r"C:\x.json",
        r"C:x.json",
        "",
    ] {
        t.write_index(&json!({ "3_29": { "tag": "3.29.1", "file": file } }).to_string());
        assert!(matches!(
            DataPack::load(t.0.path(), Game::Poe1),
            Err(LoadError::Invalid { file, .. }) if file == t.0.path().join("tree").join("index.json")
        ));
        pack.tree_index
            .as_mut()
            .unwrap()
            .versions
            .get_mut("3_29")
            .unwrap()
            .file = file.into();
        assert!(
            matches!(resolve("3_29", &pack), Err(TreeVersionError::Malformed(_))),
            "{file:?}"
        );
    }
}
