use super::*;

const H: i32 = 1440;
const SIZE: PhysicalSize = PhysicalSize {
    width: 2560,
    height: H as u32,
};

fn open(tab: Tab) -> (Layout, OpenTab) {
    let layout = Layout::poe2();
    let index = layout.tab(tab).unwrap();
    let open = OpenTab::new(&layout, index, SIZE, false, &TabConfig::default());
    (layout, open)
}

fn index_of(open: &OpenTab, name: &str) -> usize {
    open.slots
        .iter()
        .position(|s| s.item_name() == Some(name))
        .unwrap()
}

fn price(chaos: f64, exalt: f64, divine: f64, trend: &[Option<f64>]) -> Price {
    Price {
        name: String::new(),
        units: [chaos, exalt, divine].map(Some),
        trend: trend.to_vec(),
    }
}

fn league(text: &str) -> LeagueLine {
    LeagueLine {
        text: text.into(),
        ..LeagueLine::default()
    }
}

/// 한국어 이름이 없는 화면: 배치 자료의 영어 이름을 그대로 적는다.
fn english(name: &str) -> String {
    name.to_owned()
}

/// 프로필 2로 균열 시세를 보는 장면. 시험마다 다른 값만 바꿔 쓴다.
fn scene<'a>(
    open: &'a OpenTab,
    profiles: &'a [Profile; 5],
    settings: &'a StashNinjaSettings,
) -> Scene<'a> {
    Scene {
        open,
        profiles,
        mode: Mode::Prices(Some(1)),
        bookmarks: None,
        hover: None,
        league: LeagueLine::default(),
        settings,
        app_font: 14,
        prices: &breach_prices,
        names: &english,
    }
}

fn breach_prices(id: &str) -> Result<Price, NoPrice> {
    Ok(match id {
        "breachstone" => price(40., 4., 2., &[Some(1.), None, Some(-2.), Some(5.)]),
        "breach-splinter" => price(0.5, 0.05, 0.001, &[]),
        _ => price(0., 0., 0., &[]),
    })
}

#[test]
fn collect_group_fails_whole_group_on_any_error_or_empty_kind() {
    let ok = r#"{"core": {"primary": "exalted", "rates": {"chaos": 1, "divine": 1}},
        "items": [], "lines": [{"id": "a", "primaryValue": 2}]}"#;
    let empty = r#"{"core": {"primary": "exalted", "rates": {}}, "items": [], "lines": []}"#;
    let collect = |expedition: Result<&str, &str>, verisium: Result<&str, &str>| {
        let own = |r: Result<&str, &str>| r.map(str::to_owned).map_err(str::to_owned);
        collect_group(
            Game::Poe2,
            GroupId::Expedition,
            &[
                ("Expedition", own(expedition)),
                ("Verisium", own(verisium)),
                // 다른 묶음의 실패는 상관없다.
                ("Runes", Err("offline".into())),
            ]
            .into(),
        )
    };
    let merged = collect(Ok(ok), Ok(ok)).unwrap();
    assert_eq!(merged["a"].units[1], Some(2.));
    assert_eq!(
        collect(Ok(ok), Err("timeout")),
        Err("Verisium: timeout".into())
    );
    assert_eq!(collect(Ok(ok), Ok(empty)), Err("Verisium: 빈 응답".into()));
    assert!(collect(Ok("{"), Ok(ok)).is_err());
    assert!(collect_group(Game::Poe2, GroupId::Delve, &BTreeMap::new()).is_err());
}

#[test]
fn pick_tab_uses_the_cursor_when_a_name_is_in_several_tabs() {
    let layout = Layout::poe2();
    let fragments = layout.tab(Tab::Fragments).unwrap();
    let breach = layout.tab(Tab::Breach).unwrap();
    let currency = layout.tab(Tab::Currency1).unwrap();
    // 한 탭에만 있는 이름은 커서 없이도 연다.
    assert_eq!(
        pick_tab(
            &layout,
            "Orb of Transmutation",
            None,
            SIZE,
            false,
            &Config::default(),
            |_| false,
        ),
        Some(currency)
    );
    // 조각 탭과 균열 탭에 모두 있는 이름은 커서 없이 게임처럼 조각 탭을 연다.
    let without_cursor = |dedicated: &dyn Fn(Tab) -> bool| {
        pick_tab(
            &layout,
            "breachstone",
            None,
            SIZE,
            false,
            &Config::default(),
            dedicated,
        )
    };
    assert_eq!(without_cursor(&|_| false), Some(fragments));
    // 균열 탭을 켜면 균열 탭, 다른 전용 탭만 켜면 그대로 조각 탭이다.
    assert_eq!(without_cursor(&|tab| tab == Tab::Breach), Some(breach));
    assert_eq!(without_cursor(&|tab| tab == Tab::Abyss), Some(fragments));
    let in_breach = OpenTab::new(&layout, breach, SIZE, false, &TabConfig::default());
    let stone = &in_breach.slots[index_of(&in_breach, "breachstone")];
    let point = PhysicalPoint {
        x: stone.x + 1,
        y: stone.y + 1,
    };
    let picked = pick_tab(
        &layout,
        "breachstone",
        Some(point),
        SIZE,
        false,
        &Config::default(),
        |_| false,
    );
    assert!(picked == Some(breach) || picked == Some(fragments));
    assert_eq!(
        pick_tab(
            &layout,
            "no such item",
            Some(point),
            SIZE,
            false,
            &Config::default(),
            |_| false,
        ),
        None
    );
}

