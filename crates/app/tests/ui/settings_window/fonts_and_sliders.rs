use super::*;

#[test]
fn theme_preset_click_repaints_and_saves_without_closing_settings() {
    use exile_core::settings::ThemePreset;

    let source = "[ui]\noverlay_opacity = 55 # 유지\n";
    let (mut opened, _dir, path) = open_pending(source);
    assert!(opened.shows("settings-help-테마"));
    let carbon = opened.cx.read(|cx| cx.global::<Theme>().colors.accent);
    opened.click("settings-theme-carbon");
    assert!(opened.changes().is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    for (selector, preset) in [
        ("settings-theme-obsidian", ThemePreset::Obsidian),
        ("settings-theme-carbon", ThemePreset::Carbon),
    ] {
        opened.click(selector);
        opened.cx.read(|cx| {
            let theme = cx.global::<Theme>();
            assert_eq!(theme.preset, preset);
            assert_eq!(theme.colors.accent == carbon, preset == ThemePreset::Carbon);
            assert_eq!(theme.overlay_opacity, 55);
        });
        opened.cx.run_until_parked_with_frame();
        let center = opened.cx.debug_bounds(selector).unwrap().center();
        opened.cx.update(|window, cx| {
            let center = center.scale(window.scale_factor());
            let accent = gpui::Background::from(cx.global::<Theme>().colors.accent);
            assert!(
                window.painted_quads().iter().any(|quad| {
                    let corners = &quad.corner_radii;
                    quad.background == accent
                        && quad.bounds.contains(&center)
                        && corners.top_left.0 > 0.
                        && corners.top_right.0 > 0.
                        && corners.bottom_left.0 > 0.
                        && corners.bottom_right.0 > 0.
                }),
                "{selector}"
            );
        });
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            Settings::parse(&path, &saved).unwrap().ui.theme_preset,
            preset
        );
        assert!(saved.contains("overlay_opacity = 55 # 유지"));
        assert!(opened.shows("settings-opacity-hint"));
    }
}

#[test]
fn the_opacity_slider_works_on_the_click_that_ends_a_composition() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    opened.click("settings-size-input");
    let input = opened.view.read_with(&opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "체", None, window, cx)
    });
    opened.cx.run_until_parked_with_frame();
    opened.click_slider(OPACITY_SLIDER, 15. / 16.);
    assert!(!input.read_with(&opened.cx, |input, _| input.is_composing()));
    assert!(matches!(opened.changes().as_slice(), [live] if live.ui.overlay_opacity == 95));
}

#[test]
fn percent_controls_fit_narrow_content_at_max_font_size() {
    for (section, group, controls) in [
        (
            SettingsSection::General,
            "settings-display-card",
            &[
                "settings-theme-carbon",
                "settings-theme-obsidian",
                OPACITY_SLIDER,
                "settings-overlay-opacity-thumb",
                "settings-overlay-opacity-value:100%",
            ][..],
        ),
        (
            SettingsSection::Guide,
            "settings-picture-card",
            &[
                "settings-layout_scale-slider",
                "settings-layout_scale-thumb",
                "settings-layout_scale-value:70%",
                "settings-hint_scale-slider",
                "settings-hint_scale-thumb",
                "settings-hint_scale-value:70%",
            ][..],
        ),
    ] {
        let (opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, section);
        let mut cx = opened.cx;
        let scale = cx.update(|window, cx| {
            cx.global_mut::<Theme>().font_size = 48;
            cx.refresh_windows();
            window.scale_factor()
        });
        let width = gpui::px(1280. / scale);
        cx.simulate_resize(gpui::size(width, gpui::px(984. / scale)));
        cx.run_until_parked_with_frame();
        let content = cx.debug_bounds(group).unwrap();
        for &selector in controls {
            let b = cx.debug_bounds(selector).unwrap();
            assert!(
                b.size.width > gpui::px(0.)
                    && b.left() >= content.left()
                    && b.right() <= content.right().min(width),
                "{selector} {b:?} {content:?}"
            );
        }
    }
}

const OPACITY_SLIDER: &str = "settings-overlay-opacity-slider";

#[test]
fn align_opacity_track_value_and_thumb_at_both_limits() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    let scale = opened.cx.update(|window, _| window.scale_factor());
    let px = |n: f32| gpui::px(n / scale);
    let track = opened.cx.debug_bounds(OPACITY_SLIDER).unwrap();
    let value = opened
        .cx
        .debug_bounds("settings-overlay-opacity-value:100%")
        .unwrap();
    assert_eq!(track.size, gpui::size(px(200.), px(4.)));
    assert_eq!(value.left() - track.right(), px(4.));
    assert_eq!(value.size.width, px(42.));
    for fraction in [1., 0.] {
        opened.click_slider(OPACITY_SLIDER, fraction);
        let thumb = opened
            .cx
            .debug_bounds("settings-overlay-opacity-thumb")
            .unwrap();
        assert_eq!(thumb.size, gpui::size(px(14.), px(14.)));
        assert_eq!(thumb.left(), track.left() + px(186.) * fraction);
        assert_eq!(thumb.center().y, track.center().y);
    }
}

#[test]
fn align_font_stepper_buttons_and_input() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    let scale = opened.cx.update(|window, _| window.scale_factor());
    let px = |n: f32| gpui::px(n / scale);
    let [minus, input, plus] = [
        "settings-size-minus",
        "settings-size-input",
        "settings-size-plus",
    ]
    .map(|id| opened.cx.debug_bounds(id).unwrap());
    assert_eq!(minus.size, gpui::size(px(34.), px(24.)));
    assert_eq!(input.size, gpui::size(px(52.), px(24.)));
    assert_eq!(plus.size, minus.size);
    assert_eq!(minus.right(), input.left());
    assert_eq!(input.right(), plus.left());
}

#[test]
fn shared_opacity_snaps_to_five_percent_steps_only_after_input() {
    let (mut opened, _dir, path) = open_pending("[ui]\noverlay_opacity = 87\n");
    assert!(opened.shows("settings-overlay-opacity-value:87%"));
    assert!(!opened.shows("settings-overlay-opacity-minus"));
    assert!(!opened.shows("settings-overlay-opacity-plus"));
    assert!(opened.changes().is_empty());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[ui]\noverlay_opacity = 87\n"
    );
    for step in 0u8..=16 {
        let fraction = f32::from(step) / 16.;
        let expected = 20u8 + step * 5;
        opened.click_slider(OPACITY_SLIDER, fraction);
        opened.click_slider(OPACITY_SLIDER, fraction);
        let changes = opened.changes();
        assert_eq!(changes.len(), usize::from(step) + 1);
        assert_eq!(changes.last().unwrap().ui.overlay_opacity, expected);
        assert_eq!(
            opened.cx.read(|cx| cx.global::<Theme>().overlay_opacity),
            expected
        );
    }
    opened.click_slider(OPACITY_SLIDER, 0.54);
    assert!(opened.shows("settings-overlay-opacity-value:65%"));
    opened.cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.ui.overlay_opacity, 65);
}

