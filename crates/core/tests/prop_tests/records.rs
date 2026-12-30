use super::datapack::{archive, hash, inventory, members};
use super::harness::check;
use exile_core::anoints::AnointDatabase;
use exile_core::datapack::install::{InstallError, validate_archive};
use exile_core::datapack::{DataPack, Items, LoadError, Meta, Names};
use exile_core::game::Game;
use exile_core::rune_ninja::parse_index_state_leagues;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use zip::CompressionMethod;

#[test]
fn record_parsers_require_field_names_even_when_the_value_order_matches() {
    check(0x8f01, |rng| {
        let name = rng.poe_text(4);
        let display = rng.poe_text(5);
        let record = json!({"name":name, "displayName":display, "extra":true});
        let state = json!({"economyLeagues":[record],"unused":[]});
        let valid = parse_index_state_leagues(&state.to_string()).unwrap();
        assert_eq!(valid[0].name, name);
        assert_eq!(valid[0].display_name, display);
        let bad = if rng.below(2) == 0 {
            json!([[record]])
        } else {
            json!({"economyLeagues":[[name,display]]})
        };
        assert!(parse_index_state_leagues(&bad.to_string()).is_err());
    });
}

#[test]
fn missing_recipe_keys_cannot_be_recovered_from_array_positions() {
    for game in Game::ALL {
        for bad in [
            "[[],[]]",
            r#"{"amulets":[["name",[1,2,3],[]]],"rings":[]}"#,
            r#"{"amulets":[],"rings":[[null,[3,2],[]]]}"#,
            r#"{"amulets":[],"rings":[{"oils":[3,2]}]}"#,
            r#"{"amulets":[],"rings":[{"stats":[]}]}"#,
        ] {
            assert!(AnointDatabase::parse(game, bad).is_err(), "{bad}");
        }
        assert!(AnointDatabase::parse(game, r#"{"amulets":[],"rings":[]}"#).is_ok());
    }
}

#[test]
fn file_inventory_cannot_repeat_a_path_even_if_the_last_digest_matches() {
    let entries = members();
    let meta = inventory(&entries);
    let doc = serde_json::to_string(&meta).unwrap();
    for key in entries.keys() {
        let original = format!("\"{key}\":");
        let duplicate = format!("{original}\"sha256:{}\",{original}", "0".repeat(64));
        let bad = doc.replace(&original, &duplicate);
        assert_ne!(doc, bad);
        assert!(serde_json::from_str::<Meta>(&bad).is_err(), "{key}");
    }
}

fn write_members(dir: &Path, entries: &BTreeMap<&str, Vec<u8>>) {
    for (member, contents) in entries {
        let target = dir.join(member);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, contents).unwrap();
    }
}

#[test]
fn poe1_quest_rewards_require_an_offers_field_even_in_format_one() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir(tmp.path().join("guide")).unwrap();
    let file = "game/quest_rewards.json";
    for (ok, contents) in [
        (true, r#"{"offers":{}}"#),
        (false, "[{}]"),
        (false, "{}"),
        (
            true,
            r#"{"offers":{"one":{"quest":"q","npcs":[],"choices":[{"gem":"g","classes":[]}]}}}"#,
        ),
        (false, r#"{"offers":{"one":["q",[],[]]}}"#),
        (
            false,
            r#"{"offers":{"one":{"quest":"q","npcs":[],"choices":[["g",[]]]}}}"#,
        ),
    ] {
        let mut entries = members();
        entries.insert(file, contents.as_bytes().to_vec());
        let mut meta = inventory(&entries);
        meta.game = Game::Poe1;
        entries.insert("meta.json", serde_json::to_vec(&meta).unwrap());
        write_members(tmp.path(), &entries);
        let loaded = DataPack::load(tmp.path(), Game::Poe1);
        if ok {
            assert_eq!(loaded.unwrap().meta, meta);
        } else {
            assert!(
                matches!(loaded, Err(LoadError::Parse {file: path, ..}) if path.ends_with(file))
            );
        }
    }
}

#[test]
fn matching_hashes_do_not_make_incomplete_game_tables_valid() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("data.zip");
    let mut files = members();
    files.insert(
        "game/items.json",
        serde_json::to_vec(&Items::default()).unwrap(),
    );
    let names = serde_json::to_value(Names::default()).unwrap();
    let items = serde_json::to_value(Items::default()).unwrap();
    let mut unnamed = names.clone();
    unnamed["NPCs"]["one"] = json!(["First", "첫째"]);
    for (file, valid, positional) in [
        (
            "game/names.json",
            names,
            json!([{}, {}, {}, {}, {}, {}, {}, {}, {}]),
        ),
        ("game/items.json", items, json!([{}, []])),
        (
            "game/gems.json",
            json!({}),
            json!({"skill":[false,false,1]}),
        ),
    ] {
        let mut variants = vec![(true, valid.clone()), (false, positional)];
        if file == "game/names.json" {
            variants.push((false, unnamed.clone()));
        } else if file == "game/items.json" {
            variants.push((false, json!({"bases":{}, "uniques":[["First","첫째"]]})));
            variants.push((
                false,
                json!({"bases":{"one":["Base","갑옷","Armour",true,false,false]}, "uniques":[]}),
            ));
        }
        for field in valid.as_object().unwrap().keys() {
            let mut missing = valid.clone();
            missing.as_object_mut().unwrap().remove(field);
            variants.push((false, missing));
            let mut null = valid.clone();
            null[field] = Value::Null;
            variants.push((false, null));
        }
        for (ok, value) in variants {
            let mut entries = files.clone();
            entries.insert(file, serde_json::to_vec(&value).unwrap());
            let mut meta = inventory(&entries);
            meta.format_version = 3;
            let doc = serde_json::to_vec(&meta).unwrap();
            let digest = hash(&doc);
            entries.insert("meta.json", doc);
            write_members(tmp.path(), &entries);
            let loaded = DataPack::load(tmp.path(), Game::Poe2);
            fs::write(&path, archive(&entries, CompressionMethod::Stored)).unwrap();
            let archived = validate_archive(&path, &meta, &digest);
            if ok {
                assert_eq!(loaded.unwrap().meta, meta);
                assert_eq!(archived, Ok(()));
            } else {
                assert!(
                    matches!(loaded, Err(LoadError::Parse { file: ref path, .. }) if path.ends_with(file)),
                    "{file} {value}"
                );
                assert_eq!(archived, Err(InstallError::InvalidPack), "{file} {value}");
            }
        }
    }
}

#[test]
fn equivalent_escaped_name_ids_cannot_overwrite_one_another() {
    let doc = serde_json::to_string(&Names::default()).unwrap().replace(
        r#""NPCs":{}"#,
        r#""NPCs":{"x":{"en":"A","ko":"가"},"\u0078":{"en":"B","ko":"나"}}"#,
    );
    assert!(serde_json::from_str::<Names>(&doc).is_err());
}

#[test]
fn localized_name_tables_require_fields_for_each_row() {
    let empty = serde_json::to_value(Names::default()).unwrap();
    check(0x8f02, |rng| {
        let mut all = empty.clone();
        let key = rng.pick(&[
            "WorldAreas",
            "Quest",
            "NPCs",
            "BaseItemTypes",
            "ItemClasses",
            "Characters",
            "Ascendancy",
            "MonsterVarieties",
            "ClientStrings",
        ]);
        let en = rng.poe_text(3);
        let ko = rng.poe_text(4);
        let mut row = json!({"en":en,"ko":ko});
        let mut values = vec![json!(en), json!(ko)];
        if key == "WorldAreas" || key == "Quest" {
            row["act"] = json!(1);
            values.push(json!(1));
        }
        if key == "WorldAreas" {
            row["is_town"] = json!(false);
            values.push(json!(false));
        }
        if key == "Ascendancy" {
            row["character"] = json!("class");
            values.push(json!("class"));
        }
        all[key]["id"] = row;
        let parsed: Names = serde_json::from_value(all.clone()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), all);
        all[key]["id"] = Value::Array(values);
        assert!(serde_json::from_value::<Names>(all).is_err(), "{key}");
    });
}
