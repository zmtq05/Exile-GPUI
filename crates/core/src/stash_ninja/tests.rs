use super::*;

fn placement(layout: &Layout, tab: Tab, height: i32) -> Placement {
    let t = &layout.tabs[layout.tab(tab).unwrap()];
    Placement {
        height,
        gap: t.default_gap(height),
        in_folder: false,
        offset: (0, 0),
    }
}

fn slot<'a>(slots: &'a [Slot], name: &str) -> &'a Slot {
    slots
        .iter()
        .find(|s| s.item_name() == Some(name))
        .unwrap_or_else(|| panic!("{name} 칸 없음"))
}

fn tab_slots(layout: &Layout, tab: Tab, p: Placement) -> Vec<Slot> {
    layout.tabs[layout.tab(tab).unwrap()].slots(p)
}

/// 열거형의 모든 탭.
const ALL: [Tab; 18] = [
    Tab::Abyss,
    Tab::Blight,
    Tab::Breach,
    Tab::Currency1,
    Tab::Currency2,
    Tab::Currency3,
    Tab::Delirium,
    Tab::Delve,
    Tab::Essences,
    Tab::Expedition,
    Tab::Fragments,
    Tab::Idols,
    Tab::Ritual,
    Tab::Runes1,
    Tab::Runes2,
    Tab::SoulCores,
    Tab::Threads,
    Tab::Ultimatum,
];

fn tabs_of(game: Game) -> Vec<Tab> {
    ALL.into_iter()
        .filter(|tab| tab.spec(game).is_some())
        .collect()
}

fn ids(layout: &Layout) -> Vec<Tab> {
    layout.tabs.iter().map(|t| t.id).collect()
}

#[test]
fn every_tab_of_a_folder_names_the_same_folder() {
    for game in [Game::Poe1, Game::Poe2] {
        for tab in tabs_of(game) {
            assert!(tab.folder(game).contains(&tab), "{tab}");
            for other in tab.folder(game) {
                assert_eq!(other.folder(game), tab.folder(game), "{tab} {other}");
            }
        }
    }
}

