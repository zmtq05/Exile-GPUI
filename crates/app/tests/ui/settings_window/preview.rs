use super::*;
use exile_core::settings::OverlayKind;
use gpui::{px, size};

fn check_map_sample(opened: &mut Opened, font: u8, opacity: u8) {
    let clock = opened.cx.debug_bounds("map-tracker-current-time").unwrap();
    let panel = opened.cx.debug_bounds("settings-map-preview").unwrap();
    let dark = opened.cx.debug_bounds("settings-preview-dark").unwrap();
    let light = opened.cx.debug_bounds("settings-preview-light").unwrap();
    assert!((dark.right() - light.left()).abs() <= px(1.));
    assert!(panel.left() < dark.right() && panel.right() > dark.right());
    assert!(panel.left() >= dark.left() && panel.right() <= light.right());
    assert!(panel.contains(&clock.center()));
    opened.cx.update(|window, cx| {
        let sample = cx.global::<Theme>().for_overlay(OverlayKind::MapTracker);
        assert_eq!((sample.font_size, sample.overlay_opacity), (font, opacity));
        let scale = window.scale_factor();
        let expected_height = 41.4 * f32::from(font) / 14.;
        assert!((f32::from(clock.size.height) * scale - expected_height).abs() <= 1.);
        let background = gpui::Background::from(sample.background());
        assert!(
            window.painted_quads().iter().any(|quad| {
                quad.background == background && quad.bounds.contains(&clock.center().scale(scale))
            }),
            "preview background {opacity}%"
        );
    });
}

#[test]
fn map_preview_tracks_the_slider_and_the_window_override() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.cx.simulate_resize(size(px(980.), px(1500.)));
    opened.cx.run_until_parked_with_frame();
    opened.click_slider("settings-overlay-opacity-slider", 0.5);
    check_map_sample(&mut opened, 14, 60);
    opened.click_slider("settings-overlay-opacity-slider", 1.);
    check_map_sample(&mut opened, 14, 100);

    let mut display = live("Gulim", 14);
    display
        .ui
        .overlay_font_sizes
        .set(OverlayKind::MapTracker, Some(22));
    display
        .ui
        .overlay_opacities
        .set(OverlayKind::MapTracker, Some(77));
    let (mut opened, _dir) = open(display);
    opened.cx.simulate_resize(size(px(980.), px(1500.)));
    opened.cx.run_until_parked_with_frame();
    opened.click("settings-theme-obsidian");
    check_map_sample(&mut opened, 22, 77);
    opened.click_slider("settings-overlay-opacity-slider", 0.);
    check_map_sample(&mut opened, 22, 77);
    opened.open_section("windows");
    opened.click("settings-window-opacity-plus-map_tracker");
    opened.open_section("general");
    check_map_sample(&mut opened, 22, 82);
}

#[test]
fn map_preview_stays_inside_the_viewport_at_max_font_size() {
    let (mut opened, _dir) = open(live("Gulim", 48));
    opened.click("settings-theme-obsidian");
    let scale = opened.cx.update(|window, _| window.scale_factor());
    let viewport = size(px(1366. / scale), px(768. / scale));
    opened.cx.simulate_resize(viewport);
    opened.cx.run_until_parked_with_frame();
    let page = opened
        .cx
        .debug_bounds("settings-content-scrollbar")
        .unwrap();
    let clock = opened.cx.debug_bounds("map-tracker-current-time").unwrap();
    opened.cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(viewport.width * 0.5, page.center().y),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), page.center().y - clock.center().y)),
        ..Default::default()
    });
    opened.cx.run_until_parked_with_frame();
    check_map_sample(&mut opened, 48, 100);
    let panel = opened.cx.debug_bounds("settings-map-preview").unwrap();
    assert!(panel.left() >= px(0.) && panel.right() <= viewport.width);
    let clock = opened.cx.debug_bounds("map-tracker-current-time").unwrap();
    assert!(
        clock.top() >= page.top() && clock.bottom() <= page.bottom(),
        "{clock:?}"
    );
}