#[test]
fn audience_with_the_king_follows_the_cursor_and_keeps_bookmarks() {
    let layout = Layout::poe2();
    let saved = br#"{"tabs":{"fragments":{"bookmarking":true,"bookmarks":[
        {"an audience the king":3},{},
        {"an audience the king":2,"an audience with the king":4294967294},{},
        {"an audience the king":2,"an audience with the king":5}
    ]}}}"#;
    let mut config = Config::from_json(saved, Game::Poe2).unwrap();
    let at = |x, y| Some(PhysicalPoint { x, y });
    let pick = |cursor, prefer_ritual| {
        pick_tab(
            &layout,
            "An Audience with the King",
            cursor,
            SIZE,
            false,
            &config,
            |tab| prefer_ritual && tab == Tab::Ritual,
        )
        .map(|i| layout.tabs[i].id)
    };
    assert_eq!(pick(at(112, 762), false), Some(Tab::Fragments));
    assert_eq!(pick(at(112, 762), true), Some(Tab::Fragments));
    assert_eq!(pick(at(310, 240), false), Some(Tab::Ritual));
    assert_eq!(pick(None, false), Some(Tab::Fragments));
    assert_eq!(pick(None, true), Some(Tab::Ritual));
    assert!(!config.bookmark(Tab::Fragments, 2, "an audience with the king", true));
    let saved = serde_json::to_value(&config).unwrap();
    assert_eq!(
        saved["tabs"]["fragments"]["bookmarks"],
        serde_json::json!([
            {"an audience with the king": 3}, {},
            {"an audience with the king": u32::MAX}, {}, {"an audience with the king": 7}
        ])
    );
}

#[test]
fn badges_sit_on_the_bottom_of_the_box_and_follow_the_profile() {
    let (_, open) = open(Tab::Breach);
    let profiles = default_profiles(crate::game::Game::Poe2);
    let s = StashNinjaSettings::default();
    // 프로필 2: 카오스 10 이상.
    let frame = frame(Scene {
        league: league("L"),
        ..scene(&open, &profiles, &s)
    });
    assert_eq!(frame.badges.len(), 1);
    let stone = &open.slots[index_of(&open, "breachstone")];
    let badge = &frame.badges[0];
    assert_eq!(badge.x, stone.x);
    assert_eq!(badge.width, stone.width);
    assert_eq!(badge.y, stone.y + stone.height - frame.small_line());
    assert_eq!(
        badge.text,
        format!(
            "{} ",
            badge_text(&breach_prices("breachstone").unwrap(), Unit::Chaos)
        )
    );
    assert!(frame.detail.is_none());
    assert_eq!(frame.league, league("L"));
    let numbers: Vec<_> = frame
        .profiles
        .iter()
        .map(|p| (p.number, p.active))
        .collect();
    assert_eq!(
        numbers,
        [(1, false), (2, true), (3, false), (4, false), (5, false)]
    );
    assert!(frame.buttons.is_empty());
}

#[test]
fn sub_tab_buttons_always_show_and_only_the_open_tab_is_active() {
    let (_, open) = open(Tab::Runes2);
    let profiles = default_profiles(crate::game::Game::Poe2);
    let s = StashNinjaSettings::default();
    let frame = frame(Scene {
        mode: Mode::Prices(Some(0)),
        prices: &|_| Ok(price(0., 0., 0., &[])),
        ..scene(&open, &profiles, &s)
    });
    assert!(frame.badges.is_empty());
    assert!(frame.buttons.len() > 1);
    let active: Vec<_> = open
        .slots
        .iter()
        .filter_map(|slot| match &slot.kind {
            SlotKind::Button { tab } => Some(*tab),
            SlotKind::Item { .. } => None,
        })
        .zip(&frame.buttons)
        .filter(|(_, b)| b.active)
        .map(|(tab, _)| tab)
        .collect();
    assert_eq!(active, [Tab::Runes2]);
}

#[test]
fn hovering_an_item_shows_only_its_badge_and_the_price_box() {
    let (_, open) = open(Tab::Breach);
    let profiles = default_profiles(crate::game::Game::Poe2);
    let stone = index_of(&open, "breachstone");
    let mut s = StashNinjaSettings::default();
    let frame = frame(Scene {
        hover: Some(stone),
        league: league("L"),
        ..scene(&open, &profiles, &s)
    });
    assert_eq!(frame.badges.len(), 1);
    assert!(frame.buttons.is_empty());
    let detail = frame.detail.unwrap();
    assert_eq!(detail.name, "breachstone");
    assert_eq!(detail.x, frame.badges[0].x + frame.badges[0].width);
    let units: Vec<_> = detail.values.iter().map(|(u, _)| *u).collect();
    assert_eq!(units, [Unit::Chaos, Unit::Exalted, Unit::Divine]);
    assert_eq!(detail.values[0].1, "40 ");
    assert_eq!(detail.trend, [Some(1.), None, Some(-2.), Some(5.)]);

    s.show_exalt = false;
    s.history = false;
    let detail = super::frame(Scene {
        hover: Some(stone),
        league: league("L"),
        ..scene(&open, &profiles, &s)
    })
    .detail
    .unwrap();
    let units: Vec<_> = detail.values.iter().map(|(u, _)| *u).collect();
    assert_eq!(units, [Unit::Chaos, Unit::Divine]);
    assert!(detail.trend.is_empty());
}

#[test]
fn font_size_zero_follows_the_app_font() {
    let (_, open) = open(Tab::Breach);
    let profiles = default_profiles(crate::game::Game::Poe2);
    let mut s = StashNinjaSettings::default();
    assert_eq!(
        frame(Scene {
            mode: Mode::Prices(Some(0)),
            app_font: 16,
            ..scene(&open, &profiles, &s)
        })
        .font,
        16.
    );
    s.font_size = 20;
    let f = frame(Scene {
        mode: Mode::Prices(Some(0)),
        app_font: 16,
        ..scene(&open, &profiles, &s)
    });
    assert_eq!(f.font, 20.);
    assert_eq!(f.small_font(), 17.);
}

#[test]
fn digits_switch_only_to_an_enabled_different_profile() {
    let mut profiles = default_profiles(crate::game::Game::Poe2);
    profiles[3].unit = None;
    assert_eq!(digit_profile(&profiles, Some(0), 2), Some(2));
    assert_eq!(digit_profile(&profiles, Some(2), 2), None);
    assert_eq!(digit_profile(&profiles, Some(0), 3), None);
    assert_eq!(digit_profile(&profiles, Some(0), 5), None);
}

