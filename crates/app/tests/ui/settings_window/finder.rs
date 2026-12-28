use super::*;
use exile_core::stash_ninja::{Tab, config::Config};
use gpui::{px, size};

#[test]
fn advanced_error_jump_reveals_and_selects_the_invalid_value() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    opened.cx.simulate_scale_factor_change(1.);
    let viewport = size(px(780.), px(680.));
    opened.cx.simulate_resize(viewport);
    opened.cx.run_until_parked_with_frame();
    scroll_page(&mut opened, viewport);
    opened.click("settings-copy_wait_ms");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("99999");
    opened.cx.run_until_parked_with_frame();
    opened.cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(px(410.), px(320.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(5000.))),
        ..Default::default()
    });
    opened.cx.run_until_parked_with_frame();

    assert!(opened.shows("settings-error-jump-advanced"));
    opened.click("settings-error-jump-advanced");
    opened.cx.run_until_parked_with_frame();
    let field = opened.cx.debug_bounds("settings-copy_wait_ms").unwrap();
    let page = opened
        .cx
        .debug_bounds("settings-content-scrollbar")
        .unwrap();
    assert!(field.top() >= page.top() && field.bottom() <= page.bottom());
    opened.cx.simulate_input("170");
    opened.cx.run_until_parked_with_frame();
    let input = settings_edit_input(&mut opened, SettingKey::CopyWaitMs);
    input.read_with(&opened.cx, |input, _| assert_eq!(input.text(), "170"));
    assert!(!opened.shows("settings-error-jump-advanced"));
}

#[test]
fn align_home_title_sits_next_to_the_finder() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    let scale = opened.cx.update(|window, _| window.scale_factor());
    opened
        .cx
        .simulate_resize(size(px(780. / scale), px(680. / scale)));
    opened.cx.run_until_parked_with_frame();
    let title = opened.cx.debug_bounds("settings-section-general").unwrap();
    let input = opened.cx.debug_bounds("placeholder:설정 찾기").unwrap();
    // 제목 옆 12px, 검색창 테두리와 왼쪽 여백, 아이콘과 간격.
    assert_eq!(
        input.left() - title.right(),
        px((12. + 1. + 10. + 16. + 8.) / scale)
    );
}

#[test]
fn align_header_drag_areas_span_the_empty_space_around_controls() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    let scale = opened.cx.update(|window, _| window.scale_factor());
    for (width, padding) in [(780., 12.), (420., 6.)] {
        let viewport = size(px(width / scale), px(680. / scale));
        opened.cx.simulate_resize(viewport);
        opened.cx.run_until_parked_with_frame();
        for finding in [false, true] {
            if finding {
                opened.click("settings-finder-input");
                opened.cx.simulate_input("맵");
                opened.cx.run_until_parked_with_frame();
            }
            let title = opened.cx.debug_bounds("settings-section-general").unwrap();
            let last = opened.cx.debug_bounds("settings-section-advanced").unwrap();
            let height = px(padding / scale);
            for (selector, top) in [
                ("settings-drag-top", title.top() - height),
                ("settings-drag-bottom", last.bottom()),
            ] {
                let strip = opened.cx.debug_bounds(selector);
                assert!(
                    strip.is_some_and(|rect| rect.top() == top
                        && rect.size.height == height
                        && rect.left() <= title.left()
                        && rect.right() >= last.right()),
                    "{selector} {width} {finding} {strip:?}"
                );
            }
        }
        opened.cx.simulate_keystrokes("escape");
        assert!(opened.shows("settings-page-home"));
    }
}

