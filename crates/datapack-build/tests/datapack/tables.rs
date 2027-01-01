use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use datapack_build::config::{self, BuildConfig};
use datapack_build::exceptions::{self, Exceptions, QuestRule};
use datapack_build::tables;
use exile_core::anoints::{AnointDatabase, AnointRecipe, RECIPES_FILE};
use exile_core::datapack::{Gems, Items, Names, QuestRewards};
use exile_core::game::Game;
use exile_core::ids::{AreaId, AscendancyId, ClassId, GemId, MonsterId, NpcId, OfferId, QuestId};
use exile_core::stash_ninja::{Layout, english_name, local_name};
use serde_json::{Value, json};

const WITCH: &str = "Metadata/Characters/Int/Int";
const POE2_WITCH: &str = "Metadata/Characters/Int/IntFour";
const GEMS: &str = "Metadata/Items/Gems/";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/raw-mini")
}

fn cfg() -> BuildConfig {
    BuildConfig {
        game: exile_core::game::Game::Poe1,
        patch: "3.29.3.4".into(),
        tree_leagues: 0,
        tree_legacy_leagues: 0,
        exile_leveling_commit: String::new(),
        client_strings: vec![
            "ItemDisplayStringClass".into(),
            "ItemDisplayStringRarity".into(),
        ],
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("datapack-build-tables")
        .join(name)
        // Wine은 `/`를 재분석 지점으로 알려 준다. `components`가 구분자를 `\`로 바꾼다.
        .components()
        .collect::<PathBuf>();
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn read<T: serde::de::DeserializeOwned>(path: PathBuf) -> T {
    serde_json::from_str(&fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}")))
        .unwrap_or_else(|e| panic!("{path:?}: {e}"))
}

fn rule(quest: &str, gems: &[&str], target: Option<&str>, skip: Option<bool>) -> QuestRule {
    QuestRule {
        quest: QuestId::from(quest),
        gems: gems.iter().map(|g| GemId(format!("{GEMS}{g}"))).collect(),
        target_offer: target.map(OfferId::from),
        skip,
        reason: "시험".into(),
        checked_on: "2026-11-09".into(),
    }
}

#[test]
fn extra_area_includes_raw_area_and_checks_exceptions() {
    let ex: Exceptions = toml::from_str("[[extra_area]]\narea = \"PersonalHideout\"\nreason = \"시험\"\nchecked_on = \"2026-11-09\"\n").unwrap();
    let out = scratch("extra_area");
    tables::run(&fixture(), &cfg(), &ex, &out).unwrap();
    let names: Names = read(out.join("game/names.json"));
    let area = &names.areas[&AreaId::from("PersonalHideout")];
    assert_eq!(
        (
            area.ko.as_str(),
            area.en.as_str(),
            area.act,
            area.is_town,
            area.level
        ),
        ("은신처", "Your Hideout", 1, false, None)
    );
    let mut invalid = ex.clone();
    invalid.extra_area.push(ex.extra_area[0].clone());
    assert!(tables::run(&fixture(), &cfg(), &invalid, &scratch("extra_area_dup")).is_err());
    invalid.extra_area.truncate(1);
    invalid.extra_area[0].area = "missing".into();
    let err =
        tables::run(&fixture(), &cfg(), &invalid, &scratch("extra_area_missing")).unwrap_err();
    assert!(format!("{err:#}").contains("missing"));
}

fn poe2_fixture(test: &str) -> (PathBuf, BuildConfig) {
    let raw = scratch(test);
    let cfg = BuildConfig {
        game: Game::Poe2,
        patch: "1.0.0.1".into(),
        client_strings: vec!["ItemDisplayStringClass".into()],
        ..cfg()
    };
    fs::write(
        raw.join("extract-meta.json"),
        json!({"game":"poe2", "patch":cfg.patch}).to_string(),
    )
    .unwrap();

    let ranger = "Metadata/Characters/Dex/DexFour";
    for (
        lang,
        [
            town,
            gem,
            support_gem,
            item_class,
            label,
            ranger_name,
            witch_name,
            infernalist,
            uncut_skill,
            uncut_support,
            uncut_spirit,
        ],
    ) in [
        (
            "English",
            [
                "Clearfell Encampment",
                "Fireball",
                "Arcane Tempo",
                "Skill Gem",
                "Item Class",
                "Ranger",
                "Witch",
                "Infernalist",
                "Uncut Skill Gem",
                "Uncut Support Gem",
                "Uncut Spirit Gem",
            ],
        ),
        (
            "Korean",
            [
                "클리어펠 야영지",
                "화염구",
                "비전의 속도",
                "스킬 젬",
                "아이템 종류",
                "레인저",
                "위치",
                "인퍼널리스트",
                "미가공 스킬 젬",
                "미가공 보조 젬",
                "미가공 정신력 젬",
            ],
        ),
    ] {
        let dir = raw.join("tables").join(lang);
        fs::create_dir_all(&dir).unwrap();
        let korean = lang == "Korean";
        let (npc, monster, quest) = if korean {
            ("렌리", "썩은 무리의 베이라", "망각의 끝자락")
        } else {
            ("Renly", "Beira of the Rotten Pack", "The Edge of Oblivion")
        };
        for (table, rows) in [
            (
                "NPCs",
                json!([{"_index":0, "Id":"Metadata/NPC/Four_Act1/Renly", "Name":npc}]),
            ),
            (
                "MonsterVarieties",
                json!([{"_index":0, "Id":"Metadata/Monsters/Hags/UrchinHagBoss", "Name":monster}]),
            ),
            (
                "Quest",
                json!([{"_index":0, "Id":"A6Beast", "Act":6, "Name":quest}]),
            ),
            (
                "WorldAreas",
                json!([
                    {"_index":0, "Id":"G1_town", "Name":town, "Act":1, "IsTown":true, "AreaLevel":0},
                    {"_index":1, "Id":"G1_other_town", "Name":"Other Town", "Act":1, "IsTown":true},
                    {"_index":2, "Id":"G2_field", "Name":"Field", "Act":2, "IsTown":false, "AreaLevel":15},
                ]),
            ),
            (
                "BaseItemTypes",
                json!([
                    {"_index":0, "Id":format!("{GEMS}SkillGemFireball"), "Name":gem, "ItemClass":0},
                    {"_index":1, "Id":format!("{GEMS}SupportGemArcaneTempo"), "Name":support_gem, "ItemClass":0},
                    {"_index":2, "Id":"Metadata/Items/Armours/Gloves/FourGlovesStr1", "Name":if korean {"뭉툭한 장갑"} else {"Stocky Mitts"}, "ItemClass":1},
                    {"_index":3, "Id":"Metadata/Items/Armours/Gloves/FourGlovesDex1", "Name":if korean {"뭉툭한 장갑"} else {"Suede Bracers"}, "ItemClass":1},
                    {"_index":4, "Id":"Metadata/Items/Armours/Gloves/FourGlovesInt1", "Name":if korean {"비단 장갑"} else {"Silk Gloves"}, "ItemClass":1},
                    {"_index":5, "Id":"Metadata/Items/SoulCores/RuneEnhance", "Name":if korean {"철 룬"} else {"Iron Rune"}, "ItemClass":2},
                    {"_index":6, "Id":"Metadata/Items/Currency/CurrencyAddModToRare", "Name":if korean {"엑잘티드 오브"} else {"Exalted Orb"}, "ItemClass":3},
                    {"_index":7, "Id":format!("{GEMS}UncutSkillGem"), "Name":uncut_skill, "ItemClass":4},
                    {"_index":8, "Id":format!("{GEMS}UncutSupportGem"), "Name":uncut_support, "ItemClass":5},
                    {"_index":9, "Id":format!("{GEMS}UncutSpiritGem"), "Name":uncut_spirit, "ItemClass":6},
                ]),
            ),
            (
                "ItemClasses",
                json!([
                    {"_index":0, "Id":"Skill Gem", "Name":item_class},
                    {"_index":1, "Id":"Gloves", "Name":if korean {"장갑"} else {"Gloves"}},
                    {"_index":2, "Id":"SoulCore", "Name":if korean {"증강물"} else {"Augment"}},
                    {"_index":3, "Id":"Currency", "Name":if korean {"화폐"} else {"Currency"}},
                    {"_index":4, "Id":"UncutSkillGemStackable", "Name":uncut_skill},
                    {"_index":5, "Id":"UncutSupportGemStackable", "Name":uncut_support},
                    {"_index":6, "Id":"UncutReservationGemStackable", "Name":uncut_spirit},
                ]),
            ),
            (
                "ArmourTypes",
                json!([
                    {"_index":0, "BaseItemType":2, "Armour":12, "Evasion":0, "EnergyShield":0},
                    {"_index":1, "BaseItemType":4, "Armour":0, "Evasion":0, "EnergyShield":15},
                ]),
            ),
            (
                "Words",
                json!([
                    {"_index":0, "Wordlist":6, "Text":"Painter's Servant", "Text2":if korean {"화가의 하인"} else {"Painter's Servant"}},
                    {"_index":1, "Wordlist":2, "Text":"Shining", "Text2":if korean {"빛나는"} else {"Shining"}},
                    {"_index":2, "Wordlist":6, "Text":"[DNT] Astral Arbiter", "Text2":"[DNT] Astral Arbiter"},
                    {"_index":3, "Wordlist":6, "Text":"Highborn Lowlander", "Text2":if korean {"[DNT] Highborn Lowlander"} else {"Highborn Lowlander"}},
                    {"_index":4, "Wordlist":6, "Text":"[UNUSED Magnetic Ward", "Text2":"[UNUSED] Magnetic Ward"},
                    {"_index":5, "Wordlist":6, "Text":"NameGoesHere", "Text2":"NameGoesHere"},
                    {"_index":6, "Wordlist":6, "Text":" DO NOT USE", "Text2":if korean {" 사용 안 함"} else {" DO NOT USE"}},
                ]),
            ),
            (
                "SkillGems",
                json!([{
                    "_index":0, "BaseItemType":0, "IsVaalVariant":false, "GemType":0,
                    "GemColour":3, "MinLevelReq":1, "IsSpiritGem":false,
                }, {
                    "_index":1, "BaseItemType":1, "IsVaalVariant":false, "GemType":1,
                    "GemColour":3, "MinLevelReq":1, "IsSpiritGem":false,
                }]),
            ),
            (
                "ClientStrings",
                json!([{"_index":0, "Id":"ItemDisplayStringClass", "Text":label}]),
            ),
            (
                "Characters",
                json!([
                    {"_index":0, "Id":ranger, "Name":ranger_name},
                    {"_index":1, "Id":POE2_WITCH, "Name":witch_name},
                ]),
            ),
            (
                "Ascendancy",
                json!([{"_index":0, "Id":"Witch1", "Name":infernalist, "Character":1}]),
            ),
            ("PassiveSkills", json!([])),
            ("Stats", json!([])),
            ("BlightCraftingItems", json!([])),
            ("BlightCraftingRecipes", json!([])),
            ("BlightCraftingResults", json!([])),
            ("Expedition2Runes", json!([])),
            ("Expedition2Recipes", json!([])),
        ] {
            fs::write(dir.join(format!("{table}.json")), rows.to_string()).unwrap();
        }
    }
    let descriptions = raw.join("tables/StatDescriptions");
    fs::create_dir_all(&descriptions).unwrap();
    for file in ["passive_skill_stat_descriptions", "stat_descriptions"] {
        fs::write(descriptions.join(format!("{file}.csd")), "").unwrap();
    }
    (raw, cfg)
}

#[test]
fn poe2_tables_keep_engraving_tiers_separate_from_required_levels() {
    let (raw, cfg) = poe2_fixture("poe2_gem_tiers");
    let skills = raw.join("tables/English/SkillGems.json");
    let mut rows: Value = read(skills.clone());
    rows[0]["Tier"] = json!(3);
    rows[0]["MinLevelReq"] = json!(7);
    rows[1]["Tier"] = json!(0);
    fs::write(skills, rows.to_string()).unwrap();
    let out = raw.join("output");
    tables::run_poe2(&raw, &cfg, &out).unwrap();
    let tiers: Value = read(out.join("game/gem_tiers.json"));
    assert_eq!(tiers[format!("{GEMS}SkillGemFireball")], 3);
    assert_eq!(tiers[format!("{GEMS}SupportGemArcaneTempo")], 0);
    let gems: Value = read(out.join("game/gems.json"));
    assert_eq!(gems[format!("{GEMS}SkillGemFireball")]["required_level"], 7);
}

#[test]
fn poe2_tables_export_localized_names_and_keep_ascendancy_owners() {
    let (raw, cfg) = poe2_fixture("poe2_class_names");
    let witch = ClassId::from(POE2_WITCH);
    let out = raw.join("output");
    let report = tables::run_poe2(&raw, &cfg, &out).unwrap();
    let names: Names = read(out.join("game/names.json"));
    let npc = &names.npcs[&NpcId::from("Metadata/NPC/Four_Act1/Renly")];
    let boss = &names.monsters[&MonsterId::from("Metadata/Monsters/Hags/UrchinHagBoss")];
    let quest = &names.quests[&QuestId::from("A6Beast")];
    assert_eq!(npc.ko, "렌리");
    assert_eq!(boss.ko, "썩은 무리의 베이라");
    assert_eq!((quest.ko.as_str(), quest.act), ("망각의 끝자락", 6));
    let class = &names.characters[&witch];
    assert_eq!((class.en.as_str(), class.ko.as_str()), ("Witch", "위치"));
    let level = |id: &str| names.areas[&AreaId::from(id)].level;
    assert_eq!(
        [level("G1_town"), level("G1_other_town"), level("G2_field")],
        [None, None, Some(15)]
    );
    let ascendancy = &names.ascendancies[&AscendancyId::from("Witch1")];
    assert_eq!(
        (
            ascendancy.en.as_str(),
            ascendancy.ko.as_str(),
            &ascendancy.character,
        ),
        ("Infernalist", "인퍼널리스트", &witch),
    );
    assert_eq!(
        report.areas_by_act,
        BTreeMap::from([
            (
                1,
                tables::ActAreas {
                    areas: 2,
                    towns: vec![AreaId::from("G1_other_town"), AreaId::from("G1_town")],
                },
            ),
            (
                2,
                tables::ActAreas {
                    areas: 1,
                    towns: Vec::new(),
                },
            ),
        ])
    );
    assert_eq!(report.gem_types, BTreeMap::from([(0, 1), (1, 1)]));
    let display = report.to_string();
    assert!(display.contains(
        "막별 지역 수:\n  1막: 2곳 (마을: G1_other_town, G1_town)\n  2막: 1곳 (마을 없음)\n"
    ));
    assert!(display.contains("SkillGems GemType별 행 수:\n  0: 1\n  1: 1\n"));
}

#[test]
fn poe2_tables_export_menu_bases_with_defences_and_unique_names() {
    let (raw, cfg) = poe2_fixture("poe2_menu_bases");
    let out = raw.join("output");
    let report = tables::run_poe2(&raw, &cfg, &out).unwrap();
    let items: Items = read(out.join("game/items.json"));
    let gloves = &items.bases["Metadata/Items/Armours/Gloves/FourGlovesInt1"];
    assert_eq!(
        (
            gloves.en.as_str(),
            gloves.ko.as_str(),
            gloves.class.as_str()
        ),
        ("Silk Gloves", "비단 장갑", "Gloves")
    );
    assert_eq!(
        (gloves.armour, gloves.evasion, gloves.energy_shield),
        (false, false, true)
    );
    let rune = &items.bases["Metadata/Items/SoulCores/RuneEnhance"];
    assert_eq!(
        (rune.en.as_str(), rune.class.as_str()),
        ("Iron Rune", "SoulCore")
    );
    for id in [
        "Metadata/Items/Armours/Gloves/FourGlovesStr1",
        "Metadata/Items/Armours/Gloves/FourGlovesDex1",
        "Metadata/Items/Currency/CurrencyAddModToRare",
    ] {
        assert!(!items.bases.contains_key(id), "{id}");
    }
    assert_eq!(
        items.uniques,
        [exile_core::datapack::NameEntry {
            en: "Painter's Servant".into(),
            ko: "화가의 하인".into(),
        }]
    );
    assert_eq!(report.rows["items.uniques"], 1);
    assert!(
        report
            .item_name_warnings
            .iter()
            .any(|w| w.contains("뭉툭한 장갑") && w.contains("Suede Bracers")),
        "{:?}",
        report.item_name_warnings
    );
}

#[test]
fn poe2_menu_bases_ignore_ascii_case_in_class_names() {
    let (raw, cfg) = poe2_fixture("poe2_menu_class_case");
    let classes = raw.join("tables/English/ItemClasses.json");
    rename_item_row(classes.clone(), 1, "gloves");
    rename_item_row(classes, 2, "aUgMeNt");
    let out = raw.join("output");
    tables::run_poe2(&raw, &cfg, &out).unwrap();
    let items: Items = read(out.join("game/items.json"));
    for (id, class) in [
        ("Metadata/Items/Armours/Gloves/FourGlovesInt1", "Gloves"),
        ("Metadata/Items/SoulCores/RuneEnhance", "SoulCore"),
    ] {
        assert_eq!(items.bases[id].class.as_str(), class);
    }
}

#[test]
fn poe2_tables_name_every_class_with_exchange_prices() {
    let (raw, cfg) = poe2_fixture("poe2_priced_classes");
    let classes = [
        "Omen",
        "VaultKey",
        "MapFragment",
        "PinnacleKeyStackable",
        "ExpeditionLogbook",
        "Expedition2Logbooks",
        "AtlasCurrency",
        "IncubatorStackable",
        "QuestItem",
    ];
    for (lang, breachstone) in [("English", "Breachstone"), ("Korean", "균열석")] {
        let dir = raw.join("tables").join(lang);
        let class_path = dir.join("ItemClasses.json");
        let base_path = dir.join("BaseItemTypes.json");
        let mut class_rows: Vec<serde_json::Value> = read(class_path.clone());
        let mut base_rows: Vec<serde_json::Value> = read(base_path.clone());
        for id in classes {
            let class = class_rows.len();
            class_rows.push(json!({"_index": class, "Id": id, "Name": format!("{lang} {id}")}));
            let name = if id == "QuestItem" && lang == "Korean" {
                breachstone.to_owned()
            } else {
                format!("{lang} {id} item")
            };
            base_rows.push(json!({
                "_index": base_rows.len(), "Id": format!("Metadata/Items/Priced/{id}"),
                "Name": name, "ItemClass": class
            }));
        }
        let class = class_rows.len();
        class_rows.push(json!({"_index": class, "Id": "Breachstone", "Name": breachstone}));
        base_rows.push(json!({
            "_index": base_rows.len(), "Id": "Metadata/Items/Currency/CurrencyBreachFragment",
            "Name": breachstone, "ItemClass": class
        }));
        fs::write(class_path, json!(class_rows).to_string()).unwrap();
        fs::write(base_path, json!(base_rows).to_string()).unwrap();
    }
    let out = raw.join("output");
    tables::run_poe2(&raw, &cfg, &out).unwrap();
    let items: Items = read(out.join("game/items.json"));
    let mini = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../core/tests/fixtures/datapack-mini"
    );
    let mut pack =
        exile_core::datapack::DataPack::load(Path::new(mini), exile_core::game::Game::Poe1)
            .unwrap();
    pack.items = items.clone();
    let english = english_name(&pack, "균열석");
    assert_eq!(english, "Breachstone");
    assert!(Layout::poe2().has_item(english));
    assert_eq!(local_name(&pack, "breachstone"), "균열석");
    for id in classes {
        let base = items.bases.get(&format!("Metadata/Items/Priced/{id}"));
        if id == "QuestItem" {
            assert!(base.is_none(), "퀘스트 아이템은 거래소에 없다");
        } else {
            let base = base.unwrap_or_else(|| panic!("{id}"));
            assert_eq!(
                (base.en.clone(), base.ko.clone(), base.class.as_str()),
                (
                    format!("English {id} item"),
                    format!("Korean {id} item"),
                    id
                )
            );
        }
    }
}

/// 룬만 보고 보상을 정할 수 없는 조합은 팩에 넣지 않는다.
#[test]
fn poe2_tables_keep_only_rune_recipes_with_one_reward() {
    use exile_core::rune_ninja::{RUNESHAPES_FILE, Runeshape};
    let (raw, cfg) = poe2_fixture("poe2_runeshapes");
    let mut first = 0;
    for (lang, names) in [
        (
            "English",
            ["Iron Rune", "Stone Rune", "Salvaging", "Disintegration"],
        ),
        ("Korean", ["철 룬", "돌 룬", "분해", "분해"]),
    ] {
        let path = raw.join(format!("tables/{lang}/BaseItemTypes.json"));
        let mut rows: Vec<Value> = read(path.clone());
        first = rows.len();
        for name in names {
            let index = rows.len();
            rows.push(json!({
                "_index": index, "Id": format!("Metadata/Items/Rune{index}"), "Name": name, "ItemClass": 0
            }));
        }
        fs::write(path, json!(rows).to_string()).unwrap();
    }
    let recipe = |runes: &[usize], reward: Option<usize>, count: u32| {
        let reward = reward.map(|reward| first + reward);
        json!({"Runes": runes, "Reward": reward, "RewardCount": count})
    };
    let mut recipes = [
        recipe(&[0, 1], Some(0), 3),
        // 순서가 다르면 다른 조합이고, 같은 조합이 두 번 있는 것은 괜찮다.
        recipe(&[1, 0], Some(1), 1),
        recipe(&[1, 0], Some(1), 1),
        // 보상이나 수량이 갈리거나, 이름 없는 보상도 나온다.
        recipe(&[0, 0], Some(0), 1),
        recipe(&[0, 0], Some(1), 1),
        recipe(&[1, 1], Some(0), 1),
        recipe(&[1, 1], Some(0), 2),
        recipe(&[0, 0, 0], Some(0), 1),
        recipe(&[0, 0, 0], None, 1),
        recipe(&[1, 1, 1], None, 1),
        recipe(&[0, 1, 1], Some(2), 1),
    ];
    for (i, row) in recipes.iter_mut().enumerate() {
        row["_index"] = json!(i);
    }
    let dir = raw.join("tables/English");
    let runes = json!([{"_index": 0, "Id": "Fire"}, {"_index": 1, "Id": "Moon"}]);
    fs::write(dir.join("Expedition2Runes.json"), runes.to_string()).unwrap();
    fs::write(
        dir.join("Expedition2Recipes.json"),
        json!(recipes).to_string(),
    )
    .unwrap();
    let out = raw.join("output");
    tables::run_poe2(&raw, &cfg, &out).unwrap();
    let shapes: Vec<Runeshape> = read(out.join(RUNESHAPES_FILE));
    let shapes: Vec<_> = shapes
        .iter()
        .map(|s| (s.runes.join(" "), s.count, s.reward.as_str()))
        .collect();
    assert_eq!(
        shapes,
        [
            ("Fire Moon".into(), 3, "철 룬"),
            // 한국어 이름이 같은 두 아이템은 영어 이름으로 구분한다.
            ("Fire Moon Moon".into(), 1, "Salvaging"),
            ("Moon Fire".into(), 1, "돌 룬"),
        ]
    );
}

#[test]
fn poe2_tables_reject_missing_uncut_gem_base() {
    let (raw, cfg) = poe2_fixture("poe2_missing_uncut_base");
    let out = raw.join("output");
    let missing_class = "UncutReservationGemStackable";
    let expected = format!("ItemClasses {missing_class}: 미가공 젬 베이스가 없습니다");
    for (table, id) in [
        ("BaseItemTypes", format!("{GEMS}UncutSpiritGem")),
        ("ItemClasses", missing_class.to_owned()),
    ] {
        for lang in ["English", "Korean"] {
            let path = raw.join(format!("tables/{lang}/{table}.json"));
            let mut rows: Vec<Value> = read(path.clone());
            assert_eq!(rows.pop().unwrap()["Id"], id);
            fs::write(path, serde_json::to_vec(&rows).unwrap()).unwrap();
        }
        let err = tables::run_poe2(&raw, &cfg, &out).unwrap_err();
        let message = format!("{err:#}");
        assert!(message.contains(&expected), "{message}");
        assert!(!out.join("game/names.json").exists());
    }
}

#[test]
fn builds_mini_tables() {
    let out = scratch("builds_mini");
    let report = tables::run(&fixture(), &cfg(), &Exceptions::default(), &out).unwrap();

    let names: Names = read(out.join("game/names.json"));
    assert_eq!(names.areas[&AreaId::from("1_1_town")].ko, "라이온아이 초소");
    assert!(names.areas[&AreaId::from("1_1_town")].is_town);
    let level = |id: &str| names.areas[&AreaId::from(id)].level;
    assert_eq!(
        [level("1_1_1"), level("1_1_town"), level("1_2_town")],
        [Some(1), Some(13), Some(23)]
    );
    assert_eq!(
        names.client_strings["ItemDisplayStringClass"].ko,
        "아이템 종류"
    );
    assert!(
        names
            .areas
            .keys()
            .all(|a| !a.as_str().contains("Hideout") && a.as_str() != "NULL")
    );
    assert_eq!(names.quests.len(), 5);
    assert!(
        !names
            .gems
            .contains_key(&GemId::from("Metadata/Items/Gems/SkillGemDashRoyale"))
    );
    assert_eq!(
        names.gems[&GemId::from("Metadata/Items/Gems/SkillGemFireball")].ko,
        "화염구"
    );
    assert!(names.item_classes.contains_key(&"Active Skill Gem".into()));
    assert!(names.item_classes.values().all(|c| !c.ko.is_empty()));
    assert_eq!(names.characters.len(), 7);
    assert_eq!(names.ascendancies.len(), 3);

    let rewards: QuestRewards = read(out.join("game/quest_rewards.json"));
    let a1q1 = &rewards.offers[&OfferId::from("a1q1")];
    assert_eq!(a1q1.quest, QuestId::from("a1q1"));
    assert_eq!(a1q1.npcs.len(), 1);
    assert!(a1q1.npcs[0].as_str().ends_with("Tarkleigh"));
    assert!(
        a1q1.choices
            .iter()
            .any(|c| c.classes.contains(&ClassId::from(WITCH)))
    );
    assert!(a1q1.choices.iter().all(|c| names.gems.contains_key(&c.gem)));
    assert_eq!(rewards.offers[&OfferId::from("a1q2b")].npcs.len(), 1);
    assert!(!rewards.offers.contains_key(&OfferId::from("a1q5")));

    let gems: Gems = read(out.join("game/gems.json"));
    assert_eq!(gems.len(), names.gems.len());
    let fireball = &gems[&GemId::from("Metadata/Items/Gems/SkillGemFireball")];
    assert!(!fireball.support && !fireball.vaal);
    assert_eq!(fireball.required_level, 1);
    let frostblink = &gems[&GemId::from("Metadata/Items/Gems/SkillGemFrostblink")];
    assert_eq!(frostblink.required_level, 4);
    assert!(gems.values().any(|g| g.support));
    assert!(gems.values().any(|g| g.vaal));

    let bosses: BTreeMap<AreaId, Vec<MonsterId>> = read(out.join("build-cache/area_bosses.json"));
    assert_eq!(bosses.len(), names.areas.len());
    assert!(
        bosses
            .values()
            .flatten()
            .all(|m| names.monsters.contains_key(m))
    );
    assert!(bosses.values().any(|b| !b.is_empty()));

    assert_eq!(report.rows["WorldAreas"], names.areas.len());
    assert_eq!(
        report
            .areas_by_act
            .values()
            .map(|summary| summary.areas)
            .sum::<usize>(),
        names.areas.len()
    );
    assert!(report.gem_types.is_empty());
    assert!(!report.to_string().contains("SkillGems GemType별 행 수:"));
    assert_eq!(report.rows["BaseItemTypes"], names.gems.len());
    assert_eq!(report.rows["QuestRewards"], rewards.offers.len());
    assert_eq!(report.rows["items.bases"], 18);
    assert_eq!(report.rows["items.uniques"], 0);

    let passives: BTreeMap<String, String> = read(out.join("game/passives.json"));
    assert_eq!(
        passives,
        BTreeMap::from([
            ("Acrimony".to_owned(), "신랄함".to_owned()),
            ("Adamant".to_owned(), "견고함".to_owned()),
        ])
    );
    assert_eq!(report.rows["PassiveSkills"], 2);

    let anoints: AnointDatabase = read(out.join(RECIPES_FILE));
    let recipe = |name: Option<&str>, oils: &[u8], stats: &[&str]| AnointRecipe {
        name: name.map(str::to_owned),
        oils: oils.to_vec(),
        stats: stats.iter().map(|&stat| stat.to_owned()).collect(),
    };
    assert_eq!(
        anoints,
        AnointDatabase {
            amulets: vec![recipe(
                Some("Acrimony"),
                &[1, 10, 14],
                &["지속 피해 배율 +15%", "공격 속도 5% 감소"],
            )],
            rings: vec![recipe(
                None,
                &[1, 10],
                &["Chilling Towers deal 25% increased Damage"],
            )],
        }
    );
    assert_eq!(report.rows["anoints"], 2);
    assert!(
        report.english_fallback.contains(
            &"StatDescriptions chilling_tower_damage_+%: Chilling Towers deal 25% increased Damage"
                .to_owned()
        )
    );
}

fn assert_missing_column_rejected(lang: &str, table: &str, column: &str, output: &str) {
    let raw = scratch(&format!("missing-{lang}-{column}"));
    copy_dir(&fixture(), &raw);
    let path = raw.join(format!("tables/{lang}/{table}.json"));
    let mut rows: Vec<Value> = read(path.clone());
    for row in &mut rows {
        let value = row.as_object_mut().unwrap().remove(column).unwrap();
        row["Renamed"] = value;
    }
    fs::write(path, serde_json::to_vec(&rows).unwrap()).unwrap();

    let out = raw.join("output");
    let error = tables::run(&raw, &cfg(), &Exceptions::default(), &out).unwrap_err();
    assert!(
        error.to_string().contains(table) && error.root_cause().to_string().contains(column),
        "{error:#}"
    );
    assert!(!out.join(output).exists());
}

#[test]
fn anoints_reject_missing_result_columns() {
    for column in ["PassiveSkill", "Mod"] {
        assert_missing_column_rejected("English", "BlightCraftingResults", column, RECIPES_FILE);
    }
}

#[test]
fn gem_required_level_uses_id_even_when_names_match() {
    let raw = scratch("unknown_gem_level");
    copy_dir(&fixture(), &raw);
    let unknown = "Metadata/Items/Gems/SkillGemUnknown";
    for lang in ["English", "Korean"] {
        let path = raw.join(format!("tables/{lang}/BaseItemTypes.json"));
        let mut rows: Vec<Value> = read(path.clone());
        let row = rows
            .iter_mut()
            .find(|row| row["Id"] == "Metadata/Items/Gems/SkillGemNewPhaseRun")
            .unwrap();
        row["Id"] = json!(unknown);
        row["DropLevel"] = json!(28);
        fs::write(path, serde_json::to_vec(&rows).unwrap()).unwrap();
    }
    let out = raw.join("output");
    tables::run(&raw, &cfg(), &Exceptions::default(), &out).unwrap();
    let gems: Gems = read(out.join("game/gems.json"));
    assert_eq!(gems[&GemId::from(unknown)].required_level, 28);
    let phase_run = &gems[&GemId::from("Metadata/Items/Gems/SkillGemPhaseRun")];
    assert_eq!(phase_run.required_level, 34);
}

fn build_item_fixture(
    test: &str,
    bases: &[(&str, &str, &str)],
    words: &[(u32, &str, &str)],
) -> (Value, String) {
    let dir = scratch(test);
    let raw = dir.join("raw");
    let out = dir.join("out");
    copy_dir(&fixture(), &raw);
    for lang in ["English", "Korean"] {
        let korean = lang == "Korean";
        let tables = raw.join("tables").join(lang);
        let base_path = tables.join("BaseItemTypes.json");
        let mut rows: Vec<Value> = read(base_path.clone());
        let first = rows.len();
        for (offset, (id, en, ko)) in bases.iter().enumerate() {
            let index = if korean {
                bases.len() - 1 - offset
            } else {
                offset
            };
            rows.push(json!({
                "_index": first + index, "Id": id, "Name": if korean { ko } else { en },
                "ItemClassesKey": 1, "DropLevel": 1
            }));
        }
        rows[first..].sort_by_key(|row| row["_index"].as_u64().unwrap());
        fs::write(base_path, serde_json::to_vec(&rows).unwrap()).unwrap();
        let armour = if bases.is_empty() {
            json!([])
        } else {
            json!([{
                "_index": 0, "BaseItemTypesKey": if korean { rows.len() - 1 } else { first },
                "ArmourMin": 2, "EvasionMin": 1, "EnergyShieldMin": 0, "EnergyShieldMax": 8
            }])
        };
        fs::write(tables.join("ArmourTypes.json"), armour.to_string()).unwrap();
        let words: Vec<_> = words
            .iter()
            .enumerate()
            .map(|(index, (list, en, ko))| {
                json!({
                    "_index": index, "Wordlist": list, "Text": en,
                    "Text2": if korean { ko } else { "" }
                })
            })
            .collect();
        fs::write(
            tables.join("Words.json"),
            serde_json::to_vec(&words).unwrap(),
        )
        .unwrap();
    }
    let report = tables::run(&raw, &cfg(), &Exceptions::default(), &out).unwrap();
    (read(out.join("game/items.json")), report.to_string())
}

#[test]
fn items_join_class_and_defence() {
    let (items, _) = build_item_fixture(
        "items_join",
        &[
            ("hybrid", "Hybrid Amulet", "혼합 목걸이"),
            ("plain", "Plain Amulet", "민무늬 목걸이"),
        ],
        &[],
    );
    assert_eq!(
        items["bases"]["hybrid"],
        json!({
            "en": "Hybrid Amulet", "ko": "혼합 목걸이", "class": "Amulet",
            "armour": true, "evasion": true, "energy_shield": false
        })
    );
    assert_eq!(
        items["bases"]["plain"],
        json!({
            "en": "Plain Amulet", "ko": "민무늬 목걸이", "class": "Amulet",
            "armour": false, "evasion": false, "energy_shield": false
        })
    );
    assert_eq!(
        items["bases"][format!("{GEMS}SkillGemFireball")]["en"],
        "Fireball"
    );
}

#[test]
fn items_skip_royale_and_empty_korean() {
    let (items, _) = build_item_fixture(
        "items_skip",
        &[
            ("TestRoyale", "Royale Test", "왕도 견본"),
            ("untranslated", "Untranslated", ""),
        ],
        &[],
    );
    let bases = items["bases"].as_object().unwrap();
    assert!(!bases.contains_key("TestRoyale"));
    assert!(!bases.contains_key("untranslated"));
}

#[test]
fn items_keep_translations_that_are_unique_within_each_class() {
    let (items, _) = build_item_fixture(
        "items_by_class",
        &[
            ("test-fire", "Fire Amulet", "화염구"),
            ("test-stone", "Blacksmith's Whetstone", "대장장이의 숫돌"),
        ],
        &[],
    );
    let bases = &items["bases"];
    assert_eq!(bases["test-fire"]["en"], "Fire Amulet");
    assert_eq!(bases[format!("{GEMS}SkillGemFireball")]["en"], "Fireball");
    assert_eq!(bases["test-stone"]["class"], "Amulet");
    assert_eq!(
        bases["Metadata/Items/Currency/CurrencyWeaponQuality"]["ko"],
        "대장장이의 숫돌"
    );
}

fn rename_item_row(path: PathBuf, index: usize, name: &str) {
    let mut rows: Vec<Value> = read(path.clone());
    rows[index]["Name"] = json!(name);
    fs::write(path, serde_json::to_vec(&rows).unwrap()).unwrap();
}

#[test]
fn poe2_items_keep_translations_that_are_unique_within_each_class() {
    let (raw, cfg) = poe2_fixture("poe2_items_by_class");
    rename_item_row(raw.join("tables/Korean/BaseItemTypes.json"), 5, "비단 장갑");
    let out = raw.join("output");
    tables::run_poe2(&raw, &cfg, &out).unwrap();
    let items: Items = read(out.join("game/items.json"));
    assert_eq!(
        items.bases["Metadata/Items/Armours/Gloves/FourGlovesInt1"].en,
        "Silk Gloves"
    );
    assert_eq!(
        items.bases["Metadata/Items/SoulCores/RuneEnhance"].en,
        "Iron Rune"
    );
}

#[test]
fn same_copied_label_and_name_do_not_keep_two_english_targets() {
    let (raw, cfg) = poe2_fixture("poe2_copy_collision");
    let korean = raw.join("tables/Korean");
    rename_item_row(korean.join("BaseItemTypes.json"), 5, "비단 장갑");
    rename_item_row(korean.join("ItemClasses.json"), 2, "장갑");
    let out = raw.join("output");
    let report = tables::run_poe2(&raw, &cfg, &out).unwrap();
    let items: Items = read(out.join("game/items.json"));
    assert!(!items.bases.values().any(|base| base.ko == "비단 장갑"));
    assert!(
        report
            .item_name_warnings
            .iter()
            .any(|line| line.contains("Silk Gloves") && line.contains("Iron Rune"))
    );
}

#[test]
fn same_copied_label_and_name_keep_one_identical_translation() {
    let dir = scratch("poe1_copy_collision");
    let raw = dir.join("raw");
    copy_dir(&fixture(), &raw);
    for lang in ["English", "Korean"] {
        let tables = raw.join("tables").join(lang);
        let path = tables.join("ItemClasses.json");
        let mut classes: Vec<Value> = read(path.clone());
        let mut alias = classes[0].clone();
        alias["Id"] = json!("CurrencyAlias");
        alias["_index"] = json!(classes.len());
        classes.push(alias);
        fs::write(path, serde_json::to_vec(&classes).unwrap()).unwrap();
        let path = tables.join("BaseItemTypes.json");
        let mut rows: Vec<Value> = read(path.clone());
        let mut alias = rows[0].clone();
        alias["Id"] = json!("SyntheticAlias");
        alias["ItemClassesKey"] = json!(classes.len() - 1);
        alias["_index"] = json!(rows.len());
        rows.push(alias);
        fs::write(path, serde_json::to_vec(&rows).unwrap()).unwrap();
    }
    let out = dir.join("out");
    tables::run(&raw, &cfg(), &Exceptions::default(), &out).unwrap();
    let items: Items = read(out.join("game/items.json"));
    assert!(
        items
            .bases
            .contains_key("Metadata/Items/Currency/CurrencyWeaponQuality")
    );
    assert!(!items.bases.contains_key("SyntheticAlias"));
}

#[test]
fn items_drop_korean_name_with_two_english() {
    let (items, report) = build_item_fixture(
        "items_collision",
        &[
            ("test-a", "First", "충돌 이름"),
            ("test-b", "Second", "충돌 이름"),
            ("test-c", "First", "충돌 이름"),
        ],
        &[],
    );
    let bases = items["bases"].as_object().unwrap();
    assert!(
        !bases.contains_key("test-a")
            && !bases.contains_key("test-b")
            && !bases.contains_key("test-c")
    );
    assert!(
        report
            .lines()
            .any(|line| ["경고", "충돌 이름", "First", "Second"]
                .iter()
                .all(|part| line.contains(part))),
        "{report}"
    );
}

#[test]
fn items_keep_same_pair_once() {
    let (items, _) = build_item_fixture(
        "items_repeat",
        &[
            ("test-a", "Repeated", "중복 이름"),
            ("test-b", "Repeated", "중복 이름"),
        ],
        &[],
    );
    let bases = items["bases"].as_object().unwrap();
    assert_eq!(
        bases
            .values()
            .filter(|row| row["ko"] == "중복 이름")
            .count(),
        1
    );
}

#[test]
fn uniques_same_rules() {
    let (items, report) = build_item_fixture(
        "items_uniques",
        &[],
        &[
            (6, "First Unique", "고유 견본"),
            (6, "First Unique", "고유 견본"),
            (6, "Other Unique", "충돌 고유"),
            (6, "Another Unique", "충돌 고유"),
            (6, "Untranslated Unique", ""),
            (5, "Not Unique", "다른 목록"),
        ],
    );
    assert_eq!(
        items["uniques"],
        json!([{ "en": "First Unique", "ko": "고유 견본" }])
    );
    assert!(
        report.lines().any(
            |line| ["경고", "충돌 고유", "Other Unique", "Another Unique"]
                .iter()
                .all(|part| line.contains(part))
        ),
        "{report}"
    );
}

#[test]
fn unique_words_reject_swapped_korean_rows_and_mismatched_wordlists() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("raw");
    let out = dir.path().join("out");
    copy_dir(&fixture(), &raw);
    let english = raw.join("tables/English/Words.json");
    let korean = raw.join("tables/Korean/Words.json");
    let rows = json!([
        {"_index": 0, "Wordlist": 6, "Text": "First Unique", "Text2": ""},
        {"_index": 1, "Wordlist": 6, "Text": "Second Unique", "Text2": ""},
    ]);
    fs::write(english, rows.to_string()).unwrap();
    let mut localized = rows.as_array().unwrap().clone();
    localized[0]["Text2"] = json!("첫째 고유");
    localized[1]["Text2"] = json!("둘째 고유");
    let mut swapped = localized.clone();
    swapped.swap(0, 1);
    for (position, row) in swapped.iter_mut().enumerate() {
        row["_index"] = json!(position);
    }
    localized[1]["Wordlist"] = json!(5);

    for (korean_rows, expected) in [(swapped, "Text"), (localized, "Wordlist")] {
        fs::write(&korean, serde_json::to_vec(&korean_rows).unwrap()).unwrap();
        let error = tables::run(&raw, &cfg(), &Exceptions::default(), &out).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("Words") && message.contains(expected),
            "{message}"
        );
        assert!(!out.exists());
    }
}