#[test]
fn opacity_drag_saves_the_release_position_after_the_last_move() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    let track = opened.cx.debug_bounds(OPACITY_SLIDER).unwrap();
    let start = opened
        .cx
        .debug_bounds("settings-overlay-opacity-thumb")
        .unwrap()
        .center();
    let m = Modifiers::default();
    opened.cx.simulate_mouse_down(start, MouseButton::Left, m);
    opened
        .cx
        .simulate_mouse_move(track.left_center(), MouseButton::Left, m);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-overlay-opacity-value:20%"));
    opened
        .cx
        .simulate_mouse_move(track.right_center(), MouseButton::Left, m);
    opened
        .cx
        .simulate_mouse_up(track.center(), MouseButton::Left, m);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-overlay-opacity-value:60%"));
    assert_eq!(opened.changes().last().unwrap().ui.overlay_opacity, 60);
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    let mut expected = Settings::parse(&path, DEFAULT_SETTINGS_TOML).unwrap();
    expected.ui.overlay_opacity = 60;
    assert_eq!(saved, expected);
}

#[test]
fn opacity_press_keeps_the_track_still_until_font_size_blur_finishes() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
    type_font_size(&mut opened, "20");
    let track = opened.cx.debug_bounds(OPACITY_SLIDER).unwrap();
    let m = Modifiers::default();
    opened
        .cx
        .simulate_mouse_down(track.center(), MouseButton::Left, m);
    opened.cx.run_until_parked_with_frame();
    assert_eq!(opened.cx.debug_bounds(OPACITY_SLIDER).unwrap(), track);
    assert!(opened.changes().iter().all(|live| live.ui.font_size != 20));
    opened
        .cx
        .simulate_mouse_up(track.center(), MouseButton::Left, m);
    opened.cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!((saved.ui.font_size, saved.ui.overlay_opacity), (20, 60));
}

#[test]
fn shared_opacity_is_reachable_at_max_font_size() {
    let (mut opened, _dir, _) = open_pending("[ui]\nfont_size = 48\n");
    let cx = &mut opened.cx;
    let scale = cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 48;
        cx.refresh_windows();
        window.scale_factor()
    });
    let size = gpui::size(gpui::px(1366. / scale), gpui::px(768. / scale));
    cx.simulate_resize(size);
    cx.run_until_parked_with_frame();
    let viewport = cx.debug_bounds("settings-content-scrollbar").unwrap();
    let track = cx.debug_bounds(OPACITY_SLIDER).unwrap();
    cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(track.center().x, viewport.center().y),
        delta: gpui::ScrollDelta::Pixels(gpui::point(
            gpui::px(0.),
            viewport.center().y - track.center().y,
        )),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    for id in [
        OPACITY_SLIDER,
        "settings-overlay-opacity-thumb",
        "settings-overlay-opacity-value:100%",
    ] {
        let b = cx.debug_bounds(id).unwrap();
        assert!(
            b.top() >= viewport.top()
                && b.bottom() <= viewport.bottom()
                && b.left() >= gpui::px(0.)
                && b.right() <= viewport.left(),
            "{id} {b:?} {viewport:?}"
        );
    }
    opened.click_slider(OPACITY_SLIDER, 0.5);
    assert!(opened.shows("settings-overlay-opacity-value:60%"));
}

const LAYOUT_SLIDER: &str = "settings-layout_scale-slider";