#[test]
fn currency_slot_and_hover_follow_the_ultrawide_stash() {
    let layout = Layout::poe2();
    let currency = layout.tab(Tab::Currency1).unwrap();
    for (width, controller, x, y) in [
        (1920, false, 36, 423),
        (2520, false, 36, 423),
        (3840, false, 660, 423),
        (3840, true, 884, 465),
    ] {
        let size = PhysicalSize {
            width,
            height: 1080,
        };
        let open = OpenTab::new(&layout, currency, size, controller, &TabConfig::default());
        let center = PhysicalPoint {
            x: x + 27,
            y: y + 27,
        };
        let chaos = index_of(&open, "chaos orb");
        assert_eq!((open.slots[chaos].x, open.slots[chaos].y), (x, y));
        assert_eq!(
            hover_at(&open.slots, center, open.height, open.offset),
            Some(chaos)
        );
    }
}

#[test]
fn hover_needs_the_cursor_inside_the_stash_panel() {
    let (_, open) = open(Tab::Breach);
    let stone = &open.slots[index_of(&open, "breachstone")];
    let inside = PhysicalPoint {
        x: stone.x + 1,
        y: stone.y + 1,
    };
    assert_eq!(
        hover_at(&open.slots, inside, H, (0, 0)),
        Some(index_of(&open, "breachstone"))
    );
    // 패널을 옮기면 같은 점이 패널 밖이 된다.
    assert_eq!(hover_at(&open.slots, inside, H, (stone.x + 10, 0)), None);
}

#[test]
fn price_box_rounds_like_the_badge() {
    let (_, open) = open(Tab::Breach);
    let profiles = default_profiles(crate::game::Game::Poe2);
    let stone = index_of(&open, "breachstone");
    let prices = |id: &str| {
        Ok(match id {
            "breachstone" => price(5.125, 0.5, 0.25, &[]),
            _ => Price::default(),
        })
    };
    let s = StashNinjaSettings::default();
    let frame = frame(Scene {
        mode: Mode::Prices(Some(2)),
        prices: &prices,
        hover: Some(stone),
        league: league("L"),
        ..scene(&open, &profiles, &s)
    });
    let detail = frame.detail.unwrap();
    assert_eq!(frame.badges[0].text.trim(), "5.13");
    assert_eq!(detail.values[0].1, "5.13 ");
}

#[test]
fn reselecting_a_league_keeps_the_new_request_pending_after_the_old_reply() {
    let mut r = Requests::default();
    let a1 = r.begin(GroupId::Currency, "A").unwrap();
    let b = r.begin(GroupId::Currency, "B").unwrap();
    let a2 = r.begin(GroupId::Currency, "A").unwrap();

    let first_a = r.finish(GroupId::Currency, a1, "A", "A", false, 10);
    let idle_after_first = r.idle();
    assert_eq!(
        r.finish(GroupId::Currency, b, "A", "B", false, 10),
        PriceReply::Stale
    );
    let second_a = r.finish(GroupId::Currency, a2, "A", "A", false, 11);
    assert_eq!(
        (first_a, idle_after_first, second_a),
        (PriceReply::Stale, false, PriceReply::Accepted)
    );
    assert!(r.idle());
}

#[test]
fn old_auto_league_reply_cannot_claim_a_new_request_after_reset() {
    let old = Requests::default().begin(GroupId::Currency, "").unwrap();
    let mut r = Requests::default();
    let current = r.begin(GroupId::Currency, "").unwrap();
    assert_eq!(
        r.finish(GroupId::Currency, old, "", "Standard", false, 1),
        PriceReply::Stale
    );
    assert!(!r.waiting(GroupId::Currency, "Standard", 1));
    assert_eq!(
        r.finish(GroupId::Currency, current, "", "Fate", true, 2),
        PriceReply::LeagueSelected
    );
    assert_eq!(r.league(""), "Fate");
}

#[test]
fn cancelling_stash_prices_preserves_retry_deadlines_and_the_selected_league() {
    let mut r = Requests::default();
    let fallback = r.begin(GroupId::Currency, "").unwrap();
    assert!(
        r.finish(GroupId::Currency, fallback, "", "Standard", false, 1000)
            .accepted()
    );
    let old = r.begin(GroupId::Runes, "").unwrap();
    r.cancel_pending();
    assert!(r.idle());
    assert!(r.waiting(GroupId::Currency, "Standard", 1000 + 11 * 60 - 1));
    assert!(!r.waiting(GroupId::Currency, "Standard", 1000 + 11 * 60));
    let new = r.begin(GroupId::Runes, "").unwrap();
    assert_eq!(
        r.finish(GroupId::Runes, old, "", "Old", true, 1001),
        PriceReply::Stale
    );
    assert_eq!(r.league(""), "");
    assert_eq!(
        r.finish(GroupId::Runes, new, "", "Fate", true, 1002),
        PriceReply::LeagueSelected
    );
    assert!(!r.waiting(GroupId::Currency, "Standard", 1002));
    let pending = r.begin(GroupId::Currency, "").unwrap();
    r.cancel_pending();
    assert_eq!(r.league(""), "Fate");
    assert_eq!(
        r.finish(GroupId::Currency, pending, "", "Fate", false, 1003),
        PriceReply::Stale
    );
}

