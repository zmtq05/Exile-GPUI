use std::fs;
use std::path::{Path, PathBuf};

use exile_core::datapack::{
    Classes, DataPack, GemColor, LoadError, Names, VendorReward, is_hideout,
};
use exile_core::game::Game;
use exile_core::guide::sources::file_hash;
use exile_core::ids::{AreaId, GemId};
use exile_core::pob;
use exile_core::tree::{data::TreeData, points::free_nodes};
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

fn copy_fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixture(), dir.path());
    dir
}

fn set_manifest_files(dir: &Path, files: Value) {
    let path = dir.join("meta.json");
    let mut meta: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    meta["files"] = files;
    fs::write(path, serde_json::to_vec(&meta).unwrap()).unwrap();
}

#[test]
fn loads_mini_pack() {
    let pack = DataPack::load(&fixture(), Game::Poe1).unwrap();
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
fn registered_names_must_match_the_manifest_hash() {
    let t = copy_fixture();
    let dir = t.path();
    let relative = "game/names.json";
    let file = dir.join(relative);
    let hash = file_hash(&file).unwrap();
    set_manifest_files(dir, json!({(relative): format!("sha256:{hash}")}));
    DataPack::load(dir, Game::Poe1).unwrap();

    fs::write(&file, serde_json::to_vec(&Names::default()).unwrap()).unwrap();
    assert!(matches!(
        DataPack::load(dir, Game::Poe1),
        Err(LoadError::Invalid { file: invalid, message })
            if invalid == file && message.contains("SHA-256")
    ));

    set_manifest_files(dir, json!({}));
    let pack = DataPack::load(dir, Game::Poe1).unwrap();
    assert!(pack.meta.files.is_empty());
    assert!(pack.names.areas.is_empty());
}

#[test]
fn missing_manifest_listed_file_reports_its_path() {
    let t = copy_fixture();
    let dir = t.path();
    let relative = "game/regex_ko.json";
    let file = dir.join(relative);
    let hash = file_hash(&file).unwrap();
    set_manifest_files(dir, json!({(relative): format!("sha256:{hash}")}));
    fs::remove_file(&file).unwrap();

    assert_eq!(
        DataPack::load(dir, Game::Poe1).unwrap_err(),
        LoadError::Missing { file }
    );
}

#[test]
fn missing_vendor_remains_optional() {
    let t = copy_fixture();
    fs::remove_dir_all(t.path().join("vendor")).unwrap();
    assert!(
        DataPack::load(t.path(), Game::Poe1)
            .unwrap()
            .vendor
            .is_none()
    );
}

#[test]
fn missing_tree_changes_remains_optional() {
    let t = copy_fixture();
    let tree = t.path().join("tree");
    fs::create_dir_all(&tree).unwrap();
    fs::write(
        tree.join("index.json"),
        r#"{"3_30":{"tag":"3.30.0","file":"3.30.0/data.json"}}"#,
    )
    .unwrap();
    assert!(
        DataPack::load(t.path(), Game::Poe1)
            .unwrap()
            .tree_changes
            .is_none()
    );
}

#[test]
fn tree_levels_come_from_the_free_node_list_without_reading_tree_data() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let raw = fs::read_to_string(fixtures.join("pob/fixed_build.xml")).unwrap();
    let data = TreeData::load(&fixtures.join("tree/data-3.29.1.json")).unwrap();
    let t = copy_fixture();
    let tree = t.path().join("tree");
    fs::create_dir_all(&tree).unwrap();
    fs::write(
        tree.join("index.json"),
        r#"{"3_29":{"tag":"3.29.1","file":"data.json"}}"#,
    )
    .unwrap();
    let starts = || -> Vec<_> {
        let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
        let pob = pob::parse(&raw, &pack).unwrap();
        pob.specs.iter().map(|spec| spec.start_level).collect()
    };

    fs::copy(
        fixtures.join("tree/data-3.29.1.json"),
        tree.join("data.json"),
    )
    .unwrap();
    let from_data = starts();
    assert!(from_data.iter().flatten().count() > 1);

    let meta_file = t.path().join("meta.json");
    let unlisted = fs::read(&meta_file).unwrap();
    let write_list = |list: Value| {
        let file = tree.join("free_nodes.json");
        fs::write(&file, list.to_string()).unwrap();
        let mut meta: Value = serde_json::from_slice(&unlisted).unwrap();
        meta["files"]["tree/free_nodes.json"] =
            json!(format!("sha256:{}", file_hash(&file).unwrap()));
        fs::write(&meta_file, meta.to_string()).unwrap();
    };
    // 트리 목록과 버전이 다른 목록은 쓰지 않는다.
    write_list(json!({ "3_28": [] }));
    assert_eq!(starts(), from_data);
    // 옛 팩을 덮어쓴 폴더에 남은 파일은 `meta.json`에 없다.
    write_list(json!({ "3_29": [] }));
    fs::write(&meta_file, &unlisted).unwrap();
    assert_eq!(starts(), from_data);

    write_list(json!({ "3_29": free_nodes(&data) }));
    fs::write(tree.join("data.json"), "읽으면 실패하는 자료").unwrap();
    assert_eq!(starts(), from_data);
}