fn open_guide_pictures() -> (Opened, tempfile::TempDir) {
    let (opened, dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    (opened, dir)
}

#[test]
fn slider_clicks_and_drags_to_bounds() {
    let (mut opened, _dir) = open_guide_pictures();
    opened.click_slider(LAYOUT_SLIDER, 0.6);
    assert!(opened.shows("settings-layout_scale-value:80%"));
    let b = opened.cx.debug_bounds(LAYOUT_SLIDER).unwrap();
    let m = Modifiers::default();
    let mut p = b.center();
    opened.cx.simulate_mouse_down(p, MouseButton::Left, m);
    p.x = b.origin.x;
    opened.cx.simulate_mouse_move(p, MouseButton::Left, m);
    p.x -= gpui::px(12.);
    opened.cx.simulate_mouse_move(p, MouseButton::Left, m);
    opened.cx.simulate_mouse_up(p, MouseButton::Left, m);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-layout_scale-value:50%"));
}

#[test]
fn one_window_opacity_still_steps_relative_to_the_inherited_value() {
    let step = |opacity: u8, press: &[&'static str]| {
        let (mut opened, _dir) = open(LiveSettings {
            ui: DisplaySettings {
                overlay_opacity: opacity,
                ..Default::default()
            },
            ..LiveSettings::default()
        });
        opened.open_section("windows");
        add_window(&mut opened, "settings-menu-add-window-guide");
        for selector in press {
            opened.click(selector);
        }
        let opacities = |opened: &Opened| -> Vec<_> {
            opened
                .changes()
                .iter()
                .map(|live| {
                    assert_eq!(live.ui.overlay_opacity, opacity);
                    live.ui
                        .overlay_opacities
                        .get(exile_core::settings::OverlayKind::Guide)
                        .unwrap()
                })
                .collect()
        };
        opacities(&opened)
    };
    let (minus, plus) = (
        "settings-window-opacity-minus-guide",
        "settings-window-opacity-plus-guide",
    );
    assert_eq!(step(83, &[plus, plus]), [88, 93]);
    assert_eq!(step(83, &[minus]), [78]);
    assert_eq!(step(97, &[plus, plus, minus]), [100, 95]);
    assert_eq!(step(22, &[minus, minus, plus]), [20, 25]);
}

#[test]
fn opening_the_page_keeps_an_opacity_that_is_not_on_a_step() {
    let source = DEFAULT_SETTINGS_TOML.replace("overlay_opacity = 100", "overlay_opacity = 83");
    assert_ne!(source, DEFAULT_SETTINGS_TOML);
    let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::General);
    assert!(opened.shows("settings-opacity-hint"));
    assert!(opened.shows("settings-overlay-opacity-value:83%"));
    opened.open_section("advanced");
    opened.open_section("general");
    opened.settle();
    assert!(opened.shows("settings-overlay-opacity-value:83%"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
}

fn add_window(opened: &mut Opened, item: &'static str) {
    opened.click("settings-window-add");
    opened.click(item);
}

#[test]
fn a_window_row_stores_only_the_value_that_was_changed() {
    use exile_core::settings::OverlayKind::{Guide, Lab, PobNotes};

    let (mut opened, _dir) = open(LiveSettings {
        ui: DisplaySettings {
            font_size: 9,
            overlay_opacity: 75,
            ..Default::default()
        },
        ..LiveSettings::default()
    });
    opened.open_section("windows");
    assert!(!opened.shows("settings-window-guide"));
    let below = opened.cx.debug_bounds("settings-window-add").unwrap();
    opened.click("settings-window-add");
    assert_eq!(
        opened.cx.debug_bounds("settings-window-add").unwrap(),
        below,
        "the menu floats"
    );
    opened.click("settings-menu-add-window-guide");
    assert!(opened.shows("settings-window-font-size-guide:shared:9"));
    assert!(opened.shows("settings-window-opacity-guide:shared:75"));
    assert!(opened.changes().is_empty(), "adding a row stores nothing");

    opened.click("settings-window-font-size-minus-guide");
    // 최솟값에서는 더 줄지 않는다.
    opened.click("settings-window-font-size-minus-guide");
    let painted = opened.cx.update(|_, cx| cx.global::<Theme>().font_sizes());
    assert_eq!((painted.of(Guide), painted.of(Lab)), (8, 9));
    assert!(opened.shows("settings-window-font-size-guide:own:8"));

    // 바꾸지 않은 값은 계속 전체 값을 따른다.
    opened.open_section("general");
    opened.click("settings-size-plus");
    opened.click_slider(OPACITY_SLIDER, 10. / 16.);
    opened.open_section("windows");
    assert!(opened.shows("settings-window-font-size-guide:own:8"));
    assert!(opened.shows("settings-window-opacity-guide:shared:70"));
    opened.click("settings-window-opacity-plus-guide");
    assert!(opened.shows("settings-window-opacity-guide:own:75"));

    opened.click("settings-window-remove-guide");
    assert!(!opened.shows("settings-window-guide"));
    let changes: Vec<_> = opened
        .changes()
        .into_iter()
        .map(|live| {
            assert_eq!(live.ui.overlay_font_sizes.get(PobNotes), None);
            assert_eq!(live.ui.overlay_opacities.get(PobNotes), None);
            (
                live.ui.overlay_font_sizes.get(Guide),
                live.ui.overlay_opacities.get(Guide),
            )
        })
        .collect();
    assert_eq!(
        changes,
        [
            (Some(8), None),
            (Some(8), None),
            (Some(8), None),
            (Some(8), Some(75)),
            (None, None)
        ]
    );
}

#[test]
fn window_rows_list_stored_values_and_drop_untouched_rows_on_leaving() {
    use exile_core::settings::OverlayKind;

    let mut live = LiveSettings::default();
    live.ui
        .overlay_opacities
        .set(OverlayKind::PriceCheck, Some(80));
    live.ui.overlay_font_sizes.set(OverlayKind::Lab, Some(20));
    let (mut opened, _dir) = open(live);
    opened.open_section("windows");
    assert!(opened.shows("settings-window-opacity-price_check:own:80"));
    assert!(
        !opened.shows("settings-window-font-size-plus-price_check"),
        "prices have their own font size"
    );
    assert!(opened.shows("settings-window-font-size-lab:own:20"));

    add_window(&mut opened, "settings-menu-add-window-anoints");
    assert!(opened.shows("settings-window-anoints"));
    opened.click("settings-window-add");
    for listed in [
        "settings-menu-add-window-anoints",
        "settings-menu-add-window-lab",
        "settings-menu-add-window-price_check",
    ] {
        assert!(!opened.shows(listed), "{listed}");
    }
    opened.cx.simulate_keystrokes("escape");
    opened.open_section("advanced");
    opened.open_section("windows");
    assert!(!opened.shows("settings-window-anoints"));
    assert!(opened.shows("settings-window-lab"));
    assert!(opened.changes().is_empty());
}

#[test]
fn the_add_window_button_goes_away_when_every_window_is_listed() {
    use exile_core::settings::OverlayOpacities;

    let mut live = LiveSettings::default();
    let (last, rest) = OverlayOpacities::KINDS.split_last().unwrap();
    for &kind in rest {
        live.ui.overlay_opacities.set(kind, Some(80));
    }
    let (mut opened, _dir) = open(live);
    assert_eq!(last.name(), "price_check");
    opened.open_section("windows");
    add_window(&mut opened, "settings-menu-add-window-price_check");
    assert!(opened.shows("settings-window-price_check"));
    assert!(!opened.shows("settings-window-add"));
    opened.click("settings-window-remove-price_check");
    assert!(opened.shows("settings-window-add"));
}

#[test]
fn slider_accepts_single_move_from_both_thumb_edges() {
    for offset in [-0.25, 0., 0.25] {
        let (mut opened, _dir) = open_guide_pictures();
        let track = opened.cx.debug_bounds(LAYOUT_SLIDER).unwrap();
        let thumb = opened
            .cx
            .debug_bounds("settings-layout_scale-thumb")
            .unwrap();
        let mut start = thumb.center();
        start.x += thumb.size.width * offset;
        let m = Modifiers::default();
        opened.cx.simulate_mouse_down(start, MouseButton::Left, m);
        let end = track.right_center();
        opened.cx.simulate_mouse_move(end, MouseButton::Left, m);
        opened.cx.simulate_mouse_up(end, MouseButton::Left, m);
        opened.cx.run_until_parked_with_frame();
        assert!(opened.shows("settings-layout_scale-value:100%"), "{offset}");
    }
}

#[test]
fn slider_single_move_and_release_use_latest_position() {
    let (mut opened, _dir) = open_guide_pictures();
    let b = opened.cx.debug_bounds(LAYOUT_SLIDER).unwrap();
    let m = Modifiers::default();
    let mut p = b.center();
    opened.cx.simulate_mouse_down(p, MouseButton::Left, m);
    p.x = b.origin.x;
    opened.cx.simulate_mouse_move(p, MouseButton::Left, m);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-layout_scale-value:50%"));
    opened.cx.simulate_mouse_up(p, MouseButton::Left, m);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-layout_scale-value:50%"));
    opened
        .cx
        .simulate_mouse_down(b.center(), MouseButton::Left, m);
    opened.cx.simulate_mouse_move(p, MouseButton::Left, m);
    p.x = b.origin.x + b.size.width + gpui::px(5.);
    opened.cx.simulate_mouse_up(p, MouseButton::Left, m);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-layout_scale-value:100%"));
}

#[test]
fn slider_stops_dragging_after_release_in_another_window() {
    let (mut opened, _dir) = open_guide_pictures();
    let track = opened.cx.debug_bounds(LAYOUT_SLIDER).unwrap();
    let m = Modifiers::default();
    opened
        .cx
        .simulate_mouse_down(track.center(), MouseButton::Left, m);
    opened
        .cx
        .simulate_mouse_move(track.left_center(), MouseButton::Left, m);
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-layout_scale-value:50%"));
    opened.cx.update(|_, cx| assert!(cx.has_active_drag()));

    // 버튼을 놓은 이벤트는 다른 창이 받아 이 창에는 버튼 없는 이동만 온다.
    opened.cx.simulate_mouse_move(track.right_center(), None, m);
    opened.cx.run_until_parked_with_frame();

    assert!(opened.shows("settings-layout_scale-value:50%"));
    opened.cx.update(|_, cx| assert!(!cx.has_active_drag()));
}

#[test]
fn auto_close_stepper_steps_by_five_and_clamps_at_bounds() {
    let (mut opened, _dir) = open(LiveSettings {
        app: AppSettings {
            auto_close_minutes: 118,
            ..Default::default()
        },
        ..LiveSettings::default()
    });
    opened.click("settings-auto-close-plus");
    opened.click("settings-auto-close-plus");
    opened.click("settings-auto-close-minus");
    let minutes = |opened: &Opened| -> Vec<_> {
        opened
            .changes()
            .iter()
            .map(|live| live.app.auto_close_minutes)
            .collect()
    };
    assert_eq!(minutes(&opened), [120, 115]);

    let (mut opened, _dir) = open(LiveSettings::default());
    opened.click("settings-auto-close-minus");
    opened.click("settings-auto-close-plus");
    opened.click("settings-auto-close-minus");
    assert_eq!(minutes(&opened), [5, 0]);
}

#[test]
fn stepped_numbers_can_be_typed_and_stay_in_range() {
    let (mut opened, _dir) = open(LiveSettings::default());
    activate_window(&mut opened.cx);
    let input = "settings-auto-close-input";
    let mut type_minutes = |text: &str| {
        opened.click(input);
        opened.cx.simulate_keystrokes("ctrl-a");
        opened.cx.simulate_input(text);
        opened.cx.simulate_keystrokes("enter");
        opened.cx.run_until_parked_with_frame();
        opened
            .changes()
            .last()
            .map(|live| live.app.auto_close_minutes)
    };
    assert_eq!(type_minutes("37"), Some(37));
    assert_eq!(type_minutes("500"), Some(120), "범위 끝으로 맞춘다");
    assert_eq!(type_minutes("x"), Some(120), "숫자가 아니면 되돌린다");
    assert_eq!(type_minutes("-1"), Some(0), "음수도 범위 끝으로 맞춘다");
    // 고치던 숫자에서 이어서 늘리거나 줄이고, 다른 곳을 누르면 단위와 함께 보인다.
    opened.click(input);
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("40");
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("settings-auto-close-label"));
    opened.click("settings-auto-close-minus");
    assert_eq!(opened.changes().last().unwrap().app.auto_close_minutes, 35);
    assert!(opened.shows("settings-auto-close-value:35분"));
    assert!(opened.shows("settings-auto-close-label"));
}

#[test]
fn leaving_a_shared_window_number_unchanged_stores_nothing() {
    let (mut opened, _dir) = open(LiveSettings::default());
    activate_window(&mut opened.cx);
    opened.open_section("windows");
    add_window(&mut opened, "settings-menu-add-window-guide");
    opened.click("settings-window-opacity-input-guide");
    opened.cx.simulate_keystrokes("escape");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.changes().is_empty());
    opened.click("settings-window-opacity-input-guide");
    opened.cx.simulate_input("83");
    opened.cx.simulate_keystrokes("escape");
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-window-opacity-guide:own:83"));
}