#[test]
fn requests_follow_the_league_setting() {
    let mut r = Requests::default();
    // 빈 설정은 이번 실행에서 자동으로 고른 리그가 생기기 전까지 받아야 한다.
    assert_eq!(r.league(""), "");
    let request = r.begin(GroupId::Currency, "Standard").unwrap();
    assert!(r.begin(GroupId::Currency, "Standard").is_none());
    assert!(r.begin(GroupId::Currency, " Standard ").is_none());
    assert!(
        r.finish(GroupId::Currency, request, "Standard", "Standard", false, 0)
            .accepted()
    );
    assert!(r.idle());
    assert_eq!(r.league(" Standard "), "Standard");
    assert_eq!(r.league(""), "");

    // A를 받는 중에 B로 바꾸면 B를 새로 받고, 늦게 온 A 응답은 버린다.
    let a = r.begin(GroupId::Currency, "A").unwrap();
    let b = r.begin(GroupId::Currency, "B").unwrap();
    assert_eq!(
        r.finish(GroupId::Currency, a, "B", "A", false, 0),
        PriceReply::Stale
    );
    assert!(!r.idle());
    assert!(
        r.finish(GroupId::Currency, b, "B", "B", false, 0)
            .accepted()
    );
    assert!(r.idle());

    // B 캐시가 아직 신선해 B를 따로 받지 않아도, 늦게 온 A 응답은 B를 덮지 않는다.
    let a = r.begin(GroupId::Currency, "A").unwrap();
    assert_eq!(
        r.finish(GroupId::Currency, a, "B", "A", false, 0),
        PriceReply::Stale
    );
    assert!(r.idle());

    // 리그 목록을 못 받아 대신 쓴 리그는 빈 설정의 리그로 남기지 않고, 그 묶음은 11분 뒤에 다시 묻는다.
    let fragments = r.begin(GroupId::Fragments, "").unwrap();
    assert!(
        r.finish(GroupId::Fragments, fragments, "", "Standard", false, 1000)
            .accepted()
    );
    assert_eq!(r.league(""), "");
    assert!(r.waiting(GroupId::Fragments, "Standard", 1000 + 10 * 60));
    assert!(!r.waiting(GroupId::Fragments, "Standard", 1000 + 11 * 60));
    assert!(!r.waiting(GroupId::Currency, "Standard", 1000));

    // 목록에서 확인한 리그는 이번 실행 동안 빈 설정의 리그가 되고, 다른 묶음도 그대로 쓴다.
    // 두 묶음을 함께 물었을 때 한쪽이 확인한 리그와 다른 늦은 대체 응답은 버린다.
    let currency = r.begin(GroupId::Currency, "").unwrap();
    let runes = r.begin(GroupId::Runes, "").unwrap();
    assert_eq!(
        r.finish(GroupId::Currency, currency, "", "Fate", true, 2000),
        PriceReply::LeagueSelected
    );
    assert!(!r.idle());
    assert_eq!(r.league(""), "Fate");
    assert_eq!(
        r.finish(GroupId::Runes, runes, "", "Standard", false, 2000),
        PriceReply::LeagueMismatch
    );
    assert!(r.idle());
    let fragments = r.begin(GroupId::Fragments, "").unwrap();
    assert!(
        r.finish(GroupId::Fragments, fragments, "", "Fate", false, 2000)
            .accepted()
    );
    assert!(!r.waiting(GroupId::Fragments, "Fate", 2000));
    assert_eq!(r.league(""), "Fate");
}

#[test]
fn cached_prices_shorten_only_the_matching_leagues_retry() {
    let group = GroupId::Currency;
    let mut requests = Requests::default();
    for (league, now) in [("A", 4500), ("B", 4600)] {
        let token = requests.begin(group, "").unwrap();
        assert_eq!(
            requests.finish(group, token, "", league, false, now),
            PriceReply::Accepted
        );
    }
    let mut cache = PriceCache::default();
    cache.store(
        group,
        "A",
        1000,
        [("chaos".into(), Price::default())].into(),
    );
    requests.use_prices(group, "A", &cache);
    assert!(requests.waiting(group, "A", 4659));
    assert!(!requests.waiting(group, "A", 4660));
    assert!(requests.waiting(group, "B", 5259));
    assert!(!requests.waiting(group, "B", 5260));
}

#[test]
fn numbers_mode_labels_every_item_slot_in_layout_order() {
    let (_, open) = open(Tab::Breach);
    let profiles = default_profiles(crate::game::Game::Poe2);
    let s = StashNinjaSettings::default();
    let stone = index_of(&open, "breachstone");
    let f = frame(Scene {
        mode: Mode::Numbers,
        hover: Some(stone),
        league: league("L"),
        ..scene(&open, &profiles, &s)
    });
    let items = open
        .slots
        .iter()
        .filter(|s| s.item_name().is_some())
        .count();
    assert_eq!(f.badges.len(), items, "프로필과 커서를 보지 않고 모든 칸");
    let texts: Vec<_> = f.badges.iter().map(|b| b.text.trim().to_owned()).collect();
    let expected: Vec<_> = (1..=items).map(|n| n.to_string()).collect();
    assert_eq!(texts, expected);
    assert!(f.detail.is_none());
    assert!(
        f.profiles.iter().all(|p| !p.active),
        "시험 표시에는 고른 프로필이 없다"
    );
}

#[test]
fn colors_come_from_the_settings() {
    let (_, open) = open(Tab::Breach);
    let profiles = default_profiles(crate::game::Game::Poe2);
    let mut s = StashNinjaSettings::default();
    let f = frame(Scene {
        mode: Mode::Prices(Some(0)),
        ..scene(&open, &profiles, &s)
    });
    assert_eq!((f.text_color, f.fill_color), (None, None));
    s.text_color = "FFFFFF".into();
    s.background_color = "#123456".into();
    let f = frame(Scene {
        mode: Mode::Prices(Some(0)),
        ..scene(&open, &profiles, &s)
    });
    assert_eq!(
        (f.text_color, f.fill_color),
        (Some(0xFFFFFF), Some(0x123456))
    );
}

#[test]
fn tab_config_moves_the_slots() {
    let layout = Layout::poe2();
    let breach = layout.tab(Tab::Breach).unwrap();
    let base = OpenTab::new(&layout, breach, SIZE, false, &TabConfig::default());
    let wide = TabConfig {
        gap: Some(base_gap(&layout, breach) + 5),
        ..TabConfig::default()
    };
    let folder = TabConfig {
        in_folder: true,
        ..TabConfig::default()
    };
    let wide = OpenTab::new(&layout, breach, SIZE, false, &wide);
    let folder = OpenTab::new(&layout, breach, SIZE, false, &folder);
    let moved = |other: &OpenTab| {
        base.slots
            .iter()
            .zip(&other.slots)
            .map(|(a, b)| (b.x - a.x, b.y - a.y))
            .collect::<Vec<_>>()
    };
    assert!(
        moved(&wide).iter().any(|&(dx, dy)| dx > 0 && dy == 0),
        "간격은 x만 늘린다"
    );
    assert!(moved(&wide).iter().all(|&(_, dy)| dy == 0));
    assert!(
        moved(&folder).iter().all(|&(dx, dy)| dx == 0 && dy == 47),
        "1440p 폴더는 47 아래"
    );
}

