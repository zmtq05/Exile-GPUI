use super::*;
use exile_core::stash_ninja::{Tab, config::Config};

fn route_query(opened: &mut Opened, key: SettingKey) {
    let query = if key.section().is_empty() {
        key.name().to_owned()
    } else {
        format!("{}.{}", key.section(), key.name())
    };
    opened.click("settings-finder-input");
    opened.cx.simulate_input(&query);
    opened.cx.run_until_parked();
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
        opened.view.update(opened.cx, |view, cx| {
            view.set_stash_config(Ok(Some(config)), Some((Tab::Ritual, 9)), cx);
        });
        let size = gpui::size(gpui::px(900.), gpui::px(620.));
        opened.cx.simulate_resize(size);
        opened.cx.run_until_parked();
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
            opened
                .cx
                .update(|window, cx| window.simulate_next_frame(cx));
            opened.cx.run_until_parked();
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

#[test]
fn finder_home_results_scroll_to_the_named_control() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    let size = gpui::size(gpui::px(900.), gpui::px(230.));
    opened.cx.simulate_resize(size);
    opened.cx.run_until_parked();
    for (query, result, control) in [
        (
            "창별",
            "settings-finder-home:Windows",
            "settings-window-add",
        ),
        (
            "테마",
            "settings-finder-home:Theme",
            "settings-theme-carbon",
        ),
        ("글꼴", "settings-finder-home:Font", "settings-font-select"),
        (
            "글자 크기",
            "settings-finder-home:Size",
            "settings-size-input",
        ),
        (
            "불투명도",
            "settings-finder-home:Opacity",
            "settings-opacity-hint",
        ),
        (
            "자동 종료",
            "settings-finder-home:AutoClose",
            "settings-auto-close-plus",
        ),
        (
            "모아 보기",
            "settings-finder-home:Hold",
            "settings-hold-view-card",
        ),
    ] {
        opened.click("settings-finder-input");
        opened.cx.simulate_input(query);
        opened.click(result);
        opened
            .cx
            .update(|window, cx| window.simulate_next_frame(cx));
        opened.cx.run_until_parked();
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
                slider.top() >= header.bottom() && slider.bottom() <= size.height,
                "{slider:?}"
            );
        }
        assert!(
            bounds.center().y > header.bottom() && bounds.center().y < size.height,
            "{query} -> {control} {bounds:?}"
        );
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
