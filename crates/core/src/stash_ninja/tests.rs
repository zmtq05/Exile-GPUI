use super::*;

fn placement(layout: &Layout, tab: &str, height: i32) -> Placement {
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

fn tab_slots(layout: &Layout, tab: &str, p: Placement) -> Vec<Slot> {
    layout.tabs[layout.tab(tab).unwrap()].slots(p)
}

#[test]
fn embedded_layout_has_all_poe2_tabs() {
    let layout = Layout::poe2();
    let mut ids: Vec<_> = layout.tabs.iter().map(|t| t.id.as_str()).collect();
    ids.sort();
    let mut expected: Vec<_> = POE2_TABS.iter().map(|(id, ..)| *id).collect();
    expected.sort();
    assert_eq!(ids, expected);
}

#[test]
fn zero_x_advances_by_box_and_gap_and_zero_y_keeps_previous() {
    let layout = Layout::poe2();
    let slots = tab_slots(&layout, "breach", placement(&layout, "breach", 1440));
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
    let delirium = &layout.tabs[layout.tab("delirium").unwrap()];
    assert_eq!(delirium.default_gap(1600), 23);
    assert_eq!(delirium.default_gap(2160), 32);
}

#[test]
fn coordinates_scale_with_client_height() {
    let layout = Layout::poe2();
    let p = placement(&layout, "breach", 1080);
    assert_eq!(p.gap, 14);
    let slots = tab_slots(&layout, "breach", p);
    assert_eq!(slot(&slots, "breach splinter").x, 273);
    assert_eq!(slot(&slots, "breachstone").x, 273 + 54 + 14);
    assert_eq!(slot(&slots, "breachstone").y, 228);
}

#[test]
fn folder_tabs_move_down_by_47_reference_pixels() {
    let layout = Layout::poe2();
    let p = Placement {
        in_folder: true,
        ..placement(&layout, "breach", 1440)
    };
    let slots = tab_slots(&layout, "breach", p);
    assert_eq!(slot(&slots, "breachstone").y, 305 + 47);
}

#[test]
fn offsets_and_gap_setting_apply_to_every_slot() {
    let layout = Layout::poe2();
    let p = Placement {
        gap: 0,
        offset: (10, -5),
        ..placement(&layout, "breach", 1440)
    };
    let slots = tab_slots(&layout, "breach", p);
    assert_eq!(slot(&slots, "breach splinter").x, 374);
    assert_eq!(
        (slot(&slots, "breachstone").x, slot(&slots, "breachstone").y),
        (364 + 72 + 10, 300)
    );
}

#[test]
fn duplicate_names_keep_the_last_slot_like_upstream() {
    let layout = Layout::poe2();
    let slots = tab_slots(&layout, "runes2", placement(&layout, "runes2", 1440));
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
    let slots = tab_slots(&layout, "idols", placement(&layout, "idols", 1440));
    let buttons: Vec<_> = slots
        .iter()
        .filter_map(|s| match &s.kind {
            SlotKind::Button { tab } => Some((tab.as_str(), s.x, s.y, s.width, s.height)),
            SlotKind::Item { .. } => None,
        })
        .collect();
    assert_eq!(
        buttons,
        [
            ("runes1", 243, 176, 72, 72),
            ("runes2", 326, 176, 72, 72),
            ("soulcores", 409, 176, 72, 72),
            // 상류는 x/1440을 소수 열 자리로 자른 뒤 곱해 내림하므로 491이 490이 된다.
            ("idols", 490, 176, 72, 72),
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
    let breach = layout.tab("breach").unwrap();
    let fragments = layout.tab("fragments").unwrap();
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
        kind: SlotKind::Button { tab: "x".into() },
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
    assert_eq!(price_group(Game::Poe2, "currency1"), "currency");
    assert_eq!(price_group(Game::Poe2, "runes2"), "runes");
    assert_eq!(price_group(Game::Poe2, "breach"), "fragments");
    assert_eq!(price_group(Game::Poe2, "idols"), "idols");
    assert_eq!(
        fetch_types(Game::Poe2, "expedition"),
        ["Expedition", "Verisium"]
    );
    assert_eq!(fetch_types(Game::Poe2, "ritual"), ["Ritual"]);
    assert_eq!(
        fetch_types(Game::Poe2, "fragments"),
        ["Fragments", "Breach", "Ritual"]
    );
    // 상류는 균열 탭을 fragments로 바꾼 뒤 종류 표를 찾는다. Catalysts는 받지 않는다.
    assert_eq!(
        fetch_types(Game::Poe2, price_group(Game::Poe2, "breach")),
        ["Fragments", "Breach", "Ritual"]
    );
    for tab in Layout::poe2().tabs {
        assert!(
            !fetch_types(Game::Poe2, price_group(Game::Poe2, &tab.id)).is_empty(),
            "{}",
            tab.id
        );
    }
    assert_eq!(
        folder_group(Game::Poe2, "idols"),
        ["runes1", "runes2", "soulcores", "idols"]
    );
    assert_eq!(folder_group(Game::Poe2, "breach"), ["breach"]);
}

#[test]
fn panel_and_controller_geometry() {
    assert_eq!(panel_width(1440), 888);
    assert_eq!(controller_offset(1440), (346 - 48, 260 - 204));
    assert_eq!(button_size(Game::Poe2, "runes1", 1080), (54, 54));
}

fn price(units: [f64; 3], trend: &[f64]) -> Price {
    Price {
        name: String::new(),
        units,
        trend: trend.to_vec(),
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
    assert_eq!(badge_text(&p, Unit::Exalted), "15.0");
    assert_eq!(badge_text(&p, Unit::Divine), "0.12");
    assert_eq!(badge_text(&p, Unit::Trend), "+3.5%");
}

#[test]
fn parse_overview_converts_primary_value_to_three_units() {
    let json = r#"{
        "core": {"primary": "exalted", "rates": {"chaos": 0.5, "divine": 0.01}},
        "items": [{"id": "breachstone", "name": "Breachstone"}],
        "lines": [
            {"id": "breachstone", "primaryValue": 200, "sparkline": {"data": [1.5, null, -2]}},
            {"id": "breach-splinter", "primaryValue": 2}
        ]
    }"#;
    let prices = parse_overview(json, Game::Poe2).unwrap();
    assert_eq!(
        prices["breachstone"],
        Price {
            name: "Breachstone".into(),
            ..price([100., 200., 2.], &[1.5, 0., -2.])
        }
    );
    assert_eq!(prices["breach-splinter"].trend, vec![0.; 7]);
}

#[test]
fn price_cache_refetches_after_61_minutes_league_change_or_failure() {
    let mut cache = PriceCache::default();
    assert!(cache.stale("runes", "A", 10_000));
    let prices = BTreeMap::from([("x".to_string(), price([1., 2., 3.], &[]))]);
    cache.store("runes", "A", 10_000, prices);
    assert!(!cache.stale("runes", "A", 10_000 + PRICE_TTL_SECS - 1));
    assert!(cache.stale("runes", "A", 10_000 + PRICE_TTL_SECS));
    assert!(cache.stale("runes", "B", 10_001));
    assert_eq!(cache.price("runes", "A", "x").unwrap().units, [1., 2., 3.]);
    assert_eq!(cache.price("runes", "B", "x"), Err(NoPrice::NotFetched));

    cache.failed("runes", "A", 20_000);
    assert_eq!(cache.price("runes", "A", "x").unwrap().units, [1., 2., 3.]);
    assert!(!cache.stale("runes", "A", 20_000 + 11 * 60 - 1));
    assert!(cache.stale("runes", "A", 20_000 + 11 * 60));

    cache.failed("runes", "B", 30_000);
    assert_eq!(cache.price("runes", "B", "x"), Err(NoPrice::NotFetched));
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
    cache.store("runes", "A", 10_000, prices);
    cache.store("runes", "A", 20_000, BTreeMap::new());
    assert_eq!(cache.price("runes", "A", "x").unwrap().units, [1., 2., 3.]);
    assert!(!cache.stale("runes", "A", 20_000 + 11 * 60 - 1));
    assert!(cache.stale("runes", "A", 20_000 + 11 * 60));
}

#[test]
fn hover_needs_the_cursor_inside_the_panel_and_a_slot() {
    let layout = Layout::poe2();
    let p = placement(&layout, "breach", 1440);
    let slots = layout.tabs[layout.tab("breach").unwrap()].slots(p);
    let hit = hover(&slots, PhysicalPoint { x: 400, y: 340 }).unwrap();
    assert_eq!(slots[hit].item_name(), Some("breach splinter"));
    assert_eq!(hover(&slots, PhysicalPoint { x: 10, y: 10 }), None);
    assert!(in_panel(PhysicalPoint { x: 888, y: 1440 }, 1440, (0, 0)));
    assert!(!in_panel(PhysicalPoint { x: 889, y: 10 }, 1440, (0, 0)));
    assert!(in_panel(PhysicalPoint { x: 889, y: 10 }, 1440, (5, 0)));
}

#[test]
fn hovering_an_item_hides_every_other_badge_and_the_buttons() {
    let layout = Layout::poe2();
    let p = placement(&layout, "runes1", 1440);
    let slots = layout.tabs[layout.tab("runes1").unwrap()].slots(p);
    let profile = Profile {
        bot: Some(0.),
        top: None,
        unit: Some(Unit::Chaos),
    };
    let price = |_: &str| {
        Ok(Price {
            name: String::new(),
            units: [1., 0., 0.],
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
fn trend_summary_matches_upstream_history_labels() {
    assert_eq!(trend_summary(&[1.25, -3.04, 2.0]), [2.0, 2.0, -3.0]);
    assert_eq!(trend_labels([2.0, 2.0, -3.0]), ["", "2.0%", "-3.0%"]);
    assert_eq!(trend_summary(&[]), [0., 0., 0.]);
    assert_eq!(trend_labels([0., 0., 0.]), ["", "0.0%", ""]);
    assert_eq!(trend_labels([5., 1., -1.]), ["5.0%", "1.0%", "-1.0%"]);
}

#[test]
fn english_name_falls_back_to_the_clipboard_name() {
    use crate::datapack::{BaseEntry, Items};
    let mut items = Items::default();
    items.bases.insert(
        "Metadata/Items/Currency/BreachSplinter".into(),
        BaseEntry {
            en: "Breach Splinter".into(),
            ko: "균열 파편".into(),
            class: crate::ids::ItemClassId("StackableCurrency".into()),
            armour: false,
            evasion: false,
            energy_shield: false,
        },
    );
    assert_eq!(english_name(&items, "균열 파편"), "Breach Splinter");
    assert_eq!(english_name(&items, "Breach Splinter"), "Breach Splinter");
    // 배치 자료는 소문자 영어 이름이다. 북마크 정규식은 게임 화면 이름을 쓴다.
    assert_eq!(local_name(&items, "breach splinter"), "균열 파편");
    assert_eq!(local_name(&items, "breachstone"), "breachstone");
}

#[test]
fn embedded_layout_has_all_poe1_tabs() {
    let layout = Layout::poe1();
    assert_eq!(layout.game, Game::Poe1);
    let mut ids: Vec<_> = layout.tabs.iter().map(|t| t.id.as_str()).collect();
    ids.sort();
    let mut expected: Vec<_> = POE1_TABS.iter().map(|(id, ..)| *id).collect();
    expected.sort();
    assert_eq!(ids, expected);
}

#[test]
fn poe1_short_names_expand_like_upstream() {
    let layout = Layout::poe1();
    let has = |tab: &str, name: &str| layout.tabs[layout.tab(tab).unwrap()].has_item(name);
    assert!(has("essences", "Deafening Essence of Greed"));
    assert!(has("essences", "Whispering Essence of Greed"));
    assert!(has("essences", "Essence of Hysteria"));
    assert!(has("blight", "Clear Oil"));
    assert!(has("delirium", "Singular Delirium Orb"));
    assert!(has("delirium", "Simulacrum Splinter"));
    assert!(has("ultimatum", "Sinistral Catalyst"));
    assert!(has("delve", "Jagged Fossil"));
    assert!(has("delve", "Primitive Chaotic Resonator"));
    assert!(!has("delve", "Primitive Chaotic Resonator Fossil"));
    assert!(has("currency1", "Chaos Orb"));
}

#[test]
fn poe1_resonators_are_taller_and_powerful_ones_wider() {
    let layout = Layout::poe1();
    let slots = tab_slots(&layout, "delve", placement(&layout, "delve", 1440));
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
    let essences = &layout.tabs[layout.tab("essences").unwrap()];
    assert_eq!(essences.default_gap(1080), 4);
    assert_eq!(essences.default_gap(2160), 4);
    let delve = &layout.tabs[layout.tab("delve").unwrap()];
    assert_eq!(delve.default_gap(1440), 18);

    let buttons = |tab: &str| -> Vec<_> {
        tab_slots(&layout, tab, placement(&layout, tab, 1440))
            .into_iter()
            .filter_map(|s| match s.kind {
                SlotKind::Button { tab } => Some((tab, s.width, s.height)),
                SlotKind::Item { .. } => None,
            })
            .collect()
    };
    let wide = |tab: &str, w, h| (tab.to_string(), w, h);
    assert_eq!(
        buttons("currency2"),
        [
            wide("currency1", 180, 40),
            wide("currency2", 180, 40),
            wide("currency3", 180, 40)
        ]
    );
    assert_eq!(
        buttons("threads"),
        [wide("fragments", 152, 38), wide("threads", 152, 38)]
    );
}

#[test]
fn poe1_price_groups_types_and_folders_follow_upstream() {
    for tab in ["currency1", "currency2", "currency3", "ultimatum"] {
        assert_eq!(price_group(Game::Poe1, tab), "currency");
    }
    // 상류 PoE1은 실 탭의 종류 표가 없다. 같은 폴더의 fragments 묶음으로 받는다.
    assert_eq!(price_group(Game::Poe1, "threads"), "fragments");
    assert_eq!(price_group(Game::Poe1, "delve"), "delve");
    assert_eq!(fetch_types(Game::Poe1, "delve"), ["Fossil", "Resonator"]);
    assert_eq!(
        fetch_types(Game::Poe1, "delirium"),
        ["DeliriumOrb", "Fragment"]
    );
    assert_eq!(
        fetch_types(Game::Poe1, "fragments"),
        ["Fragment", "Currency"]
    );
    for tab in Layout::poe1().tabs {
        let group = price_group(Game::Poe1, &tab.id);
        assert!(!fetch_types(Game::Poe1, group).is_empty(), "{}", tab.id);
    }
    assert_eq!(
        folder_group(Game::Poe1, "currency2"),
        ["currency1", "currency2", "currency3"]
    );
    assert_eq!(
        folder_group(Game::Poe1, "threads"),
        ["fragments", "threads"]
    );
    assert_eq!(folder_group(Game::Poe2, "fragments"), ["fragments"]);
}

#[test]
fn poe1_overview_has_no_exalted_value() {
    let json = r#"{
        "core": {"primary": "chaos", "rates": {"divine": 0.005, "exalted": 0.1}},
        "lines": [{"id": "jagged-fossil", "primaryValue": 4}]
    }"#;
    let prices = parse_overview(json, Game::Poe1).unwrap();
    assert_eq!(prices["jagged-fossil"].units, [4., 0., 0.02]);
}

#[test]
fn poe1_currency_right_block_starts_level_with_the_scroll_row() {
    // 상류 자료는 숫돌 줄이 가운데 열(히네코라의 자물쇠, 262)의 y를 물려받는다. 게임에서는 오른쪽
    // 묶음 첫 줄이 두루마리 줄(248)과 같은 높이라 시세 막대가 칸 아래 테두리 밖으로 내려갔다.
    let layout = Layout::poe1();
    let slots = tab_slots(&layout, "currency1", placement(&layout, "currency1", 1440));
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
    assert_eq!(cache.price("runes", "A", "x"), Err(NoPrice::NotFetched));
    let prices = BTreeMap::from([("x".to_string(), price([1., 2., 3.], &[]))]);
    cache.store("runes", "A", 10_000, prices);
    assert!(cache.price("runes", "A", "x").is_ok());
    assert_eq!(cache.price("runes", "A", "y"), Err(NoPrice::NotListed));
    assert_eq!(cache.price("runes", "B", "x"), Err(NoPrice::NotFetched));
    // 리그를 바꿔 받다 실패하면 옛 시세를 버리므로 받지 못한 것이다.
    cache.failed("runes", "B", 20_000);
    assert_eq!(cache.price("runes", "B", "x"), Err(NoPrice::NotFetched));
}

#[test]
fn cheap_prices_keep_a_readable_digit_and_trends_carry_a_sign() {
    for (value, text) in [
        (0., "0.00"),
        (0.0004, "<0.001"),
        (0.004, "0.004"),
        (0.0123, "0.012"),
        (0.05, "0.05"),
        (0.125, "0.13"),
        (1234.5, "1234.50"),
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
    assert_eq!(trend_text(-0.04), "0.0%");
}

#[test]
fn league_line_tells_the_real_age_of_the_prices() {
    let mut cache = PriceCache::default();
    let line = |cache: &PriceCache, league: &str, now| {
        let line = cache.league_line("runes", league, now);
        (line.text, line.failed)
    };
    assert_eq!(line(&cache, "", 0), ("리그 확인 중…".into(), false));
    assert_eq!(line(&cache, "A", 0), ("A(받는 중…)".into(), false));
    let prices = BTreeMap::from([("x".to_string(), price([1., 2., 3.], &[]))]);
    cache.store("runes", "A", 100_000, prices.clone());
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
    cache.failed("runes", "A", 100_000 + 7200);
    assert_eq!(
        line(&cache, "A", 100_000 + 7260),
        ("A(2시간 전, 갱신 실패)".into(), true)
    );
    cache.store("runes", "A", 200_000, prices);
    assert_eq!(line(&cache, "A", 200_000), ("A(방금)".into(), false));
    cache.failed("runes", "B", 200_000);
    assert_eq!(line(&cache, "B", 200_000), ("B(받기 실패)".into(), true));
}

#[test]
fn rune_ninja_asks_for_every_reward_kind_and_nothing_else() {
    let kinds: std::collections::BTreeSet<_> = crate::rune_ninja::PRICE_GROUPS
        .iter()
        .flat_map(|group| fetch_types(Game::Poe2, group))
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
        parse_overview(&json, Game::Poe2).unwrap()
    };
    let mut cache = PriceCache::default();
    let prices = |cache: &PriceCache| cache.exalted_by_name(|_| "A".into());
    assert!(prices(&cache).is_empty());
    cache.store("runes", "A", 200, overview("5"));
    // 더 오래된 묶음과 다른 리그, 룬 닌자가 쓰지 않는 묶음은 이 값을 덮지 않는다.
    cache.store("ritual", "A", 100, overview("1"));
    cache.store("abyss", "B", 300, overview("2"));
    cache.store("fragments", "A", 300, overview("3"));
    let expected = [
        ("Exalted Orb".to_owned(), 1.),
        ("Iron Rune".to_owned(), 500.),
    ];
    assert_eq!(prices(&cache), expected.clone().into());
    // 다시 받다 실패해도 남은 시세를 쓴다.
    cache.failed("runes", "A", 400);
    assert_eq!(prices(&cache), expected.into());
}