#[test]
fn saved_price_groups_keep_their_file_names_and_skip_unknown_ones() {
    let json = r#"{"groups":{"soulcores":{"league":"A","fetched_unix_secs":1,"prices":{}},"uncut-gems":{"league":"B","fetched_unix_secs":2,"prices":{}},"scarabs":["새 형식"]}}"#;
    let cache: PriceCache = serde_json::from_str(json).unwrap();
    assert_eq!(
        cache.groups.keys().copied().collect::<Vec<_>>(),
        [GroupId::SoulCores, GroupId::UncutGems]
    );
    let saved = serde_json::to_value(&cache).unwrap();
    assert_eq!(
        saved["groups"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["soulcores", "uncut-gems"]
    );
}

#[test]
fn embedded_layout_has_all_poe2_tabs() {
    let layout = Layout::poe2();
    assert_eq!(ids(&layout), tabs_of(Game::Poe2));
}

#[test]
fn zero_x_advances_by_box_and_gap_and_zero_y_keeps_previous() {
    let layout = Layout::poe2();
    let slots = tab_slots(&layout, Tab::Breach, placement(&layout, Tab::Breach, 1440));
    let splinter = slot(&slots, "breach splinter");
    assert_eq!(
        (splinter.x, splinter.y, splinter.width, splinter.height),
        (364, 305, 72, 72)
    );
    let stone = slot(&slots, "breachstone");
    assert_eq!((stone.x, stone.y), (364 + 72 + 18, 305));
}

#[test]
fn delirium_gap_keeps_its_numerator() {
    // 상류 74행 round(h × 7/480). 정수 하나로 나누는 식으로는 두 높이를 함께 맞출 수 없다.
    let layout = Layout::poe2();
    let delirium = &layout.tabs[layout.tab(Tab::Delirium).unwrap()];
    assert_eq!(delirium.default_gap(1600), 23);
    assert_eq!(delirium.default_gap(2160), 32);
}

#[test]
fn coordinates_scale_with_client_height() {
    let layout = Layout::poe2();
    let p = placement(&layout, Tab::Breach, 1080);
    assert_eq!(p.gap, 14);
    let slots = tab_slots(&layout, Tab::Breach, p);
    assert_eq!(slot(&slots, "breach splinter").x, 273);
    assert_eq!(slot(&slots, "breachstone").x, 273 + 54 + 14);
    assert_eq!(slot(&slots, "breachstone").y, 228);
}

#[test]
fn folder_tabs_move_down_by_47_reference_pixels() {
    let layout = Layout::poe2();
    let p = Placement {
        in_folder: true,
        ..placement(&layout, Tab::Breach, 1440)
    };
    let slots = tab_slots(&layout, Tab::Breach, p);
    assert_eq!(slot(&slots, "breachstone").y, 305 + 47);
}

#[test]
fn offsets_and_gap_setting_apply_to_every_slot() {
    let layout = Layout::poe2();
    let p = Placement {
        gap: 0,
        offset: (10, -5),
        ..placement(&layout, Tab::Breach, 1440)
    };
    let slots = tab_slots(&layout, Tab::Breach, p);
    assert_eq!(slot(&slots, "breach splinter").x, 374);
    assert_eq!(
        (slot(&slots, "breachstone").x, slot(&slots, "breachstone").y),
        (364 + 72 + 10, 300)
    );
}

#[test]
fn duplicate_names_keep_the_last_slot_like_upstream() {
    let layout = Layout::poe2();
    let slots = tab_slots(&layout, Tab::Runes2, placement(&layout, Tab::Runes2, 1440));
    let vitality: Vec<_> = slots
        .iter()
        .filter(|s| s.item_name() == Some("rune of vitality"))
        .collect();
    assert_eq!(vitality.len(), 1);
    assert_eq!((vitality[0].x, vitality[0].y), (49, 637));
}

#[test]
fn sub_tab_buttons_are_square_and_name_their_target() {
    let layout = Layout::poe2();
    let slots = tab_slots(&layout, Tab::Idols, placement(&layout, Tab::Idols, 1440));
    let buttons: Vec<_> = slots
        .iter()
        .filter_map(|s| match &s.kind {
            SlotKind::Button { tab } => Some((*tab, s.x, s.y, s.width, s.height)),
            SlotKind::Item { .. } => None,
        })
        .collect();
    assert_eq!(
        buttons,
        [
            (Tab::Runes1, 243, 176, 72, 72),
            (Tab::Runes2, 326, 176, 72, 72),
            (Tab::SoulCores, 409, 176, 72, 72),
            // 상류는 x/1440을 소수 열 자리로 자른 뒤 곱해 내림하므로 491이 490이 된다.
            (Tab::Idols, 490, 176, 72, 72),
        ]
    );
}

#[test]
fn pick_uses_cursor_to_tell_tabs_sharing_a_name_apart() {
    let layout = Layout::poe2();
    let place = |t: &TabLayout| Placement {
        height: 1440,
        gap: t.default_gap(1440),
        in_folder: false,
        offset: (0, 0),
    };
    let breach = layout.tab(Tab::Breach).unwrap();
    let fragments = layout.tab(Tab::Fragments).unwrap();
    let at = |x, y| PhysicalPoint { x, y };
    assert_eq!(
        layout.pick("Breach Splinter", at(400, 340), place),
        Some(breach)
    );
    assert_eq!(
        layout.pick("breach splinter", at(113, 430), place),
        Some(fragments)
    );
    assert_eq!(layout.pick("Breach Splinter", at(700, 700), place), None);
    assert_eq!(layout.pick("Breachstone", at(400, 340), place), None);
    assert_eq!(layout.pick("Exalted Orb", at(400, 340), place), None);
}

#[test]
fn slot_bounds_include_both_edges() {
    let s = Slot {
        kind: SlotKind::Button { tab: Tab::Runes1 },
        x: 10,
        y: 20,
        width: 5,
        height: 7,
    };
    let at = |x, y| PhysicalPoint { x, y };
    assert!(s.contains(at(10, 20)) && s.contains(at(15, 27)));
    assert!(!s.contains(at(16, 25)) && !s.contains(at(10, 19)) && !s.contains(at(15, 28)));
}

#[test]
fn price_groups_and_types_follow_upstream() {
    assert_eq!(
        Tab::Currency1.spec(Game::Poe2).unwrap().group,
        GroupId::Currency
    );
    assert_eq!(Tab::Runes2.spec(Game::Poe2).unwrap().group, GroupId::Runes);
    assert_eq!(
        Tab::Breach.spec(Game::Poe2).unwrap().group,
        GroupId::Fragments
    );
    assert_eq!(Tab::Idols.spec(Game::Poe2).unwrap().group, GroupId::Idols);
    assert_eq!(
        GroupId::Expedition.fetch_types(Game::Poe2),
        ["Expedition", "Verisium"]
    );
    assert_eq!(GroupId::Ritual.fetch_types(Game::Poe2), ["Ritual"]);
    assert_eq!(
        GroupId::Fragments.fetch_types(Game::Poe2),
        ["Fragments", "Breach", "Ritual"]
    );
    // 상류는 균열 탭을 fragments로 바꾼 뒤 종류 표를 찾는다. Catalysts는 받지 않는다.
    assert_eq!(
        Tab::Breach
            .spec(Game::Poe2)
            .unwrap()
            .group
            .fetch_types(Game::Poe2),
        ["Fragments", "Breach", "Ritual"]
    );
    for tab in Layout::poe2().tabs {
        assert!(
            !tab.spec.group.fetch_types(Game::Poe2).is_empty(),
            "{}",
            tab.id
        );
    }
    assert_eq!(
        Tab::Idols.folder(Game::Poe2),
        [Tab::Runes1, Tab::Runes2, Tab::SoulCores, Tab::Idols]
    );
    assert_eq!(Tab::Breach.folder(Game::Poe2), [Tab::Breach]);
}

#[test]
fn panel_and_controller_geometry() {
    assert_eq!(panel_width(1440), 888);
    assert_eq!(controller_offset(1440), (346 - 48, 260 - 204));
    assert_eq!(button_size(Game::Poe2, Tab::Runes1, 1080), (54, 54));
}

fn price(units: [f64; 3], trend: &[f64]) -> Price {
    Price {
        name: String::new(),
        units: units.map(Some),
        trend: trend.iter().copied().map(Some).collect(),
    }
}

#[test]
fn profile_filter_uses_the_rounding_shown_on_badges() {
    let p = |bot, top, unit| Profile { bot, top, unit };
    let cheap = price([0.0004, 0.0, 0.0], &[]);
    assert!(p(None, Some(0.), Some(Unit::Chaos)).passes(&cheap));
    assert!(!p(None, Some(0.), Some(Unit::Chaos)).passes(&price([0.004, 0., 0.], &[])));
    assert!(p(Some(1.), Some(2.), Some(Unit::Divine)).passes(&price([0., 0., 2.0], &[])));
    assert!(!p(Some(1.), None, Some(Unit::Divine)).passes(&price([0., 0., 0.994], &[])));
    assert!(p(None, None, Some(Unit::Trend)).passes(&price([0.; 3], &[1., -50.])));
    assert!(!p(None, Some(-60.), Some(Unit::Trend)).passes(&price([0.; 3], &[-50.])));
    assert!(!p(None, None, None).passes(&cheap));
}

#[test]
fn disabled_current_profile_falls_back_to_first_enabled() {
    let mut profiles = default_profiles(Game::Poe2);
    assert_eq!(active_profile(&profiles, 3), Some(3));
    profiles[3].unit = None;
    profiles[0].unit = None;
    assert_eq!(active_profile(&profiles, 3), Some(1));
    for p in &mut profiles {
        p.unit = None;
    }
    assert_eq!(active_profile(&profiles, 0), None);
}

#[test]
fn badge_text_rounds_like_upstream() {
    let p = price([1234.56, 15.04, 0.123], &[3.5]);
    assert_eq!(badge_text(&p, Unit::Chaos), "1235");
    assert_eq!(badge_text(&p, Unit::Exalted), "15");
    assert_eq!(badge_text(&p, Unit::Divine), "0.12");
    assert_eq!(badge_text(&p, Unit::Trend), "+3.5%");
}

#[test]
fn parse_overview_converts_primary_value_to_three_units() {
    let json = r#"{
        "core": {"primary": "exalted", "rates": {"chaos": 0.5, "divine": 0.01}},
        "items": [{"id": "breachstone", "name": "Breachstone"}],
        "lines": [
            {"id": "breachstone", "primaryValue": 200, "sparkline": {"data": [1.5, 0, -2]}},
            {"id": "breach-splinter", "primaryValue": 2}
        ]
    }"#;
    let prices = parse_overview(json, Game::Poe2, GroupId::Fragments).unwrap();
    assert_eq!(
        prices["breachstone"],
        Price {
            name: "Breachstone".into(),
            ..price([100., 200., 2.], &[1.5, 0., -2.])
        }
    );
    assert!(prices["breach-splinter"].trend.is_empty());
}