#[test]
fn overlay_panel_background_uses_only_the_configured_alpha() {
    use gpui::Styled as _;

    let theme = Theme::new(
        "Malgun Gothic".into(),
        &exile_core::settings::DisplaySettings {
            overlay_opacity: 55,
            ..Default::default()
        },
    );
    let mut panel = widgets::panel(&theme, 1.);
    assert_eq!(
        panel
            .style()
            .background
            .as_ref()
            .unwrap()
            .color()
            .unwrap()
            .as_solid(),
        Some(theme.background().into())
    );
    assert_eq!(
        theme.background(),
        gpui::Rgba {
            a: 0.55,
            ..theme.colors.background
        }
    );
}

#[test]
fn the_font_search_starts_empty_and_stays_on_one_line() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    assert_eq!(opened.input_text(), "");
    opened
        .input
        .update(&mut opened.cx, |input, cx| input.set_text("C\tD", cx));
    assert_eq!(opened.input_text(), "CD");
    opened.cx.simulate_keystrokes("escape");
    open_font_list(&mut opened);
    assert_eq!(opened.input_text(), "");
    assert!(opened.shows("settings-font-row:Gulim"));
    assert!(opened.changes().is_empty());
}

#[test]
fn size_change_keeps_resolved_font_and_saves_configured_name() {
    let (mut opened, _dir) = open(live("Absent Family", 14));
    opened.settings.update(&mut opened.cx, |settings, cx| {
        settings.apply_live(live("Absent Family", 15), cx);
        assert_eq!(settings.live().ui.font_family, "Absent Family");
        assert_eq!(cx.global::<Theme>().font_family.as_ref(), "Malgun Gothic");
        assert_eq!(cx.global::<Theme>().font_size, 15);
    });
}

#[test]
fn opening_the_font_list_focuses_its_search() {
    let dir = tempfile::tempdir().unwrap();
    let mut opened = open_on_guide(
        &mut TestAppContext::single(),
        live("Gulim", 14),
        dir.path().join("settings.toml"),
        None,
    );
    opened.open_section("general");
    open_font_list(&mut opened);
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("Batang");
    assert_eq!(opened.input_text(), "Batang");
}

#[test]
fn installed_name_applies_with_enter() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    let root = opened.cx.update(|window, cx| window.focused(cx).unwrap());
    open_font_list(&mut opened);
    opened.type_name("batang");
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(opened.changes(), [live("Batang", 14)]);
    assert!(!opened.shows("settings-font-input"));
    assert!(opened.cx.update(|window, _| root.is_focused(window)));
    open_font_list(&mut opened);
    opened.type_name("굴림체");
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(opened.changes(), [live("Batang", 14), live("굴림체", 14)]);
    assert!(!opened.shows("settings-font-error"));
}

#[test]
fn enter_during_composition_does_not_apply_a_partial_font() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    opened.type_name("굴림");
    assert!(opened.shows("settings-font-row:굴림"));
    assert!(opened.shows("settings-font-row:굴림체"));
    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㅊ", None, window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("settings-font-row:굴림"));
    assert!(opened.shows("settings-font-row:굴림체"));
    assert!(!opened.shows("settings-font-empty"));
    opened.cx.simulate_keystrokes("enter");
    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "체", None, window, cx);
    });
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.changes().is_empty());
    assert!(!opened.shows("settings-font-error"));
    assert!(opened.shows("settings-font-input"));
    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_text_in_range(None, "체", window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("settings-font-row:굴림"));
    assert!(opened.shows("settings-font-row:굴림체"));
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(opened.changes(), [live("굴림체", 14)]);
}