#[test]
fn tree_levels_recover_after_a_failed_read_on_the_same_pack() {
    let t = copy_fixture();
    let tree = t.path().join("tree");
    fs::create_dir_all(&tree).unwrap();
    fs::write(
        tree.join("index.json"),
        r#"{
            "3_29":{"tag":"3.29.0","file":"first.json"},
            "3_30":{"tag":"3.30.0","file":"second.json"}
        }"#,
    )
    .unwrap();
    let first = tree.join("first.json");
    let second = tree.join("second.json");
    fs::write(
        &second,
        r#"{
            "nodes":{"21":{"classStartIndex":3}},
            "groups":{},
            "constants":{"orbitRadii":[],"skillsPerOrbit":[]}
        }"#,
    )
    .unwrap();
    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    let raw = r#"<PathOfBuilding><Build className="Witch"/>
        <Tree>
            <Spec treeVersion="3_29" classId="3" ascendClassId="0"
                  nodes="21,1,2,3,4,5,6,7,8,9,10"/>
            <Spec treeVersion="3_30" classId="3" ascendClassId="0"
                  nodes="21,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20"/>
        </Tree>
        <Skills><SkillSet id="1"/></Skills></PathOfBuilding>"#;
    let starts = || -> Vec<_> {
        let pob = pob::parse(raw, &pack).unwrap();
        pob.specs.iter().map(|spec| spec.start_level).collect()
    };
    assert_eq!(starts(), [None, Some(1)]);
    fs::write(&first, "{").unwrap();
    assert_eq!(starts(), [None, Some(1)]);

    // 먼저 읽은 버전은 파일이 없어도 계속 쓸 수 있어야 한다.
    fs::rename(second, first).unwrap();
    assert_eq!(starts(), [Some(1), Some(11)]);
}

#[test]
fn tree_changes_rejects_missing_target_or_indexed_legacy_version() {
    let t = copy_fixture();
    let tree = t.path().join("tree");
    fs::create_dir_all(&tree).unwrap();
    fs::write(
        tree.join("index.json"),
        r#"{
            "3_30":{"tag":"3.30.0","file":"3.30.0/data.json"},
            "3_29":{"tag":"3.29.0","file":"3.29.0/data.json"}
        }"#,
    )
    .unwrap();
    let changes = tree.join("changes.json");
    for (target, legacy) in [("3_31", "3_28"), ("3_30", "3_29")] {
        fs::write(
            &changes,
            json!({
                "target": target,
                "versions": { (legacy): { "tag": legacy.replace('_', ".") + ".0", "changed": [123] } }
            })
            .to_string(),
        )
        .unwrap();
        assert!(
            matches!(DataPack::load(t.path(), Game::Poe1), Err(LoadError::Invalid { file, .. }) if file == changes),
            "target={target}, legacy={legacy}"
        );
    }
}