#[test]
fn gem_color_maps_known_gems() {
    let raw = scratch("gem_color_raw");
    copy_dir(&fixture(), &raw);
    for (lang, names) in [
        ("English", ["Shield Charge", "Frost Blades", "Portal"]),
        ("Korean", ["방패 돌진", "서리 칼날", "포탈"]),
    ] {
        let base_path = raw.join(format!("tables/{lang}/BaseItemTypes.json"));
        let gem_path = raw.join(format!("tables/{lang}/SkillGems.json"));
        let mut bases: Vec<Value> = read(base_path.clone());
        let mut gems: Vec<Value> = read(gem_path.clone());
        for ((id, color), name) in [
            ("SkillGemShieldCharge", 1),
            ("SkillGemFrostBlades", 2),
            ("SkillGemPortal", 4),
        ]
        .into_iter()
        .zip(names)
        {
            let base = bases.len();
            bases.push(json!({
                "_index": base, "Id": format!("{GEMS}{id}"), "Name": name, "DropLevel": 1,
                "ItemClassesKey": 2
            }));
            gems.push(json!({
                "_index": gems.len(), "BaseItemTypesKey": base, "IsSupport": false,
                "IsVaalVariant": false, "GemColour": color
            }));
        }
        fs::write(base_path, serde_json::to_vec(&bases).unwrap()).unwrap();
        fs::write(gem_path, serde_json::to_vec(&gems).unwrap()).unwrap();
    }

    let out = scratch("gem_color_out");
    tables::run(&raw, &cfg(), &Exceptions::default(), &out).unwrap();
    let gems: BTreeMap<String, Value> = read(out.join("game/gems.json"));
    for (id, expected) in [
        ("SkillGemFireball", "int"),
        ("SkillGemShieldCharge", "str"),
        ("SkillGemFrostBlades", "dex"),
        ("SkillGemPortal", "white"),
    ] {
        assert_eq!(gems[&format!("{GEMS}{id}")]["color"], expected, "{id}");
    }
    assert!(gems.values().all(|entry| entry["color"].is_string()));
}

