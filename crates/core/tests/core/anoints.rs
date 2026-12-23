use exile_core::{anoints::*, game::Game};

#[test]
fn parses_both_vendor_schemas_preserving_oil_order() {
    let poe1 = AnointDatabase::parse(
        Game::Poe1,
        r#"{
        "_timestamp":"test",
        "amulets":{"_ignored":false,"Vitality":{"recipe":"10, 1, 10","stats":["Life"]}},
        "rings":[{"recipe":"5, 1","stats":["Tower Damage"]}]
    }"#,
    )
    .unwrap();
    assert_eq!(poe1.amulets[0].name.as_deref(), Some("Vitality"));
    assert_eq!(poe1.amulets[0].oils, [10, 1, 10]);
    assert_eq!(poe1.rings[0].name, None);
    assert_eq!(poe1.rings[0].oils, [5, 1]);

    let poe2 = AnointDatabase::parse(
        Game::Poe2,
        r#"{
        "_timestamp":"test","Ward":{"recipe":"13, 3, 2","stats":["Energy-shield"]}
    }"#,
    )
    .unwrap();
    assert_eq!(poe2.amulets[0].oils, [13, 3, 2]);
    assert!(poe2.rings.is_empty());
    for recipe in ["0, 1, 2", "14, 1, 2", "1, 2", "1, x, 2"] {
        let raw = format!(r#"{{"Ward":{{"recipe":"{recipe}","stats":[]}}}}"#);
        assert!(AnointDatabase::parse(Game::Poe2, &raw).is_err());
    }
}

#[test]
fn upgrades_only_deficits_and_reserves_lower_tier_requirements() {
    assert!(can_craft(&[3, 2, 1], &[7, 2], true, 13));
    assert!(!can_craft(&[3, 2, 1], &[6, 2], true, 13));
    assert!(!can_craft(&[3, 2, 1], &[7, 2], false, 13));
    assert!(can_craft(&[3, 2, 1], &[1, 1, 1], false, 13));
    assert!(can_craft(&[13, 13, 13], &[1_594_323], true, 13));
    assert!(can_craft(&[10], &[19_683], true, 10));
    assert!(!can_craft(&[14], &[u32::MAX; 13], true, 13));
    for tier in 11..=13 {
        assert!(!can_craft(&[tier], &[u32::MAX; 10], true, 10));
    }
    assert!(can_craft(&[14], &[1; 14], true, 13));
    assert!(!can_craft(&[13; 10_000], &[u32::MAX], true, 13));
    for oils in [&[][..], &[0], &[15]] {
        assert!(!can_craft(oils, &[u32::MAX; 16], true, 13));
    }
    assert!(!can_craft(&[255, 255], &[u32::MAX], true, 255));
}

#[test]
fn missing_oils_count_each_stocked_oil_once() {
    assert_eq!(missing_oils(&[3, 3, 1], &[1, 0, 1]), [false, true, false]);
    assert_eq!(missing_oils(&[2, 2, 2], &[0, 3]), [false, false, false]);
    assert_eq!(missing_oils(&[0, 9], &[1, 1]), [true, true]);
    assert_eq!(missing_oils(&[1, 2], &[]), [true, true]);
}

#[test]
fn costs_saturate_and_sort_by_base_tier_equivalent() {
    let mut recipes = [[3, 1], [2, 2], [2, 1]];
    recipes.sort_by_key(|recipe| recipe_cost(recipe));
    assert_eq!(recipes.map(|oils| recipe_cost(&oils)), [4, 6, 10]);
    assert_eq!(recipe_cost(&[0, 14, 14]), 3_188_646);
    assert_eq!(recipe_cost(&[255, 255]), u64::MAX);
}

#[test]
fn keywords_match_case_insensitively_with_include_and_exclude() {
    let db = AnointDatabase::parse(
        Game::Poe2,
        r#"{
        "Vital Ward":{"recipe":"1,1,1","stats":["Maximum LIFE","Energy-shield"]},
        "Other":{"recipe":"1,1,2","stats":["Lightning Resistance"]}
    }"#,
    )
    .unwrap();
    let available = available_keywords(&db.amulets);
    assert_eq!(
        available
            .iter()
            .map(|&i| KEYWORDS[i].label)
            .collect::<Vec<_>>(),
        ["생명력", "에너지 보호막", "저항", "번개"]
    );
    let recipe = db
        .amulets
        .iter()
        .find(|r| r.name.as_deref() == Some("Vital Ward"))
        .unwrap();
    let [life, shield, resistance, ..] = available[..] else {
        panic!("missing chips")
    };
    assert!(matches_keywords(recipe, &[life, shield], &[resistance]));
    assert!(!matches_keywords(recipe, &[life, resistance], &[]));
    assert!(!matches_keywords(recipe, &[life], &[shield]));
}

