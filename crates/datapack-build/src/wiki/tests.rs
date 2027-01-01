use std::fs;
use std::sync::Mutex;

use exile_core::datapack::{Classes, Gems, Names, QuestEntry, QuestRewards};
use exile_core::game::Game;

use crate::config::BuildConfig;
use crate::exceptions::Exceptions;

use super::test_fixtures::{Temp, shops, with_server, write_shop_table};
use super::{CargoRow, WikiReport, map_rows, parse_page, run_with};

#[test]
fn incomplete_tables_block_wiki_fetch_and_preserve_publication() {
    let temp = Temp::new();
    let build = temp.0.join("build");
    let staging = build.join("pack-staging/fixture");
    let game = staging.join("game");
    fs::create_dir_all(&game).unwrap();
    let (names, gems, rewards) = data();
    for (file, value) in [
        ("names.json", serde_json::to_vec(&names).unwrap()),
        ("gems.json", serde_json::to_vec(&gems).unwrap()),
        ("quest_rewards.json", serde_json::to_vec(&rewards).unwrap()),
    ] {
        fs::write(game.join(file), value).unwrap();
    }
    write_shop_table(&build);
    fs::create_dir_all(temp.0.join("tools/datapack")).unwrap();
    fs::write(temp.0.join("tools/datapack/exceptions.toml"), "").unwrap();
    fs::write(staging.join(".tables-incomplete"), "").unwrap();
    let published = [
        (
            staging.join(exile_core::datapack::table_files::VENDOR_JSON),
            "previous rewards",
        ),
        (
            staging.join(crate::content::VENDOR_NOTICE),
            "previous license",
        ),
        (build.join("wiki/fixture/report.json"), "previous report"),
    ];
    for (path, contents) in &published {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let cfg = BuildConfig {
        game: Game::Poe1,
        patch: "fixture".into(),
        tree_leagues: 0,
        tree_legacy_leagues: 0,
        exile_leveling_commit: "fixture".into(),
        client_strings: vec![],
    };
    let (result, requests, extra, diagnostics) = with_server(
        vec![(500, "unexpected fetch".into())],
        &Mutex::new(Vec::new()),
        |url| run_with(&build, &temp.0, &cfg, url, "fixture-time", &mut |_| {}),
    );
    let error = result.unwrap_err();
    assert!(
        error.to_string().contains(".tables-incomplete"),
        "{diagnostics}"
    );
    assert!(requests.is_empty(), "{diagnostics}");
    assert_eq!(extra, 0, "{diagnostics}");
    for (path, contents) in published {
        assert_eq!(fs::read_to_string(path).unwrap(), contents);
    }
}

pub(super) fn data() -> (Names, Gems, QuestRewards) {
    let mut names: Names = serde_json::from_value(serde_json::json!({
        "WorldAreas": {}, "Quest": {"q1":{"en":"Fixture quest","ko":"시험","act":1}, "q2":{"en":"Split quest","ko":"분할","act":1}},
        "NPCs": {"npc1":{"en":"Fixture vendor","ko":"상인"},"npc2":{"en":"Split fixture vendor","ko":"상인"}},
        "BaseItemTypes": {"Metadata/Items/Gems/FixtureA":{"en":"Fixture A","ko":"시험 A"},"Metadata/Items/Gems/FixtureB":{"en":"Fixture B","ko":"시험 B"}},
        "ItemClasses": {}, "Characters": {}, "Ascendancy": {}, "MonsterVarieties": {}, "ClientStrings": {}
    })).unwrap();
    for (code, name) in [
        ("Str", "Marauder"),
        ("Dex", "Ranger"),
        ("Int", "Witch"),
        ("StrDex", "Duelist"),
        ("StrInt", "Templar"),
        ("DexInt", "Shadow"),
        ("StrDexInt", "Scion"),
    ] {
        names.characters.insert(
            format!("Metadata/Characters/{code}/{code}").as_str().into(),
            exile_core::datapack::NameEntry {
                en: name.into(),
                ko: "시험".into(),
            },
        );
    }
    let gems = serde_json::from_value(serde_json::json!({
        "Metadata/Items/Gems/FixtureA":{"support":false,"vaal":false,"required_level":1},
        "Metadata/Items/Gems/FixtureB":{"support":true,"vaal":false,"required_level":1}
    }))
    .unwrap();
    let rewards = serde_json::from_value(serde_json::json!({"offers":{
        "offer1":{"quest":"q1","npcs":["npc1"],"choices":[]},
        "split-offer":{"quest":"q2","npcs":["npc2"],"choices":[]}
    }}))
    .unwrap();
    (names, gems, rewards)
}
fn row() -> CargoRow {
    parse_page(include_str!("../../tests/fixtures/cargo_page.json"))
        .unwrap()
        .remove(0)
}
fn map(rows: &[CargoRow], exceptions: &Exceptions) -> WikiReport {
    let (names, gems, rewards) = data();
    map_rows(
        rows,
        &names,
        &gems,
        &rewards,
        &shops(),
        exceptions,
        "2026-11-17T00:00:00Z",
    )
}
#[test]
fn class_codes_map_to_character_ids() {
    for (code, name, want) in [
        ("Str", "Marauder", "Metadata/Characters/Str/Str"),
        ("Dex", "Ranger", "Metadata/Characters/Dex/Dex"),
        ("Int", "Witch", "Metadata/Characters/Int/Int"),
        ("StrDex", "Duelist", "Metadata/Characters/StrDex/StrDex"),
        ("StrInt", "Templar", "Metadata/Characters/StrInt/StrInt"),
        ("DexInt", "Shadow", "Metadata/Characters/DexInt/DexInt"),
        (
            "StrDexInt",
            "Scion",
            "Metadata/Characters/StrDexInt/StrDexInt",
        ),
    ] {
        let mut r = row();
        r.class_ids = code.into();
        r.classes = name.into();
        let report = map(&[r], &Exceptions::default());
        assert_eq!(
            report.vendor.rewards[0].classes,
            Classes::List(vec![want.into()])
        );
    }
    let mut r = row();
    r.class_ids = "Int,Str,Int".into();
    r.classes = "Marauder,Witch".into();
    assert_eq!(
        map(&[r], &Exceptions::default()).vendor.rewards[0].classes,
        Classes::List(vec![
            "Metadata/Characters/Int/Int".into(),
            "Metadata/Characters/Str/Str".into()
        ])
    );
}
#[test]
fn empty_class_ids_means_all() {
    let mut r = row();
    r.class_ids.clear();
    r.classes.clear();
    assert_eq!(
        map(&[r], &Exceptions::default()).vendor.rewards[0].classes,
        Classes::All
    );
}

#[test]
fn observed_paired_null_classes_mean_all() {
    let rows = parse_page(include_str!("../../tests/fixtures/cargo_null_classes.json")).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].wiki_page, "Clarity");
    assert!(rows[0].class_ids.is_empty());
    assert!(rows[0].classes.is_empty());
    let mut fixture = row();
    fixture.class_ids.clone_from(&rows[0].class_ids);
    fixture.classes.clone_from(&rows[0].classes);
    let report = map(&[fixture], &Exceptions::default());
    assert!(report.vendor.unresolved.is_empty());
    assert_eq!(report.vendor.rewards[0].classes, Classes::All);
}