#[test]
fn layout_shift_finder_keeps_its_text_area_when_typing_and_clearing() {
    for (source, width) in [
        (DEFAULT_SETTINGS_TOML, 780.),
        ("[hotkeys]\ntoggle_settings = 'Ctrl+F'\n", 420.),
    ] {
        let (mut opened, _dir, _) = open_pending(source);
        let scale = opened.cx.update(|window, _| window.scale_factor());
        opened
            .cx
            .simulate_resize(size(px(width / scale), px(680. / scale)));
        opened.cx.run_until_parked_with_frame();
        let bounds = |o: &mut Opened| {
            [
                "settings-finder-input",
                "settings-section-hotkeys",
                "settings-close",
            ]
            .map(|id| o.cx.debug_bounds(id).unwrap())
        };
        let before = bounds(&mut opened);
        opened.click("settings-finder-input");
        opened.cx.simulate_input("맵");
        opened.cx.run_until_parked_with_frame();
        assert!(opened.shows("settings-finder-results"));
        assert_eq!(bounds(&mut opened), before, "{width}");
        opened.click("settings-finder-clear");
        assert!(!opened.shows("settings-finder-results"));
        assert_eq!(bounds(&mut opened), before, "{width}");
    }
}

#[test]
fn align_finder_groups_matches_in_one_card() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    let scale = opened.cx.update(|window, _| window.scale_factor());
    opened.click("settings-finder-input");
    opened.cx.simulate_input("ui.overlay");
    opened.cx.run_until_parked_with_frame();
    let [opacity, windows] = [
        "settings-finder-home:Opacity",
        "settings-finder-section:windows",
    ]
    .map(|id| opened.cx.debug_bounds(id).unwrap());
    assert_eq!(opacity.bottom(), windows.top());
    assert_eq!(opacity.size.height, px(36. / scale));
    assert_eq!(opacity.left(), px(17. / scale));
}

fn route_query(opened: &mut Opened, key: SettingKey) {
    let query = if key.section().is_empty() {
        key.name().to_owned()
    } else {
        format!("{}.{}", key.section(), key.name())
    };
    opened.click("settings-finder-input");
    opened.commit_text(&query);
}