#[test]
fn pick_tab_uses_each_tab_config() {
    let layout = Layout::poe2();
    let size = PhysicalSize {
        width: 5120,
        ..SIZE
    };
    let breach = layout.tab(Tab::Breach).unwrap();
    let mut config = Config::default();
    config.tabs.insert(
        Tab::Breach,
        TabConfig {
            in_folder: true,
            ..TabConfig::default()
        },
    );
    let moved = OpenTab::new(&layout, breach, size, false, &config.tab(Tab::Breach));
    let stone = &moved.slots[index_of(&moved, "breachstone")];
    let below = PhysicalPoint {
        x: stone.x + 1,
        y: stone.y + stone.height - 1,
    };
    // 폴더로 내려간 칸 아래쪽은 기본 배치의 균열 칸 밖이다.
    assert_eq!(
        pick_tab(
            &layout,
            "breachstone",
            Some(below),
            size,
            false,
            &config,
            |_| false
        ),
        Some(breach)
    );
    assert_ne!(
        pick_tab(
            &layout,
            "breachstone",
            Some(below),
            size,
            false,
            &Config::default(),
            |_| false,
        ),
        Some(breach)
    );
}

fn base_gap(layout: &Layout, tab: usize) -> i32 {
    layout.tabs[tab].default_gap(H)
}

fn marks(items: &[(&str, u32)]) -> BTreeMap<String, u32> {
    items.iter().map(|&(n, c)| (n.to_owned(), c)).collect()
}

fn breach_frame(
    open: &OpenTab,
    marks: Option<Bookmarks<'_>>,
    hover: Option<usize>,
    font: u32,
    names: impl Fn(&str) -> String,
) -> Frame {
    frame(Scene {
        bookmarks: marks,
        hover,
        app_font: font,
        names: &names,
        ..scene(
            open,
            &default_profiles(crate::game::Game::Poe2),
            &StashNinjaSettings::default(),
        )
    })
}

#[test]
fn bookmarked_slots_show_whatever_the_profile_and_use_bookmark_colors() {
    let (_, open) = open(Tab::Breach);
    let items = marks(&[("breach splinter", 3)]);
    let b = Bookmarks {
        set: 1,
        items: &items,
    };
    // 프로필 2(카오스 10 이상)는 균열석만 통과하지만 북마크한 파편도 보인다.
    let f = breach_frame(&open, Some(b), None, 14, english);
    assert_eq!(f.badges.len(), 2);
    let splinter = &open.slots[index_of(&open, "breach splinter")];
    let badge = f.badges.iter().find(|b| b.x == splinter.x).unwrap();
    assert!(badge.bookmarked);
    assert!(f.badges.iter().filter(|b| b.bookmarked).count() == 1);
    assert_eq!((f.bookmark_text_color, f.bookmark_fill_color), (None, None));
    // 북마크를 켜지 않은 탭이면 프로필만 본다.
    let f = breach_frame(&open, None, None, 14, english);
    assert_eq!(f.badges.len(), 1);
    assert!(f.bookmarks.is_none());
}

#[test]
fn divine_minimum_excludes_smaller_badges_except_bookmarks() {
    let (_, open) = open(Tab::Breach);
    let profiles = [Profile::new(Some(0.001), None, Some(Unit::Divine)); 5];
    let items = marks(&[("breachstone", 1)]);
    let f = frame(Scene {
        prices: &|id| {
            let value = match id {
                "breachstone" | "breachlord-sac" => 0.0006,
                "breach-splinter" => 0.001,
                _ => 0.000999,
            };
            Ok(price(0., 0., value, &[]))
        },
        bookmarks: Some(Bookmarks {
            set: 0,
            items: &items,
        }),
        ..scene(&open, &profiles, &StashNinjaSettings::default())
    });
    let badges: Vec<_> = f
        .badges
        .iter()
        .map(|b| (b.text.trim(), b.bookmarked))
        .collect();
    assert_eq!(badges, [("0.001", false), ("<0.001", true)]);
}

#[test]
fn zero_exalted_quote_counts_as_one_in_badges_and_totals() {
    let prices = parse_overview(
        r#"{
            "core": {"primary": "divine", "rates": {"exalted": 100, "chaos": 200}},
            "lines": [{"id": "exalted", "primaryValue": 0}, {"id": "chaos", "primaryValue": 0.005}]
        }"#,
        Game::Poe2,
        GroupId::Currency,
    )
    .unwrap();
    assert_eq!(prices["exalted"].units, [2., 1., 0.01].map(Some));
    let (_, open) = open(Tab::Currency1);
    let profiles = [Profile::new(None, None, Some(Unit::Exalted)); 5];
    let items = marks(&[("exalted orb", 3), ("chaos orb", 1)]);
    let f = frame(Scene {
        prices: &|id| prices.get(id).cloned().ok_or(NoPrice::NotListed),
        bookmarks: Some(Bookmarks {
            set: 0,
            items: &items,
        }),
        hover: Some(index_of(&open, "exalted orb")),
        ..scene(&open, &profiles, &StashNinjaSettings::default())
    });
    assert_eq!(f.badges[0].text.trim(), "1");
    let panel = f.bookmarks.unwrap();
    assert_eq!(panel.rows[1].price.trim(), "3");
    assert_eq!(panel.total.unwrap().trim(), "3.5");
}

#[test]
fn bookmark_rows_and_total_use_unrounded_quotes() {
    let (_, open) = open(Tab::Breach);
    let profiles = [Profile::new(None, None, Some(Unit::Chaos)); 5];
    let items = marks(&[("breach splinter", 5_000), ("breachstone", 100)]);
    let f = frame(Scene {
        prices: &|id| match id {
            "breach-splinter" => Ok(price(0.0014, 0., 0., &[])),
            "breachstone" => Ok(price(12.34, 0., 0., &[])),
            _ => Err(NoPrice::NotListed),
        },
        bookmarks: Some(Bookmarks {
            set: 0,
            items: &items,
        }),
        hover: Some(index_of(&open, "breachstone")),
        ..scene(&open, &profiles, &StashNinjaSettings::default())
    });
    let panel = f.bookmarks.unwrap();
    assert_eq!(
        [
            panel.rows[0].price.trim(),
            panel.rows[1].price.trim(),
            panel.total.unwrap().trim(),
        ],
        ["7", "1234", "1241"]
    );
    assert_eq!(f.detail.unwrap().values[0].1.trim(), "12.3");
}

