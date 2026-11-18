use std::fs;
use std::path::{Path, PathBuf};

use exile_core::datapack::{
    Classes, DataPack, LoadError, Lookup, NameIndex, Table, VendorReward, is_hideout,
};
use exile_core::ids::AreaId;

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

#[test]
fn lookup_by_name() {
    let pack = DataPack::load(&fixture()).unwrap();
    let idx = NameIndex::build(&pack.names);
    assert_eq!(
        idx.lookup_ko(Table::Areas, "라이온아이 초소"),
        Lookup::One("1_1_town".into())
    );
    match idx.lookup_ko(Table::Gems, "위상 질주") {
        Lookup::Many(ids) => {
            assert_eq!(ids.len(), 2);
            assert!(ids.windows(2).all(|w| w[0] < w[1]));
        }
        other => panic!("Many가 아님: {other:?}"),
    }
    assert_eq!(
        idx.lookup_en(Table::Characters, "Witch"),
        Lookup::One("Metadata/Characters/Int/Int".into())
    );
    assert_eq!(
        idx.lookup_ko(Table::Gems, "화염구"),
        Lookup::One("Metadata/Items/Gems/SkillGemFireball".into())
    );
    assert_eq!(idx.lookup_ko(Table::Gems, "없는 이름"), Lookup::None);
}

#[test]
fn newer_format_refused() {
    let t = Temp::new("newer_format_refused");
    let f = t.0.join("meta.json");
    let text = fs::read_to_string(&f).unwrap();
    fs::write(
        &f,
        text.replace("\"format_version\": 1", "\"format_version\": 2"),
    )
    .unwrap();
    assert_eq!(
        DataPack::load(&t.0).unwrap_err(),
        LoadError::NewerFormat {
            found: 2,
            supported: 1
        }
    );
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
    check(
        "game/gems.json",
        serde_json::to_string_pretty(&pack.gems).unwrap(),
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
