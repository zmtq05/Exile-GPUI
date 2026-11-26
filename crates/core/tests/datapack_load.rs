use std::fs;
use std::path::{Path, PathBuf};

use exile_core::datapack::{Classes, DataPack, GemColor, LoadError, VendorReward, is_hideout};
use exile_core::ids::{AreaId, GemId};
use serde_json::{Value, json};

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

/// 픽스처 사본. 끝에 지운다.
struct Temp(PathBuf);

impl Temp {
    fn new(test: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        copy_dir(&fixture(), &dir);
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn loads_mini_pack() {
    let pack = DataPack::load(&fixture()).unwrap();
    let town = &pack.names.areas[&AreaId("1_1_town".into())];
    assert_eq!(town.en, "Lioneye's Watch");
    assert_eq!(town.ko, "라이온아이 초소");
    assert_eq!(town.act, 1);
    assert!(town.is_town);
    let vendor = pack.vendor.as_ref().unwrap();
    assert_eq!(vendor.rewards.len(), 122);
    assert_eq!(vendor.unresolved.len(), 2);
    assert_eq!(vendor.license, "CC BY-NC-SA 3.0");
    assert_eq!(
        pack.meta.wiki_fetched_at.as_deref(),
        Some(vendor.fetched_at.as_str())
    );
    assert!(pack.tree_index.is_none());
    assert!(pack.orbits.is_none());
    assert_eq!(pack.patch().unwrap().to_string(), "3.29.3.4");
}

#[test]
fn missing_vendor_remains_optional() {
    let t = Temp::new("missing_vendor_remains_optional");
    fs::remove_dir_all(t.0.join("vendor")).unwrap();
    assert!(DataPack::load(&t.0).unwrap().vendor.is_none());
}

fn set_pack_format(t: &Temp, version: u32) {
    let path = t.0.join("meta.json");
    let mut meta: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    meta["format_version"] = json!(version);
    fs::write(path, meta.to_string()).unwrap();
}

#[test]
fn v1_gems_default_to_white() {
    let t = Temp::new("v1_gems_default_to_white");
    set_pack_format(&t, 1);
    fs::write(
        t.0.join("game/gems.json"),
        r#"{"legacy_gem":{"support":true,"vaal":false,"required_level":8}}"#,
    )
    .unwrap();

    let pack = DataPack::load(&t.0).unwrap();
    let gem = &pack.gems[&GemId::from("legacy_gem")];
    assert_eq!(gem.color, GemColor::White);
    assert_eq!(
        serde_json::to_value(gem).unwrap(),
        json!({"support": true, "vaal": false, "required_level": 8, "color": "white"})
    );
}

#[test]
fn v2_gems_keep_color() {
    let t = Temp::new("v2_gems_keep_color");
    set_pack_format(&t, 2);
    let gems = json!({
        "red_gem": {"support":false,"vaal":false,"required_level":4,"color":"str"},
        "green_gem": {"support":true,"vaal":false,"required_level":8,"color":"dex"},
        "blue_gem": {"support":false,"vaal":true,"required_level":12,"color":"int"},
        "white_gem": {"support":false,"vaal":false,"required_level":10,"color":"white"}
    });
    fs::write(t.0.join("game/gems.json"), gems.to_string()).unwrap();

    let pack = DataPack::load(&t.0).unwrap();
    for (id, expected) in [
        ("red_gem", GemColor::Str),
        ("green_gem", GemColor::Dex),
        ("blue_gem", GemColor::Int),
        ("white_gem", GemColor::White),
    ] {
        assert_eq!(pack.gems[&GemId::from(id)].color, expected, "{id}");
    }
    assert_eq!(serde_json::to_value(&pack.gems).unwrap(), gems);
}

#[test]
fn load_rejects_format4() {
    let t = Temp::new("load_rejects_format4");
    set_pack_format(&t, 4);
    fs::write(t.0.join("game/gems.json"), "{").unwrap();
    assert_eq!(
        DataPack::load(&t.0).unwrap_err(),
        LoadError::NewerFormat {
            found: 4,
            supported: 3,
        }
    );
}

#[test]
fn load_format3_missing_items_is_error() {
    let t = Temp::new("load_format3_missing_items_is_error");
    set_pack_format(&t, 3);
    assert_eq!(
        DataPack::load(&t.0).unwrap_err(),
        LoadError::Missing {
            file: t.0.join("game/items.json")
        }
    );
}

#[test]
fn load_format3_rejects_unknown_item_fields() {
    let t = Temp::new("load_format3_rejects_unknown_item_fields");
    set_pack_format(&t, 3);
    let file = t.0.join("game/items.json");
    fs::write(&file, r#"{"bases":{},"uniques":[],"extra":0}"#).unwrap();
    assert!(
        matches!(DataPack::load(&t.0), Err(LoadError::Parse { file: path, .. }) if path == file)
    );
}

fn format3_with_items(test: &str) -> Temp {
    let t = Temp::new(test);
    set_pack_format(&t, 3);
    fs::write(
        t.0.join("game/items.json"),
        r#"{
            "bases": {
                "ring": {
                    "en": "Ring", "ko": "링", "class": "Ring",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "leather": {
                    "en": "Leather", "ko": "가죽", "class": "Gloves",
                    "armour": false, "evasion": false, "energy_shield": false
                },
                "leather_ring": {
                    "en": "Leather Ring", "ko": "가죽 링", "class": "Ring",
                    "armour": true, "evasion": true, "energy_shield": false
                }
            },
            "uniques": [{"en": "Test Unique", "ko": "고유 견본"}]
        }"#,
    )
    .unwrap();
    t
}

#[test]
fn load_format3_reads_items() {
    let t = format3_with_items("load_format3_reads_items");
    let pack = DataPack::load(&t.0).unwrap();
    let base = &pack.items.bases["leather_ring"];
    assert_eq!(base.en, "Leather Ring");
    assert_eq!(base.class.as_str(), "Ring");
    assert!(base.armour && base.evasion && !base.energy_shield);
    assert_eq!(pack.base_by_ko("가죽 링"), Some(base));
    assert_eq!(pack.base_by_ko("가죽 "), None);
    assert_eq!(pack.unique_en("고유 견본"), Some("Test Unique"));
    assert_eq!(pack.unique_en("고유"), None);
}

#[test]
fn load_format2_without_items_is_empty() {
    let t = Temp::new("load_format2_without_items_is_empty");
    set_pack_format(&t, 2);
    let pack = DataPack::load(&t.0).unwrap();
    assert_eq!(pack.items, exile_core::datapack::items::Items::default());
}

#[test]
fn longest_base_in_prefers_longer() {
    let t = format3_with_items("longest_base_in_prefers_longer");
    let pack = DataPack::load(&t.0).unwrap();
    let ring = "Ring".into();
    assert_eq!(
        pack.longest_base_in("강인한 가죽 링", &ring),
        Some(&pack.items.bases["leather_ring"])
    );
    assert_eq!(pack.longest_base_in("견본", &ring), None);
    // 다른 종류의 베이스는 후보가 아니다.
    assert_eq!(pack.longest_base_in("강인한 가죽", &ring), None);
    assert_eq!(
        pack.longest_base_in("강인한 가죽", &"Gloves".into()),
        Some(&pack.items.bases["leather"])
    );
}

#[test]
fn format_zero_is_rejected() {
    let t = Temp::new("format_zero_is_rejected");
    set_pack_format(&t, 0);
    assert!(matches!(
        DataPack::load(&t.0),
        Err(LoadError::Invalid { file, .. }) if file.ends_with("meta.json")
    ));
}

#[test]
fn unknown_gem_fields_are_rejected() {
    let t = Temp::new("unknown_gem_fields_are_rejected");
    set_pack_format(&t, 2);
    fs::write(
        t.0.join("game/gems.json"),
        r#"{"future_gem":{"support":false,"vaal":false,"required_level":4,"color":"str","extra":0}}"#,
    )
    .unwrap();
    assert!(matches!(
        DataPack::load(&t.0),
        Err(LoadError::Parse { file, .. }) if file.ends_with("game/gems.json")
    ));
}

#[test]
fn broken_json_reports_position() {
    let t = Temp::new("broken_json_reports_position");
    let f = t.0.join("game").join("names.json");
    let text = fs::read_to_string(&f).unwrap();
    let broken: Vec<&str> = text
        .lines()
        .enumerate()
        .map(|(i, l)| if i == 2 { "  !!!" } else { l })
        .collect();
    fs::write(&f, broken.join("\n")).unwrap();
    match DataPack::load(&t.0).unwrap_err() {
        LoadError::Parse { file, line, .. } => {
            assert_eq!(line, 3);
            assert!(file.ends_with("game/names.json"), "{file:?}");
        }
        other => panic!("Parse가 아님: {other:?}"),
    }
}

#[test]
fn vendor_classes_rules() {
    let base = r#"{"gem":"g","quest":"q","npc":"n","act":1,"classes":CLASSES}"#;
    let parse = |c: &str| serde_json::from_str::<VendorReward>(&base.replace("CLASSES", c));
    assert!(parse("[]").is_err());
    assert!(parse("\"some\"").is_err());
    let all = parse("\"all\"").unwrap();
    assert_eq!(all.classes, Classes::All);
    assert_eq!(serde_json::to_string(&all.classes).unwrap(), "\"all\"");
    let list = parse("[\"Metadata/Characters/Int/Int\"]").unwrap();
    assert_eq!(
        list.classes,
        Classes::List(vec!["Metadata/Characters/Int/Int".into()])
    );
}

#[test]
fn orbits_length_checked() {
    let t = Temp::new("orbits_length_checked");
    let tree = t.0.join("tree");
    fs::create_dir_all(&tree).unwrap();
    let o16 = vec!["0"; 15].join(",");
    let o40 = vec!["0"; 40].join(",");
    fs::write(
        tree.join("orbits.json"),
        format!("{{\"16\":[{o16}],\"40\":[{o40}]}}"),
    )
    .unwrap();
    assert!(matches!(
        DataPack::load(&t.0).unwrap_err(),
        LoadError::Invalid { .. }
    ));
    let o16 = vec!["0"; 16].join(",");
    fs::write(
        tree.join("orbits.json"),
        format!("{{\"16\":[{o16}],\"40\":[{o40}]}}"),
    )
    .unwrap();
    let pack = DataPack::load(&t.0).unwrap();
    assert_eq!(pack.orbits.unwrap().o40.len(), 40);
}

#[test]
fn hideout_rule() {
    assert!(is_hideout(&AreaId("HideoutVilla".into())));
    assert!(!is_hideout(&AreaId("1_1_town".into())));
}

#[test]
fn fixture_files_are_canonical() {
    let pack = DataPack::load(&fixture()).unwrap();
    let check = |rel: &str, json: String| {
        let on_disk = fs::read_to_string(fixture().join(rel))
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(on_disk, format!("{json}\n"), "{rel}");
    };
    check(
        "meta.json",
        serde_json::to_string_pretty(&pack.meta).unwrap(),
    );
    check(
        "game/names.json",
        serde_json::to_string_pretty(&pack.names).unwrap(),
    );
    // 형식 1 픽스처는 새로 직렬화되는 색 필드를 제외하고 비교한다.
    check(
        "game/gems.json",
        serde_json::to_string_pretty(&pack.gems)
            .unwrap()
            .replace(",\n    \"color\": \"white\"", ""),
    );
    check(
        "game/regex_ko.json",
        serde_json::to_string_pretty(&pack.regex_ko).unwrap(),
    );
    check(
        "game/quest_rewards.json",
        serde_json::to_string_pretty(&pack.quest_rewards).unwrap(),
    );
    check(
        "vendor/vendor_rewards.ko.json",
        serde_json::to_string_pretty(pack.vendor.as_ref().unwrap()).unwrap(),
    );
}

#[test]
fn regex_ko_loads_gem_ids_as_a_set() {
    let t = Temp::new("regex_ko_loads_gem_ids_as_a_set");
    fs::write(
        t.0.join("game/regex_ko.json"),
        r#"["Metadata/Items/Gems/SkillGemFireball","Metadata/Items/Gems/SkillGemFireball"]"#,
    )
    .unwrap();
    let pack = DataPack::load(&t.0).unwrap();
    assert_eq!(
        pack.regex_ko,
        std::collections::BTreeSet::from([exile_core::ids::GemId::from(
            "Metadata/Items/Gems/SkillGemFireball"
        ),])
    );
}

#[test]
fn absent_regex_ko_keeps_old_pack_loadable() {
    let t = Temp::new("absent_regex_ko_keeps_old_pack_loadable");
    let file = t.0.join("game/regex_ko.json");
    if file.exists() {
        fs::remove_file(file).unwrap();
    }
    assert!(DataPack::load(&t.0).unwrap().regex_ko.is_empty());
}

#[test]
fn malformed_regex_ko_is_not_silently_ignored() {
    let t = Temp::new("malformed_regex_ko_is_not_silently_ignored");
    fs::write(t.0.join("game/regex_ko.json"), "{}").unwrap();
    assert!(
        matches!(DataPack::load(&t.0), Err(LoadError::Parse { file, .. })
        if file.ends_with("game/regex_ko.json"))
    );
}