#[test]
fn invalid_gem_color_stops_pack_output() {
    for color in [Some(99), None] {
        let raw = scratch("invalid_gem_color_raw");
        copy_dir(&fixture(), &raw);
        let path = raw.join("tables/English/SkillGems.json");
        let mut rows: Vec<Value> = read(path.clone());
        if let Some(value) = color {
            rows[0]["GemColour"] = json!(value);
        } else {
            rows[0]
                .as_object_mut()
                .unwrap()
                .remove("GemColour")
                .unwrap();
        }
        fs::write(path, serde_json::to_vec(&rows).unwrap()).unwrap();
        let out = scratch("invalid_gem_color_out");
        assert!(tables::run(&raw, &cfg(), &Exceptions::default(), &out).is_err());
        assert!(!out.join("game/gems.json").exists());
    }
}

#[test]
fn deterministic_output() {
    let a = scratch("deterministic_a");
    let b = scratch("deterministic_b");
    tables::run(&fixture(), &cfg(), &Exceptions::default(), &a).unwrap();
    tables::run(&fixture(), &cfg(), &Exceptions::default(), &b).unwrap();
    for file in [
        "game/names.json",
        "game/quest_rewards.json",
        "game/gems.json",
        "game/regex_ko.json",
        "game/items.json",
        "build-cache/area_bosses.json",
    ] {
        let bytes = fs::read(a.join(file)).unwrap();
        assert_eq!(bytes, fs::read(b.join(file)).unwrap(), "{file}");
        assert_eq!(bytes.last(), Some(&b'\n'), "{file}");
        assert_ne!(
            bytes.get(bytes.len().wrapping_sub(2)),
            Some(&b'\n'),
            "{file}"
        );
    }
}