#[test]
fn click_started_during_composition_applies_the_font_once() {
    assert_composing_font_click_applies_once(false);
}

#[test]
fn click_started_before_composition_redraw_applies_the_font_once() {
    assert_composing_font_click_applies_once(true);
}

#[test]
fn missing_font_shows_an_error_without_changing_anything() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    opened.cx.simulate_scale_factor_change(1.);
    opened.cx.run_until_parked_with_frame();
    open_font_list(&mut opened);
    opened.type_name("No Such Font");
    let panel = opened.cx.debug_bounds("settings-font-popup").unwrap();
    let input = opened.cx.debug_bounds("settings-font-input").unwrap();
    let list = opened.cx.debug_bounds("settings-font-empty").unwrap();
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.changes().is_empty());
    assert!(opened.shows("settings-font-error"));
    assert_eq!(
        opened.cx.debug_bounds("settings-font-input").unwrap(),
        input
    );
    assert_eq!(
        opened.cx.debug_bounds("settings-font-popup").unwrap(),
        panel
    );
    assert!(panel.size.height <= gpui::px(254.));
    let error = opened.cx.debug_bounds("settings-font-error").unwrap();
    assert!(input.bottom() <= list.top() && list.bottom() <= error.top());
    assert!(error.bottom() <= panel.bottom());
    assert!(input.left() <= error.left() && error.right() <= input.right());
    assert_eq!(opened.cx.debug_bounds("settings-font-empty").unwrap(), list);
    assert_eq!(
        opened
            .settings
            .read_with(&opened.cx, |view, _| view.live().clone()),
        live("Gulim", 14)
    );
    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(Some(0..12), "굴", None, window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("settings-font-error"));
    opened.type_name("Batang");
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(opened.changes(), [live("Batang", 14)]);
    assert!(!opened.shows("settings-font-error"));
}

#[test]
fn pretendard_appears_first_and_remains_searchable_when_available() {
    let dir = tempfile::tempdir().unwrap();
    let settings = SettingsStore::new(
        Settings::default(),
        dir.path().join("settings.toml"),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let fonts = vec!["Arial".into(), "Pretendard".into(), "Batang".into()];
    let mut opened =
        open_configured_with_fonts(settings, SettingsSection::General, fonts, Game::Poe1, None);
    open_font_list(&mut opened);
    let first = opened
        .cx
        .debug_bounds("settings-font-row:Pretendard")
        .unwrap();
    assert_eq!(
        first.top(),
        opened.cx.debug_bounds("settings-font-list").unwrap().top()
    );
    assert_eq!(
        first.bottom(),
        opened
            .cx
            .debug_bounds("settings-font-row:Arial")
            .unwrap()
            .top()
    );
    opened.type_name("pretend");
    assert!(opened.shows("settings-font-row:Pretendard"));
    assert!(!opened.shows("settings-font-row:Arial"));
    opened.click("settings-font-row:Pretendard");
    assert_eq!(opened.changes(), [live("Pretendard", 14)]);
}

#[test]
fn font_rows_are_sorted_and_unique() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    let list = opened.cx.debug_bounds("settings-font-list").unwrap();
    assert!(!opened.shows("settings-font-row:Pretendard"));
    let rows = [
        "settings-font-row:Batang",
        "settings-font-row:Gulim",
        "settings-font-row:굴림",
        "settings-font-row:굴림체",
    ]
    .map(|selector| opened.cx.debug_bounds(selector).unwrap());
    assert_eq!(rows[0].top(), list.top());
    for pair in rows.windows(2) {
        assert_eq!(pair[0].bottom(), pair[1].top());
    }
    assert!(rows[3].bottom() <= list.bottom());
}

#[test]
fn picking_a_font_applies_it_and_restores_focus() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    let root = opened.cx.update(|window, cx| window.focused(cx).unwrap());
    open_font_list(&mut opened);
    assert!(opened.shows("settings-font-row:Batang"));
    assert!(opened.shows("settings-font-row:Gulim"));
    opened.click("settings-font-row:굴림");
    assert!(!opened.shows("settings-font-input"));
    assert!(opened.cx.update(|window, _| root.is_focused(window)));
    open_font_list(&mut opened);
    opened.click("settings-font-row:Batang");
    assert_eq!(opened.changes(), [live("굴림", 14), live("Batang", 14)]);
    assert!(!opened.shows("settings-font-list"));
}

#[test]
fn layout_shift_font_selection_keeps_samples_in_place() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    let samples = ["settings-font-sample:Batang", "settings-font-sample:Gulim"];
    let before = samples.map(|id| opened.cx.debug_bounds(id).unwrap());
    opened.click("settings-font-row:Batang");
    open_font_list(&mut opened);
    assert_eq!(
        samples.map(|id| opened.cx.debug_bounds(id).unwrap()),
        before
    );
}

#[test]
fn layout_shift_partial_font_error_keeps_matching_rows_in_place() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    opened.type_name("aTa");
    let row = "settings-font-row:Batang";
    let before = opened.cx.debug_bounds(row).unwrap();
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows("settings-font-error"));
    assert_eq!(opened.cx.debug_bounds(row).unwrap(), before);
    opened.click(row);
    assert_eq!(opened.changes(), [live("Batang", 14)]);
}

#[test]
fn font_list_opens_under_the_select_and_stays_inside_a_short_window() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    opened.cx.simulate_scale_factor_change(1.);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(960.), gpui::px(900.)));
    opened.cx.run_until_parked_with_frame();
    open_font_list(&mut opened);
    let button = opened.cx.debug_bounds("settings-font-select").unwrap();
    let panel = opened.cx.debug_bounds("settings-font-popup").unwrap();
    assert!(panel.top() >= button.bottom() && panel.top() <= button.bottom() + gpui::px(4.));
    assert!(panel.left() <= button.center().x && button.center().x <= panel.right());
    let size = gpui::size(gpui::px(600.), gpui::px(220.));
    opened.cx.simulate_resize(size);
    opened.cx.run_until_parked_with_frame();
    let panel = opened.cx.debug_bounds("settings-font-popup").unwrap();
    assert!(panel.left() >= gpui::px(0.) && panel.right() <= size.width);
    assert!(panel.top() >= gpui::px(8.) && panel.bottom() <= size.height - gpui::px(8.));
    assert!(opened.shows("settings-font-row:Gulim"));

    opened.type_name("aTa");
    let input = opened.cx.debug_bounds("settings-font-input").unwrap();
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows("settings-font-error"));
    assert_eq!(
        opened.cx.debug_bounds("settings-font-popup").unwrap(),
        panel
    );
    assert_eq!(
        opened.cx.debug_bounds("settings-font-input").unwrap(),
        input
    );
    let error = opened.cx.debug_bounds("settings-font-error").unwrap();
    let row = opened.cx.debug_bounds("settings-font-row:Batang").unwrap();
    assert!(input.bottom() <= row.top() && row.bottom() <= error.top());
    assert!(error.bottom() <= panel.bottom());
    opened.click("settings-font-row:Batang");
    assert_eq!(opened.changes(), [live("Batang", 14)]);
}

