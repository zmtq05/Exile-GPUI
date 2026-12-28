use super::*;
use gpui::{Bounds, Pixels, ScrollDelta, ScrollEvent, point, px, size};

fn bounds(opened: &mut Opened, selector: &'static str) -> Bounds<Pixels> {
    opened
        .cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"))
}

fn scroll_home(opened: &mut Opened, dy: Pixels) {
    let track = bounds(opened, "settings-content-scrollbar");
    opened.cx.simulate_event(ScrollEvent {
        position: point(track.left() * 0.5, track.center().y),
        delta: ScrollDelta::Pixels(point(px(0.), dy)),
        ..Default::default()
    });
    opened.cx.run_until_parked_with_frame();
}

#[test]
fn align_home_cards_follow_the_mockup_at_default_size() {
    let (mut o, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    o.cx.simulate_scale_factor_change(1.);
    o.cx.simulate_resize(size(px(780.), px(680.)));
    o.cx.run_until_parked_with_frame();
    let card = bounds(&mut o, "settings-display-card");
    let grid = bounds(&mut o, "settings-home-tiles");
    let preview = bounds(&mut o, "settings-map-preview");
    assert_eq!(card.origin, point(px(17.), px(59.)));
    assert_eq!(card.size, size(px(746.), px(176.)));
    assert_eq!(grid.top(), px(274.));
    assert_eq!(grid.size.height, px(186.));
    assert!((preview.size.width - px(134.)).abs() <= px(1.));
    assert!((preview.size.height - px(101.)).abs() <= px(1.));
}

#[test]
fn align_details_group_their_rows_on_a_common_card() {
    for (section, first, last) in [
        (
            SettingsSection::Hotkeys,
            "settings-omni",
            "settings-toggle_settings",
        ),
        (
            SettingsSection::Advanced,
            "settings-datapack_dir",
            "settings-datapack-auto-restart",
        ),
        (
            SettingsSection::MapTracker,
            "settings-toggle_map_tracker",
            "settings-portal_reminder",
        ),
    ] {
        let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, section);
        assert!(bounds(&mut opened, first).bottom() <= bounds(&mut opened, last).top());
        assert_common_card(&mut opened, first, last);
    }
}

#[test]
fn home_tiles_and_switches_follow_the_game() {
    let tiles = [
        ("settings-section-guide", "settings-guide-enabled"),
        ("settings-section-map-info", "settings-map_info-enabled"),
        (
            "settings-section-map-tracker",
            "settings-map_tracker-enabled",
        ),
        ("settings-section-map-events", "settings-map_events-enabled"),
        (
            "settings-section-cheatsheets",
            "settings-cheatsheets-enabled",
        ),
        ("settings-section-anoints", "settings-anoints-enabled"),
        ("settings-section-rune-ninja", "settings-rune_ninja-enabled"),
        (
            "settings-section-stash-ninja",
            "settings-stash_ninja-enabled",
        ),
        ("settings-section-memo", "settings-notepad_enabled"),
        ("settings-section-alarm", "settings-alarm_enabled"),
        (
            "settings-section-chat-macros",
            "settings-chat_macros-enabled",
        ),
        (
            "settings-section-search-strings",
            "settings-search_strings-enabled",
        ),
    ];
    for (game, expected) in [(Game::Poe1, 12), (Game::Poe2, 11)] {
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
        let grid = bounds(&mut opened, "settings-home-tiles");
        let mut count = 0;
        for (tile, switch) in tiles {
            if game == Game::Poe2 && tile == "settings-section-map-events" {
                assert!(!opened.shows(tile) && !opened.shows(switch));
                continue;
            }
            let left = bounds(&mut opened, tile);
            assert!(grid.contains(&left.center()), "{game:?} {tile}");
            count += 1;
            if game == Game::Poe1 && tile == "settings-section-rune-ninja" {
                assert!(!opened.shows(switch));
                continue;
            }
            let right = bounds(&mut opened, switch);
            assert!(grid.contains(&right.center()), "{game:?} {switch}");
            assert!(
                left.right() < right.left(),
                "{game:?} {tile} {left:?} {right:?}"
            );
            assert!(
                left.top() < right.center().y && right.center().y < left.bottom(),
                "{tile}"
            );
        }
        assert_eq!(count, expected);
    }
}