fn set_pack_format(t: &tempfile::TempDir, version: u32) {
    let path = t.path().join("meta.json");
    let mut meta: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    meta["format_version"] = json!(version);
    fs::write(path, meta.to_string()).unwrap();
}

#[test]
fn v1_gems_default_to_white() {
    let t = copy_fixture();
    set_pack_format(&t, 1);
    fs::write(
        t.path().join("game/gems.json"),
        r#"{"legacy_gem":{"support":true,"vaal":false,"required_level":8}}"#,
    )
    .unwrap();

    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    let gem = &pack.gems[&GemId::from("legacy_gem")];
    assert_eq!(gem.color, GemColor::White);
    assert_eq!(
        serde_json::to_value(gem).unwrap(),
        json!({"support": true, "vaal": false, "required_level": 8, "color": "white"})
    );
}

#[test]
fn v2_gems_keep_color() {
    let t = copy_fixture();
    set_pack_format(&t, 2);
    let gems = json!({
        "red_gem": {"support":false,"vaal":false,"required_level":4,"color":"str"},
        "green_gem": {"support":true,"vaal":false,"required_level":8,"color":"dex"},
        "blue_gem": {"support":false,"vaal":true,"required_level":12,"color":"int"},
        "white_gem": {"support":false,"vaal":false,"required_level":10,"color":"white"}
    });
    fs::write(t.path().join("game/gems.json"), gems.to_string()).unwrap();

    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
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
    let t = copy_fixture();
    set_pack_format(&t, 4);
    fs::write(t.path().join("game/gems.json"), "{").unwrap();
    let error = DataPack::load(t.path(), Game::Poe1).unwrap_err();
    assert!(error.to_string().contains("새롭습니다 (팩 4, 앱 3)"));
    assert_eq!(
        error,
        LoadError::NewerFormat {
            found: 4,
            supported: 3,
        }
    );
}

#[test]
fn invalid_patch_in_metadata_rejects_the_pack_before_loading_tables() {
    let t = copy_fixture();
    let file = t.path().join("meta.json");
    let mut meta: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    meta["patch"] = json!("3.29.invalid");
    fs::write(&file, meta.to_string()).unwrap();
    assert!(matches!(
        DataPack::load(t.path(), Game::Poe1),
        Err(LoadError::Invalid { file: path, .. }) if path == file
    ));
}