#[test]
fn one_sided_null_class_restrictions_remain_unresolved() {
    for field in ["class ids", "classes"] {
        let mut page: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/cargo_page.json")).unwrap();
        page["cargoquery"][0]["title"]["class ids"] = "Int".into();
        page["cargoquery"][0]["title"]["classes"] = "Witch".into();
        page["cargoquery"][0]["title"][field] = serde_json::Value::Null;
        let rows = parse_page(&page.to_string()).unwrap();
        let report = map(&rows, &Exceptions::default());
        assert!(report.vendor.rewards.is_empty(), "{field}");
        assert_eq!(report.vendor.unresolved.len(), 1, "{field}");
        assert!(report.vendor.unresolved[0].reason.contains("class"));
    }
}

#[test]
fn null_required_fields_are_unresolved_not_dropped() {
    for (field, reason) in [
        ("quest id", "missing required quest_id"),
        ("npc", "missing required npc"),
        ("act", "missing required act"),
    ] {
        let mut page: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/cargo_page.json")).unwrap();
        page["cargoquery"][0]["title"][field] = serde_json::Value::Null;
        let rows = parse_page(&page.to_string()).unwrap();
        let report = map(&rows, &Exceptions::default());
        assert_eq!(report.rows, 1);
        assert!(report.vendor.rewards.is_empty(), "{field}");
        assert_eq!(report.vendor.unresolved.len(), 1, "{field}");
        assert!(
            report.vendor.unresolved[0].reason.contains(reason),
            "{field}"
        );
    }
}