#[test]
fn font_filter_matches_a_substring_ignoring_case_and_recovers_from_no_matches() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    opened.type_name("aTa");
    assert!(opened.shows("settings-font-row:Batang"));
    assert!(!opened.shows("settings-font-row:Gulim"));

    opened.type_name("No Such Font");
    assert!(opened.shows("settings-font-empty"));
    assert!(!opened.shows("settings-font-row:Batang"));
    assert!(!opened.shows("settings-font-error"));

    opened.type_name("");
    assert!(!opened.shows("settings-font-empty"));
    assert!(opened.shows("settings-font-row:Batang"));
    assert!(opened.shows("settings-font-row:Gulim"));
    assert!(opened.changes().is_empty());
}

#[gpui::test]
fn opening_the_font_list_scrolls_the_current_font_into_view(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let fonts = (0..64).map(|i| format!("Fixture Font {i:02}")).collect();
    let settings = SettingsStore::new(
        Settings {
            ui: live("Fixture Font 63", 14).ui,
            ..Default::default()
        },
        dir.path().join("settings.toml"),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened = open_with_slots(
        app,
        settings,
        SettingsSection::Guide,
        fonts,
        Game::Poe1,
        None,
        true,
    );
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(600.), gpui::px(620.)));
    opened.cx.run_until_parked_with_frame();
    opened.open_section("general");
    open_font_list(&mut opened);
    let list = opened.cx.debug_bounds("settings-font-list").unwrap();
    let first = opened.cx.debug_bounds("settings-font-row:Fixture Font 00");
    let last = opened
        .cx
        .debug_bounds("settings-font-row:Fixture Font 63")
        .unwrap();
    assert!(
        first.is_none() && last.top() >= list.top() && last.bottom() <= list.bottom(),
        "list: {list:?}; first row: {first:?}; last row: {last:?}",
    );

    let wheel = |opened: &mut Opened, position, dy| {
        opened
            .cx
            .simulate_mouse_move(position, None, Modifiers::default());
        opened.cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy))),
            ..Default::default()
        });
        opened.cx.run_until_parked_with_frame();
    };
    let select = opened.cx.debug_bounds("settings-font-select").unwrap();
    let inside = gpui::point(list.center().x, list.top() + gpui::px(10.));
    wheel(&mut opened, inside, 160.);
    let row = |opened: &mut Opened| {
        opened
            .cx
            .debug_bounds("settings-font-row:Fixture Font 52")
            .unwrap()
            .top()
    };
    let before = row(&mut opened);
    wheel(&mut opened, inside, -10.);
    assert_eq!(row(&mut opened), before - gpui::px(10.));
    let over_scrollbar = gpui::point(list.right() - gpui::px(2.), inside.y);
    wheel(&mut opened, over_scrollbar, -10.);
    assert_eq!(row(&mut opened), before - gpui::px(20.));
    wheel(&mut opened, inside, 20.);
    assert!(!opened.shows("settings-font-row:Fixture Font 63"));
    assert_eq!(
        opened.cx.debug_bounds("settings-font-select").unwrap(),
        select
    );
    // 창 밖의 휠은 뒤에 있는 화면을 움직이지 않는다.
    wheel(&mut opened, select.center(), -60.);
    assert_eq!(
        opened.cx.debug_bounds("settings-font-select").unwrap(),
        select
    );
    opened.type_name("Fixture");
    assert!(opened.shows("settings-font-row:Fixture Font 00"));
    assert!(!opened.shows("settings-font-row:Fixture Font 63"));
    opened.cx.simulate_keystrokes("escape");
    open_font_list(&mut opened);
    assert!(opened.shows("settings-font-row:Fixture Font 63"));
}

#[test]
fn font_size_steps_by_one_and_stops_at_8_and_48() {
    let (mut opened, _dir) = open(live("Gulim", 47));
    opened.click("settings-size-plus");
    opened.click("settings-size-plus");
    assert_eq!(opened.changes(), [live("Gulim", 48)]);

    let (mut opened, _dir) = open(live("Gulim", 9));
    opened.click("settings-size-minus");
    opened.click("settings-size-minus");
    opened.click("settings-size-plus");
    assert_eq!(opened.changes(), [live("Gulim", 8), live("Gulim", 9)]);
}

#[test]
fn typed_font_size_applies_on_enter_and_rejects_other_values() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    type_font_size(&mut opened, "21");
    assert!(opened.changes().is_empty());
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(opened.changes(), [live("Gulim", 21)]);

    let opacity = opened.cx.debug_bounds(OPACITY_SLIDER).unwrap();
    for bad in ["7", "49", "300", "1.5", "큰"] {
        type_font_size(&mut opened, bad);
        opened.cx.simulate_keystrokes("enter");
        assert!(opened.shows("settings-size-error"), "{bad}");
        assert_eq!(
            opened.cx.debug_bounds(OPACITY_SLIDER).unwrap(),
            opacity,
            "{bad}"
        );
        assert_eq!(opened.changes().len(), 1, "{bad}");
        type_font_size(&mut opened, "2");
        assert!(!opened.shows("settings-size-error"), "{bad}");
        assert_eq!(
            opened.cx.debug_bounds(OPACITY_SLIDER).unwrap(),
            opacity,
            "{bad}"
        );
    }
    for (edge, count) in [("8", 2), ("48", 3)] {
        type_font_size(&mut opened, edge);
        opened.cx.simulate_keystrokes("enter");
        assert_eq!(opened.changes().len(), count);
        assert_eq!(
            opened.changes().last(),
            Some(&live("Gulim", edge.parse().unwrap()))
        );
    }
}