#[test]
fn empty_korean_name_uses_english() {
    let raw = scratch("empty_ko_raw");
    copy_dir(&fixture(), &raw);
    let path = raw.join("tables/Korean/WorldAreas.json");
    let mut rows: Vec<serde_json::Value> = read(path.clone());
    let row = rows.iter_mut().find(|r| r["Id"] == "1_2_town").unwrap();
    row["Name"] = "".into();
    fs::write(&path, serde_json::to_string_pretty(&rows).unwrap()).unwrap();

    let out = scratch("empty_ko_out");
    let report = tables::run(&raw, &cfg(), &Exceptions::default(), &out).unwrap();
    assert!(
        report
            .english_fallback
            .iter()
            .any(|r| r.starts_with("WorldAreas 1_2_town: ")),
        "{:?}",
        report.english_fallback
    );
    let names: serde_json::Value = read(out.join("game/names.json"));
    let area = &names["areas"]["1_2_town"];
    assert_eq!(area["ko"], area["en"]);
    assert_ne!(area["en"], "");
}

#[test]
fn english_fallback_in_korean_check_values_fails() {
    for (table, id, field, english, expected) in [
        (
            "BaseItemTypes",
            "Metadata/Items/Gems/SkillGemFireball",
            "Name",
            "Fireball",
            "화염구",
        ),
        (
            "WorldAreas",
            "1_1_town",
            "Name",
            "Lioneye's Watch",
            "라이온아이 초소",
        ),
        (
            "ClientStrings",
            "ItemDisplayStringClass",
            "Text",
            "Item Class",
            "아이템 종류",
        ),
    ] {
        let raw = scratch(&format!("english_check_{table}_raw"));
        copy_dir(&fixture(), &raw);
        let path = raw.join(format!("tables/Korean/{table}.json"));
        let mut rows: Vec<serde_json::Value> = read(path.clone());
        rows.iter_mut().find(|row| row["Id"] == id).unwrap()[field] = english.into();
        fs::write(path, serde_json::to_string(&rows).unwrap()).unwrap();
        let out = scratch(&format!("english_check_{table}_out"));
        let error = tables::run(&raw, &cfg(), &Exceptions::default(), &out).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains(expected), "{message}");
        assert!(!out.join("game/names.json").exists());
    }
}