#[test]
fn newer_meta_schema_is_rejected_as_newer_before_other_fields() {
    let t = copy_fixture();
    let file = t.path().join("meta.json");
    for (version, found) in [(4, 4), (u64::from(u32::MAX) + 1, u32::MAX)] {
        fs::write(
            &file,
            json!({"format_version": version, "next_schema": []}).to_string(),
        )
        .unwrap();
        assert_eq!(
            DataPack::load(t.path(), Game::Poe1).unwrap_err(),
            LoadError::NewerFormat {
                found,
                supported: 3
            }
        );
    }

    fs::write(&file, r#"{"format_version":3,"next_schema":[]}"#).unwrap();
    assert!(
        matches!(DataPack::load(t.path(), Game::Poe1), Err(LoadError::Parse { file: path, .. }) if path == file)
    );
}

#[test]
fn invalid_names_take_precedence_over_invalid_items() {
    let t = format3_with_items();
    let names = t.path().join("game/names.json");
    fs::write(&names, "{").unwrap();
    fs::write(t.path().join("game/items.json"), "{").unwrap();
    assert!(matches!(
        DataPack::load(t.path(), Game::Poe1),
        Err(LoadError::Parse { file, .. }) if file == names
    ));
}

#[test]
fn item_file_errors_follow_earlier_required_files() {
    for game in [Game::Poe1, Game::Poe2] {
        let t = format3_with_items();
        let meta_path = t.path().join("meta.json");
        let mut meta: Value = serde_json::from_slice(&fs::read(&meta_path).unwrap()).unwrap();
        meta["game"] = json!(game);
        fs::write(meta_path, meta.to_string()).unwrap();
        let names = t.path().join("game/names.json");
        let gems = t.path().join("game/gems.json");
        let items = t.path().join("game/items.json");
        fs::remove_file(&names).unwrap();
        fs::remove_file(&gems).unwrap();
        fs::remove_file(&items).unwrap();

        for file in [&names, &gems, &items] {
            assert_eq!(
                DataPack::load(t.path(), game).unwrap_err(),
                LoadError::Missing {
                    file: file.to_owned()
                }
            );
            if file != &items {
                fs::copy(fixture().join(file.strip_prefix(t.path()).unwrap()), file).unwrap();
            }
        }
    }
}

#[test]
fn load_format3_missing_items_is_error() {
    let t = copy_fixture();
    set_pack_format(&t, 3);
    assert_eq!(
        DataPack::load(t.path(), Game::Poe1).unwrap_err(),
        LoadError::Missing {
            file: t.path().join("game/items.json")
        }
    );
}

#[test]
fn load_format3_rejects_unknown_item_fields() {
    let t = copy_fixture();
    set_pack_format(&t, 3);
    let file = t.path().join("game/items.json");
    fs::write(&file, r#"{"bases":{},"uniques":[],"extra":0}"#).unwrap();
    assert!(
        matches!(DataPack::load(t.path(), Game::Poe1), Err(LoadError::Parse { file: path, .. }) if path == file)
    );
}

fn format3_with_items() -> tempfile::TempDir {
    let t = copy_fixture();
    set_pack_format(&t, 3);
    fs::write(
        t.path().join("game/items.json"),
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
    let t = format3_with_items();
    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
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
    let t = copy_fixture();
    set_pack_format(&t, 2);
    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    assert_eq!(pack.items, exile_core::datapack::items::Items::default());
}

#[test]
fn longest_base_keeps_identical_names_in_different_classes() {
    let t = format3_with_items();
    let file = t.path().join("game/items.json");
    let mut items: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    items["bases"]["leather"]["ko"] = json!("가죽 링");
    fs::write(file, items.to_string()).unwrap();
    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    assert_eq!(pack.base_by_ko("가죽 링"), None);
    for (class, id) in [("Ring", "leather_ring"), ("Gloves", "leather")] {
        assert_eq!(
            pack.longest_base_in("강인한 가죽 링", &class.into()),
            Some(&pack.items.bases[id]),
            "{class}"
        );
    }
}

#[test]
fn pack_equality_ignores_when_the_index_was_built() {
    let t = format3_with_items();
    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    let mut edited = pack.clone();
    let name = &mut edited.items.bases.get_mut("leather").unwrap().ko;
    name.push('!');
    name.pop();
    assert_eq!(edited, pack);
    assert_eq!(edited.base_by_ko("가죽"), pack.base_by_ko("가죽"));
    assert_eq!(edited, pack);
}

#[test]
fn longest_base_in_prefers_longer() {
    let t = format3_with_items();
    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    let ring = "Ring".into();
    assert_eq!(
        pack.longest_base_in("강인한 가죽 링", &ring),
        Some(&pack.items.bases["leather_ring"])
    );
    assert_eq!(pack.longest_base_in("견본", &ring), None);
    assert_eq!(pack.longest_base_in("강인한 가죽", &ring), None);
    assert_eq!(
        pack.longest_base_in("강인한 가죽", &"Gloves".into()),
        Some(&pack.items.bases["leather"])
    );
}

#[test]
fn longest_base_matches_literals_and_ranks_by_characters_then_name() {
    let t = format3_with_items();
    let file = t.path().join("game/items.json");
    let mut items: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    for name in ["가나", "가나마", "다라", "A.+B", "가나마바", "별"] {
        let mut base = items["bases"]["ring"].clone();
        base["ko"] = json!(name);
        items["bases"][name] = base;
    }
    fs::write(file, items.to_string()).unwrap();
    let mut pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    let ring = "Ring".into();
    for (name, expected) in [
        ("가나마바의 별", "가나마바"),
        ("별의 가나마", "가나마"),
        ("가나와 다라", "다라"),
        ("다라와 가나", "다라"),
        ("가나마 A.+B", "A.+B"),
        ("가나다 AXXXB", "가나"),
    ] {
        assert_eq!(
            pack.longest_base_in(name, &ring).unwrap().ko,
            expected,
            "{name}"
        );
    }
    pack.items.bases.get_mut("가나마").unwrap().class = "Gloves".into();
    assert_eq!(
        pack.longest_base_in("별의 가나마", &ring).unwrap().ko,
        "가나"
    );
}

#[test]
fn emotion_english_alias_keeps_first_valid_id_and_korean_priority() {
    use exile_core::anoints::clipboard_stock;

    let t = format3_with_items();
    let file = t.path().join("game/items.json");
    let mut items: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    for (id, en, ko) in [
        ("DistilledEmotion0", "Liquid Envy", "무효"),
        ("DistilledEmotion2", "Liquid Envy", ""),
        (
            "Metadata/Items/Currency/DistilledEmotion5",
            "Liquid Envy",
            "액체 선망",
        ),
        ("EndgameDistilledEmotion3", "액체 선망", "다른 감정"),
    ] {
        let mut base = items["bases"]["ring"].clone();
        base["class"] = json!("StackableCurrency");
        base["en"] = json!(en);
        base["ko"] = json!(ko);
        items["bases"][id] = base;
    }
    fs::write(file, items.to_string()).unwrap();
    let mut pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    pack.meta.game = Game::Poe2;
    let stock = |name: &str| {
        clipboard_stock(
            &format!("아이템 종류: 화폐\n{name}\n--------\n중첩 개수: 7/10"),
            &pack,
        )
    };
    assert_eq!(stock("Liquid Envy"), Some((1, Some(7))));
    assert_eq!(stock("액체 선망"), Some((4, Some(7))));
    assert_eq!(stock("다른 감정"), Some((12, Some(7))));
    assert_eq!(stock("무효"), Some((4, Some(7))));
    assert_eq!(stock("가죽 링"), None);
}

#[test]
fn format_zero_is_rejected() {
    let t = copy_fixture();
    set_pack_format(&t, 0);
    assert!(matches!(
        DataPack::load(t.path(), Game::Poe1),
        Err(LoadError::Invalid { file, .. }) if file.ends_with("meta.json")
    ));
}

#[test]
fn unknown_gem_fields_are_rejected() {
    let t = copy_fixture();
    set_pack_format(&t, 2);
    fs::write(
        t.path().join("game/gems.json"),
        r#"{"future_gem":{"support":false,"vaal":false,"required_level":4,"color":"str","extra":0}}"#,
    )
    .unwrap();
    assert!(matches!(
        DataPack::load(t.path(), Game::Poe1),
        Err(LoadError::Parse { file, .. }) if file.ends_with("game/gems.json")
    ));
}

#[test]
fn broken_json_reports_position() {
    let t = copy_fixture();
    let f = t.path().join("game").join("names.json");
    let text = fs::read_to_string(&f).unwrap();
    let broken: Vec<&str> = text
        .lines()
        .enumerate()
        .map(|(i, l)| if i == 2 { "  !!!" } else { l })
        .collect();
    fs::write(&f, broken.join("\n")).unwrap();
    match DataPack::load(t.path(), Game::Poe1).unwrap_err() {
        LoadError::Parse { file, line, .. } => {
            assert_eq!(line, 3);
            assert!(file.ends_with("game/names.json"), "{file:?}");
        }
        other @ (LoadError::Missing { .. }
        | LoadError::Io { .. }
        | LoadError::NewerFormat { .. }
        | LoadError::GameMismatch { .. }
        | LoadError::Invalid { .. }) => panic!("Parse가 아님: {other:?}"),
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
    let t = copy_fixture();
    let tree = t.path().join("tree");
    fs::create_dir_all(&tree).unwrap();
    let o16 = vec!["0"; 15].join(",");
    let o40 = vec!["0"; 40].join(",");
    fs::write(
        tree.join("orbits.json"),
        format!("{{\"16\":[{o16}],\"40\":[{o40}]}}"),
    )
    .unwrap();
    assert!(matches!(
        DataPack::load(t.path(), Game::Poe1).unwrap_err(),
        LoadError::Invalid { .. }
    ));
    let o16 = vec!["0"; 16].join(",");
    fs::write(
        tree.join("orbits.json"),
        format!("{{\"16\":[{o16}],\"40\":[{o40}]}}"),
    )
    .unwrap();
    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    assert_eq!(pack.orbits.unwrap().o40.len(), 40);
}

#[test]
fn hideout_rule() {
    assert!(is_hideout(&AreaId("HideoutVilla".into())));
    assert!(!is_hideout(&AreaId("1_1_town".into())));
    assert!(is_hideout(&AreaId("PersonalHideout".into())));
    assert!(is_hideout(&AreaId("MapHideoutFelled_Claimable".into())));
    assert!(!is_hideout(&AreaId("G1_town".into())));
}

fn poe2_pack() -> tempfile::TempDir {
    let t = copy_fixture();
    let file = t.path().join("meta.json");
    let mut meta: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    meta["game"] = json!("poe2");
    fs::write(file, meta.to_string()).unwrap();
    fs::remove_file(t.path().join("game/quest_rewards.json")).unwrap();
    fs::remove_dir_all(t.path().join("guide")).unwrap();
    t
}

#[test]
fn meta_without_game_is_poe1() {
    let pack = DataPack::load(&fixture(), Game::Poe1).unwrap();
    assert_eq!(pack.meta.game, Game::Poe1);
    let meta: Value =
        serde_json::from_slice(&fs::read(fixture().join("meta.json")).unwrap()).unwrap();
    assert!(meta.get("game").is_none());
}

#[test]
fn game_mismatch_is_rejected_both_ways() {
    let poe2 = poe2_pack();
    assert_eq!(
        DataPack::load(poe2.path(), Game::Poe1).unwrap_err(),
        LoadError::GameMismatch {
            file: poe2.path().join("meta.json"),
            expected: Game::Poe1,
            found: Game::Poe2,
        }
    );
    assert_eq!(
        DataPack::load(&fixture(), Game::Poe2).unwrap_err(),
        LoadError::GameMismatch {
            file: fixture().join("meta.json"),
            expected: Game::Poe2,
            found: Game::Poe1,
        }
    );
}

#[test]
fn poe2_cutting_uses_engraving_tiers_for_rows_and_patterns() {
    use exile_core::{datapack::GemKind, gem_cut};
    let dir = poe2_pack();
    let path = dir.path().join("game/gem_tiers.json");
    let fire = "Metadata/Items/Gems/SkillGemFireball";
    let support = "Metadata/Items/Gems/SupportGemArcaneSurge";
    fs::write(&path, json!({fire:3, support:5}).to_string()).unwrap();
    set_manifest_files(
        dir.path(),
        json!({"game/gem_tiers.json": format!("sha256:{}", file_hash(&path).unwrap())}),
    );
    let mut pack = DataPack::load(dir.path(), Game::Poe2).unwrap();
    pack.gems.get_mut(&fire.into()).unwrap().required_level = 7;
    pack.gems.get_mut(&support.into()).unwrap().required_level = 1;
    let xml = format!(
        "<PathOfBuilding2><Build className='Witch'/><Skills><SkillSet id='1'><Skill active='true'><Gem nameSpec='Fireball' gemId='{fire}'/><Gem nameSpec='Arcane Surge Support' gemId='{support}'/></Skill></SkillSet></Skills></PathOfBuilding2>"
    );
    let pob = pob::parse(&xml, &pack).unwrap();
    let set = &pob.skill_sets[0];
    assert!(set.groups[0].enabled);
    for (kind, level, allowed) in [
        (GemKind::Skill, 2, false),
        (GemKind::Skill, 3, true),
        (GemKind::Skill, 21, false),
        (GemKind::Support, 1, false),
        (GemKind::Support, 4, false),
        (GemKind::Support, 5, true),
    ] {
        let cut = gem_cut::for_set(set, kind, &pack, &[], Some(level), true).unwrap();
        assert_eq!(!cut.groups.is_empty(), allowed, "{kind:?} {level}");
        assert_eq!(!cut.all_patterns.is_empty(), allowed);
        let all = gem_cut::for_set(set, kind, &pack, &[], Some(level), false).unwrap();
        assert_eq!(all.groups[0].gems.iter().any(|gem| gem.cuttable), allowed);
    }
}

#[test]
fn poe2_pack_needs_no_rewards_guide_or_vendor() {
    let t = poe2_pack();
    let pack = DataPack::load(t.path(), Game::Poe2).unwrap();
    assert_eq!(pack.meta.game, Game::Poe2);
    assert!(pack.quest_rewards.offers.is_empty());
    assert!(t.path().join("vendor").is_dir());
    assert!(pack.vendor.is_none());
}

#[test]
fn poe1_pack_still_requires_rewards_and_guide() {
    let t = copy_fixture();
    fs::remove_file(t.path().join("game/quest_rewards.json")).unwrap();
    assert_eq!(
        DataPack::load(t.path(), Game::Poe1).unwrap_err(),
        LoadError::Missing {
            file: t.path().join("game/quest_rewards.json")
        }
    );
    let t = copy_fixture();
    fs::remove_dir_all(t.path().join("guide")).unwrap();
    assert_eq!(
        DataPack::load(t.path(), Game::Poe1).unwrap_err(),
        LoadError::Missing {
            file: t.path().join("guide")
        }
    );
}

#[test]
fn regex_ko_loads_gem_ids_as_a_set() {
    let t = copy_fixture();
    set_manifest_files(t.path(), json!({}));
    fs::write(
        t.path().join("game/regex_ko.json"),
        r#"["Metadata/Items/Gems/SkillGemFireball","Metadata/Items/Gems/SkillGemFireball"]"#,
    )
    .unwrap();
    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    assert_eq!(
        pack.regex_ko,
        std::collections::BTreeSet::from([exile_core::ids::GemId::from(
            "Metadata/Items/Gems/SkillGemFireball"
        ),])
    );
}

#[test]
fn absent_regex_ko_keeps_old_pack_loadable() {
    let t = copy_fixture();
    set_manifest_files(t.path(), json!({}));
    let file = t.path().join("game/regex_ko.json");
    if file.exists() {
        fs::remove_file(file).unwrap();
    }
    assert!(
        DataPack::load(t.path(), Game::Poe1)
            .unwrap()
            .regex_ko
            .is_empty()
    );
}

#[test]
fn malformed_regex_ko_is_not_silently_ignored() {
    let t = copy_fixture();
    set_manifest_files(t.path(), json!({}));
    fs::write(t.path().join("game/regex_ko.json"), "{}").unwrap();
    assert!(
        matches!(DataPack::load(t.path(), Game::Poe1), Err(LoadError::Parse { file, .. })
        if file.ends_with("game/regex_ko.json"))
    );
}

#[test]
fn empty_korean_item_names_do_not_match() {
    let t = copy_fixture();
    set_pack_format(&t, 3);
    fs::write(
        t.path().join("game/items.json"),
        r#"{
            "bases": {
                "blank_ring": {
                    "en": "Blank Ring", "ko": "", "class": "Ring",
                    "armour": false, "evasion": false, "energy_shield": false
                }
            },
            "uniques": [{"en": "Blank Unique", "ko": ""}]
        }"#,
    )
    .unwrap();
    let pack = DataPack::load(t.path(), Game::Poe1).unwrap();
    let ring = "Ring".into();
    assert_eq!(pack.longest_base_in("견본", &ring), None);
    assert_eq!(pack.base_by_ko(""), None);
    assert_eq!(pack.unique_en(""), None);
}
