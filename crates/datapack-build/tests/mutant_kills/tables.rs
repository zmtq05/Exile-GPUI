use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use datapack_build::tables::{self, TablesReport};
use serde_json::{Value, json};

use super::config;

fn raw_tables() -> tempfile::TempDir {
    fn copy_dir(source: &Path, dest: &Path) {
        fs::create_dir_all(dest).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            let target = dest.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let raw = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/raw-mini");
    copy_dir(&source, raw.path());
    raw
}

fn edit(raw: &Path, table: &str, change: impl FnOnce(&mut Vec<Value>)) {
    let path = raw.join("tables").join(format!("{table}.json"));
    let mut rows = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut rows);
    fs::write(path, serde_json::to_vec(&rows).unwrap()).unwrap();
}

fn build(raw: &Path) -> anyhow::Result<TablesReport> {
    let mut cfg = config();
    cfg.client_strings.push("ItemDisplayStringClass".into());
    tables::run(raw, &cfg, &Default::default(), &raw.join("out"))
}

#[test]
fn passive_translations_require_both_names_after_trimming() {
    let raw = raw_tables();
    edit(raw.path(), "Korean/PassiveSkills", |rows| {
        for row in rows {
            match row["Id"].as_str().unwrap() {
                "untranslated" => row["Name"] = json!("  "),
                "empty" => row["Name"] = json!("이름만 있는 노드"),
                _ => {}
            }
        }
    });
    build(raw.path()).unwrap();
    let names: BTreeMap<String, String> =
        serde_json::from_slice(&fs::read(raw.path().join("out/game/passives.json")).unwrap())
            .unwrap();
    assert_eq!(names["Acrimony"], "신랄함");
    assert!(!names.contains_key("Ward"));
    assert!(!names.contains_key(""));
}

#[test]
fn an_energy_shield_base_does_not_gain_armour_or_evasion_from_zero_minima() {
    let raw = raw_tables();
    let mut base = 0;
    for (lang, name) in [("English", "Moonstone Amulet"), ("Korean", "월장석 목걸이")] {
        edit(raw.path(), &format!("{lang}/BaseItemTypes"), |rows| {
            base = rows.len();
            rows.push(json!({
                "_index": base, "Id": "moonstone", "Name": name,
                "ItemClassesKey": 1, "DropLevel": 1
            }));
        });
    }
    edit(raw.path(), "English/ArmourTypes", |rows| {
        rows.push(json!({
            "_index": rows.len(), "BaseItemTypesKey": base,
            "ArmourMin": 0, "EvasionMin": 0, "EnergyShieldMin": 1
        }));
    });
    build(raw.path()).unwrap();
    let items: exile_core::datapack::Items =
        serde_json::from_slice(&fs::read(raw.path().join("out/game/items.json")).unwrap()).unwrap();
    let amulet = &items.bases["moonstone"];
    assert!(amulet.energy_shield);
    assert!(!amulet.armour);
    assert!(!amulet.evasion);
}
