use exile_core::{anoints::*, game::Game};

fn amulets(recipes: &str) -> String {
    format!(r#"{{"amulets":[{recipes}],"rings":[]}}"#)
}

#[test]
fn parses_recipes_preserving_oil_order_and_rejects_impossible_ones() {
    let db = AnointDatabase::parse(
        Game::Poe1,
        r#"{
        "amulets":[{"name":"Vitality","oils":[10,1,10],"stats":["생명력"]}],
        "rings":[{"oils":[5,1],"stats":["탑의 피해"]}]
    }"#,
    )
    .unwrap();
    assert_eq!(db.amulets[0].name.as_deref(), Some("Vitality"));
    assert_eq!(db.amulets[0].oils, [10, 1, 10]);
    assert_eq!(db.rings[0].name, None);
    assert_eq!(db.rings[0].oils, [5, 1]);

    let ward = |oils: &str| amulets(&format!(r#"{{"name":"Ward","oils":{oils},"stats":[]}}"#));
    let poe2 = |oils: &str| AnointDatabase::parse(Game::Poe2, &ward(oils));
    assert_eq!(poe2("[13,3,2]").unwrap().amulets[0].oils, [13, 3, 2]);
    assert!(AnointDatabase::parse(Game::Poe1, &ward("[14,1,2]")).is_ok());
    for oils in ["[0,1,2]", "[14,1,2]", "[1,2]", "[256,1,2]"] {
        assert!(poe2(oils).is_err(), "{oils}");
    }
}

#[test]
fn recipe_and_stock_accept_the_same_tiers_including_unforgeable_ones() {
    for game in [Game::Poe1, Game::Poe2] {
        let last = tiers(game).len() as u8;
        for (tier, valid) in [(0, false), (1, true), (last, true), (last + 1, false)] {
            let oils = [tier, 1, 1];
            let json = amulets(&format!(r#"{{"oils":{oils:?},"stats":[]}}"#));
            assert_eq!(AnointDatabase::parse(game, &json).is_ok(), valid);
            assert_eq!(
                can_craft(&oils, &[3; 16], true, max_craftable_tier(game)),
                valid
            );
        }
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
fn keywords_match_effect_text_with_include_and_exclude() {
    let db = AnointDatabase::parse(
        Game::Poe2,
        &amulets(
            r#"{"name":"Vital Ward","oils":[1,1,1],"stats":["최대 생명력 5% 증가","에너지 보호막 +20"]},
            {"name":"Other","oils":[1,1,2],"stats":["번개 저항 +10%"]}"#,
        ),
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
fn missing_and_invalid_recipes_leave_an_empty_database() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        AnointDatabase::load(Game::Poe2, dir.path()).1,
        LoadStatus::Missing
    );
    let path = dir.path().join(RECIPES_FILE);
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "invalid").unwrap();
    let (db, status) = AnointDatabase::load(Game::Poe2, dir.path());
    assert_eq!(status, LoadStatus::Invalid);
    assert!(db.amulets.is_empty());
    std::fs::write(
        path,
        amulets(r#"{"name":"Ward","oils":[1,2,3],"stats":[]}"#),
    )
    .unwrap();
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
fn stock_with_utf8_bom_loads_without_recovery() {
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(STOCK_FILE);
    let original = b"\xEF\xBB\xBF[17,23,0,0,0,0,0,0,0,0,0,0,0,0]";
    fs::write(&path, original).unwrap();

    let (stock, status) = load_stock(Game::Poe1, &path);
    assert!(matches!(status, StockLoadStatus::Loaded));
    assert_eq!(stock, [17, 23, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!dir.path().join("anoints_stock.json.corrupt").exists());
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
    let (_, status) = load_stock(Game::Poe2, &path);
    assert!(matches!(
        status,
        StockLoadStatus::Corrupt {
            backup_saved: false,
            ..
        }
    ));
    assert!(!status.writable());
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
    assert!(status.writable());
    fs::write(&path, exile_core::state::store::to_json_bytes(&stock)).unwrap();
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
    let (_, status) = load_stock(Game::Poe2, &path);
    assert!(matches!(status, StockLoadStatus::ReadError(_)));
    drop(locked);
    assert!(!status.writable());
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn keywords_read_client_wording_without_matching_inside_other_words() {
    let matches = |label: &str, stat: &str| {
        let index = KEYWORDS.iter().position(|k| k.label == label).unwrap();
        let recipe = AnointRecipe {
            name: None,
            oils: vec![],
            stats: vec![stat.to_owned()],
        };
        let included = matches_keywords(&recipe, &[index], &[]);
        assert_ne!(included, matches_keywords(&recipe, &[], &[index]), "{stat}");
        included
    };
    for (label, stat, expected) in [
        ("회피", "방어도 및 회피 25% 증가", true),
        ("회피", "30%의 확률로 중독 긴급회피", false),
        ("지속 피해", "지속 피해 배율 +15%", true),
        ("지속 피해", "지속 화염 피해 배율 +12%", true),
        ("지속 피해", "스킬 효과 지속시간 16% 감소", false),
        ("막기", "최근 4초 이내 막아낸 경우 가시 피해 75% 증가", true),
        ("화염", "화염 저항 +24%", true),
        ("화염", "활 공격 시 추가 투사체 발사", false),
        ("탑", "냉각의 탑의 피해 25% 증가", true),
    ] {
        assert_eq!(matches(label, stat), expected, "{label}: {stat}");
    }
}