#[test]
fn duplicate_gem_names_reported_not_fatal() {
    let out = scratch("dup_gems");
    let report = tables::run(&fixture(), &cfg(), &Exceptions::default(), &out).unwrap();
    let (_, ids) = report
        .duplicate_gem_names
        .iter()
        .find(|(name, _)| name == "위상 질주")
        .expect("위상 질주가 중복으로 보고되어야 합니다");
    assert_eq!(ids.len(), 2);
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
    assert!(
        report
            .duplicate_gem_names
            .iter()
            .all(|(_, ids)| ids.len() > 1)
    );
}

#[test]
fn exceptions_validate() {
    let out = scratch("validate");
    tables::run(&fixture(), &cfg(), &Exceptions::default(), &out).unwrap();
    let names: Names = read(out.join("game/names.json"));

    let ok = Exceptions {
        quest_rule: vec![rule("a1q4", &["SkillGemSteelskin"], Some("a1q4b"), None)],
        ..Exceptions::default()
    };
    assert_eq!(ok.validate(&names), Vec::<String>::new());

    let bad = Exceptions {
        quest_rule: vec![rule("a1q4", &["SkillGemDoesNotExist"], Some("a1q4b"), None)],
        ..Exceptions::default()
    };
    let errs = bad.validate(&names);
    assert!(
        errs.iter().any(|e| e.contains("SkillGemDoesNotExist")),
        "{errs:?}"
    );

    let both = Exceptions {
        quest_rule: vec![rule("a1q4", &[], Some("a1q4b"), Some(true))],
        ..Exceptions::default()
    };
    assert!(!both.validate(&names).is_empty());
    let neither = Exceptions {
        quest_rule: vec![rule("a1q4", &[], None, None)],
        ..Exceptions::default()
    };
    assert!(!neither.validate(&names).is_empty());

    let dup = Exceptions {
        quest_rule: vec![
            rule("a2q9", &[], None, Some(true)),
            rule("a2q9", &[], None, Some(true)),
        ],
        ..Exceptions::default()
    };
    assert!(!dup.validate(&names).is_empty());

    let mut bad_date = ok.clone();
    bad_date.quest_rule[0].checked_on = "2026/11/09".into();
    assert!(!bad_date.validate(&names).is_empty());
}