#[test]
fn skip_rules_apply_to_rows_missing_npc_or_act() {
    let skip: Exceptions = toml::from_str(
        "[[quest_rule]]\nquest='q1'\ngems=['Metadata/Items/Gems/FixtureA']\nskip=true\nreason='fixture obsolete'\nchecked_on='2026-11-17'\n",
    )
    .unwrap();
    let mut missing_npc = row();
    missing_npc.npc = None;
    let mut missing_act = row();
    missing_act.row_id += 1;
    missing_act.act = None;
    let rows = [missing_npc, missing_act];

    let mut report = map(&rows, &skip);
    report.server_count = Some(rows.len());
    assert!(report.vendor.rewards.is_empty());
    assert!(report.vendor.unresolved.is_empty());
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].rows, 2);
    assert!(report.passes_p05());

    let mut report = map(&rows, &Exceptions::default());
    report.server_count = Some(rows.len());
    assert!(report.vendor.rewards.is_empty());
    assert!(report.skipped.is_empty());
    assert_eq!(report.vendor.unresolved.len(), 2);
    assert!(
        report.vendor.unresolved[0]
            .reason
            .contains("missing required npc")
    );
    assert!(
        report.vendor.unresolved[1]
            .reason
            .contains("missing required act")
    );
    assert!(!report.passes_p05());
}

#[test]
fn null_metadata_uses_title_fallback() {
    let mut page: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/fixtures/cargo_page.json")).unwrap();
    page["cargoquery"][0]["title"]["metadata id"] = serde_json::Value::Null;
    page["cargoquery"][0]["title"]["wiki_page"] = "Fixture B".into();
    let rows = parse_page(&page.to_string()).unwrap();
    let report = map(&rows, &Exceptions::default());
    assert!(report.vendor.unresolved.is_empty());
    assert_eq!(
        report.vendor.rewards[0].gem.as_str(),
        "Metadata/Items/Gems/FixtureB"
    );
}
#[test]
fn class_name_mismatch_is_unresolved() {
    let mut r = row();
    r.classes = "Witch".into();
    let report = map(&[r], &Exceptions::default());
    assert!(report.vendor.rewards.is_empty());
    assert_eq!(report.vendor.unresolved.len(), 1);
    assert!(report.vendor.unresolved[0].reason.contains("class"));
}
#[test]
fn metadata_id_wins_over_page_name() {
    let mut r = row();
    r.wiki_page = "Fixture B".into();
    assert_eq!(
        map(&[r.clone()], &Exceptions::default()).vendor.rewards[0]
            .gem
            .as_str(),
        "Metadata/Items/Gems/FixtureA"
    );
    r.metadata_id = Some("missing".into());
    assert!(map(&[r], &Exceptions::default()).vendor.rewards.is_empty());
}
#[test]
fn missing_metadata_uses_title() {
    let mut r = row();
    r.metadata_id = None;
    r.wiki_page = "Fixture B".into();
    assert_eq!(
        map(&[r], &Exceptions::default()).vendor.rewards[0]
            .gem
            .as_str(),
        "Metadata/Items/Gems/FixtureB"
    );
}
fn npc_cases() -> (Names, Gems, QuestRewards) {
    let (mut names, gems, rewards) = data();
    names.npcs.clear();
    let raw: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/fixtures/npc_shops.json")).unwrap();
    for npc in raw.as_array().unwrap() {
        names.npcs.insert(
            npc["Id"].as_str().unwrap().into(),
            exile_core::datapack::NameEntry {
                en: npc["Name"].as_str().unwrap().into(),
                ko: "시험".into(),
            },
        );
    }
    (names, gems, rewards)
}