#[test]
fn home_tile_hover_rounds_only_the_outer_corners() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.cx.simulate_resize(size(px(1200.), px(1200.)));
    opened.cx.run_until_parked_with_frame();
    for (tile, has_switch) in [
        ("settings-section-guide", true),
        ("settings-section-rune-ninja", false),
    ] {
        let rect = bounds(&mut opened, tile);
        opened
            .cx
            .simulate_mouse_move(rect.center(), None, Modifiers::default());
        opened.cx.run_until_parked_with_frame();
        opened.cx.update(|window, cx| {
            let rect = rect.scale(window.scale_factor());
            let colors = &cx.global::<Theme>().colors;
            let quads = window.painted_quads();
            // GPUI는 둥근 면의 내부와 모서리를 서로 다른 마스크로 그린다.
            let corners = |color: gpui::Rgba| {
                quads
                    .iter()
                    .find(|q| {
                        q.bounds.contains(&rect.center())
                            && q.content_mask.bounds.contains(&rect.origin)
                            && q.background == gpui::Background::from(color)
                    })
                    .unwrap_or_else(|| panic!("{tile} {color:?}"))
                    .corner_radii
            };
            let mut expected = corners(colors.settings_box);
            assert!(expected.top_left.0 > 0., "{tile}");
            if has_switch {
                expected.top_right = Default::default();
                expected.bottom_right = Default::default();
            }
            assert_eq!(corners(colors.settings_control_hover), expected, "{tile}");
        });
    }
}

#[test]
fn home_switch_clears_an_invalid_threshold_and_disabled_tile_opens_without_toggling() {
    let (mut opened, _dir, path) = open_pending_on(
        "[map_info]\nenabled = true\nmin_quantity = 60\n",
        SettingsSection::MapInfo,
    );
    let input = settings_edit_input(&mut opened, SettingKey::MapInfoMinQuantity);
    for value in ["72", "1000"] {
        input.update(&mut opened.cx, |input, cx| input.set_text(value, cx));
        opened.cx.run_until_parked_with_frame();
    }
    assert!(opened.shows("settings-min_quantity-error:0~999 사이여야 합니다"));
    opened.open_section("general");
    assert!(opened.shows("settings-error-jump-map-info"));
    let track = bounds(&mut opened, "settings-content-scrollbar");
    let switch = "settings-map_info-enabled";
    let y = bounds(&mut opened, switch).center().y;
    scroll_home(&mut opened, track.center().y - y);
    let position = bounds(&mut opened, switch).center();
    assert!(track.top() < position.y && position.y < track.bottom());
    opened.cx.simulate_click(position, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-home-tiles"));
    assert!(!opened.shows("settings-apply-band"));
    assert!(opened.shows("settings-section-map-info-off"));
    let saved = std::fs::read_to_string(&path).unwrap();
    let settings = Settings::parse(&path, &saved).unwrap();
    assert!(!settings.map_info.enabled);
    assert_eq!(settings.map_info.min_quantity, 72);
    opened.open_section("map-info");
    assert!(!opened.shows("settings-home-tiles"));
    assert!(opened.shows("settings-min_quantity-plus-disabled"));
    assert_eq!(
        input.read_with(&opened.cx, |input, _| input.text().to_owned()),
        "72"
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), saved);
}