#[test]
fn exceptions_validate_every_section_names_the_bad_entry() {
    let out = scratch("validate_sections");
    tables::run(&fixture(), &cfg(), &Exceptions::default(), &out).unwrap();
    let names: Names = read(out.join("game/names.json"));
    let npc = names.npcs.keys().next().unwrap();
    let monster = names.monsters.keys().next().unwrap();
    let area = names.areas.keys().next().unwrap();
    let gem = names.gems.keys().next().unwrap();
    let entry = |section: &str, fields: &str| {
        format!("[[{section}]]\n{fields}\nreason = \"시험\"\nchecked_on = \"2026-11-09\"\n")
    };
    let valid = [
        entry("npc_alias", &format!("name = \"견본\"\nnpc = {:?}", npc.0)),
        entry("extra_monster", &format!("monster = {:?}", monster.0)),
        entry("extra_area", &format!("area = {:?}", area.0)),
        entry(
            "monster_name",
            &format!(
                "name = \"견본\"\narea = {:?}\nmonster = {:?}",
                area.0, monster.0
            ),
        ),
        entry("korean_search_gem", &format!("gem = {:?}", gem.0)),
    ]
    .concat();
    let ok: Exceptions = toml::from_str(&valid).unwrap();
    assert_eq!(ok.validate(&names), Vec::<String>::new());

    let missing = [
        entry("npc_alias", "name = \"견본\"\nnpc = \"NoSuchNpc\""),
        entry("extra_monster", "monster = \"NoSuchMonster\""),
        entry("extra_area", "area = \"NoSuchArea\""),
        entry(
            "monster_name",
            "name = \"견본\"\narea = \"NoSuchArea\"\nmonster = \"NoSuchMonster\"",
        ),
        entry("korean_search_gem", "gem = \"NoSuchGem\""),
    ]
    .concat();
    let errs = toml::from_str::<Exceptions>(&missing)
        .unwrap()
        .validate(&names);
    for expected in [
        "npc_alias[0] (견본): 없는 NPC Id NoSuchNpc",
        "extra_monster[0] (NoSuchMonster): 없는 몬스터 Id",
        "extra_area[0] (NoSuchArea): 원본 WorldAreas에 없는 지역 Id",
        "monster_name[0] (견본): 없는 지역 Id NoSuchArea",
        "monster_name[0] (견본): 없는 몬스터 Id NoSuchMonster",
        "korean_search_gem[0] (NoSuchGem): 없는 젬 Id",
    ] {
        assert!(
            errs.iter().any(|e| e == expected),
            "{expected} not in {errs:?}"
        );
    }
    assert_eq!(errs.len(), 6, "{errs:?}");

    let doubled = toml::from_str::<Exceptions>(&format!("{valid}{valid}"))
        .unwrap()
        .validate(&names);
    for section in [
        "npc_alias",
        "extra_monster",
        "extra_area",
        "monster_name",
        "korean_search_gem",
    ] {
        assert!(
            doubled.iter().any(|e| e.starts_with(section)),
            "{section} duplicate not reported: {doubled:?}"
        );
    }

    let blank = entry("extra_area", &format!("area = {:?}", area.0))
        .replace("reason = \"시험\"", "reason = \"  \"");
    assert_eq!(
        toml::from_str::<Exceptions>(&blank)
            .unwrap()
            .validate(&names),
        [format!("extra_area[0] ({}): reason이 비었습니다", area.0)]
    );
}

#[test]
fn quest_rules_for_one_quest_overlap_only_when_gem_conditions_meet() {
    let out = scratch("validate_overlap");
    tables::run(&fixture(), &cfg(), &Exceptions::default(), &out).unwrap();
    let names: Names = read(out.join("game/names.json"));
    let skip = |gems: &[&str]| rule("a1q4", gems, None, Some(true));
    let overlaps = |rules: Vec<QuestRule>| {
        Exceptions {
            quest_rule: rules,
            ..Exceptions::default()
        }
        .validate(&names)
        .iter()
        .any(|e| e.contains("겹칩니다"))
    };
    assert!(!overlaps(vec![
        skip(&["SkillGemSteelskin"]),
        rule("a1q4", &["SkillGemDoesNotExist"], None, Some(true)),
    ]));
    assert!(overlaps(vec![
        skip(&["SkillGemSteelskin"]),
        skip(&["SkillGemSteelskin"])
    ]));
    assert!(overlaps(vec![skip(&["SkillGemSteelskin"]), skip(&[])]));
    assert!(!overlaps(vec![
        skip(&[]),
        rule("a2q9", &[], None, Some(true))
    ]));
}

#[test]
fn quest_rules_apply_after_join() {
    let steelskin = GemId::from("Metadata/Items/Gems/SkillGemSteelskin");
    let plain = scratch("rules_plain");
    tables::run(&fixture(), &cfg(), &Exceptions::default(), &plain).unwrap();
    let before: QuestRewards = read(plain.join("game/quest_rewards.json"));
    let a1q4 = &before.offers[&OfferId::from("a1q4")];
    assert!(a1q4.choices.iter().any(|c| c.gem == steelskin));
    assert!(before.offers.contains_key(&OfferId::from("a2q9b_tencent")));

    let ex = Exceptions {
        quest_rule: vec![
            rule("a1q4", &["SkillGemSteelskin"], Some("a1q4b"), None),
            rule("a2q9", &[], None, Some(true)),
        ],
        ..Exceptions::default()
    };
    let out = scratch("rules_applied");
    tables::run(&fixture(), &cfg(), &ex, &out).unwrap();
    let after: QuestRewards = read(out.join("game/quest_rewards.json"));
    assert!(
        after.offers[&OfferId::from("a1q4")]
            .choices
            .iter()
            .all(|c| c.gem != steelskin)
    );
    assert!(
        after.offers[&OfferId::from("a1q4b")]
            .choices
            .iter()
            .any(|c| c.gem == steelskin)
    );
    assert!(!after.offers.contains_key(&OfferId::from("a2q9b_tencent")));
}

#[test]
fn quest_rule_skips_only_listed_gems_and_removes_empty_offers() {
    let ex = Exceptions {
        quest_rule: vec![rule(
            "a1q4",
            &["SkillGemSteelskin", "SkillGemFrostblink", "SkillGemDash"],
            None,
            Some(true),
        )],
        ..Exceptions::default()
    };
    let out = scratch("rules_skip_gems");
    tables::run(&fixture(), &cfg(), &ex, &out).unwrap();
    let rewards: QuestRewards = read(out.join("game/quest_rewards.json"));

    let choices = &rewards.offers[&OfferId::from("a1q4")].choices;
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].gem.as_str(), format!("{GEMS}SkillGemFrostBomb"));
    assert!(!rewards.offers.contains_key(&OfferId::from("a1q4b")));
}

#[test]
fn quest_rule_with_empty_skip_list_removes_all_offers_for_quest() {
    let ex = Exceptions {
        quest_rule: vec![rule("a1q4", &[], None, Some(true))],
        ..Exceptions::default()
    };
    let out = scratch("rules_skip_quest");
    tables::run(&fixture(), &cfg(), &ex, &out).unwrap();
    let rewards: QuestRewards = read(out.join("game/quest_rewards.json"));

    assert!(!rewards.offers.contains_key(&OfferId::from("a1q4")));
    assert!(!rewards.offers.contains_key(&OfferId::from("a1q4b")));
    assert!(rewards.offers.contains_key(&OfferId::from("a2q9b_tencent")));
}

#[test]
fn quest_rule_with_unknown_target_offer_fails() {
    let ex = Exceptions {
        quest_rule: vec![rule("a1q4", &["SkillGemSteelskin"], Some("a1q4zz"), None)],
        ..Exceptions::default()
    };
    let err = tables::run(&fixture(), &cfg(), &ex, &scratch("rules_bad_target")).unwrap_err();
    assert!(format!("{err:#}").contains("a1q4zz"), "{err:#}");
}

#[test]
fn row_count_mismatch_fails() {
    let raw = scratch("count_raw");
    copy_dir(&fixture(), &raw);
    let path = raw.join("tables/Korean/NPCs.json");
    let mut rows: Vec<serde_json::Value> = read(path.clone());
    rows.pop();
    fs::write(&path, serde_json::to_string_pretty(&rows).unwrap()).unwrap();
    let err = tables::run(&raw, &cfg(), &Exceptions::default(), &scratch("count_out")).unwrap_err();
    assert!(format!("{err:#}").contains("NPCs"), "{err:#}");
}

#[test]
fn patch_mismatch_fails() {
    let mut other = cfg();
    other.patch = "9.9.9.9".into();
    let err = tables::run(
        &fixture(),
        &other,
        &Exceptions::default(),
        &scratch("patch"),
    )
    .unwrap_err();
    assert!(format!("{err:#}").contains("9.9.9.9"), "{err:#}");
}

#[test]
fn repo_config_files_load() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    config::load(&repo, exile_core::game::Game::Poe1).unwrap();
    let poe2 = config::load(&repo, exile_core::game::Game::Poe2).unwrap();
    assert_eq!(poe2.game, exile_core::game::Game::Poe2);
    exceptions::load(&repo).unwrap();
}