#[test]
fn act_six_lilly_sells_every_vendor_gem_once_to_all_classes() {
    let (mut names, gems, rewards) = npc_cases();
    names.quests.get_mut(&"q1".into()).unwrap().act = 3;
    names.quests.insert(
        "a6q4".into(),
        QuestEntry {
            en: "Fallen from Grace".into(),
            ko: "사라진 은총".into(),
            act: 6,
        },
    );
    let mut clarissa = row();
    clarissa.act = Some(3);
    clarissa.npc = Some("Clarissa".into());
    clarissa.class_ids = "Int".into();
    clarissa.classes = "Witch".into();
    let mut lilly = row();
    lilly.row_id = 2;
    lilly.quest_id = Some("a6q4".into());
    lilly.act = Some(6);
    lilly.npc = Some("Lilly Roth".into());
    lilly.metadata_id = Some("Metadata/Items/Gems/FixtureB".into());
    let mut shops = shops();
    shops.insert("Metadata/NPC/Act6/NessaBrineKing".into(), 6);
    let exceptions = Exceptions::default();
    let offers = |rows: &[CargoRow]| {
        let report = map_rows(rows, &names, &gems, &rewards, &shops, &exceptions, "time");
        assert!(report.vendor.unresolved.is_empty());
        report.vendor.rewards
    };
    let mut nessa = lilly.clone();
    nessa.npc = Some("Nessa".into());
    let other = offers(&[clarissa.clone(), nessa]);
    assert_eq!(other.len(), 2);
    assert!(other.iter().all(|r| matches!(&r.classes, Classes::List(_))));

    let mut restricted = lilly.clone();
    restricted.class_ids = "Int".into();
    restricted.classes = "Witch".into();
    assert_eq!(offers(&[clarissa.clone(), restricted]).len(), 2);

    let mut implicit = lilly.clone();
    implicit.row_id = 3;
    implicit.class_ids.clear();
    implicit.classes.clear();
    let mut duplicate = clarissa.clone();
    duplicate.row_id = 4;
    for (rows, expected) in [
        (offers(&[clarissa.clone(), lilly.clone()]), 3),
        (offers(&[clarissa.clone(), duplicate, implicit.clone()]), 4),
        (offers(&[clarissa, lilly, implicit]), 3),
    ] {
        assert_eq!(rows.len(), expected);
        let mut sold: Vec<_> = rows
            .iter()
            .filter(|r| r.npc.as_str() == "Metadata/NPC/Act6/Lilly" && r.classes == Classes::All)
            .map(|r| &r.gem)
            .collect();
        sold.sort();
        assert_eq!(sold, gems.keys().collect::<Vec<_>>());
    }
}