#[gpui::test]
fn font_size_blur_waits_for_the_first_font_button_click(app: &mut TestAppContext) {
    let (mut opened, _dir) = open_in(app, live("Gulim", 14));
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
    type_font_size(&mut opened, "20");
    let button = opened.cx.debug_bounds("settings-font-select").unwrap();
    opened
        .cx
        .simulate_mouse_down(button.center(), MouseButton::Left, Modifiers::default());
    opened.cx.update(|_, cx| cx.refresh_windows());
    opened.cx.run_until_parked_with_frame();
    assert!(opened.changes().is_empty(), "resized during the press");
    assert_eq!(
        opened.cx.debug_bounds("settings-font-select").unwrap(),
        button
    );
    opened
        .cx
        .simulate_mouse_up(button.center(), MouseButton::Left, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-font-input"));
    assert_eq!(opened.changes(), [live("Gulim", 20)]);
}

#[test]
fn leaving_the_font_size_applies_it_or_restores_the_last_one() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();

    type_font_size(&mut opened, "20");
    opened.click("settings-font-select");
    assert_eq!(opened.changes(), [live("Gulim", 20)]);
    opened.cx.simulate_keystrokes("escape");

    type_font_size(&mut opened, "99");
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows("settings-size-error"));
    opened.click("settings-font-select");
    assert!(!opened.shows("settings-size-error"));
    assert_eq!(opened.changes(), [live("Gulim", 20)]);
    opened.cx.simulate_keystrokes("escape");
    opened.click("settings-size-plus");
    assert_eq!(opened.changes().last(), Some(&live("Gulim", 21)));
}

#[test]
fn font_size_steps_continue_from_a_typed_size() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
    type_font_size(&mut opened, "13");
    opened.click("settings-size-plus");
    assert!(opened.changes().is_empty());
    let anchor = opened
        .view
        .update(&mut opened.cx, |view, _| view.take_size_anchor());
    assert!(anchor.is_none());

    type_font_size(&mut opened, "30");
    opened.click("settings-size-plus");
    assert_eq!(opened.changes(), [live("Gulim", 31)]);
    type_font_size(&mut opened, "abc");
    opened.click("settings-size-minus");
    assert_eq!(opened.changes().last(), Some(&live("Gulim", 30)));
    for (limit, button, expected) in [
        (48, "settings-size-plus", 21),
        (8, "settings-size-minus", 19),
    ] {
        let (mut opened, _dir) = open(live("Gulim", limit));
        type_font_size(&mut opened, "20");
        opened.click(button);
        assert_eq!(opened.changes(), [live("Gulim", expected)]);
    }
}

#[test]
fn escape_closes_the_font_list_before_the_settings_hotkey() {
    let dir = tempfile::tempdir().unwrap();
    let mut opened = open_with(
        live("Gulim", 14),
        dir.path().join("settings.toml"),
        Some(Hotkey::parse("Esc").unwrap()),
    );
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked();
    assert!(opened.cx.update(|window, _| window.is_window_active()));
    open_font_list(&mut opened);
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-font-input"));
    assert!(!opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn escape_during_font_ime_composition_keeps_the_list_open_until_composition_ends() {
    let dir = tempfile::tempdir().unwrap();
    let mut opened = open_with(
        live("Gulim", 14),
        dir.path().join("settings.toml"),
        Some(Hotkey::parse("Esc").unwrap()),
    );
    activate_window(&mut opened.cx);
    opened.cx.run_until_parked_with_frame();
    open_font_list(&mut opened);
    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "굴", None, window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    opened.cx.simulate_keystrokes("escape");
    assert!(opened.shows("settings-font-input"));
    assert!(
        opened
            .cx
            .update(|window, cx| { opened.input.read(cx).focus_handle(cx).is_focused(window) })
    );
    assert!(opened.events.borrow().is_empty());

    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.unmark_text(window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-font-input"));
    assert!(opened.events.borrow().is_empty());
}

#[test]
fn a_family_the_system_knows_under_another_language_name_is_installed() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    opened.type_name("Malgun Gothic");
    opened.cx.simulate_keystrokes("enter");
    open_font_list(&mut opened);
    opened.type_name("맑은 고딕");
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(
        opened.changes(),
        [live("Malgun Gothic", 14), live("맑은 고딕", 14)]
    );
    assert!(!opened.shows("settings-font-error"));
}

#[test]
fn guide_picture_sliders_change_independently_in_ten_percent_steps() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    assert!(opened.shows("settings-layout_scale-value:70%"));
    assert!(opened.shows("settings-hint_scale-value:70%"));
    for (fraction, value) in [
        (0.23, "settings-layout_scale-value:60%"),
        (0., "settings-layout_scale-value:50%"),
    ] {
        opened.click_slider("settings-layout_scale-slider", fraction);
        assert!(opened.shows(value));
        assert!(opened.shows("settings-hint_scale-value:70%"));
    }
    for (fraction, value) in [
        (0.57, "settings-hint_scale-value:80%"),
        (0.83, "settings-hint_scale-value:90%"),
        (1., "settings-hint_scale-value:100%"),
    ] {
        opened.click_slider("settings-hint_scale-slider", fraction);
        assert!(opened.shows(value));
        assert!(opened.shows("settings-layout_scale-value:50%"));
    }
    for stepper in [
        "settings-layout_scale-minus",
        "settings-layout_scale-minus-disabled",
        "settings-layout_scale-plus",
        "settings-hint_scale-minus",
        "settings-hint_scale-plus",
        "settings-hint_scale-plus-disabled",
    ] {
        assert!(!opened.shows(stepper), "{stepper}");
    }
    assert_eq!(saved_changes(DEFAULT_SETTINGS_TOML, &path), 2);
}

#[test]
fn guide_picture_size_rows_fit_the_content_at_the_default_window_size() {
    let (opened, _dir, _path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    let mut cx = opened.cx;
    let scale = cx.update(|window, _| window.scale_factor());
    let (width, height) = SettingsWindow::content_size(14);
    assert_eq!((width, height), (780, 680));
    cx.simulate_resize(gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    ));
    cx.run_until_parked_with_frame();

    let content = cx.debug_bounds("settings-picture-card").unwrap();
    let rows = [
        [
            "settings-layout_scale-slider",
            "settings-layout_scale-value:70%",
        ],
        [
            "settings-hint_scale-slider",
            "settings-hint_scale-value:70%",
        ],
    ]
    .map(|selectors| selectors.map(|selector| cx.debug_bounds(selector).unwrap()));
    for [slider, value] in &rows {
        assert!(slider.left() - content.left() > gpui::px(100. / scale));
        assert!(slider.right() < value.left());
        assert!(value.right() <= content.right());
        let offset = f32::from(slider.center().y - value.center().y) * scale;
        assert!(offset.abs() <= 1., "label offset {offset}");
    }
    let pitch = f32::from(rows[1][1].center().y - rows[0][1].center().y) * scale;
    assert!((33. ..=36.).contains(&pitch), "row pitch {pitch}");
}

#[gpui::test]
fn font_size_steps_grow_the_window_and_stay_under_the_cursor(app: &mut TestAppContext) {
    let work = PhysicalRect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1400,
    };
    for (start, end, selector) in [
        (14_u8, 24_u8, "settings-size-plus"),
        (24, 10, "settings-size-minus"),
    ] {
        for (fx, fy) in [(0.5, 0.5), (0.1, 0.1), (0.9, 0.9)] {
            let mut screen = OnScreen::new(app, start, work);
            let [left, top, right, bottom] = screen.button(selector);
            let cursor = (left + (right - left) * fx, top + (bottom - top) * fy);
            let mut size = start;
            while size != end {
                let window = screen.window;
                let [left, _, right, _] = screen.button(selector);
                let width = right - left;
                screen.click(cursor);
                size = if end > start { size + 1 } else { size - 1 };
                assert_eq!(screen.opened.changes().last(), Some(&live("Gulim", size)));
                assert_eq!(
                    screen
                        .opened
                        .cx
                        .update(|_, cx| cx.global::<Theme>().font_size),
                    size
                );

                let [left, top, right, bottom] = screen.button(selector);
                if fx == 0.5 && (16..=21).contains(&size) {
                    assert!(
                        ((left + right) / 2. - cursor.0).abs() <= 1.,
                        "{size}: {left} {right} {cursor:?}"
                    );
                    assert!(
                        ((top + bottom) / 2. - cursor.1).abs() <= 1.,
                        "{size}: {top} {bottom} {cursor:?}"
                    );
                }
                assert!(
                    (left..right).contains(&cursor.0) && (top..bottom).contains(&cursor.1),
                    "{size}: {cursor:?} outside {:?}",
                    (left, top, right, bottom),
                );

                let grew = |before: f32, after: f32| {
                    if end > start {
                        after > before
                    } else {
                        after < before
                    }
                };
                assert!(
                    grew(window.width as f32, screen.window.width as f32),
                    "{size}"
                );
                assert!(
                    grew(window.height as f32, screen.window.height as f32),
                    "{size}"
                );
                assert!(grew(width, right - left), "{size}");
            }
        }
    }
}