#[test]
fn missing_and_invalid_vendor_data_leave_an_empty_database() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        AnointDatabase::load(Game::Poe2, dir.path()).1,
        LoadStatus::Missing
    );
    let path = dir.path().join(VENDOR_PATH);
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "invalid").unwrap();
    let (db, status) = AnointDatabase::load(Game::Poe2, dir.path());
    assert_eq!(status, LoadStatus::Invalid);
    assert!(db.amulets.is_empty());
    std::fs::write(path, r#"{"Ward":{"recipe":"1,2,3","stats":[]}}"#).unwrap();
    assert_eq!(
        AnointDatabase::load(Game::Poe2, dir.path()).1,
        LoadStatus::Loaded(1)
    );
    let stock = dir.path().join(STOCK_FILE);
    exile_core::state::store::save_atomic(&stock, &[2u32, 3]).unwrap();
    let (loaded, status) = load_stock(Game::Poe2, &stock);
    assert!(matches!(status, StockLoadStatus::Loaded));
    assert_eq!(loaded.len(), 13);
    assert_eq!(&loaded[..3], &[2, 3, 0]);
}

#[test]
fn corrupt_stock_is_preserved_before_first_edit() {
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(STOCK_FILE);
    let backup = dir.path().join("anoints_stock.json.corrupt");
    let original = b"[17,";
    fs::write(&path, original).unwrap();

    fs::write(&backup, b"older backup").unwrap();
    let (mut stock, status) = load_stock(Game::Poe2, &path);
    assert!(matches!(
        status,
        StockLoadStatus::Corrupt {
            backup_saved: false,
            ..
        }
    ));
    stock[0] += 1;
    assert!(status.save(&path, &stock).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(&backup).unwrap(), b"older backup");

    fs::remove_file(&backup).unwrap();
    let (mut stock, status) = load_stock(Game::Poe2, &path);
    assert!(matches!(
        status,
        StockLoadStatus::Corrupt {
            backup_saved: true,
            ..
        }
    ));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(&backup).unwrap(), original);
    stock[0] += 1;
    status.save(&path, &stock).unwrap();
    assert_eq!(load_stock(Game::Poe2, &path).0, stock);
    assert_eq!(fs::read(&backup).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn unreadable_stock_blocks_first_edit_even_after_handle_is_released() {
    use std::{fs, os::windows::fs::OpenOptionsExt as _};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(STOCK_FILE);
    let original = b"[17,23]";
    fs::write(&path, original).unwrap();
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let (mut stock, status) = load_stock(Game::Poe2, &path);
    assert!(matches!(status, StockLoadStatus::ReadError(_)));
    drop(locked);
    stock[0] += 1;
    assert!(status.save(&path, &stock).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn critical_keyword_matches_full_and_abbreviated_vendor_stats() {
    let poe1 = include_str!("../../../../tools/datapack/anoints/poe1/anoints.json");
    let poe2 = include_str!("../../../../tools/datapack/anoints/poe2/anoints.json");
    let poe1 = AnointDatabase::parse(Game::Poe1, poe1).unwrap();
    let poe2 = AnointDatabase::parse(Game::Poe2, poe2).unwrap();
    let crit = KEYWORDS.iter().position(|k| k.label == "치명타").unwrap();
    for (db, name, expected) in [
        (&poe1, "Assassination", true),
        (&poe1, "Throatseeker", true),
        (&poe1, "Careful Conservationist", true),
        (&poe1, "Acrimony", false),
        (&poe2, "Critical Exploit", true),
        (&poe2, "Deadly Invocations", true),
        (&poe2, "Aspiring Genius", true),
        (&poe2, "Acceleration", false),
    ] {
        let recipe = db
            .amulets
            .iter()
            .find(|r| r.name.as_deref() == Some(name))
            .expect(name);
        assert_eq!(matches_keywords(recipe, &[crit], &[]), expected, "{name}");
        assert_eq!(matches_keywords(recipe, &[], &[crit]), !expected, "{name}");
    }
}

#[test]
fn fire_keyword_distinguishes_elemental_effects_from_firing_projectiles() {
    let fire = KEYWORDS.iter().position(|k| k.label == "화염").unwrap();
    for (stat, is_fire) in [
        ("Bow Attacks fire an additional Arrow", false),
        ("Attacks fire an additional Projectile", false),
        ("Ammunition fired in the past 10 seconds", false),
        ("Grenade Skills Fire an additional Projectile", false),
        ("Freezebolt Towers fire 2 additional Projectiles", false),
        ("+10% to Fire Damage-over-Time Multiplier", true),
        ("Extra Fire Damage for every different Grenade fired", true),
        ("+8% to Fire Resistance", true),
        ("5% increased Cast Speed with fire skills", true),
        ("The next Fire Spell you cast yourself", true),
        ("+1 to maximum Fire Infusions", true),
        ("Fireball Towers fire an additional 2 Projectiles", true),
        ("deal full damage to Fire Enemies", true),
    ] {
        let recipe = AnointRecipe {
            name: None,
            oils: vec![],
            stats: vec![stat.to_owned()],
        };
        assert_eq!(matches_keywords(&recipe, &[fire], &[]), is_fire, "{stat}");
        assert_eq!(matches_keywords(&recipe, &[], &[fire]), !is_fire, "{stat}");
    }
}