#[test]
fn npc_tie_uses_act_and_non_null_shop_set() {
    for (name, act, expected) in [
        ("Clarissa", 3, "Metadata/NPC/Act3/ClarissaTown"),
        ("Nessa", 1, "Metadata/NPC/Act1/Nessa"),
        ("Lilly Roth", 6, "Metadata/NPC/Act6/Lilly"),
        ("Lilly Roth", 10, "Metadata/NPC/Act10/Lilly"),
    ] {
        let (mut names, gems, rewards) = npc_cases();
        names.quests.get_mut(&"q1".into()).unwrap().act = act;
        let mut r = row();
        r.npc = Some(name.into());
        r.act = Some(act);
        let report = map_rows(
            &[r],
            &names,
            &gems,
            &rewards,
            &shops(),
            &Exceptions::default(),
            "time",
        );
        assert!(report.vendor.unresolved.is_empty());
        assert_eq!(report.vendor.rewards[0].npc.as_str(), expected);
    }
}

#[test]
fn npc_tie_zero_or_multiple_shops_stays_unresolved() {
    let (mut names, gems, rewards) = npc_cases();
    names.quests.get_mut(&"q1".into()).unwrap().act = 3;
    let mut r = row();
    r.npc = Some("Clarissa".into());
    r.act = Some(3);
    for (shops, expected) in [
        (
            std::collections::BTreeMap::new(),
            "no NPC matches act and ShopSet",
        ),
        (
            std::collections::BTreeMap::from([
                ("Metadata/NPC/Act3/ClarissaTown".into(), 3),
                ("Metadata/NPC/Act3/ClarissaSlums".into(), 3),
            ]),
            "ambiguous NPC after act and ShopSet",
        ),
    ] {
        let report = map_rows(
            &[r.clone()],
            &names,
            &gems,
            &rewards,
            &shops,
            &Exceptions::default(),
            "time",
        );
        assert!(report.vendor.rewards.is_empty());
        assert_eq!(report.vendor.unresolved.len(), 1);
        assert!(report.vendor.unresolved[0].reason.contains(expected));
    }
}