#[test]
fn home_header_stays_fixed_and_returning_from_details_restores_the_scroll_position() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    let scale = opened.cx.update(|window, _| window.scale_factor());
    let viewport = size(px(780. / scale), px(680. / scale));
    opened.cx.simulate_resize(viewport);
    opened.cx.run_until_parked_with_frame();
    let header = [
        "settings-finder-input",
        "settings-section-hotkeys",
        "settings-section-advanced",
        "settings-current-game",
        "settings-pack-version",
    ];
    let before = header.map(|id| bounds(&mut opened, id));
    let top = bounds(&mut opened, "settings-content-scrollbar").top();
    for (id, rect) in header.into_iter().zip(before) {
        assert!(
            rect.left() >= px(0.)
                && rect.right() <= viewport.width
                && rect.top() >= px(0.)
                && rect.bottom() <= top,
            "{id} {rect:?}"
        );
    }
    let start = bounds(&mut opened, "settings-home-tiles");
    scroll_home(&mut opened, px(-205.));
    let scrolled = bounds(&mut opened, "settings-home-tiles");
    assert!(scrolled.top() < start.top());
    for (token, field) in [
        ("hotkeys", "settings-hotkeys-app"),
        ("advanced", "settings-copy_wait_ms-plus"),
    ] {
        assert_eq!(header.map(|id| bounds(&mut opened, id)), before);
        opened.open_section(token);
        assert!(opened.shows(field));
        assert!(!opened.shows("settings-home-tiles"));
        opened.open_section("general");
        assert_eq!(bounds(&mut opened, "settings-home-tiles"), scrolled);
    }
}

#[test]
fn home_compact_header_keeps_both_shortcuts_and_search_reachable() {
    for (font, width, height) in [(14, 420., 380.), (48, 1366., 768.)] {
        let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
        let scale = opened.cx.update(|window, cx| {
            cx.global_mut::<Theme>().font_size = font;
            cx.refresh_windows();
            window.scale_factor()
        });
        let viewport = size(px(width / scale), px(height / scale));
        opened.cx.simulate_resize(viewport);
        opened.cx.run_until_parked_with_frame();
        let top = bounds(&mut opened, "settings-content-scrollbar").top();
        assert!(top < viewport.height);
        for id in [
            "settings-section-general",
            "settings-finder-input",
            "settings-section-hotkeys",
            "settings-section-advanced",
            "settings-current-game",
            "settings-pack-version",
            "settings-close",
        ] {
            let rect = bounds(&mut opened, id);
            assert!(
                rect.size.width > px(0.)
                    && rect.left() >= px(0.)
                    && rect.right() <= viewport.width
                    && rect.top() >= px(0.)
                    && rect.bottom() <= top,
                "{font} {id} {rect:?}"
            );
        }
        opened.click("settings-finder-input");
        opened.cx.simulate_input("맵");
        assert!(opened.shows("settings-finder-results"));
        opened.open_section("hotkeys");
        assert!(opened.shows("settings-hotkeys-app"));
        opened.open_section("advanced");
        assert!(opened.shows("settings-copy_wait_ms-plus"));
    }
}

#[test]
fn home_shows_the_hold_key_in_its_card_and_reports_app_key_clashes_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.hotkeys.guide_hint = Some(settings.hotkeys.omni);
    let store = SettingsStore::new(
        settings,
        dir.path().join("settings.toml"),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened = open_configured(store, SettingsSection::General);
    let card = bounds(&mut opened, "settings-hold-view-card");
    assert!(card.contains(&bounds(&mut opened, "settings-guide_hint").center()));
    for key in [
        "settings-omni",
        "settings-menu_widget",
        "settings-toggle_settings",
    ] {
        assert!(!card.contains(&bounds(&mut opened, key).center()), "{key}");
    }
    assert!(opened.shows("settings-guide_hint-error:만능 키와 같은 키입니다"));
    assert!(opened.shows("settings-omni-error:모아 보기와 같은 키입니다"));
    assert!(opened.shows("settings-apply-band"));
    assert!(!opened.shows("settings-error-jump-general"));
    assert!(!opened.shows("settings-error-jump-hotkeys"));
    opened.open_section("advanced");
    assert!(
        opened.shows("settings-error-jump-hotkeys") || opened.shows("settings-error-jump-general")
    );
}