#[test]
fn trend_gaps_survive_the_price_cache_and_show_a_dash() {
    let json = r#"{"core":{"primary":"chaos"},"lines":[
        {"id":"stone","primaryValue":40,"sparkline":{"data":[0,null,-2,null]}}
    ]}"#;
    let group = GroupId::Fragments;
    let prices = parse_overview(json, Game::Poe2, group).unwrap();
    let mut cache = PriceCache::default();
    cache.store(group, "A", 10, prices);
    let saved = serde_json::to_vec(&cache).unwrap();
    let restored = PriceCache::from_json(&saved, Game::Poe2).unwrap();
    let stone = restored.price(group, "A", "stone").unwrap();
    assert_eq!(
        serde_json::json!(stone.trend),
        serde_json::json!([0.0, null, -2.0, null])
    );
    assert_eq!(badge_text(&stone, Unit::Trend), view::NO_PRICE);
    assert_eq!(badge_text(&stone, Unit::Chaos), "40");
}

#[test]
fn trend_filter_distinguishes_missing_samples_from_zero() {
    let filter = Profile::new(None, Some(0.), Some(Unit::Trend));
    let zero = price([1.; 3], &[0.]);
    assert!(filter.passes(&zero));
    assert_eq!(badge_text(&zero, Unit::Trend), "0%");
    assert!(!filter.passes(&price([1.; 3], &[])));
    let mut gap = price([1.; 3], &[-1.]);
    gap.trend.push(None);
    assert!(!filter.passes(&gap));
}

#[test]
fn trend_without_samples_keeps_the_price_but_has_no_history() {
    let json = r#"{"core":{"primary":"chaos"},"lines":[
        {"id":"a","primaryValue":2,"sparkline":null},
        {"id":"b","primaryValue":2,"sparkline":{}},
        {"id":"c","primaryValue":2,"sparkline":{"data":null}},
        {"id":"d","primaryValue":2,"sparkline":{"data":[]}}
    ]}"#;
    let prices = parse_overview(json, Game::Poe1, GroupId::Fragments).unwrap();
    for id in ["a", "b", "c", "d"] {
        assert_eq!(prices[id].units, [Some(2.), None, None]);
        assert!(prices[id].trend.is_empty());
    }
}

#[test]
fn trend_in_older_caches_can_be_numeric_or_absent() {
    let saved = br#"{"groups":{"runes":{"league":"A","fetched_unix_secs":10,"prices":{
        "a":{"name":"","units":[1,2,3],"trend":[0,1.5]},
        "b":{"name":"","units":[1,2,3]}
    }}}}"#;
    let cache = PriceCache::from_json(saved, Game::Poe2).unwrap();
    let quote = |id| cache.price(GroupId::Runes, "A", id).unwrap();
    assert_eq!(quote("a"), price([1., 2., 3.], &[0., 1.5]));
    assert_eq!(quote("b"), price([1., 2., 3.], &[]));
}