#[test]
fn build_config_rejects_patch_field() {
    let err = toml::from_str::<BuildConfig>(
        "patch = '3.29.3.4'\ntree_leagues = 0\nexile_leveling_commit = 'fixture'\nclient_strings = []\n",
    )
    .unwrap_err();
    assert!(err.to_string().contains("unknown field `patch`"), "{err}");

    let repo = scratch("poe2_patch_field");
    fs::create_dir_all(repo.join("tools/datapack")).unwrap();
    fs::write(
        repo.join("tools/datapack/build-poe2.toml"),
        "patch = '1.0.0.2'\nclient_strings = []\n",
    )
    .unwrap();
    let err = config::load(&repo, Game::Poe2).unwrap_err();
    assert!(
        format!("{err:#}").contains("unknown field `patch`"),
        "{err:#}"
    );
}

#[test]
fn regex_ko_list_roundtrips_from_exceptions() {
    let ex: Exceptions = toml::from_str(
        r#"
[[korean_search_gem]]
gem = "Metadata/Items/Gems/SkillGemPhaseRun"
reason = "합성 시험"
checked_on = "2026-11-18"
[[korean_search_gem]]
gem = "Metadata/Items/Gems/SkillGemFireball"
reason = "합성 시험"
checked_on = "2026-11-18"
"#,
    )
    .unwrap();
    let out = scratch("regex_ko_roundtrip");
    let mini = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    copy_dir(&mini, &out);
    tables::run(&fixture(), &cfg(), &ex, &out).unwrap();
    let expected = std::collections::BTreeSet::from([
        GemId::from("Metadata/Items/Gems/SkillGemFireball"),
        GemId::from("Metadata/Items/Gems/SkillGemPhaseRun"),
    ]);
    let exported: std::collections::BTreeSet<GemId> = read(out.join("game/regex_ko.json"));
    assert_eq!(exported, expected);
    let expected_json = serde_json::to_string_pretty(&expected).unwrap() + "\n";
    assert_eq!(
        fs::read_to_string(out.join("game/regex_ko.json")).unwrap(),
        expected_json
    );
    let mut meta: serde_json::Value = read(out.join("meta.json"));
    meta["files"] = serde_json::json!({});
    fs::write(
        out.join("meta.json"),
        serde_json::to_string_pretty(&meta).unwrap(),
    )
    .unwrap();
    assert_eq!(
        exile_core::datapack::DataPack::load(&out, exile_core::game::Game::Poe1)
            .unwrap()
            .regex_ko,
        expected
    );
}

#[test]
fn approved_regex_ko_fixture_matches_actual_exceptions() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let actual = exceptions::load(&repo).unwrap();
    let ex = Exceptions {
        korean_search_gem: actual.korean_search_gem,
        ..Exceptions::default()
    };
    let out = scratch("regex_ko_actual");
    tables::run(&fixture(), &cfg(), &ex, &out).unwrap();
    let exported: std::collections::BTreeSet<GemId> = read(out.join("game/regex_ko.json"));
    let approved: std::collections::BTreeSet<GemId> =
        read(repo.join("crates/core/tests/fixtures/datapack-mini/game/regex_ko.json"));
    assert_eq!(
        exported,
        ex.korean_search_gem
            .into_iter()
            .map(|row| row.gem)
            .collect()
    );
    assert_eq!(exported, approved);
}

#[test]
fn quest_join_rejects_missing_offer_column() {
    for lang in ["English", "Korean"] {
        assert_missing_column_rejected(
            lang,
            "NPCTalk",
            "QuestRewardOffersKey",
            "game/quest_rewards.json",
        );
    }
}

#[test]
fn quest_join_rejects_out_of_range_source_rows_and_duplicate_offers() {
    for (step, (table, field, target, expected)) in [
        (
            "QuestRewards",
            "Reward",
            Some(("BaseItemTypes", false)),
            "Reward에 없는 BaseItemTypes",
        ),
        (
            "QuestRewards",
            "Reward",
            Some(("BaseItemTypes", true)),
            "Reward에 없는 BaseItemTypes",
        ),
        (
            "QuestRewards",
            "RewardOffer",
            Some(("QuestRewardOffers", false)),
            "없는 QuestRewardOffers",
        ),
        (
            "QuestRewards",
            "RewardOffer",
            Some(("QuestRewardOffers", true)),
            "없는 QuestRewardOffers",
        ),
        (
            "NPCTalk",
            "QuestRewardOffersKey",
            Some(("QuestRewardOffers", false)),
            "없는 QuestRewardOffers",
        ),
        (
            "NPCTalk",
            "QuestRewardOffersKey",
            Some(("QuestRewardOffers", true)),
            "없는 QuestRewardOffers",
        ),
        ("QuestRewardOffers", "Id", None, "중복 Id"),
    ]
    .into_iter()
    .enumerate()
    {
        let raw = scratch(&format!("quest-source-row-{step}"));
        copy_dir(&fixture(), &raw);
        let en = raw.join("tables/English");
        let out = raw.join("output");
        let value = match target {
            Some((target, largest)) => {
                let rows: Vec<Value> = read(en.join(format!("{target}.json")));
                json!(if largest { usize::MAX } else { rows.len() })
            }
            None => {
                let rows: Vec<Value> = read(en.join(format!("{table}.json")));
                rows[1][field].clone()
            }
        };
        let locales: &[&str] = match target {
            Some((_, false)) => &["English"],
            Some((_, true)) => &["Korean"],
            None => &["English", "Korean"],
        };
        for locale in locales {
            let file = raw.join(format!("tables/{locale}/{table}.json"));
            let mut rows: Vec<Value> = read(file.clone());
            rows[0][field] = value.clone();
            fs::write(file, serde_json::to_vec(&rows).unwrap()).unwrap();
        }
        let error = tables::run(&raw, &cfg(), &Exceptions::default(), &out)
            .expect_err(&format!("step={step}: corrupt input must fail"));
        let message = format!("{error:#}");
        assert!(
            message.contains(table) && message.contains(expected),
            "step={step}: {message}"
        );
        assert!(!out.join("game/quest_rewards.json").exists(), "step={step}");
    }
}

#[test]
fn valid_non_gem_reward_remains_filtered() {
    let raw = scratch("valid-non-gem-reward");
    copy_dir(&fixture(), &raw);
    let en = raw.join("tables/English");
    let gems: Vec<Value> = read(en.join("SkillGems.json"));
    let bases: Vec<Value> = read(en.join("BaseItemTypes.json"));
    let non_gem = (0..bases.len())
        .find(|&row| gems.iter().all(|gem| gem["BaseItemTypesKey"] != json!(row)))
        .unwrap();
    let baseline = raw.join("baseline");
    tables::run(&raw, &cfg(), &Exceptions::default(), &baseline).unwrap();
    for locale in ["English", "Korean"] {
        let file = raw.join(format!("tables/{locale}/QuestRewards.json"));
        let mut rows: Vec<Value> = read(file.clone());
        rows.push(
            json!({"_index": rows.len(), "Reward": non_gem, "RewardOffer": 0, "Characters": []}),
        );
        fs::write(file, serde_json::to_vec(&rows).unwrap()).unwrap();
    }
    let changed = raw.join("changed");
    tables::run(&raw, &cfg(), &Exceptions::default(), &changed).unwrap();
    assert_eq!(
        fs::read(baseline.join("game/quest_rewards.json")).unwrap(),
        fs::read(changed.join("game/quest_rewards.json")).unwrap()
    );
}

#[test]
fn poe2_tables_export_localized_emotion_bases_and_requirement_labels() {
    let (raw, mut cfg) = poe2_fixture("poe2_emotion_bases");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let shipped = config::load(&repo, Game::Poe2).unwrap();
    let labels = [
        ("ItemPopupRequirements", "Requirements", "요구사항"),
        ("Level", "Level", "레벨"),
        ("ItemRequirementsLabel", "Requires: ", "요구 사항: "),
    ];
    let bases = [
        (
            "DistilledEmotion1",
            "Diluted Liquid Ire",
            "희석된 액체 진노",
        ),
        (
            "DistilledEmotion2",
            "Diluted Liquid Guilt",
            "희석된 액체 죄책감",
        ),
        (
            "DistilledEmotion3",
            "Diluted Liquid Greed",
            "희석된 액체 탐욕",
        ),
        ("DistilledEmotion4", "Liquid Paranoia", "액체 집착"),
        ("DistilledEmotion5", "Liquid Envy", "액체 선망"),
        ("DistilledEmotion6", "Liquid Disgust", "액체 혐오"),
        ("DistilledEmotion7", "Liquid Despair", "액체 절망"),
        (
            "DistilledEmotion8",
            "Concentrated Liquid Fear",
            "농축된 액체 두려움",
        ),
        (
            "DistilledEmotion9",
            "Concentrated Liquid Suffering",
            "농축된 액체 고통",
        ),
        (
            "DistilledEmotion10",
            "Concentrated Liquid Isolation",
            "농축된 액체 고립",
        ),
        (
            "EndgameDistilledEmotion1",
            "Potent Liquid Melancholy",
            "위력적인 액체 우울",
        ),
        (
            "EndgameDistilledEmotion2",
            "Potent Liquid Ferocity",
            "위력적인 액체 흉포함",
        ),
        (
            "EndgameDistilledEmotion3",
            "Potent Liquid Contempt",
            "위력적인 액체 경멸",
        ),
        (
            "DistilledEmotionTimeLost1",
            "Ancient Diluted Liquid Ire",
            "고대 희석된 액체 진노",
        ),
    ];
    for (id, _, _) in labels {
        assert!(shipped.client_strings.iter().any(|key| key == id), "{id}");
        cfg.client_strings.push(id.into());
    }
    for (lang, korean) in [("English", false), ("Korean", true)] {
        let dir = raw.join("tables").join(lang);
        let classes = dir.join("ItemClasses.json");
        let mut rows: Vec<serde_json::Value> = read(classes.clone());
        let class = rows.len();
        rows.push(json!({"_index":class, "Id":"StackableCurrency", "Name":"Currency"}));
        fs::write(classes, json!(rows).to_string()).unwrap();

        let path = dir.join("BaseItemTypes.json");
        let mut rows: Vec<serde_json::Value> = read(path.clone());
        for (id, en, ko) in bases {
            rows.push(json!({
                "_index": rows.len(), "Id": format!("Metadata/Items/Currency/{id}"),
                "Name": if korean { ko } else { en }, "ItemClass":class
            }));
        }
        fs::write(path, json!(rows).to_string()).unwrap();

        let strings = dir.join("ClientStrings.json");
        let mut rows: Vec<serde_json::Value> = read(strings.clone());
        for (id, en, ko) in labels {
            rows.push(json!({"_index":rows.len(), "Id":id, "Text":if korean { ko } else { en }}));
        }
        fs::write(strings, json!(rows).to_string()).unwrap();
    }
    let out = raw.join("output");
    tables::run_poe2(&raw, &cfg, &out).unwrap();
    let items: exile_core::datapack::Items = read(out.join("game/items.json"));
    for (id, en, ko) in &bases {
        let entry = &items.bases[&format!("Metadata/Items/Currency/{id}")];
        assert_eq!((entry.en.as_str(), entry.ko.as_str()), (*en, *ko));
        assert_eq!(entry.class.as_str(), "StackableCurrency");
    }
    let names: Names = read(out.join("game/names.json"));
    for (id, en, ko) in labels {
        let entry = &names.client_strings[id];
        assert_eq!((entry.en.as_str(), entry.ko.as_str()), (en, ko));
    }
}