fn assert_common_card(opened: &mut Opened, left: &'static str, right: &'static str) {
    let a = bounds(opened, left);
    let b = bounds(opened, right);
    opened.cx.update(|window, cx| {
        let scale = window.scale_factor();
        let fill = gpui::Background::from(cx.global::<Theme>().colors.settings_box);
        assert!(
            window.painted_quads().iter().any(|q| {
                q.background == fill
                    && q.bounds.contains(&a.center().scale(scale))
                    && q.bounds.contains(&b.center().scale(scale))
            }),
            "{left} / {right}"
        );
    });
}

#[test]
fn common_card_groups_timer_fields_with_presets() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Alarm);
    assert_common_card(&mut o, "qol-delete-timer-secs-60", "qol-timer-name-input");
}

#[test]
fn common_card_groups_map_note_and_add_button() {
    let (mut o, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    assert_common_card(&mut o, "settings-map-note-input", "settings-map-note-add");
}

#[test]
fn common_card_groups_rune_rules_and_editor() {
    let (mut o, _dir, _) = open_rune_settings();
    assert_common_card(&mut o, "rune-add", "rune-delete-0");
}

#[test]
fn common_card_groups_stash_tab_controls() {
    use exile_core::stash_ninja::{Tab, config::Config};
    let (mut o, _dir, _) =
        open_pending_on("[stash_ninja]\nenabled = true", SettingsSection::StashNinja);
    o.cx.simulate_resize(size(px(1100.), px(1050.)));
    o.cx.update(|_, cx| {
        o.view.update(cx, |view, cx| {
            view.set_stash_config(Ok(Some(Config::default())), Some((Tab::Ritual, 9)), cx)
        })
    });
    o.cx.run_until_parked_with_frame();
    assert_common_card(&mut o, "stash-tab:ritual", "stash-gap-plus");
}

#[test]
fn home_details_tab_reveals_the_label_and_opens_without_toggling() {
    let source = "[guide]\nenabled = false\n";
    for stroke in ["enter", "space"] {
        let (mut o, _dir, path) = open_pending(source);
        o.cx.simulate_resize(size(px(440.), px(320.)));
        o.cx.run_until_parked_with_frame();
        scroll_home(&mut o, px(-1200.));
        o.cx.simulate_keystrokes("tab tab shift-tab");
        o.cx.run_until_parked_with_frame();
        let tile = bounds(&mut o, "settings-section-guide");
        let track = bounds(&mut o, "settings-content-scrollbar");
        assert!(tile.top() >= track.top() && tile.bottom() <= track.bottom());
        o.cx.update(|window, cx| {
            let focus = gpui::Hsla::from(cx.global::<Theme>().colors.focus_border);
            assert!(window.painted_quads().iter().any(|quad| {
                quad.bounds == tile.scale(window.scale_factor()) && quad.border_color == focus
            }));
        });
        o.cx.simulate_keystrokes(stroke);
        o.cx.run_until_parked_with_frame();
        assert!(!o.shows("settings-home-tiles"));
        assert!(o.shows("settings-guide-enabled"));
        assert!(o.shows("settings-enable-hint"));
        assert_eq!(saved_changes(source, &path), 0);
    }
}

#[test]
fn home_details_respects_the_configured_close_key() {
    let (mut o, _dir, _) = open_pending("[hotkeys]\ntoggle_settings = 'Enter'\n");
    activate_window(&mut o.cx);
    o.cx.simulate_keystrokes("tab");
    assert_key_consumed(&mut o, "enter", false);
    o.cx.simulate_event(gpui::KeyUpEvent {
        keystroke: key("enter"),
    });
    o.cx.run_until_parked();
    assert_eq!(o.events.borrow().as_slice(), [SettingsEvent::Close]);
    assert!(o.shows("settings-home-tiles"));
}