#[test]
fn bookmark_panel_lists_counts_prices_and_total() {
    let (_, open) = open(Tab::Breach);
    let s = StashNinjaSettings::default();
    let items = marks(&[("breach splinter", 3), ("breachstone", 2)]);
    let b = Bookmarks {
        set: 2,
        items: &items,
    };
    let stone = index_of(&open, "breachstone");
    // 프로필 2: 카오스. 파편 3 × 0.5 = 1.5, 균열석 2 × 40 = 80.
    let f = breach_frame(&open, Some(b), Some(stone), 14, english);
    let p = f.bookmarks.clone().unwrap();
    assert_eq!(p.set, 3);
    assert_eq!(p.x, open.offset.0);
    assert_eq!(p.width, panel_width(H) / 2);
    let rows: Vec<_> = p
        .rows
        .iter()
        .map(|r| (r.label.as_str(), r.price.trim(), r.hovered))
        .collect();
    assert_eq!(
        rows,
        [
            ("3x breach splinter", "1.5", false),
            ("2x breachstone", "80", true),
        ]
    );
    assert_eq!(p.total.as_deref().map(str::trim), Some("81.5"));
    let regex = p.regex.unwrap();
    assert_eq!(regex.x, p.x);
    assert!(regex.x + regex.width < p.x + p.width - p.price_width);
    assert_eq!(regex.y, p.y + f.line() + f.small_line() * 2);

    // 변동률은 수량과 관계없이 마지막 값의 평균이다. 결측은 빼고 실제 0은 센다.
    let trend = [Profile {
        bot: None,
        top: None,
        unit: Some(Unit::Trend),
    }; 5];
    let items = marks(&[
        ("breach splinter", 3),
        ("breachstone", 2),
        ("breachlord sac", 1),
    ]);
    let f = frame(Scene {
        mode: Mode::Prices(Some(0)),
        bookmarks: Some(Bookmarks { items: &items, ..b }),
        prices: &|id| match id {
            "breachlord-sac" => Ok(price(1., 0., 0., &[Some(0.)])),
            _ => breach_prices(id),
        },
        ..scene(&open, &trend, &s)
    });
    let p = f.bookmarks.clone().unwrap();
    let prices: Vec<_> = p.rows.iter().map(|r| r.price.trim().to_owned()).collect();
    assert_eq!(prices, [NO_PRICE, "0%", "+5%"]);
    assert_eq!(p.total.as_deref().map(str::trim), Some("+2.5%"));
}

#[test]
fn missing_latest_trend_shows_a_dash_and_keeps_currency_detail() {
    let (_, open) = open(Tab::Breach);
    let profiles = [Profile::new(Some(1.), None, Some(Unit::Trend)); 5];
    let f = frame(Scene {
        hover: Some(index_of(&open, "breachstone")),
        prices: &|_| Ok(price(40., 4., 2., &[Some(5.), None])),
        ..scene(&open, &profiles, &StashNinjaSettings::default())
    });
    assert_eq!(f.badges.len(), 1);
    assert!(f.badges[0].missing);
    assert_eq!(f.badges[0].text.trim(), NO_PRICE);
    let detail = f.detail.unwrap();
    assert_eq!(detail.missing, None);
    assert_eq!(detail.values[0].1, "40 ");
    assert_eq!(detail.trend, [Some(5.), None]);
}

#[test]
fn bookmark_prices_get_enough_width_for_large_fonts() {
    let (_, open) = open(Tab::Breach);
    let items = marks(&[("breach splinter", 3), ("breachstone", 30)]);
    let b = Bookmarks {
        set: 0,
        items: &items,
    };
    let f = breach_frame(&open, Some(b), None, 48, english);
    let p = f.bookmarks.unwrap();
    let total = p.total.unwrap();
    assert_eq!(total, "1201.5 ");
    // 맑은 고딕 숫자 폭은 글자 크기의 약 0.55배다.
    assert!(p.price_width as f32 >= total.chars().count() as f32 * 0.55 * 45.);
    let regex = p.regex.unwrap();
    assert_eq!(regex.x, p.x);
    assert!(regex.x + regex.width < p.x + p.width - p.price_width);
}

#[test]
fn bookmark_panel_drops_the_total_for_one_row_or_a_full_list() {
    let (_, open) = open(Tab::Breach);
    let one = marks(&[("breachstone", 1)]);
    let b = Bookmarks {
        set: 0,
        items: &one,
    };
    let f = breach_frame(&open, Some(b), None, 14, english);
    let p = f.bookmarks.clone().unwrap();
    assert_eq!(p.rows.len(), 1);
    assert!(
        p.total.is_none() && p.regex.is_none(),
        "한 줄이면 합계가 없다"
    );

    // 화면 아래에 닿는 줄에서 멈추고 합계를 뺀다.
    let names: Vec<String> = open
        .slots
        .iter()
        .filter_map(|s| s.item_name().map(str::to_owned))
        .collect();
    let many: BTreeMap<String, u32> = names.iter().map(|n| (n.clone(), 1)).collect();
    let b = Bookmarks {
        set: 0,
        items: &many,
    };
    let f = breach_frame(&open, Some(b), None, 48, english);
    let p = f.bookmarks.clone().unwrap();
    assert!(
        p.rows.len() < many.len(),
        "큰 글자에서는 다 들어가지 않는다"
    );
    let last = p.y + f.line() + f.small_line() * p.rows.len() as i32;
    assert!(last + f.small_line() >= H);
    assert!(p.total.is_none() && p.regex.is_none());
}

