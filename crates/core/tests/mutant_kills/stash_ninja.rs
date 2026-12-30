use exile_core::{
    game::Game,
    stash_ninja::{
        GroupId, PriceCache, Tab, Unit,
        config::{Config, Edit, ProfileText, Scope},
        mirror::MarketMirror,
    },
};

#[test]
fn tab_limits_survive_a_reload_with_global_profiles_enabled() {
    let mut config = Config::new(Game::Poe2);
    let tab = Tab::Ritual;
    for (scope, bot) in [(Scope::Global, "8"), (Scope::Tab(tab), "2.5")] {
        let edit = Edit::Profile {
            scope,
            index: 4,
            text: ProfileText {
                unit: Some(Unit::Chaos),
                bot: bot.into(),
                top: String::new(),
            },
        };
        assert!(config.apply(&edit, |_| 0));
    }
    assert!(config.apply(&Edit::UseGlobal(true), |_| 0));

    let bytes = serde_json::to_vec(&config).unwrap();
    let mut saved = Config::from_json(&bytes, Game::Poe2).unwrap();
    assert_eq!(saved.scope(tab), Scope::Global);
    assert_eq!(saved.profiles(tab)[4].bot, Some(8.0));
    assert!(saved.apply(&Edit::UseGlobal(false), |_| 0));
    assert_eq!(saved.scope(tab), Scope::Tab(tab));
    assert_eq!(saved.profiles(tab)[4].bot, Some(2.5));
    assert_eq!(saved.profiles(tab)[4].unit, Some(Unit::Chaos));
}

#[test]
fn a_day_old_index_still_identifies_the_league_for_fresh_mirror_prices() {
    let now = 100_000;
    let file = serde_json::json!({
        "format_version": 1, "game": "poe2", "generated_at": now,
        "index_fetched_at": now - 86_400,
        "index_state": r#"{"economyLeagues":[{"name":"Test","displayName":"Test"}]}"#,
        "leagues": {"Test": {"Currency": {
            "fetched_at": now - 100,
            "body": r#"{"core":{"primary":"chaos"},"lines":[{"id":"orb","primaryValue":3}]}"#
        }}}
    });
    let bytes = serde_json::to_vec(&file).unwrap();
    let mirror = MarketMirror::parse(&bytes, Game::Poe2, now).unwrap();
    let leagues = mirror.leagues().unwrap();
    let group = GroupId::Currency;
    let prices = mirror
        .collect_price_group(Game::Poe2, group, &leagues[0].name, now)
        .unwrap();
    let mut cache = PriceCache::default();
    cache.groups.insert(group, prices);
    assert!(!cache.stale(group, "Test", now));
    assert!(cache.stale(group, "Standard", now));

    let expired = MarketMirror::parse(&bytes, Game::Poe2, now + 1).unwrap();
    assert!(expired.leagues().is_err());
}

#[test]
fn tab_selectors_and_price_notices_use_the_saved_identifiers() {
    assert_eq!(Tab::Currency1.to_string(), "currency1");
    assert_eq!(Tab::SoulCores.to_string(), "soulcores");
    assert_eq!(GroupId::SoulCores.to_string(), "soulcores");
    assert_eq!(GroupId::UncutGems.to_string(), "uncut-gems");
}