#[test]
fn finder_routes_each_game_to_its_rendered_controls() {
    use SettingKey::*;
    let special = [
        (MapInfoRecallHold, "settings-map_info_recall"),
        (Universal, "settings-universal"),
        (ChatMacroGroups, "settings-chat-group-add"),
        (VendorAlert, "settings-vendor-alert-off"),
        (VendorAlertMaxLevel, "settings-vendor-alert-level-minus"),
        (NotepadEnabled, "settings-notepad_enabled"),
        (AlarmEnabled, "settings-alarm_enabled"),
    ];
    let selectors = SettingKey::ALL.map(|key| {
        let target: &'static str =
            if let Some(&(_, selector)) = special.iter().find(|(k, _)| *k == key) {
                selector
            } else if key.section() == "hold_view" {
                "settings-hold-view-card"
            } else if key.name() == "enabled" {
                format!("settings-{}-enabled", key.section()).leak()
            } else {
                format!("settings-finder-target:{key:?}").leak()
            };
        let result: &'static str = format!("settings-finder-result:{key:?}").leak();
        (key, result, target)
    });
    let mut failures = Vec::new();
    for game in Game::ALL {
        let dir = tempfile::tempdir().unwrap();
        let search = dir.path().join("search_strings.toml");
        std::fs::write(&search, "[[list]]\nid = 'vendor'\nname = 'Vendor'\n").unwrap();
        let mut settings = Settings {
            game,
            ..Default::default()
        };
        settings.hotkeys.map_info_recall = None;
        settings.guide.enabled = false;
        settings.stash_ninja.enabled = true;
        let store = SettingsStore::new(settings, dir.path().join("settings.toml"), search, |_| {
            Ok(())
        });
        let mut opened = open_configured_for_game(store, SettingsSection::Guide, game);
        let mut config = Config::new(game);
        config.tabs.entry(Tab::Ritual).or_default().bookmarking = true;
        opened.view.update(&mut opened.cx, |view, cx| {
            view.set_stash_config(Ok(Some(config)), Some((Tab::Ritual, 9)), cx);
        });
        let size = gpui::size(gpui::px(900.), gpui::px(620.));
        opened.cx.simulate_resize(size);
        opened.cx.run_until_parked_with_frame();
        opened.click("settings-guide-tab-character");
        for (key, result, target) in selectors {
            route_query(&mut opened, key);
            let hidden = match game {
                Game::Poe1 => {
                    key.section() == "rune_ninja"
                        || matches!(
                            key,
                            VendorAlert
                                | VendorAlertMaxLevel
                                | PricesLeague
                                | StashNinjaShowExalt
                                | StashNinjaOpenBreachTab
                                | StashNinjaOpenDeliriumTab
                                | StashNinjaOpenRitualTab
                                | StashNinjaOpenAbyssTab
                        )
                }
                Game::Poe2 => {
                    key.section() == "map_events"
                        || matches!(key, PricesLeaguePoe1 | GamePassiveTree | MapInfoMinQuantity)
                }
            };
            let found = opened.shows(result);
            if found == hidden {
                failures.push(format!("{game:?} {key:?} result shown={found}"));
            }
            if hidden || !found {
                opened.cx.simulate_keystrokes("escape");
                continue;
            }
            opened.click(result);
            opened.cx.run_until_parked_with_frame();
            if opened.shows(result) {
                failures.push(format!("{game:?} {key:?} result still open"));
                opened.cx.simulate_keystrokes("escape");
                continue;
            }
            let header = opened.cx.debug_bounds("settings-finder-input").unwrap();
            let bounds = opened.cx.debug_bounds(target);
            if !bounds.is_some_and(|b| b.center().y > header.bottom() && b.center().y < size.height)
            {
                failures.push(format!("{game:?} {key:?} -> {target} {bounds:?}"));
            }
            if key == GuidePrev {
                assert!(opened.shows("settings-guide-tab-general"));
                assert!(opened.shows("settings-guide_prev"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn assert_finder_target(
    opened: &mut Opened,
    query: &str,
    result: &'static str,
    control: &'static str,
    height: gpui::Pixels,
) {
    opened.click("settings-finder-input");
    opened.commit_text(query);
    assert!(opened.shows(result), "{query} -> {result}");
    opened.click(result);
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows(result), "{query}");
    let bounds = opened
        .cx
        .debug_bounds(control)
        .unwrap_or_else(|| panic!("{query} -> {control}"));
    let header = opened.cx.debug_bounds("settings-finder-input").unwrap();
    if result == "settings-finder-home:Opacity" {
        let slider = opened
            .cx
            .debug_bounds("settings-overlay-opacity-slider")
            .unwrap();
        assert!(
            slider.top() >= header.bottom() && slider.bottom() <= height,
            "{slider:?}"
        );
    }
    assert!(
        bounds.center().y > header.bottom() && bounds.center().y < height,
        "{query} -> {control} {bounds:?}"
    );
}

#[test]
fn finder_home_results_scroll_to_the_named_control() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    let size = gpui::size(gpui::px(900.), gpui::px(230.));
    opened.cx.simulate_resize(size);
    opened.cx.run_until_parked_with_frame();
    for (queries, result, control) in [
        (
            ["창별", "ui.overlay_font_sizes.guide"],
            "settings-finder-section:windows",
            "settings-window-add",
        ),
        (
            ["ui.overlay_opacities", "ui.overlay_opacities.price_check"],
            "settings-finder-section:windows",
            "settings-window-add",
        ),
        (
            ["테마", "ui.theme_preset"],
            "settings-finder-home:Theme",
            "settings-theme-carbon",
        ),
        (
            ["글꼴", "ui.font_family"],
            "settings-finder-home:Font",
            "settings-font-select",
        ),
        (
            ["글자 크기", "ui.font_size"],
            "settings-finder-home:Size",
            "settings-size-input",
        ),
        (
            ["불투명도", "ui.overlay_opacity"],
            "settings-finder-home:Opacity",
            "settings-opacity-hint",
        ),
        (
            ["자동 종료", "app.auto_close_minutes"],
            "settings-finder-home:AutoClose",
            "settings-auto-close-plus",
        ),
        (
            ["모아 보기", "hold_view"],
            "settings-finder-home:Hold",
            "settings-hold-view-card",
        ),
    ] {
        for query in queries {
            assert_finder_target(&mut opened, query, result, control, size.height);
        }
    }
    opened.click("settings-finder-input");
    opened.commit_text("ui.overlay_font_sizes.price_check");
    assert!(!opened.shows("settings-finder-section:windows"));
    assert!(opened.changes.borrow().is_empty());
}

#[test]
fn finder_live_results_reveal_the_control_by_label_and_toml_path() {
    let fields = [
        (
            "자동 추적",
            "guide.slot_switch",
            "settings-finder-live:SlotSwitch",
            "character-slot-switch",
        ),
        (
            "자동 숨김",
            "guide.guide_fade_seconds",
            "settings-finder-live:GuideFade",
            "settings-guide-fade-plus",
        ),
        (
            "캠페인 타이머",
            "guide.campaign_timer",
            "settings-finder-live:CampaignTimer",
            "settings-campaign-timer",
        ),
        (
            "경험치 패널티",
            "guide.guide_xp_penalty",
            "settings-finder-live:XpPenalty",
            "settings-guide-xp-penalty",
        ),
        (
            "지역 배치도",
            "guide.zone_layouts",
            "settings-finder-live:ZoneLayouts",
            "settings-zone-layouts",
        ),
        (
            "미궁 배치 오버레이",
            "guide.lab_layout",
            "settings-finder-live:LabLayout",
            "settings-lab-layout",
        ),
        (
            "업데이트 자동 재시작",
            "app.datapack_auto_restart",
            "settings-finder-live:AutoRestart",
            "settings-datapack-auto-restart",
        ),
    ];
    for game in Game::ALL {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(
            Settings {
                game,
                ..Default::default()
            },
            dir.path().join("settings.toml"),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(store, SettingsSection::General, game);
        let size = gpui::size(gpui::px(900.), gpui::px(400.));
        opened.cx.simulate_resize(size);
        opened.cx.run_until_parked_with_frame();
        for (label, path, result, control) in fields {
            for query in [path, label] {
                if game == Game::Poe2 && path == "guide.lab_layout" {
                    opened.click("settings-finder-input");
                    opened.commit_text(query);
                    assert!(!opened.shows(result), "{query}");
                    opened.cx.simulate_keystrokes("escape");
                } else {
                    assert_finder_target(&mut opened, query, result, control, size.height);
                }
            }
        }
        for query in ["레벨ㅇ", "추적 캐ㄹ"] {
            assert_finder_target(
                &mut opened,
                query,
                "settings-finder-live:SlotSwitch",
                "character-slot-switch",
                size.height,
            );
        }
        opened.click("settings-finder-input");
        opened.commit_text("액트 가이드");
        assert!(opened.shows("settings-finder-live:CampaignTimer"));
        assert!(opened.shows("settings-finder-live:SlotSwitch"));
        assert!(opened.changes.borrow().is_empty());
    }
}

#[test]
fn finder_error_jump_returns_to_the_hidden_guide_field() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.hotkeys.guide_next = settings.hotkeys.guide_prev;
    let store = SettingsStore::new(
        settings,
        dir.path().join("settings.toml"),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened = open_configured(store, SettingsSection::Guide);
    assert!(!opened.shows("settings-error-jump-guide"));
    route_query(&mut opened, SettingKey::ToggleDebug);
    let result = "settings-finder-result:ToggleDebug";
    assert!(opened.shows(result));
    opened.click("settings-error-jump-guide");
    assert!(!opened.shows(result));
    assert!(!opened.shows("settings-error-jump-guide"));
    assert!(opened.shows("settings-guide_next"));
}