#[gpui::test]
fn font_size_steps_never_push_the_window_off_the_work_area(app: &mut TestAppContext) {
    let work = PhysicalRect {
        x: -1280,
        y: 40,
        width: 1280,
        height: 984,
    };
    let mut screen = OnScreen::new(app, 14, work);
    for _ in 14..48 {
        let [left, top, right, bottom] = screen.button("settings-size-plus");
        screen.click(((left + right) / 2., (top + bottom) / 2.));
        let window = screen.window;
        assert!(window.x >= work.x && window.y >= work.y, "{window:?}");
        assert!(
            window.x + window.width as i32 <= work.x + work.width as i32
                && window.y + window.height as i32 <= work.y + work.height as i32,
            "{window:?}"
        );
    }
    assert_eq!(screen.opened.changes().last(), Some(&live("Gulim", 48)));
}

#[test]
fn composition_press_in_same_input_moves_caret_and_keeps_text_once() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    opened.type_name("가");
    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "그", None, window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    let bounds = opened.cx.debug_bounds("settings-font-editor").unwrap();
    let mut point = bounds.center();
    point.x = bounds.left() + gpui::px(3.);
    opened.cx.simulate_click(point, Modifiers::default());
    opened.input.read_with(&opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "가그");
        assert_eq!(input.selection(), 0..0);
    });
}

#[test]
fn composition_filters_fonts_before_commit() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    opened.type_name("굴");
    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "림ㅊ", None, window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("settings-font-row:굴림체"));
    assert!(!opened.shows("settings-font-row:굴림"));
}

#[test]
fn composition_ends_outside_the_font_list_which_only_closes() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_list(&mut opened);
    opened.type_name("굴림");
    opened.input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "체", None, window, cx);
    });
    opened.cx.run_until_parked_with_frame();
    let blank = opened.cx.update(|window, _| {
        gpui::point(gpui::px(5.), window.viewport_size().height - gpui::px(5.))
    });
    opened.cx.simulate_click(blank, Modifiers::default());
    opened.cx.run_until_parked_with_frame();
    assert!(opened.changes().is_empty());
    assert!(!opened.shows("settings-font-input"));
    opened.input.read_with(&opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "굴림체");
    });
}

/// `selector` 자리에 그려진 테두리 색. 겹치면 위에 그린 것이 뒤에 온다.
fn borders_at(opened: &mut Opened, selector: &'static str) -> Vec<gpui::Hsla> {
    opened.cx.run_until_parked_with_frame();
    let area = opened.cx.debug_bounds(selector).expect(selector);
    let mut colors: Vec<_> = opened.cx.update(|window, _| {
        let area = area.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.border_color.a > 0. && area == quad.bounds)
            .map(|quad| quad.border_color)
            .collect()
    });
    // GPUI는 테두리를 변마다 나눠 그린다.
    colors.dedup();
    colors
}

#[test]
fn focus_is_grey_and_a_wrong_value_stays_red_while_it_is_fixed() {
    use exile_app::ui::theme;
    let (mut opened, _dir) = open(live("Gulim", 14));
    let field = "settings-size-input";
    assert_eq!(borders_at(&mut opened, field), []);
    type_font_size(&mut opened, "5");
    assert_eq!(
        borders_at(&mut opened, field),
        [theme::Palette::of(Default::default()).focus_border.into()]
    );
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows("settings-size-error"));
    assert_eq!(
        borders_at(&mut opened, field).last(),
        Some(&theme::Palette::of(Default::default()).danger.into())
    );
}

#[test]
fn the_font_list_moves_no_row_and_a_click_outside_only_closes_it() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    let rows = |opened: &mut Opened| {
        opened.cx.run_until_parked_with_frame();
        ["settings-size-input", OPACITY_SLIDER].map(|row| opened.cx.debug_bounds(row).unwrap())
    };
    let before = rows(&mut opened);
    open_font_list(&mut opened);
    assert_eq!(rows(&mut opened), before);
    assert!(opened.shows("settings-layer-backdrop"));
    opened.cx.simulate_keystrokes("tab");
    let input = opened.input.clone();
    assert!(
        opened
            .cx
            .update(|window, cx| input.read(cx).focus_handle(cx).is_focused(window)),
        "Tab은 목록 뒤의 칸으로 가지 않는다"
    );
    opened.open_section("advanced");
    assert!(!opened.shows("settings-font-popup"));
    assert!(opened.shows("settings-font-select"), "화면은 그대로다");
}

#[test]
fn the_font_list_marks_the_current_font_under_its_other_language_name() {
    let dir = tempfile::tempdir().unwrap();
    let settings = SettingsStore::new(
        Settings {
            ui: live("Malgun Gothic", 14).ui,
            ..Default::default()
        },
        dir.path().join("settings.toml"),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let fonts = (0..64)
        .map(|i| format!("Fixture Font {i:02}"))
        .chain(["맑은 고딕".into()])
        .collect();
    let mut opened =
        open_configured_with_fonts(settings, SettingsSection::General, fonts, Game::Poe1, None);
    open_font_list(&mut opened);
    assert!(opened.shows("settings-font-row:맑은 고딕"));
    assert!(!opened.shows("settings-font-row:Fixture Font 00"));
}
