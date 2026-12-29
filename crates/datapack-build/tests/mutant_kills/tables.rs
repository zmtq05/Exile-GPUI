mod stat_text;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use datapack_build::exceptions::{Exceptions, ExtraMonster};
use datapack_build::tables::{self, TablesReport};
use exile_core::datapack::{Items, Names, QuestRewards};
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
    build_with(raw, &Exceptions::default())
}

fn build_with(raw: &Path, exceptions: &Exceptions) -> anyhow::Result<TablesReport> {
    let mut cfg = config();
    cfg.client_strings.push("ItemDisplayStringClass".into());
    tables::run(raw, &cfg, exceptions, &raw.join("out"))
}

fn output<T: serde::de::DeserializeOwned>(raw: &Path, file: &str) -> T {
    serde_json::from_slice(&fs::read(raw.join("out/game").join(file)).unwrap()).unwrap()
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
    let names: BTreeMap<String, String> = output(raw.path(), "passives.json");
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
    let items: Items = output(raw.path(), "items.json");
    let amulet = &items.bases["moonstone"];
    assert!(amulet.energy_shield);
    assert!(!amulet.armour);
    assert!(!amulet.evasion);
}

#[test]
fn campaign_area_ids_need_a_part_and_a_numeric_act_between_separators() {
    let raw = raw_tables();
    let invalid = ["3_1_side", "2x1_side", "1__side", "1_2side"];
    for lang in ["English", "Korean"] {
        edit(raw.path(), &format!("{lang}/WorldAreas"), |rows| {
            for id in invalid.into_iter().chain(["2_10_side"]) {
                rows.push(json!({
                    "_index": rows.len(), "Id": id, "Name": "Side", "Act": 10,
                    "AreaLevel": 67, "IsTown": false, "Bosses_MonsterVarietiesKeys": []
                }));
            }
        });
    }
    build(raw.path()).unwrap();
    let names: Names = output(raw.path(), "names.json");
    assert_eq!(names.areas[&"2_10_side".into()].act, 10);
    for id in invalid {
        assert!(!names.areas.contains_key(&id.into()), "{id}");
    }
}

#[test]
fn unrestricted_reward_row_opens_the_same_gem_to_all_classes() {
    let raw = raw_tables();
    for lang in ["English", "Korean"] {
        edit(raw.path(), &format!("{lang}/QuestRewards"), |rows| {
            rows.push(json!({
                "_index": rows.len(), "RewardOffer": 0, "Reward": 3, "Characters": []
            }));
        });
    }
    build(raw.path()).unwrap();
    let rewards: QuestRewards = output(raw.path(), "quest_rewards.json");
    let offer = &rewards.offers[&"a1q1".into()];
    let classes = |name: &str| {
        &offer
            .choices
            .iter()
            .find(|c| c.gem.as_str().ends_with(name))
            .unwrap()
            .classes
    };
    assert!(classes("SkillGemFreezingPulse").is_empty());
    assert_eq!(
        classes("SkillGemMagmaOrb"),
        &["Metadata/Characters/Int/Int".into()]
    );
}

#[test]
fn an_extra_monster_is_included_by_id_even_outside_area_boss_lists() {
    let raw = raw_tables();
    for (lang, name) in [("English", "Scout"), ("Korean", "정찰병")] {
        edit(raw.path(), &format!("{lang}/MonsterVarieties"), |rows| {
            rows.push(json!({"_index": rows.len(), "Id": "scout", "Name": name}));
        });
    }
    let exceptions = Exceptions {
        extra_monster: vec![ExtraMonster {
            monster: "scout".into(),
            reason: "Guide encounter".into(),
            checked_on: "2026-01-01".into(),
        }],
        ..Exceptions::default()
    };
    build_with(raw.path(), &exceptions).unwrap();
    let names: Names = output(raw.path(), "names.json");
    assert_eq!(names.monsters[&"scout".into()].ko, "정찰병");
}

#[test]
fn moving_a_whole_quest_keeps_the_target_choices_and_other_quests() {
    use datapack_build::exceptions::QuestRule;

    let raw = raw_tables();
    let exceptions = Exceptions {
        quest_rule: vec![QuestRule {
            quest: "a1q4".into(),
            gems: vec![],
            target_offer: Some("a1q4b".into()),
            skip: None,
            reason: "Consolidate rewards".into(),
            checked_on: "2026-01-01".into(),
        }],
        ..Exceptions::default()
    };
    build_with(raw.path(), &exceptions).unwrap();
    let rewards: QuestRewards = output(raw.path(), "quest_rewards.json");
    assert!(!rewards.offers.contains_key(&"a1q4".into()));
    let target = &rewards.offers[&"a1q4b".into()];
    assert_eq!(target.choices.len(), 4);
    for gem in [
        "SkillGemFrostBomb",
        "SkillGemSteelskin",
        "SkillGemFrostblink",
        "SkillGemDash",
    ] {
        assert!(
            target.choices.iter().any(|c| c.gem.as_str().ends_with(gem)),
            "{gem}"
        );
    }
    assert!(
        rewards.offers[&"a1q1".into()]
            .choices
            .iter()
            .any(|c| c.gem.as_str().ends_with("SkillGemSmite"))
    );
}

