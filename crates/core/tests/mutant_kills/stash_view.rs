use exile_core::{
    game::Game,
    geometry::{PhysicalPoint, PhysicalRect, PhysicalSize},
    settings::StashNinjaSettings,
    stash_ninja::{
        GroupId, Layout, NoPrice, Price, PriceCache, Tab,
        config::TabConfig,
        view::{Bookmarks, Mode, OpenTab, PriceReply, Rect, Requests, Scene, frame},
    },
};

#[test]
fn a_stash_slot_on_a_second_monitor_uses_the_game_window_origin() {
    let window = PhysicalRect {
        x: -1920,
        y: 120,
        width: 1920,
        height: 1080,
    };
    let layout = Layout::poe2();
    let tab = layout.tab(Tab::Currency1).unwrap();
    let open = OpenTab::new(&layout, tab, window.size(), false, &TabConfig::default());
    let chaos = open
        .slots
        .iter()
        .find(|slot| slot.item_name() == Some("chaos orb"))
        .unwrap();
    let cursor = PhysicalPoint {
        x: window.x + chaos.x + chaos.width / 2,
        y: window.y + chaos.y + chaos.height / 2,
    };
    assert_eq!(open.item_at(window, cursor), Some("chaos orb"));
    assert_eq!(open.item_at(PhysicalRect { x: 0, ..window }, cursor), None);
}

#[test]
fn the_bookmark_copy_button_excludes_pixels_belonging_to_adjacent_cells() {
    let button = Rect {
        x: 12,
        y: 40,
        width: 32,
        height: 14,
    };
    let hits = |x, y| button.contains(PhysicalPoint { x, y });
    assert!(hits(12, 40) && hits(43, 53));
    assert!(!hits(11, 40) && !hits(44, 40));
    assert!(!hits(12, 39) && !hits(12, 54));
}

fn currency_tab(controller: bool) -> OpenTab {
    let layout = Layout::parse(
        r#"{"currency1":[[80,400,"chaos orb","chaos"],[180,400,"divine orb","divine"]]}"#,
        Game::Poe2,
    )
    .unwrap();
    let size = PhysicalSize {
        width: 2560,
        height: 1440,
    };
    OpenTab::new(&layout, 0, size, controller, &TabConfig::default())
}

fn scene<'a>(open: &'a OpenTab, tab: &'a TabConfig, settings: &'a StashNinjaSettings) -> Scene<'a> {
    Scene {
        open,
        profiles: &tab.profiles,
        mode: Mode::Prices(Some(1)),
        bookmarks: None,
        hover: None,
        league: Default::default(),
        settings,
        app_font: 14,
        prices: &|_| Err(NoPrice::NotFetched),
        names: &str::to_owned,
    }
}

#[test]
fn the_profile_bar_tracks_the_controller_offset_and_only_moves_for_overlapping_slots() {
    let config = TabConfig::default();
    let settings = StashNinjaSettings::default();
    let render = |open: &OpenTab| frame(scene(open, &config, &settings));
    let (x, y) = render(&currency_tab(false)).profile_bar;
    let mut open = currency_tab(true);
    let bar = render(&open);
    let (left, top) = bar.profile_bar;
    assert_eq!((left, top), (x + open.offset.0, y + open.offset.1));

    let right = left + bar.profile_column * bar.profiles.len() as i32;
    let width = open.slots[0].width;
    let bottom = top + open.slots[0].height;
    open.slots[0].y = top;
    for (start, expected_top) in [
        (left - width, top),
        (left - width + 1, bottom),
        (right - 1, bottom),
        (right, top),
    ] {
        open.slots[0].x = start;
        assert_eq!(render(&open).profile_bar, (left, expected_top), "x={start}");
    }
}

#[test]
fn the_last_visible_bookmark_fits_below_the_heading_at_maximum_font_size() {
    let layout = Layout::poe2();
    let tab = layout.tab(Tab::Currency1).unwrap();
    let config = TabConfig::default();
    let size = PhysicalSize {
        width: 1920,
        height: 1080,
    };
    let open = OpenTab::new(&layout, tab, size, false, &config);
    let items = open
        .slots
        .iter()
        .filter_map(|slot| slot.item_name().map(|name| (name.to_owned(), 1)))
        .collect();
    let settings = StashNinjaSettings {
        font_size: 48,
        ..Default::default()
    };
    let view = frame(Scene {
        bookmarks: Some(Bookmarks {
            set: 0,
            items: &items,
        }),
        ..scene(&open, &config, &settings)
    });
    let panel = view.bookmarks.as_ref().unwrap();
    assert!(panel.rows.len() < items.len());
    let bottom = panel.y + view.line() + panel.rows.len() as i32 * view.small_line();
    assert!(bottom <= open.height && bottom + view.small_line() >= open.height);
    assert!(panel.regex.is_none());
}