#[test]
fn poe1_resonator_badge_sits_on_its_tall_slot_and_detail_has_no_exalt() {
    let layout = Layout::poe1();
    let delve = layout.tab(Tab::Delve).unwrap();
    let open = OpenTab::new(&layout, delve, SIZE, false, &TabConfig::new(Game::Poe1));
    assert_eq!(open.group, GroupId::Delve);
    let prime = index_of(&open, "prime chaotic resonator");
    let s = StashNinjaSettings {
        show_exalt: true,
        ..StashNinjaSettings::default()
    };
    let frame = super::frame(Scene {
        mode: Mode::Prices(Some(2)),
        prices: &|_| Ok(price(12., 0., 0.06, &[])),
        hover: Some(prime),
        league: league("L"),
        ..scene(&open, &default_profiles(Game::Poe1), &s)
    });
    let slot = &open.slots[prime];
    let badge = &frame.badges[0];
    assert_eq!(badge.width, slot.width);
    assert_eq!(badge.y, slot.y + slot.height - frame.small_line());
    let units: Vec<_> = frame
        .detail
        .unwrap()
        .values
        .iter()
        .map(|(u, _)| *u)
        .collect();
    assert_eq!(units, [Unit::Chaos, Unit::Divine]);
}

#[test]
fn bookmark_rows_and_detail_show_the_game_name_and_fall_back_to_english() {
    let (_, open) = open(Tab::Breach);
    let items = marks(&[("breach splinter", 3), ("breachstone", 2)]);
    let names = |name: &str| match name {
        "breach splinter" => "균열 파편".to_owned(),
        name => name.to_owned(),
    };
    let b = Bookmarks {
        set: 0,
        items: &items,
    };
    let f = breach_frame(&open, Some(b), None, 14, names);
    let p = f.bookmarks.unwrap();
    let labels: Vec<_> = p.rows.iter().map(|r| r.label.as_str()).collect();
    // 한국어 이름이 있으면 그것을, 없으면 영어 이름을 적는다. 가격은 영어 이름으로 찾는다.
    assert_eq!(labels, ["3x 균열 파편", "2x breachstone"]);
    let prices: Vec<_> = p.rows.iter().map(|r| r.price.trim()).collect();
    assert_eq!(prices, ["1.5", "80"]);

    // 커서를 올린 칸의 시세 상자도 같은 이름을 쓴다(북마크라 프로필과 상관없이 보인다).
    for (item, shown) in [
        ("breach splinter", "균열 파편"),
        ("breachstone", "breachstone"),
    ] {
        let f = breach_frame(&open, Some(b), Some(index_of(&open, item)), 14, names);
        assert_eq!(f.detail.unwrap().name, shown);
    }
}

#[test]
fn slots_without_a_price_show_a_grey_dash_and_stay_out_of_totals() {
    let (_, open) = open(Tab::Breach);
    let profiles = default_profiles(crate::game::Game::Poe2);
    let s = StashNinjaSettings::default();
    let prices = |id: &str| match id {
        "breachstone" => Ok(price(40., 4., 2., &[])),
        "breach-splinter" => Err(NoPrice::NotListed),
        _ => Err(NoPrice::NotFetched),
    };
    let items = marks(&[("breach splinter", 3), ("breachstone", 2)]);
    let splinter = index_of(&open, "breach splinter");
    let frame_at = |hover| {
        frame(Scene {
            prices: &prices,
            bookmarks: Some(Bookmarks {
                set: 0,
                items: &items,
            }),
            hover,
            ..scene(&open, &profiles, &s)
        })
    };
    let f = frame_at(None);
    // 카오스 10 이상 프로필: 균열석은 통과하고, 시세 없는 칸은 "–"로 남는다.
    let item_slots = open
        .slots
        .iter()
        .filter(|s| s.item_name().is_some())
        .count();
    assert_eq!(f.badges.len(), item_slots);
    let dash = format!("{NO_PRICE} ");
    let stone = &open.slots[index_of(&open, "breachstone")];
    for badge in &f.badges {
        if badge.x == stone.x && badge.y == stone.y + stone.height - f.small_line() {
            assert!(!badge.missing);
            assert_eq!(badge.text, "40 ");
        } else {
            assert!(badge.missing);
            assert_eq!(badge.text, dash);
        }
    }
    let panel = f.bookmarks.unwrap();
    let rows: Vec<_> = panel.rows.iter().map(|r| r.price.as_str()).collect();
    assert_eq!(rows, [dash.as_str(), "80 "]);
    // 시세 있는 줄이 하나뿐이라 합계를 두지 않는다.
    assert_eq!(panel.total, None);
    // 정규식은 이름으로 만들므로 합계가 없어도 복사 칸은 남는다.
    assert!(panel.regex.is_some());

    let detail = frame_at(Some(splinter)).detail.unwrap();
    assert_eq!(detail.missing, Some(NoPrice::NotListed));
    assert!(detail.values.is_empty() && detail.trend.is_empty());
}

#[test]
fn no_price_slot_does_not_pass_an_up_to_profile_as_zero() {
    let (_, open) = open(Tab::Breach);
    let s = StashNinjaSettings::default();
    // PoE1 기본 프로필 5처럼 하한 없이 1 카오스 이하.
    let cheap = Profile {
        bot: None,
        top: Some(1.),
        unit: Some(Unit::Chaos),
    };
    let profiles = [cheap; 5];
    let f = frame(Scene {
        mode: Mode::Prices(Some(0)),
        prices: &|_| Err(NoPrice::NotFetched),
        ..scene(&open, &profiles, &s)
    });
    assert!(!f.badges.is_empty());
    assert!(
        f.badges
            .iter()
            .all(|b| b.missing && b.text.trim() == NO_PRICE)
    );
}

#[test]
fn opposite_bookmark_trends_show_a_zero_average_and_keep_copy() {
    let (_, open) = open(Tab::Breach);
    let s = StashNinjaSettings::default();
    let trend = Profile {
        bot: None,
        top: None,
        unit: Some(Unit::Trend),
    };
    let profiles = [trend; 5];
    let prices = |id: &str| {
        Ok(match id {
            "breachstone" => price(40., 4., 2., &[Some(-5.)]),
            "breach-splinter" => price(0.5, 0.05, 0.001, &[Some(5.)]),
            _ => Price::default(),
        })
    };
    let items = marks(&[("breach splinter", 1), ("breachstone", 1)]);
    let f = frame(Scene {
        mode: Mode::Prices(Some(0)),
        prices: &prices,
        bookmarks: Some(Bookmarks {
            set: 0,
            items: &items,
        }),
        ..scene(&open, &profiles, &s)
    });
    let p = f.bookmarks.unwrap();
    assert_eq!(p.total.as_deref().map(str::trim), Some("0%"));
    assert!(p.regex.is_some());
}