#[test]
fn poe2_exports_support_gems_hybrid_armour_and_untranslated_emotions() {
    use exile_core::datapack::{GemKind, Gems};
    use exile_core::game::Game;

    let raw = raw_tables();
    let root = raw.path();
    let mut cfg = config();
    cfg.game = Game::Poe2;
    cfg.client_strings.push("ItemDisplayStringClass".into());
    fs::write(
        root.join("extract-meta.json"),
        json!({"game":"poe2", "patch":cfg.patch}).to_string(),
    )
    .unwrap();

    let emotion = "Metadata/Items/Currency/DistilledEmotion1";
    let classes = [
        "Skill Gem",
        "Gloves",
        "StackableCurrency",
        "UncutSkillGemStackable",
        "UncutSupportGemStackable",
        "UncutReservationGemStackable",
    ];
    let bases = [
        ("fireball", 0, "Fireball", "화염구"),
        ("tempo", 0, "Arcane Tempo", "비전의 속도"),
        ("gauntlets", 1, "Scale Gauntlets", "비늘 건틀릿"),
        (emotion, 2, "Diluted Liquid Ire", ""),
        ("uncut", 3, "Uncut Skill Gem", "미가공 스킬 젬"),
        ("support", 4, "Uncut Support Gem", "미가공 보조 젬"),
        ("spirit", 5, "Uncut Spirit Gem", "미가공 정신력 젬"),
    ];
    for lang in ["English", "Korean"] {
        let korean = lang == "Korean";
        edit(root, &format!("{lang}/WorldAreas"), |rows| {
            let town = if korean {
                "클리어펠 야영지"
            } else {
                "Clearfell Encampment"
            };
            *rows = vec![json!({
                "_index": 0, "Id": "G1_town", "Name": town, "Act": 1, "IsTown": true
            })];
        });
        edit(root, &format!("{lang}/ItemClasses"), |rows| {
            *rows = classes
                .into_iter()
                .enumerate()
                .map(|(i, id)| json!({"_index": i, "Id": id, "Name": id}))
                .collect();
        });
        edit(root, &format!("{lang}/BaseItemTypes"), |rows| {
            *rows = bases
                .into_iter()
                .enumerate()
                .map(|(i, (id, class, en, ko))| {
                    let name = if korean { ko } else { en };
                    json!({"_index": i, "Id": id, "ItemClass": class, "Name": name})
                })
                .collect();
        });
    }
    edit(root, "English/SkillGems", |rows| {
        *rows = [0, 1]
            .into_iter()
            .map(|i| {
                json!({
                    "_index": i, "BaseItemType": i, "GemType": i, "IsVaalVariant": false,
                    "GemColour": 3, "MinLevelReq": 1, "IsSpiritGem": false
                })
            })
            .collect();
    });
    edit(root, "English/ArmourTypes", |rows| {
        rows.push(json!({
            "_index": 0, "BaseItemType": 2, "Armour": 6, "Evasion": 5, "EnergyShield": 0
        }));
    });
    for table in [
        "BlightCraftingRecipes",
        "Expedition2Runes",
        "Expedition2Recipes",
    ] {
        fs::write(root.join(format!("tables/English/{table}.json")), "[]").unwrap();
    }
    tables::run_poe2(root, &cfg, &root.join("out")).unwrap();

    let gems: Gems = output(root, "gems.json");
    let tempo = &gems[&"tempo".into()];
    assert!(tempo.support);
    assert_eq!(tempo.kind, Some(GemKind::Support));
    assert_eq!(gems[&"fireball".into()].kind, Some(GemKind::Skill));
    let items: Items = output(root, "items.json");
    let gloves = &items.bases["gauntlets"];
    assert!(gloves.armour && gloves.evasion && !gloves.energy_shield);
    assert_eq!(items.bases[emotion].ko, "Diluted Liquid Ire");
}

#[test]
fn a_unique_name_only_in_the_korean_wordlist_blocks_publication() {
    let raw = raw_tables();
    for (table, list, name) in [("English/Words", 2, ""), ("Korean/Words", 6, "견본 고유")] {
        edit(raw.path(), table, |rows| {
            rows.push(json!({
                "_index": 0, "Wordlist": list, "Text": "Test Unique", "Text2": name
            }));
        });
    }
    assert!(build(raw.path()).is_err());
    assert!(!raw.path().join("out/game/items.json").exists());

    edit(raw.path(), "English/Words", |rows| {
        rows[0]["Wordlist"] = json!(6)
    });
    build(raw.path()).unwrap();
    let items: Items = output(raw.path(), "items.json");
    assert_eq!(items.uniques[0].ko, "견본 고유");
}
