use std::fs;
use std::process::Command;

use exile_core::guide::sources::file_hash;
use serde_json::json;

use super::PATCH;

#[test]
fn diff_lists_ids_from_a_new_group_even_when_existing_groups_are_unchanged() {
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("old");
    let new = root.path().join("new");
    let before = json!({"WorldAreas": {"same_area": {"act": 1}}});
    let mut after = before.clone();
    after["Quest"] = json!({"new_quest": {"act": 1}});
    for (dir, names) in [(&old, before), (&new, after)] {
        fs::create_dir_all(dir.join("game")).unwrap();
        let file = dir.join("game/names.json");
        fs::write(&file, names.to_string()).unwrap();
        let hash = file_hash(&file).unwrap();
        let meta = json!({"patch": PATCH, "files": {"game/names.json": format!("sha256:{hash}")}});
        fs::write(dir.join("meta.json"), meta.to_string()).unwrap();
    }

    let diff = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .arg("diff")
        .arg(old)
        .arg(new)
        .output()
        .unwrap();
    assert!(
        diff.status.success(),
        "{}",
        String::from_utf8_lossy(&diff.stderr)
    );
    let report = String::from_utf8(diff.stdout).unwrap();
    assert!(report.contains("Quest: 추가 1"), "{report}");
    assert!(report.contains("추가: new_quest"), "{report}");
    assert!(!report.contains("same_area"), "{report}");
}