#[test]
fn profile_bar_clears_foldered_essences_even_on_hover() {
    let layout = Layout::poe1();
    let tab = layout.tab(Tab::Essences).unwrap();
    let size = PhysicalSize {
        width: 1280,
        height: 720,
    };
    let render = |in_folder, hover: Option<&str>, enabled| {
        let config = TabConfig {
            in_folder,
            ..TabConfig::new(Game::Poe1)
        };
        let open = OpenTab::new(&layout, tab, size, false, &config);
        let profiles =
            std::array::from_fn(|i| Profile::new(None, None, (i < enabled).then_some(Unit::Chaos)));
        frame(Scene {
            mode: Mode::Prices(Some(0)),
            hover: hover.map(|name| index_of(&open, name)),
            app_font: 22,
            prices: &|_| Ok(Price::default()),
            ..scene(&open, &profiles, &StashNinjaSettings::default())
        })
    };
    assert_eq!(render(false, None, 5).profile_bar, (112, 503));
    // 한 칸짜리 막대는 마지막 줄의 빈 공간에 들어간다.
    assert_eq!(render(true, None, 1).profile_bar, (200, 503));
    let f = render(true, None, 5);
    let doubt = f.badges.iter().find(|b| b.x == 128 && b.y == 495).unwrap();
    assert_eq!(f.profile_bar, (112, doubt.y + f.small_line()));
    let hovered = render(true, Some("deafening essence of greed"), 5);
    assert_eq!(hovered.badges.len(), 1);
    assert_eq!(hovered.profile_bar, f.profile_bar);
}

#[test]
fn bookmark_title_clears_essence_badges_without_moving_on_hover() {
    let layout = Layout::poe1();
    let tab = layout.tab(Tab::Essences).unwrap();
    let items = marks(&[("deafening essence of doubt", 1)]);
    for height in [720, 1440] {
        for in_folder in [false, true] {
            let config = TabConfig {
                in_folder,
                ..TabConfig::new(Game::Poe1)
            };
            let size = PhysicalSize {
                width: height as u32,
                height: height as u32,
            };
            let open = OpenTab::new(&layout, tab, size, false, &config);
            let render = |hover| {
                frame(Scene {
                    mode: Mode::Prices(None),
                    prices: &|_| Ok(Price::default()),
                    bookmarks: Some(Bookmarks {
                        set: 0,
                        items: &items,
                    }),
                    hover,
                    app_font: 22,
                    ..scene(&open, &config.profiles, &StashNinjaSettings::default())
                })
            };
            let f = render(None);
            let panel = f.bookmarks.as_ref().unwrap();
            let badge = f.badges.iter().find(|b| b.bookmarked).unwrap();
            let bottom = badge.y + f.small_line();
            let original = height * 4 / 5 - panel_width(height) / 10 - f.line();
            assert_eq!(panel.y, if in_folder { bottom } else { original });
            let hovered = render(Some(index_of(&open, "deafening essence of greed")));
            assert_eq!(hovered.bookmarks.unwrap().y, panel.y);
        }
    }
}

#[test]
fn price_box_drops_unit_rows_too_small_to_read() {
    let (_, open) = open(Tab::Breach);
    let stone = index_of(&open, "breachstone");
    let rows = |chaos, exalt, divine| -> Vec<(Unit, String)> {
        let f = frame(Scene {
            prices: &|_| Ok(price(chaos, exalt, divine, &[])),
            bookmarks: Some(Bookmarks {
                set: 0,
                items: &marks(&[("breachstone", 1)]),
            }),
            hover: Some(stone),
            ..scene(
                &open,
                &default_profiles(Game::Poe2),
                &StashNinjaSettings {
                    show_exalt: true,
                    ..StashNinjaSettings::default()
                },
            )
        });
        f.detail.unwrap().values
    };
    assert_eq!(
        rows(1., 0.0123, 0.0004),
        [
            (Unit::Chaos, "1 ".to_owned()),
            (Unit::Exalted, "0.012 ".to_owned())
        ]
    );
    // 모두 작아도 값이 있다는 것은 보인다.
    assert_eq!(
        rows(0.0002, 0.0001, 0.),
        [(Unit::Chaos, "<0.001 ".to_owned())]
    );
}

#[test]
fn essence_key_follows_the_binding_only_where_the_table_opens() {
    let size = PhysicalSize {
        width: 1920,
        height: 1080,
    };
    let open = |layout: &Layout, id| {
        let config = TabConfig::new(layout.game);
        OpenTab::new(layout, layout.tab(id).unwrap(), size, false, &config)
    };
    let slot = |open: &OpenTab, wanted: &str| {
        open.slots
            .iter()
            .position(|s| matches!(&s.kind, SlotKind::Item { name, .. } if name == wanted))
            .unwrap()
    };
    let essences = open(&Layout::poe1(), Tab::Essences);
    let mut settings = Settings::default();
    let common = slot(&essences, "deafening essence of doubt");
    for label in ["F6", "`", "Ctrl+Shift+`", "NumAdd"] {
        settings.hotkeys.omni = crate::settings::Hotkey::parse(label).unwrap();
        assert_eq!(
            essence_key(&essences, common, &settings),
            Some(settings.hotkeys.omni)
        );
    }
    let special = slot(&essences, "essence of horror");
    assert_eq!(essence_key(&essences, special, &settings), None);

    settings.cheatsheets.essence_tooltip = false;
    assert_eq!(essence_key(&essences, common, &settings), None);
    settings.cheatsheets.essence_tooltip = true;
    settings.cheatsheets.enabled = false;
    assert_eq!(essence_key(&essences, common, &settings), None);
}