#[test]
fn zero_exalted_quote_is_one_only_for_poe2() {
    let quote = |game, primary, value| {
        let json = serde_json::json!({
            "core": {"primary": primary, "rates": {"chaos": 2}},
            "lines": [{"id": "exalted", "primaryValue": value}]
        });
        parse_overview(&json.to_string(), game, GroupId::Currency).unwrap()["exalted"].units
    };
    assert_eq!(quote(Game::Poe2, "exalted", 0), [Some(2.), Some(1.), None]);
    assert_eq!(quote(Game::Poe2, "divine", 0), [None, Some(1.), None]);
    assert_eq!(quote(Game::Poe2, "exalted", 3), [Some(6.), Some(3.), None]);
    assert_eq!(quote(Game::Poe1, "exalted", 0), [Some(0.), None, None]);
}

#[test]
fn missing_exalted_quote_is_restored_only_for_nonempty_poe2_currency() {
    let body = r#"{"core":{"primary":"exalted","rates":{"chaos":2,"divine":0.01}},
        "lines":[{"id":"chaos","primaryValue":0.5}]}"#;
    let group = GroupId::Currency;
    let mut prices =
        view::collect_group(Game::Poe2, group, &[("Currency", Ok(body.into()))].into()).unwrap();
    let orb = prices.remove("exalted").expect("기준 화폐");
    assert_eq!(orb.units, [2., 1., 0.01].map(Some));
    assert_eq!(orb.name, "Exalted Orb");
    let mut cache = PriceCache::default();
    cache.store(group, "A", 10, prices.clone());
    cache.store(GroupId::Runes, "A", 10, prices);
    let bytes = serde_json::to_vec(&cache).unwrap();
    let restored = PriceCache::from_json(&bytes, Game::Poe2).unwrap();
    assert_eq!(
        restored.price(group, "A", "exalted").unwrap().units,
        orb.units
    );
    assert_eq!(
        restored.price(GroupId::Runes, "A", "exalted"),
        Err(NoPrice::NotListed)
    );
    assert_eq!(PriceCache::from_json(&bytes, Game::Poe1).unwrap(), cache);
    cache.failed(group, "B", 20);
    let empty = PriceCache::from_json(&serde_json::to_vec(&cache).unwrap(), Game::Poe2).unwrap();
    assert_eq!(empty.price(group, "B", "exalted"), Err(NoPrice::NotFetched));
}

#[test]
fn cached_zero_exalted_quote_uses_the_same_currency_group() {
    let saved = br#"{"groups":{"currency":{"league":"A","fetched_unix_secs":10,"prices":{
        "exalted":{"name":"Exalted Orb","units":[0,0,0]},
        "chaos":{"name":"Chaos Orb","units":[1,0.5,0.005]}
    }}}}"#;
    let quote = |game| {
        let mut cache = PriceCache::from_json(saved, game).unwrap();
        cache.failed(GroupId::Currency, "A", 20);
        cache
            .price(GroupId::Currency, "A", "exalted")
            .unwrap()
            .units
    };
    assert_eq!(quote(Game::Poe2), [2., 1., 0.01].map(Some));
    assert_eq!(quote(Game::Poe1), [Some(0.); 3]);
}

#[test]
fn price_cache_refetches_after_61_minutes_league_change_or_failure() {
    let mut cache = PriceCache::default();
    assert!(cache.stale(GroupId::Runes, "A", 10_000));
    let prices = BTreeMap::from([("x".to_string(), price([1., 2., 3.], &[]))]);
    cache.store(GroupId::Runes, "A", 10_000, prices);
    assert!(!cache.stale(GroupId::Runes, "A", 10_000 + PRICE_TTL_SECS - 1));
    assert!(cache.stale(GroupId::Runes, "A", 10_000 + PRICE_TTL_SECS));
    assert!(cache.stale(GroupId::Runes, "B", 10_001));
    assert_eq!(
        cache.price(GroupId::Runes, "A", "x").unwrap().units,
        [1., 2., 3.].map(Some)
    );
    assert_eq!(
        cache.price(GroupId::Runes, "B", "x"),
        Err(NoPrice::NotFetched)
    );

    cache.failed(GroupId::Runes, "A", 20_000);
    assert_eq!(
        cache.price(GroupId::Runes, "A", "x").unwrap().units,
        [1., 2., 3.].map(Some)
    );
    assert!(!cache.stale(GroupId::Runes, "A", 20_000 + 11 * 60 - 1));
    assert!(cache.stale(GroupId::Runes, "A", 20_000 + 11 * 60));

    cache.failed(GroupId::Runes, "B", 30_000);
    assert_eq!(
        cache.price(GroupId::Runes, "B", "x"),
        Err(NoPrice::NotFetched)
    );
    let cache = PriceCache::from_json(&serde_json::to_vec(&cache).unwrap(), Game::Poe2).unwrap();
    assert_eq!(
        cache.price(GroupId::Runes, "A", "x").unwrap().units,
        [1., 2., 3.].map(Some)
    );
    assert!(cache.stale(GroupId::Runes, "A", 30_001));
    assert!(!cache.stale(GroupId::Runes, "B", 30_000 + RETRY_SECS - 1));
    assert!(cache.stale(GroupId::Runes, "B", 30_000 + RETRY_SECS));
    assert!(cache.stale(GroupId::Runes, "C", 30_001));
}