#[test]
fn growing_bookmark_totals_leave_space_for_names_copy_and_the_total_label() {
    let open = currency_tab(false);
    let config = TabConfig::default();
    let items = [("chaos orb".into(), 1), ("divine orb".into(), 1)].into();
    let render = |font_size, quote| {
        let settings = StashNinjaSettings {
            font_size,
            ..Default::default()
        };
        frame(Scene {
            bookmarks: Some(Bookmarks {
                set: 0,
                items: &items,
            }),
            prices: &|id| {
                Ok(Price {
                    units: [Some(if id == "chaos" { 1.0 } else { quote }), None, None],
                    ..Default::default()
                })
            },
            ..scene(&open, &config, &settings)
        })
        .bookmarks
        .unwrap()
    };

    let short = render(24, 1.0);
    let ordinary = render(24, 1_000_000.0);
    assert_eq!(ordinary.total.as_deref().map(str::trim), Some("1000001"));
    assert_eq!(ordinary.price_width, short.price_width);
    assert!(ordinary.price_width < ordinary.width / 2);

    let large = render(48, 12_345_678.99);
    let label_width = large.width - large.price_width;
    assert!(large.price_width > large.width / 2);
    assert!(label_width >= large.width * 3 / 8);
    assert!((label_width / 2..label_width).contains(&large.regex.unwrap().width));
}

#[test]
fn a_missing_quote_opens_its_explanation_next_to_the_hovered_badge() {
    let open = currency_tab(true);
    let view = frame(Scene {
        hover: Some(1),
        ..scene(&open, &TabConfig::default(), &StashNinjaSettings::default())
    });
    let detail = view.detail.unwrap();
    let badge = &view.badges[0];
    assert_eq!(detail.name, "divine orb");
    assert_eq!(detail.missing, Some(NoPrice::NotFetched));
    assert_eq!((detail.x, detail.y), (badge.x + badge.width, badge.y));
}

#[test]
fn selecting_a_league_refreshes_all_groups_but_a_late_mismatch_only_retries_its_own() {
    let mut requests = Requests::default();
    let currency = GroupId::Currency;
    let runes = GroupId::Runes;
    let first = requests.begin(currency, "").unwrap();
    let late = requests.begin(runes, "").unwrap();

    let selected = requests.finish(currency, first, "", "Event", true, 100);
    assert!(selected.accepted());
    assert!(selected.refreshes(currency, runes));

    let wrong = requests.finish(runes, late, "", "Standard", false, 101);
    assert!(!wrong.accepted());
    assert!(wrong.refreshes(runes, runes));
    assert!(!wrong.refreshes(runes, currency));
    assert_eq!(requests.league(""), "Event");
}

fn cached_currency() -> PriceCache {
    let mut cache = PriceCache::default();
    let price = Price {
        units: [Some(1.0), None, None],
        ..Default::default()
    };
    cache.store(
        GroupId::Currency,
        "Standard",
        1000,
        [("chaos".into(), price)].into(),
    );
    cache
}

#[test]
fn an_unavailable_league_keeps_the_cached_league_and_its_own_retry_deadline() {
    let group = GroupId::Currency;
    let mut cache = cached_currency();
    cache.failed(group, "Event", 4100);
    let mut requests = Requests::default();
    let token = requests.begin(group, "").unwrap();
    let reply = requests.finish(group, token, "", "Event", false, 4600);
    assert_eq!(reply, PriceReply::Accepted);
    requests.use_prices(group, "Event", &cache);

    assert_eq!(requests.fallback_league(&cache), Some("Standard"));
    let retry = 4100 + 11 * 60;
    assert!(requests.waiting(group, retry - 1));
    assert!(!requests.waiting(group, retry));
}

#[test]
fn a_successful_fallback_resolves_mixed_leagues_until_a_manual_selection() {
    let group = GroupId::Currency;
    let mut cache = cached_currency();
    cache.store(
        GroupId::Runes,
        "Event",
        4000,
        [("rune".into(), Price::default())].into(),
    );
    let mut requests = Requests::default();
    assert_eq!(requests.fallback_league(&cache), None);
    let token = requests.begin(group, "").unwrap();
    assert!(
        requests
            .finish(group, token, "", "Standard", false, 4600)
            .accepted()
    );
    requests.use_prices(group, "Standard", &cache);
    assert_eq!(requests.fallback_league(&cache), Some("Standard"));
    assert!(requests.waiting(group, 4601));
    assert!(!requests.waiting(group, 1000 + 61 * 60));

    requests.cancel_other_leagues("Event");
    assert_eq!(requests.fallback_league(&cache), None);
    assert!(!requests.waiting(group, 4601));
}

#[test]
fn automatic_selection_keeps_the_first_nonempty_league_discovered_in_auto_mode() {
    let mut requests = Requests::default();
    assert!(!requests.confirm_auto("Standard", "Previous"));
    assert!(!requests.confirm_auto("", ""));
    assert!(requests.confirm_auto(" ", "Event"));
    assert!(!requests.confirm_auto("", "Late"));
    assert_eq!(requests.league(""), "Event");
}

#[test]
fn a_manual_league_change_only_cancels_requests_for_other_leagues() {
    let mut requests = Requests::default();
    let old = requests.begin(GroupId::Currency, "Standard").unwrap();
    let keep = requests.begin(GroupId::Runes, "Event").unwrap();
    requests.cancel_other_leagues(" Event ");

    assert_eq!(
        requests.finish(GroupId::Runes, keep, "Event", "Event", false, 100),
        PriceReply::Accepted
    );
    assert!(requests.idle());
    assert_eq!(
        requests.finish(GroupId::Currency, old, "Standard", "Standard", false, 101),
        PriceReply::Stale
    );
}