#[test]
fn armour_tables_reject_missing_bases_in_both_games() {
    let raw = scratch("dangling-armour-poe1");
    copy_dir(&fixture(), &raw);
    for (raw, cfg) in [(raw, cfg()), poe2_fixture("dangling-armour-poe2")] {
        let row = match cfg.game {
            Game::Poe1 => json!({
                "_index": 0, "BaseItemTypesKey": 9999,
                "ArmourMin": 1, "EvasionMin": 0, "EnergyShieldMin": 0
            }),
            Game::Poe2 => json!({
                "_index": 0, "BaseItemType": 9999,
                "Armour": 1, "Evasion": 0, "EnergyShield": 0
            }),
        };
        fs::write(
            raw.join("tables/English/ArmourTypes.json"),
            json!([row]).to_string(),
        )
        .unwrap();
        let out = raw.join("output");
        let error = match cfg.game {
            Game::Poe1 => tables::run(&raw, &cfg, &Exceptions::default(), &out),
            Game::Poe2 => tables::run_poe2(&raw, &cfg, &out),
        }
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("ArmourTypes 행 0: 없는 BaseItemTypes 행 9999"),
            "{error:#}"
        );
        assert!(!out.join("game/names.json").exists());
    }
}

#[test]
fn dangling_row_references_name_the_table_and_target() {
    let missing = 1_000_000;
    for (table, field, value, expected) in [
        (
            "SkillGems",
            "BaseItemTypesKey",
            json!(missing),
            "없는 BaseItemTypes 행 1000000",
        ),
        (
            "QuestRewardOffers",
            "QuestKey",
            json!(missing),
            "없는 Quest 행 1000000",
        ),
        ("NPCTalk", "NPCKey", json!(missing), "없는 NPCs 행 1000000"),
        (
            "QuestRewards",
            "Characters",
            json!([missing]),
            "없는 Characters 행 1000000",
        ),
        (
            "WorldAreas",
            "Bosses_MonsterVarietiesKeys",
            json!([missing]),
            "없는 몬스터 행 1000000",
        ),
    ] {
        let raw = scratch(&format!("dangling-{table}"));
        copy_dir(&fixture(), &raw);
        let out = raw.join("output");
        for locale in ["English", "Korean"] {
            let file = raw.join(format!("tables/{locale}/{table}.json"));
            let mut rows: Vec<Value> = read(file.clone());
            for row in &mut rows {
                row[field] = value.clone();
            }
            fs::write(file, serde_json::to_vec(&rows).unwrap()).unwrap();
        }
        let error = tables::run(&raw, &cfg(), &Exceptions::default(), &out)
            .expect_err(&format!("{table}.{field}: dangling reference must fail"));
        let message = format!("{error:#}");
        assert!(
            message.contains(table) && message.contains(expected),
            "{table}.{field}: {message}"
        );
        assert!(!out.join("game/names.json").exists(), "{table}.{field}");
    }
}

#[test]
fn quest_rule_target_must_belong_to_the_same_quest() {
    let ex = Exceptions {
        quest_rule: vec![rule("a1q4", &["SkillGemSteelskin"], Some("a1q2b"), None)],
        ..Exceptions::default()
    };
    let err = tables::run(&fixture(), &cfg(), &ex, &scratch("rules_other_quest")).unwrap_err();
    assert!(
        format!("{err:#}").contains("quest_rule a1q4: a1q2b는 퀘스트 a1q2의 묶음입니다"),
        "{err:#}"
    );
}

#[test]
fn gem_item_class_names_must_exist_and_be_unique() {
    for (step, (row, name, expected)) in [
        (
            2,
            "",
            "ItemClasses Active Skill Gem: 한국어 이름이 있는 행이 없습니다",
        ),
        (
            3,
            "화폐",
            "ItemClasses Support Skill Gem: 한국어 이름 \"화폐\"이 Currency, Support Skill Gem에도 쓰입니다",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let raw = scratch(&format!("gem-item-class-{step}"));
        copy_dir(&fixture(), &raw);
        let file = raw.join("tables/Korean/ItemClasses.json");
        let mut rows: Vec<Value> = read(file.clone());
        rows[row]["Name"] = json!(name);
        fs::write(file, serde_json::to_vec(&rows).unwrap()).unwrap();
        let error = tables::run(&raw, &cfg(), &Exceptions::default(), &raw.join("out"))
            .expect_err(&format!("step={step}: must fail"));
        assert!(format!("{error:#}").contains(expected), "step={step}: {error:#}");
    }
}

#[test]
fn class_english_names_must_be_unique() {
    for table in ["Characters", "Ascendancy"] {
        let raw = scratch(&format!("unique-en-{table}"));
        copy_dir(&fixture(), &raw);
        let file = raw.join(format!("tables/English/{table}.json"));
        let mut rows: Vec<Value> = read(file.clone());
        let first = rows[0]["Name"].clone();
        rows[1]["Name"] = first.clone();
        fs::write(file, serde_json::to_vec(&rows).unwrap()).unwrap();
        let error = tables::run(&raw, &cfg(), &Exceptions::default(), &raw.join("out"))
            .expect_err(&format!("{table}: must fail"));
        let message = format!("{error:#}");
        assert!(
            message.contains(&format!("{table}: 영어 이름 {first}이")),
            "{table}: {message}"
        );
    }
}

#[test]
fn poe2_tables_export_currency_bases_without_descriptions() {
    let (raw, cfg) = poe2_fixture("poe2_currency_bases");
    let rows = [
        (
            "CurrencyAddModToRareOmen",
            "Omen of Sinistral Exaltation",
            "좌측 찬미의 징조",
        ),
        ("CurrencyDebug", "[DNT] Debug Orb", "[DNT] Debug Orb"),
    ];
    for (lang, korean) in [("English", false), ("Korean", true)] {
        let dir = raw.join("tables").join(lang);
        let classes = dir.join("ItemClasses.json");
        let mut class_rows: Vec<serde_json::Value> = read(classes.clone());
        let class = class_rows.len();
        class_rows
            .push(json!({"_index":class, "Id":"StackableCurrency", "Name":"Stackable Currency"}));
        fs::write(classes, json!(class_rows).to_string()).unwrap();

        let path = dir.join("BaseItemTypes.json");
        let mut base_rows: Vec<serde_json::Value> = read(path.clone());
        for (id, en, ko) in rows {
            let base = base_rows.len();
            base_rows.push(json!({
                "_index": base, "Id": format!("Metadata/Items/Currency/{id}"),
                "Name": if korean { ko } else { en }, "ItemClass": class
            }));
        }
        fs::write(path, json!(base_rows).to_string()).unwrap();
    }
    let out = raw.join("output");
    let report = tables::run_poe2(&raw, &cfg, &out).unwrap();
    let items: Items = read(out.join("game/items.json"));
    let omen = &items.bases["Metadata/Items/Currency/CurrencyAddModToRareOmen"];
    assert_eq!(
        (omen.en.as_str(), omen.ko.as_str(), omen.class.as_str()),
        (
            "Omen of Sinistral Exaltation",
            "좌측 찬미의 징조",
            "StackableCurrency"
        )
    );
    assert!(
        !items
            .bases
            .contains_key("Metadata/Items/Currency/CurrencyDebug")
    );
    assert!(!out.join("game/currency.json").exists());
    assert!(!report.rows.contains_key("CurrencyItems"));
}

#[test]
fn poe2_tables_export_translated_notable_names() {
    let (raw, cfg) = poe2_fixture("poe2_passive_names");
    for (lang, korean) in [("English", false), ("Korean", true)] {
        let rows = json!([
            {"_index":0, "Id":"notable", "Name": if korean { "철벽" } else { "Bulwark" }, "IsNotable":true,
             "Stats":[], "Stat1Value":0, "Stat2Value":0, "Stat3Value":0, "Stat4Value":0, "Stat5Value":0},
            {"_index":1, "Id":"small", "Name": if korean { "힘" } else { "Strength" }, "IsNotable":false,
             "Stats":[], "Stat1Value":0, "Stat2Value":0, "Stat3Value":0, "Stat4Value":0, "Stat5Value":0},
        ]);
        fs::write(
            raw.join("tables").join(lang).join("PassiveSkills.json"),
            rows.to_string(),
        )
        .unwrap();
    }
    let out = raw.join("output");
    let report = tables::run_poe2(&raw, &cfg, &out).unwrap();
    let passives: BTreeMap<String, String> = read(out.join("game/passives.json"));
    assert_eq!(
        passives,
        BTreeMap::from([("Bulwark".to_owned(), "철벽".to_owned())])
    );
    assert_eq!(report.rows["PassiveSkills"], 1);
}