#[test]
fn pick_refuses_when_two_tabs_have_the_name_under_the_cursor() {
    let layout = Layout::parse(
        r#"{"breach": [[100, 100, "x", "x"]], "fragments": [[100, 100, "x", "x"]]}"#,
        Game::Poe2,
    )
    .unwrap();
    let place = |_: &TabLayout| Placement {
        height: 1440,
        gap: 0,
        in_folder: false,
        offset: (0, 0),
    };
    assert_eq!(
        layout.pick("x", PhysicalPoint { x: 110, y: 110 }, place),
        None
    );
}

#[test]
fn parse_rejects_tabs_missing_from_the_tab_table() {
    assert!(Layout::parse(r#"{"scarabs": [[1, 1, "x", "x"]]}"#, Game::Poe2).is_err());
    assert!(Layout::parse(r#"{"breach": [[1, 1]]}"#, Game::Poe2).is_err());
}

#[test]
fn badge_rounds_half_away_from_zero_like_the_filter() {
    // 하한 0.13 프로필을 통과한 0.125가 배지에 0.12로 보이면 안 된다.
    let p = price([0.125, 10.25, 1000.5], &[]);
    let profile = Profile {
        bot: Some(0.13),
        top: None,
        unit: Some(Unit::Chaos),
    };
    assert!(profile.passes(&p));
    assert_eq!(badge_text(&p, Unit::Chaos), "0.13");
    assert_eq!(badge_text(&p, Unit::Exalted), "10.3");
    assert_eq!(badge_text(&p, Unit::Divine), "1001");
}

#[test]
fn empty_price_list_keeps_old_prices_and_retries_like_a_failure() {
    let mut cache = PriceCache::default();
    let prices = BTreeMap::from([("x".to_string(), price([1., 2., 3.], &[]))]);
    cache.store(GroupId::Runes, "A", 10_000, prices);
    cache.store(GroupId::Runes, "A", 20_000, BTreeMap::new());
    assert_eq!(
        cache.price(GroupId::Runes, "A", "x").unwrap().units,
        [1., 2., 3.].map(Some)
    );
    assert!(!cache.stale(GroupId::Runes, "A", 20_000 + 11 * 60 - 1));
    assert!(cache.stale(GroupId::Runes, "A", 20_000 + 11 * 60));
}

#[test]
fn hover_needs_the_cursor_inside_the_panel_and_a_slot() {
    let layout = Layout::poe2();
    let p = placement(&layout, Tab::Breach, 1440);
    let slots = layout.tabs[layout.tab(Tab::Breach).unwrap()].slots(p);
    let hit = hover(&slots, PhysicalPoint { x: 400, y: 340 }).unwrap();
    assert_eq!(slots[hit].item_name(), Some("breach splinter"));
    assert_eq!(hover(&slots, PhysicalPoint { x: 10, y: 10 }), None);
    assert!(in_panel(PhysicalPoint { x: 888, y: 1440 }, 1440, (0, 0)));
    assert!(!in_panel(PhysicalPoint { x: 889, y: 10 }, 1440, (0, 0)));
    assert!(in_panel(PhysicalPoint { x: 889, y: 10 }, 1440, (5, 0)));
}

#[test]
fn poe2_special_essences_sit_in_the_1_0_1_rows() {
    let layout = Layout::poe2();
    let p = placement(&layout, Tab::Essences, 1440);
    let slots = tab_slots(&layout, Tab::Essences, p);
    for (y, names) in [
        (683, ["essence of hysteria", "essence of horror"]),
        (764, ["essence of delirium", "essence of insanity"]),
        (845, ["essence of the abyss", "essence of the breach"]),
        (926, ["essence of the sanguar", "bloodbound essence"]),
    ] {
        for (x, name) in [379, 451].into_iter().zip(names) {
            let cursor = PhysicalPoint {
                x: x + 30,
                y: y + 30,
            };
            let hit = hover(&slots, cursor).unwrap();
            assert_eq!(slots[hit].item_name(), Some(name));
            assert_eq!(
                layout.pick(name, cursor, |tab| placement(&layout, tab.id, 1440)),
                layout.tab(Tab::Essences)
            );
        }
    }
}

#[test]
fn hovering_an_item_hides_every_other_badge_and_the_buttons() {
    let layout = Layout::poe2();
    let p = placement(&layout, Tab::Runes1, 1440);
    let slots = layout.tabs[layout.tab(Tab::Runes1).unwrap()].slots(p);
    let profile = Profile {
        bot: Some(0.),
        top: None,
        unit: Some(Unit::Chaos),
    };
    let price = |_: &str| {
        Ok(Price {
            name: String::new(),
            units: [Some(1.), None, None],
            trend: vec![],
        })
    };
    let all = visible_slots(&slots, Some(&profile), price, |_| false, None);
    assert_eq!(all.len(), slots.len());
    let item = slots.iter().position(|s| s.item_name().is_some()).unwrap();
    assert_eq!(
        visible_slots(&slots, Some(&profile), price, |_| false, Some(item)),
        [item]
    );
    let button = slots
        .iter()
        .position(|s| matches!(s.kind, SlotKind::Button { .. }))
        .unwrap();
    assert_eq!(
        visible_slots(&slots, Some(&profile), price, |_| false, Some(button)),
        all
    );
    let buttons = slots
        .iter()
        .filter(|s| matches!(s.kind, SlotKind::Button { .. }))
        .count();
    assert_eq!(
        visible_slots(&slots, None, price, |_| false, None).len(),
        buttons
    );
}

#[test]
fn english_name_falls_back_to_the_clipboard_name() {
    use crate::datapack::{BaseEntry, DataPack};
    const MINI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/datapack-mini");
    let mut pack = DataPack::load(std::path::Path::new(MINI), Game::Poe1).unwrap();
    pack.items.bases = [
        ("a", "Unnamed Shard", ""),
        ("b", "Breach Splinter", "균열 파편"),
        ("c", "Other Splinter", "균열 파편"),
        ("d", "Unnamed Shard", "조각"),
        ("e", "Unnamed Shard", "나중 조각"),
    ]
    .map(|(id, en, ko)| {
        let base = BaseEntry {
            en: en.into(),
            ko: ko.into(),
            class: crate::ids::ItemClassId("StackableCurrency".into()),
            armour: false,
            evasion: false,
            energy_shield: false,
        };
        (id.to_owned(), base)
    })
    .into();
    // 영어 이름이 다른 두 베이스가 한국어 이름을 함께 쓰면 ID가 앞선 쪽이다.
    assert_eq!(english_name(&pack, "균열 파편"), "Breach Splinter");
    assert_eq!(english_name(&pack, "Breach Splinter"), "Breach Splinter");
    // 배치 자료는 소문자 영어 이름이다. 북마크 정규식은 게임 화면 이름을 쓴다.
    assert_eq!(local_name(&pack, "breach splinter"), "균열 파편");
    assert_eq!(local_name(&pack, "breachstone"), "breachstone");
    // 한국어 이름이 빈 베이스는 건너뛴다.
    assert_eq!(local_name(&pack, "unnamed shard"), "조각");
}

#[test]
fn embedded_layout_has_all_poe1_tabs() {
    let layout = Layout::poe1();
    assert_eq!(layout.game, Game::Poe1);
    assert_eq!(ids(&layout), tabs_of(Game::Poe1));
}

#[test]
fn poe1_short_names_expand_like_upstream() {
    let layout = Layout::poe1();
    let has = |tab: Tab, name: &str| layout.tabs[layout.tab(tab).unwrap()].has_item(name);
    assert!(has(Tab::Essences, "Deafening Essence of Greed"));
    assert!(has(Tab::Essences, "Whispering Essence of Greed"));
    assert!(has(Tab::Essences, "Essence of Hysteria"));
    assert!(has(Tab::Blight, "Clear Oil"));
    assert!(has(Tab::Delirium, "Singular Delirium Orb"));
    assert!(has(Tab::Delirium, "Simulacrum Splinter"));
    assert!(has(Tab::Ultimatum, "Sinistral Catalyst"));
    assert!(has(Tab::Delve, "Jagged Fossil"));
    assert!(has(Tab::Delve, "Primitive Chaotic Resonator"));
    assert!(!has(Tab::Delve, "Primitive Chaotic Resonator Fossil"));
    assert!(has(Tab::Currency1, "Chaos Orb"));
}

#[test]
fn poe1_essence_slots_match_tooltip_tiers_and_keep_unknown_prefixes() {
    for tier in 1..=7 {
        let name = poe1_name(Tab::Essences, &format!("{tier} hatred"));
        assert_eq!(name, name.to_ascii_lowercase());
        assert_eq!(crate::essence::poe1_table_for(&name).unwrap().tier, tier);
    }
    for raw in ["", "0 hatred", "8 hatred", "essence of horror"] {
        assert_eq!(poe1_name(Tab::Essences, raw), raw);
    }
}

#[test]
fn poe1_resonators_are_taller_and_powerful_ones_wider() {
    let layout = Layout::poe1();
    let slots = tab_slots(&layout, Tab::Delve, placement(&layout, Tab::Delve, 1440));
    let size = |name: &str| {
        let s = slot(&slots, name);
        (s.width, s.height)
    };
    assert_eq!(size("jagged fossil"), (72, 72));
    assert_eq!(size("primitive chaotic resonator"), (72, 72));
    assert_eq!(size("potent chaotic resonator"), (72, 120));
    assert_eq!(size("powerful chaotic resonator"), (120, 120));
    assert_eq!(size("prime chaotic resonator"), (120, 120));
}

#[test]
fn poe1_essence_gap_is_fixed_and_buttons_are_wide() {
    let layout = Layout::poe1();
    let essences = &layout.tabs[layout.tab(Tab::Essences).unwrap()];
    assert_eq!(essences.default_gap(1080), 4);
    assert_eq!(essences.default_gap(2160), 4);
    let delve = &layout.tabs[layout.tab(Tab::Delve).unwrap()];
    assert_eq!(delve.default_gap(1440), 18);

    let buttons = |tab: Tab| -> Vec<_> {
        tab_slots(&layout, tab, placement(&layout, tab, 1440))
            .into_iter()
            .filter_map(|s| match s.kind {
                SlotKind::Button { tab } => Some((tab, s.width, s.height)),
                SlotKind::Item { .. } => None,
            })
            .collect()
    };
    let wide = |tab: Tab, w, h| (tab, w, h);
    assert_eq!(
        buttons(Tab::Currency2),
        [
            wide(Tab::Currency1, 180, 40),
            wide(Tab::Currency2, 180, 40),
            wide(Tab::Currency3, 180, 40)
        ]
    );
    assert_eq!(
        buttons(Tab::Threads),
        [wide(Tab::Fragments, 152, 38), wide(Tab::Threads, 152, 38)]
    );
}

#[test]
fn poe1_price_groups_types_and_folders_follow_upstream() {
    for tab in [
        Tab::Currency1,
        Tab::Currency2,
        Tab::Currency3,
        Tab::Ultimatum,
    ] {
        assert_eq!(tab.spec(Game::Poe1).unwrap().group, GroupId::Currency);
    }
    // 상류 PoE1은 실 탭의 종류 표가 없다. 같은 폴더의 fragments 묶음으로 받는다.
    assert_eq!(
        Tab::Threads.spec(Game::Poe1).unwrap().group,
        GroupId::Fragments
    );
    assert_eq!(Tab::Delve.spec(Game::Poe1).unwrap().group, GroupId::Delve);
    assert_eq!(
        GroupId::Delve.fetch_types(Game::Poe1),
        ["Fossil", "Resonator"]
    );
    assert_eq!(
        GroupId::Delirium.fetch_types(Game::Poe1),
        ["DeliriumOrb", "Fragment"]
    );
    assert_eq!(
        GroupId::Fragments.fetch_types(Game::Poe1),
        ["Fragment", "Currency"]
    );
    for tab in Layout::poe1().tabs {
        assert!(
            !tab.spec.group.fetch_types(Game::Poe1).is_empty(),
            "{}",
            tab.id
        );
    }
    assert_eq!(
        Tab::Currency2.folder(Game::Poe1),
        [Tab::Currency1, Tab::Currency2, Tab::Currency3]
    );
    assert_eq!(
        Tab::Threads.folder(Game::Poe1),
        [Tab::Fragments, Tab::Threads]
    );
    assert_eq!(Tab::Fragments.folder(Game::Poe2), [Tab::Fragments]);
}

#[test]
fn poe1_overview_has_no_exalted_value() {
    let json = r#"{
        "core": {"primary": "chaos", "rates": {"divine": 0.005, "exalted": 0.1}},
        "lines": [{"id": "jagged-fossil", "primaryValue": 4}]
    }"#;
    let prices = parse_overview(json, Game::Poe1, GroupId::Delve).unwrap();
    assert_eq!(prices["jagged-fossil"].units, [Some(4.), None, Some(0.02)]);
}

#[test]
fn poe1_currency_right_block_starts_level_with_the_scroll_row() {
    // 상류 자료는 숫돌 줄이 가운데 열(히네코라의 자물쇠, 262)의 y를 물려받는다. 게임에서는 오른쪽
    // 묶음 첫 줄이 두루마리 줄(248)과 같은 높이라 시세 막대가 칸 아래 테두리 밖으로 내려갔다.
    let layout = Layout::poe1();
    let slots = tab_slots(
        &layout,
        Tab::Currency1,
        placement(&layout, Tab::Currency1, 1440),
    );
    let scroll = slot(&slots, "scroll fragment").y;
    for name in [
        "blacksmith's whetstone",
        "armourer's scrap",
        "glassblower's bauble",
        "gemcutter's prism",
    ] {
        assert_eq!(slot(&slots, name).y, scroll, "{name}");
    }
    assert_eq!(slot(&slots, "hinekora's lock").y, 262);
}

#[test]
fn price_cache_tells_an_unlisted_slot_from_prices_not_fetched() {
    let mut cache = PriceCache::default();
    assert_eq!(
        cache.price(GroupId::Runes, "A", "x"),
        Err(NoPrice::NotFetched)
    );
    let prices = BTreeMap::from([("x".to_string(), price([1., 2., 3.], &[]))]);
    cache.store(GroupId::Runes, "A", 10_000, prices);
    assert!(cache.price(GroupId::Runes, "A", "x").is_ok());
    assert_eq!(
        cache.price(GroupId::Runes, "A", "y"),
        Err(NoPrice::NotListed)
    );
    assert_eq!(
        cache.price(GroupId::Runes, "B", "x"),
        Err(NoPrice::NotFetched)
    );
    // 다른 리그의 시세를 대신 보여 주지 않는다.
    cache.failed(GroupId::Runes, "B", 20_000);
    assert_eq!(
        cache.price(GroupId::Runes, "B", "x"),
        Err(NoPrice::NotFetched)
    );
}

#[test]
fn cheap_prices_keep_a_readable_digit_and_trends_carry_a_sign() {
    for (value, text) in [
        (0., "0"),
        (0.0004, "<0.001"),
        (0.001, "0.001"),
        (0.004, "0.004"),
        (0.0123, "0.012"),
        (0.05, "0.05"),
        (0.125, "0.13"),
        (1234.5, "1234.5"),
    ] {
        assert_eq!(price_text(value), text, "{value}");
    }
    let cheap = price([1., 0., 0.004], &[-3.456]);
    assert_eq!(badge_text(&cheap, Unit::Divine), "0.004");
    let filter = Profile {
        bot: Some(0.004),
        top: None,
        unit: Some(Unit::Divine),
    };
    assert!(filter.passes(&cheap), "배지에 보이는 값으로 거른다");
    assert_eq!(badge_text(&cheap, Unit::Trend), "-3.5%");
    assert_eq!(trend_text(-0.04), "0%");
}

#[test]
fn price_and_trend_drop_only_fractional_zeros_after_rounding() {
    assert_eq!(price_text(-0.), "0");
    assert_eq!(price_text(0.90), "0.9");
    assert_eq!(price_text(10.004), "10");
    assert_eq!(price_text(10.01), "10.01");
    assert_eq!(price_text(1200.), "1200");
    assert_eq!(trend_text(9.96), "+10%");
    assert_eq!(trend_text(-10.04), "-10%");
    assert_eq!(trend_text(0.05), "+0.1%");
    assert_eq!(trend_text(-0.05), "-0.1%");
}

#[test]
fn offline_auto_reports_only_the_failed_group_without_selecting_a_league() {
    let mut cache = PriceCache::default();
    cache.failed(GroupId::Runes, "A", 100);
    assert_eq!(view::Requests::default().fallback_league(&cache), None);
    let line = cache.league_line(GroupId::Runes, "", 101);
    assert_eq!(line.text, "A(받기 실패)");
    assert!(line.failed);
    assert!(!cache.league_line(GroupId::Runes, "B", 101).failed);
    assert!(!cache.league_line(GroupId::Currency, "", 101).failed);
}

#[test]
fn league_line_tells_the_real_age_of_the_prices() {
    let mut cache = PriceCache::default();
    let line = |cache: &PriceCache, league: &str, now| {
        let line = cache.league_line(GroupId::Runes, league, now);
        (line.text, line.failed)
    };
    assert_eq!(line(&cache, "", 0), ("리그 확인 중…".into(), false));
    assert_eq!(line(&cache, "A", 0), ("A(받는 중…)".into(), false));
    let prices = BTreeMap::from([("x".to_string(), price([1., 2., 3.], &[]))]);
    cache.store(GroupId::Runes, "A", 100_000, prices.clone());
    for (age, text) in [
        (59, "A(방금)"),
        (60, "A(1분 전)"),
        (59 * 60, "A(59분 전)"),
        (3 * 3600 + 5, "A(3시간 전)"),
        (50 * 3600, "A(2일 전)"),
    ] {
        assert_eq!(line(&cache, "A", 100_000 + age), (text.into(), false));
    }
    // 실패해도 남은 시세를 받은 시각은 그대로다.
    cache.failed(GroupId::Runes, "A", 100_000 + 7200);
    assert_eq!(
        line(&cache, "A", 100_000 + 7260),
        ("A(2시간 전, 갱신 실패)".into(), true)
    );
    cache.store(GroupId::Runes, "A", 200_000, prices);
    assert_eq!(line(&cache, "A", 200_000), ("A(방금)".into(), false));
    cache.failed(GroupId::Runes, "B", 200_000);
    assert_eq!(line(&cache, "B", 200_000), ("B(받기 실패)".into(), true));
    assert_eq!(line(&cache, "A", 200_060), ("A(1분 전)".into(), false));
    assert!(!cache.stale(GroupId::Runes, "A", 200_060));
    assert_eq!(line(&cache, "C", 200_060), ("C(받는 중…)".into(), false));
}

#[test]
fn rune_ninja_asks_for_every_reward_kind_and_nothing_else() {
    let kinds: std::collections::BTreeSet<_> = crate::rune_ninja::PRICE_GROUPS
        .iter()
        .flat_map(|group| group.fetch_types(Game::Poe2))
        .copied()
        .collect();
    assert_eq!(
        kinds.into_iter().collect::<Vec<_>>(),
        [
            "Abyss",
            "Currency",
            "Delirium",
            "Essences",
            "Expedition",
            "Fragments",
            "Idols",
            "Ritual",
            "Runes",
            "SoulCores",
            "UncutGems",
            "Verisium",
        ]
    );
}

#[test]
fn rune_prices_come_from_the_shared_cache_by_english_name() {
    let overview = |value: &str| {
        let json = r#"{
            "core": {"primary": "divine", "rates": {"exalted": 100}},
            "items": [{"id": "a", "name": "Iron Rune"}, {"id": "exalted", "name": "Exalted Orb"},
                {"id": "bad", "name": "Bad"}],
            "lines": [{"id": "a", "primaryValue": VALUE}, {"id": "exalted", "primaryValue": 0},
                {"id": "bad", "primaryValue": -1}, {"id": "unnamed", "primaryValue": 1}]
        }"#
        .replace("VALUE", value);
        parse_overview(&json, Game::Poe2, GroupId::Runes).unwrap()
    };
    let mut cache = PriceCache::default();
    assert!(cache.exalted_by_name("A").is_empty());
    cache.store(GroupId::Runes, "A", 200, overview("5"));
    // 더 오래된 묶음과 다른 리그, 룬 닌자가 쓰지 않는 묶음은 이 값을 덮지 않는다.
    cache.store(GroupId::Ritual, "A", 100, overview("1"));
    cache.store(GroupId::Abyss, "B", 300, overview("2"));
    cache.store(GroupId::Fragments, "A", 300, overview("3"));
    let expected = BTreeMap::from([
        ("Exalted Orb".to_owned(), 1.),
        ("Iron Rune".to_owned(), 500.),
    ]);
    let values = |cache: &PriceCache| {
        cache
            .exalted_by_name("A")
            .into_iter()
            .map(|(name, quote)| (name, quote.value))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(values(&cache), expected);
    assert_eq!(
        cache.exalted_by_name("A")["Iron Rune"].expires,
        200 + PRICE_TTL_SECS
    );
    // 다시 받다 실패해도 남은 시세를 쓴다.
    cache.failed(GroupId::Runes, "A", 400);
    assert_eq!(values(&cache), expected);
    assert_eq!(cache.exalted_by_name("A")["Iron Rune"].expires, 0);
}