#[test]
fn single_npc_and_explicit_alias_do_not_require_shop_filtering() {
    let (names, gems, rewards) = data();
    let report = map_rows(
        &[row()],
        &names,
        &gems,
        &rewards,
        &std::collections::BTreeMap::new(),
        &Exceptions::default(),
        "time",
    );
    assert_eq!(report.vendor.rewards[0].npc.as_str(), "npc1");
    let (mut names, gems, rewards) = npc_cases();
    names.quests.get_mut(&"q1".into()).unwrap().act = 3;
    let mut r = row();
    r.npc = Some("Clarissa".into());
    r.act = Some(3);
    let aliases: Exceptions = toml::from_str("[[npc_alias]]\nname='Clarissa'\nnpc='Metadata/NPC/Act3/ClarissaSlums'\nreason='fixture alias'\nchecked_on='2026-11-18'\n").unwrap();
    let report = map_rows(&[r], &names, &gems, &rewards, &shops(), &aliases, "time");
    assert_eq!(
        report.vendor.rewards[0].npc.as_str(),
        "Metadata/NPC/Act3/ClarissaSlums"
    );
}
#[test]
fn quest_split_and_skip_rules_apply() {
    let ex: Exceptions = toml::from_str("[[quest_rule]]\nquest='q1'\ntarget_offer='split-offer'\nreason='fixture split'\nchecked_on='2026-11-17'\n").unwrap();
    let report = map(&[row()], &ex);
    assert_eq!(report.vendor.rewards[0].quest.as_str(), "q2");
    assert_eq!(report.vendor.rewards[0].npc.as_str(), "npc1");
    let skip: Exceptions = toml::from_str("[[quest_rule]]\nquest='q1'\nskip=true\nreason='fixture obsolete'\nchecked_on='2026-11-17'\n").unwrap();
    let report = map(&[row(), row()], &skip);
    assert!(report.vendor.rewards.is_empty());
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["skipped"][0]["rows"], 2);
    assert_eq!(json["skipped"][0]["reason"], "fixture obsolete");
}
#[test]
fn normalized_cargo_keys_are_read() {
    let r = row();
    assert_eq!(r.quest_id.as_deref(), Some("q1"));
    assert_eq!(
        r.metadata_id.as_deref(),
        Some("Metadata/Items/Gems/FixtureA")
    );
    assert_eq!(
        r.class_ids,
        "Str, Dex, Int, StrDex, StrInt, DexInt, StrDexInt"
    );
    let text = include_str!("../../tests/fixtures/cargo_page.json")
        .replace("quest id", "quest_id")
        .replace("metadata id", "metadata_id")
        .replace("class ids", "class_ids");
    assert_eq!(
        parse_page(&text).unwrap()[0].quest_id.as_deref(),
        Some("q1")
    );
}
#[test]
fn html_200_is_not_cargo_success() {
    for text in [
        "<html>bot check</html>",
        r#"{"error":{"code":"badquery"}}"#,
        r#"{}"#,
        r#"{"cargoquery":[{"title":{"wiki_page":"missing fields"}}]}"#,
    ] {
        assert!(parse_page(text).is_err(), "{text}");
    }
    assert!(parse_page(r#"{"cargoquery":[]}"#).unwrap().is_empty());
}
#[test]
fn p05_uses_server_count_and_unique_gems_not_reward_rows() {
    let mut report = map(&vec![row(); 1308], &Exceptions::default());
    report.server_count = Some(1308);
    assert_eq!(
        (report.rows, report.wiki_gems, report.matched_gems),
        (1308, 1, 1)
    );
    assert!(report.passes_p05());
    report.server_count = Some(1306);
    assert!(!report.passes_p05());
    report.server_count = Some(1308);
    report.duplicate_rows = 1;
    assert!(!report.passes_p05());
    let mut rows = vec![row(); 1308];
    rows[0].metadata_id = Some("unknown".into());
    let mut report = map(&rows, &Exceptions::default());
    report.server_count = Some(1308);
    assert_eq!((report.wiki_gems, report.matched_gems), (2, 1));
    assert!(!report.passes_p05());
    assert!(!map(&[], &Exceptions::default()).passes_p05());
    assert!(!map(&[row()], &Exceptions::default()).passes_p05());
}

#[test]
fn p05_counts_metadata_and_title_rows_for_the_same_gem_once() {
    let with_metadata = row();
    let title_only = CargoRow {
        row_id: with_metadata.row_id + 1,
        wiki_page: "Fixture A".into(),
        metadata_id: None,
        ..with_metadata.clone()
    };
    let mut report = map(&[with_metadata, title_only], &Exceptions::default());
    report.server_count = Some(2);
    assert_eq!(report.vendor.rewards.len(), 2);
    assert_eq!((report.wiki_gems, report.matched_gems), (1, 1));
    assert!(report.passes_p05());
}

#[test]
fn unresolved_quest_or_npc_rows_do_not_count_toward_p05_matched_gems() {
    let mut bad = row();
    bad.npc = None;
    let mut report = map(&[bad], &Exceptions::default());
    report.server_count = Some(1);
    assert!(report.vendor.rewards.is_empty());
    assert_eq!(report.vendor.unresolved.len(), 1);
    assert_eq!(report.wiki_gems, 1);
    assert_eq!(report.matched_gems, 0);
    assert!(!report.passes_p05());

    let skip: Exceptions = toml::from_str(
        "[[quest_rule]]\nquest='q1'\nskip=true\nreason='fixture obsolete'\nchecked_on='2026-11-17'\n",
    )
    .unwrap();
    let mut skipped_report = map(&[row()], &skip);
    skipped_report.server_count = Some(1);
    assert!(skipped_report.vendor.rewards.is_empty());
    assert!(skipped_report.vendor.unresolved.is_empty());
    assert_eq!(skipped_report.wiki_gems, 1);
    assert_eq!(skipped_report.matched_gems, 1);
    assert!(skipped_report.passes_p05());
}
