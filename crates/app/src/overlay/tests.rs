use super::*;

fn overlaps(a: PhysicalRect, b: PhysicalRect) -> bool {
    let (ax, ay, bx, by) = (
        i64::from(a.x),
        i64::from(a.y),
        i64::from(b.x),
        i64::from(b.y),
    );
    ax < bx + i64::from(b.width)
        && bx < ax + i64::from(a.width)
        && ay < by + i64::from(b.height)
        && by < ay + i64::from(a.height)
}

const CLIENT: PhysicalRect = PhysicalRect {
    x: 100,
    y: 50,
    width: 1920,
    height: 1080,
};

#[test]
fn picture_scale_only_limits_the_resolution_cap() {
    for layouts in [true, false] {
        let small =
            picture_column_rect(CLIENT, None, layouts, 0.7, &[(300., 200., 0)], 0.).unwrap();
        assert_eq!((small.rect.width, small.rect.height), (210, 140));
        for size in [(1200., 200., 0), (300., 2000., 0)] {
            let full = picture_column_rect(CLIENT, None, layouts, 1., &[size], 0.).unwrap();
            let scaled = picture_column_rect(CLIENT, None, layouts, 0.7, &[size], 0.).unwrap();
            assert!(full.factor < 0.7);
            assert_eq!(scaled.rect, full.rect);
        }
    }
}

#[test]
fn layout_column_hugs_the_left_edge_centered_and_shrinks_the_whole_stack_to_fit() {
    let client = CLIENT;
    let plan = picture_column_rect(
        client,
        None,
        true,
        1.,
        &[(256., 256., 0), (256., 256., 0), (169., 169., 0)],
        0.,
    )
    .unwrap();
    assert_eq!((plan.factor, plan.gap), (1., 5.));
    assert_eq!(
        plan.rect,
        PhysicalRect {
            x: 105,
            y: 50 + (1080 - 691) / 2,
            width: 256,
            height: 691,
        }
    );
    let tall = picture_column_rect(client, None, true, 1., &[(660., 660., 0); 3], 0.).unwrap();
    assert!(tall.factor < 1.);
    assert_eq!(tall.rect.y, 50 + (1080 - tall.rect.height as i32) / 2);
    assert!(tall.rect.height <= 1080 - 10);
    assert_eq!(tall.rect.width, (660. * tall.factor).round() as u32);
    let big = PhysicalRect {
        height: 2160,
        width: 3840,
        ..client
    };
    assert_eq!(
        picture_column_rect(big, None, true, 1., &[(256., 256., 0)], 0.)
            .unwrap()
            .factor,
        2.
    );
    assert!(picture_column_rect(client, None, true, 1., &[], 0.).is_none());
    let tiny = PhysicalRect {
        height: 1,
        width: 1,
        ..client
    };
    assert!(picture_column_rect(tiny, None, true, 1., &[(256., 256., 0)], 0.).is_none());
}

#[test]
fn centered_guide_sends_layouts_left_and_the_hint_right() {
    let guide = PhysicalRect {
        x: 100 + 740,
        y: 50 + 900,
        width: 440,
        height: 158,
    };
    let layouts =
        picture_column_rect(CLIENT, Some(guide), true, 1., &[(256., 256., 0)], 0.).unwrap();
    assert_eq!(
        (layouts.rect.x, layouts.rect.y),
        (105, 50 + (1080 - 256) / 2)
    );
    let hint =
        picture_column_rect(CLIENT, Some(guide), false, 1., &[(1000., 1087., 0)], 0.).unwrap();
    assert_eq!(hint.rect.width, 571);
    assert_eq!(hint.rect.x + hint.rect.width as i32, 100 + 1920 - 5);
    assert_eq!(hint.rect.height, (1087. * hint.factor).round() as u32);
}

#[test]
fn guide_on_the_left_keeps_the_hint_beside_it_and_moves_layouts_right() {
    let guide = PhysicalRect {
        x: 105,
        y: 400,
        width: 440,
        height: 300,
    };
    let hint = picture_column_rect(CLIENT, Some(guide), false, 1., &[(500., 200., 0)], 0.).unwrap();
    assert_eq!(
        hint.rect,
        PhysicalRect {
            x: 105,
            y: 700 + (430 - 200) / 2,
            width: 500,
            height: 200,
        }
    );
    let layouts =
        picture_column_rect(CLIENT, Some(guide), true, 1., &[(256., 256., 0)], 0.).unwrap();
    assert_eq!(
        layouts.rect,
        PhysicalRect {
            x: 100 + 1920 - 5 - 256,
            y: 50 + (1080 - 256) / 2,
            width: 256,
            height: 256,
        }
    );
}

#[test]
fn pictures_stay_in_the_side_bands_clear_of_the_guide_and_each_other() {
    let center = PhysicalRect {
        x: 100 + 576,
        y: 50,
        width: 1920 - 2 * 576,
        height: 1080,
    };
    let layouts = [(600., 600., 0), (600., 600., 0), (396., 396., 0)];
    let hint = [(693., 919., 0)];
    for x in (100..=100 + 1920 - 440).step_by(97) {
        for y in (50..=50 + 1080 - 200).step_by(110) {
            let guide = PhysicalRect {
                x,
                y,
                width: 440,
                height: 200,
            };
            let a = picture_column_rect(CLIENT, Some(guide), true, 1., &layouts, 0.).unwrap();
            let b = picture_column_rect(CLIENT, Some(guide), false, 1., &hint, 0.).unwrap();
            for rect in [a.rect, b.rect] {
                assert_eq!(clamp_into(rect, CLIENT), rect, "{guide:?} {rect:?}");
                assert!(!overlaps(rect, center), "{guide:?} {rect:?}");
                assert!(!overlaps(rect, guide), "{guide:?} {rect:?}");
            }
            assert!(!overlaps(a.rect, b.rect), "{guide:?}");
        }
    }
}

#[test]
fn gem_cut_aligns_with_the_game_gemcutting_edge() {
    let client = PhysicalRect {
        x: -1920,
        y: 20,
        width: 1920,
        height: 1080,
    };
    let rect = gem_cut_rect(client, 14);
    assert_eq!(rect.x + rect.width as i32, client.x + 960 - 578);
    assert_eq!(rect.y, client.y + 121);
}

#[test]
fn gem_cut_keeps_its_width_when_the_left_margin_is_too_small() {
    for (width, expected_width) in [(1096, 360), (1100, 360), (1280, 360), (320, 320)] {
        let client = PhysicalRect {
            width,
            height: 1024,
            ..CLIENT
        };
        let rect = gem_cut_rect(client, 14);
        assert_eq!((rect.x, rect.width), (client.x, expected_width));
        assert_eq!(clamp_into(rect, client), rect);
    }
}

#[test]
fn placement_retries_once_and_returns_the_last_measurement() {
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 300,
        height: 100,
    };
    let different_dpi = PhysicalRect {
        width: 450,
        height: 150,
        ..rect
    };
    let adjusted = PhysicalRect {
        x: rect.x - 20,
        height: 125,
        ..different_dpi
    };
    for (actual, expected, count) in [
        ([Some(rect), None], Some(rect), 1),
        ([Some(different_dpi), Some(rect)], Some(rect), 2),
        ([Some(different_dpi), Some(adjusted)], Some(adjusted), 2),
        ([Some(different_dpi), None], None, 2),
        ([None, Some(rect)], Some(rect), 2),
    ] {
        let mut measurements = actual.into_iter();
        assert_eq!(
            measure_placement_with_retry(rect, || measurements.next().expect("at most two tries")),
            expected
        );
        assert_eq!(measurements.len(), 2 - count);
    }
}

#[test]
fn first_overlay_show_distinguishes_foreground_loss_from_final_placement_failure() {
    let rect = PhysicalRect {
        x: 0,
        y: 0,
        width: 200,
        height: 100,
    };
    let mismatch = PhysicalRect { width: 201, ..rect };
    let mut attempts = [Some(mismatch), Some(mismatch)].into_iter();
    let measured = measure_placement_with_retry(rect, || attempts.next().unwrap());
    assert_eq!(attempts.len(), 0);
    assert!(check_initial_overlay_placement(rect, measured, true).is_err());
    assert!(check_initial_overlay_placement(rect, None, true).is_err());
    assert!(!check_initial_overlay_placement(rect, measured, false).unwrap());
    assert!(!check_initial_overlay_placement(rect, Some(rect), false).unwrap());
    assert!(check_initial_overlay_placement(rect, Some(rect), true).unwrap());
}

#[test]
fn tree_rect_centers_default_size_even_when_bigger_than_client() {
    let client = PhysicalRect {
        x: -3840,
        y: 20,
        width: 800,
        height: 600,
    };
    let scale = tree_physical_scale(client.height, 100);
    let size = tree_window_size(None, scale);
    assert_eq!(
        tree_rect_for_size(client, None, size),
        PhysicalRect {
            x: -3952,
            y: -64,
            width: 1024,
            height: 768,
        }
    );
}

#[test]
fn tree_rect_keeps_saved_position_outside_client() {
    let client = PhysicalRect {
        x: -1000,
        y: 100,
        width: 1000,
        height: 800,
    };
    let saved = PhysicalRect {
        x: 80,
        y: -50,
        width: 600,
        height: 500,
    };
    assert_eq!(
        tree_rect_for_size(client, Some(saved), (1300, 550)),
        PhysicalRect {
            width: 1300,
            height: 550,
            ..saved
        }
    );
}

#[test]
fn tree_drag_rect_follows_cursor_beyond_client() {
    let start = PhysicalRect {
        x: -500,
        y: 250,
        width: 300,
        height: 200,
    };
    let cursor = PhysicalPoint { x: -470, y: 270 };
    assert_eq!(
        tree_drag_rect(start, cursor, PhysicalPoint { x: 200, y: -100 }),
        PhysicalRect {
            x: 170,
            y: -120,
            ..start
        }
    );
}

#[test]
fn tree_header_centers_at_client_top_and_clamps_to_client_width() {
    let client = PhysicalRect {
        x: 40,
        y: 100,
        width: 800,
        height: 600,
    };
    assert_eq!(
        tree_header_rect(client, 300, 14),
        PhysicalRect {
            x: 290,
            y: 100,
            width: 300,
            height: 26,
        }
    );
    assert_eq!(
        tree_header_rect(client, 900, 15),
        PhysicalRect {
            height: 28,
            ..client
        }
    );
    let client = PhysicalRect {
        x: -1200,
        y: -500,
        ..client
    };
    assert_eq!(
        tree_header_rect(client, 300, 14),
        PhysicalRect {
            x: -950,
            y: -500,
            width: 300,
            height: 26,
        }
    );
}

#[test]
fn tree_window_fits_only_the_canvas() {
    let bounds = TreeBounds {
        min_x: -80.0,
        min_y: -100.0,
        max_x: 80.0,
        max_y: 100.0,
    };
    assert_eq!(tree_window_size(Some(bounds), 1.0), (164, 204));
}

#[test]
fn tree_zoom_round_trips_preserve_window_position() {
    let client = PhysicalRect { x: -1920, ..CLIENT };
    let bounds = TreeBounds {
        min_x: -200.0,
        min_y: -200.0,
        max_x: 200.0,
        max_y: 200.0,
    };
    let anchor = (0.0, 0.0);
    let scale100 = tree_physical_scale(client.height, 100);
    let scale102 = tree_physical_scale(client.height, 102);
    let size = tree_window_size(Some(bounds), scale100);
    let initial = tree_rect_for_size(client, None, size);
    let mut rect = initial;
    for _ in 0..10 {
        for (from, to) in [(scale100, scale102), (scale102, scale100)] {
            let screen = tree_anchor_screen(rect, bounds, from, anchor);
            rect = tree_rect_for_anchor(bounds, to, anchor, screen);
        }
    }
    assert_eq!(rect, initial);
}

#[test]
fn tree_scale_and_stage_preserve_anchor_even_when_zoom_exceeds_client() {
    let client = PhysicalRect {
        x: -3840,
        y: 0,
        width: 600,
        height: 2160,
    };
    let scale100 = tree_physical_scale(client.height, 100);
    assert!((scale100 - 0.216).abs() < 1e-6);

    let stage1 = TreeBounds {
        min_x: -910.0,
        min_y: -4723.0,
        max_x: 1410.0,
        max_y: -2980.0,
    };
    let anchor = (-4.0, -3180.0);
    let size1 = tree_window_size(Some(stage1), scale100);
    let rect1 = tree_rect_for_size(client, None, size1);
    let screen1 = tree_anchor_screen(rect1, stage1, scale100, anchor);

    let stage2 = TreeBounds {
        min_x: -2400.0,
        min_y: -6000.0,
        max_x: 2400.0,
        max_y: -2980.0,
    };
    let rect2 = tree_rect_for_anchor(stage2, scale100, anchor, screen1);
    let screen2 = tree_anchor_screen(rect2, stage2, scale100, anchor);
    assert!((screen2.0 - screen1.0).abs() <= 1.0);
    assert!((screen2.1 - screen1.1).abs() <= 1.0);

    let scale200 = tree_physical_scale(client.height, 200);
    let rect_zoomed = tree_rect_for_anchor(stage1, scale200, anchor, screen1);
    let screen_zoomed = tree_anchor_screen(rect_zoomed, stage1, scale200, anchor);
    assert!((screen_zoomed.0 - screen1.0).abs() <= 1.0);
    assert!((screen_zoomed.1 - screen1.1).abs() <= 1.0);
    assert!(rect_zoomed.width > client.width);
    assert!(rect_zoomed.x < client.x);
    assert!(rect_zoomed.height > rect1.height);
}

#[test]
fn item_tooltip_rect_is_centered_and_clamped() {
    let client = PhysicalRect {
        x: -1200,
        y: 100,
        width: 1000,
        height: 600,
    };
    assert_eq!(
        item_tooltip_rect(client, 14, 170, None),
        PhysicalRect {
            x: -900,
            y: 315,
            width: 400,
            height: 170
        }
    );
    let small = PhysicalRect {
        width: 300,
        height: 160,
        ..client
    };
    assert_eq!(item_tooltip_rect(small, 28, 170, None), small);
}

#[test]
fn item_tooltip_rect_scales_and_clamps_at_the_first_press_cursor() {
    let client = PhysicalRect {
        x: -1200,
        y: 100,
        width: 1000,
        height: 600,
    };
    let cursor = Some(PhysicalPoint { x: -1120, y: 175 });
    let tall = item_tooltip_rect(client, 15, 170, cursor);
    assert_eq!(
        tall,
        PhysicalRect {
            x: -1104,
            y: 191,
            width: 429,
            height: 170,
        }
    );
    assert_eq!(
        item_tooltip_rect(client, 15, 1, cursor),
        PhysicalRect { height: 1, ..tall }
    );
    assert_eq!(
        item_tooltip_rect(client, 28, 170, Some(PhysicalPoint { x: -201, y: 699 })),
        PhysicalRect {
            x: -1017,
            y: 530,
            width: 800,
            height: 170,
        }
    );
}

#[test]
fn item_tooltip_rect_opens_toward_the_client_center_and_avoids_the_cursor() {
    let client = PhysicalRect {
        x: 100,
        y: 0,
        width: 1000,
        height: 800,
    };
    let rect = |x, y| item_tooltip_rect(client, 14, 200, Some(PhysicalPoint { x, y }));
    assert_eq!(
        rect(900, 100),
        PhysicalRect {
            x: 484,
            y: 116,
            width: 400,
            height: 200,
        }
    );
    assert_eq!(rect(600, 100).x, 184);
    assert_eq!(rect(599, 100).x, 615);
    assert_eq!(rect(1200, 100).x, 700);
    assert_eq!(rect(50, 100).x, 100);
    let tight = PhysicalRect {
        width: 600,
        ..client
    };
    let tight_x = |x| item_tooltip_rect(tight, 14, 200, Some(PhysicalPoint { x, y: 100 })).x;
    assert_eq!(tight_x(420), 100);
    assert_eq!(tight_x(380), 300);
    assert_eq!(rect(900, 790).y, 600);
}

#[test]
fn map_info_opens_above_the_cursor_when_neither_side_clears_it() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1280,
        height: 960,
    };
    let cursor = PhysicalPoint { x: 640, y: 900 };
    let rect = item_tooltip_rect(client, 24, 300, Some(cursor));
    assert!(!rect.contains(cursor), "{rect:?}");
    assert_eq!(
        (rect.x, rect.y, rect.width, rect.height),
        (0, 584, 686, 300)
    );

    let top = |y| item_tooltip_rect(client, 24, 600, Some(PhysicalPoint { y, ..cursor })).y;
    assert_eq!(top(616), 0);
    assert_eq!(top(615), 360);
}

#[test]
fn map_info_over_an_inventory_item_opens_left_of_the_cursor() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    for (x, y) in [(1300, 600), (1700, 620), (1890, 820)] {
        let cursor = PhysicalPoint { x, y };
        let rect = item_tooltip_rect(client, 14, 360, Some(cursor));
        assert!(rect.x >= client.x, "{rect:?}");
        assert!(rect.x + rect.width as i32 <= x - 16, "{x}: {rect:?}");
        assert!(rect.y + rect.height as i32 <= 1080, "{rect:?}");
    }
}

#[test]
fn window_options_always_open_hidden_popups() {
    let rect = PhysicalRect {
        x: 100,
        y: 50,
        width: 400,
        height: 300,
    };
    let overlay = overlay_options(rect, 1.0);
    assert_eq!(overlay.kind, WindowKind::PopUp);
    assert!(!overlay.show);
    assert!(!overlay.focus);
    assert!(overlay.titlebar.is_none());
    assert_eq!(
        overlay.window_background,
        WindowBackgroundAppearance::Transparent
    );

    let settings = settings_options(rect, 1.0);
    assert_eq!(settings.kind, WindowKind::PopUp);
    assert!(!settings.show);
    assert!(settings.is_movable);
    assert!(settings.titlebar.is_some());
}

#[test]
fn startup_window_must_land_inside_the_game_monitor() {
    let area = PhysicalRect {
        x: -1920,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let at = |x, y| PhysicalRect {
        x,
        y,
        width: 480,
        height: 200,
    };
    assert!(check_startup_placement(Some(at(-1200, 130)), area).is_ok());
    let rounded = PhysicalRect {
        width: 481,
        height: 199,
        ..at(-1201, 131)
    };
    assert!(check_startup_placement(Some(rounded), area).is_ok());
    for misplaced in [None, Some(at(100, 100)), Some(at(-240, 130))] {
        assert!(
            check_startup_placement(misplaced, area).is_err(),
            "{misplaced:?}"
        );
    }
}

#[test]
fn failed_native_adoption_closes_the_hidden_window() {
    let mut app = gpui::TestAppContext::single();
    crate::ui::theme::install_test_theme(&app, "Malgun Gothic", 14);
    let window = OverlayWindow::test_window(&mut app, WindowTheme::Global, gpui::Empty);
    assert_eq!(app.windows().len(), 1);
    assert!(
        window
            .adopt(&mut app.to_async(), WindowMode::Interactive, None)
            .is_err()
    );
    assert!(app.windows().is_empty());
}

#[test]
fn non_default_font_reaches_the_root_of_every_overlay_kind() {
    use std::{cell::RefCell, rc::Rc};

    use exile_core::settings::OverlayOpacities;
    use gpui::{PlatformTextSystem as _, TextStyle, div, prelude::*};

    use crate::ui::theme::{self, Theme};

    struct FontProbe(Rc<RefCell<Option<(TextStyle, f32)>>>);

    impl Render for FontProbe {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            *self.0.borrow_mut() = Some((window.text_style(), window.scale_factor()));
            div().child("견본")
        }
    }

    for &kind in OverlayOpacities::KINDS {
        let override_size = match kind {
            OverlayKind::Guide => Some(20),
            OverlayKind::PobNotes => Some(22),
            OverlayKind::Notepad => Some(24),
            OverlayKind::Search => Some(26),
            OverlayKind::ItemMenu => Some(18),
            OverlayKind::CheatSheet => Some(19),
            OverlayKind::Anoints => Some(21),
            OverlayKind::MapInfo => Some(23),
            OverlayKind::MapTracker => Some(25),
            OverlayKind::Lab => Some(17),
            OverlayKind::EssenceTable => Some(16),
            OverlayKind::GemCut => Some(15),
            OverlayKind::Acquire => Some(27),
            OverlayKind::Notices => Some(28),
            OverlayKind::PriceCheck => None,
        };
        let mut app = gpui::TestAppContext::single();
        let mut overlay_font_sizes = exile_core::settings::OverlayFontSizes::default();
        if let Some(size) = override_size {
            overlay_font_sizes.set(kind, Some(size));
        }
        let installed = Theme::new(
            "Georgia".into(),
            &exile_core::settings::DisplaySettings {
                overlay_font_sizes,
                ..Default::default()
            },
        );
        let expected = installed.for_overlay(kind);
        app.update(|cx| cx.set_global(installed));

        let seen = Rc::new(RefCell::new(None));
        let window = OverlayWindow::test_window(
            &mut app,
            WindowTheme::Overlay(kind),
            FontProbe(Rc::clone(&seen)),
        );
        let cx = gpui::VisualTestContext::from_window(window.handle().into(), &app);
        cx.run_until_parked_with_frame();

        let (style, scale) = seen.borrow().clone().expect("루트 뷰가 그려져야 한다");
        assert_eq!(style.font_family.as_ref(), "Georgia", "{kind:?}");
        assert_eq!(style.font_fallbacks, expected.font().fallbacks, "{kind:?}");
        assert_eq!(
            style.font_size,
            expected.px(theme::FONT_SIZE, scale).into(),
            "{kind:?}"
        );
        assert_eq!(
            style.line_height,
            expected.px(theme::LINE_HEIGHT, scale).into(),
            "{kind:?}"
        );
        assert_eq!(style.color, expected.colors.text.into(), "{kind:?}");

        let id = gpui::NoopTextSystem
            .font_id(&gpui::font("Georgia"))
            .unwrap();
        let shaped = app.read(|cx| cx.text_system().get_font_for_id(id));
        assert_eq!(
            shaped.map(|font| font.family),
            Some("Georgia".into()),
            "{kind:?}"
        );
    }
}

#[test]
fn global_window_theme_ignores_overlay_font_sizes_and_tracks_theme_updates() {
    use std::{cell::RefCell, rc::Rc};

    use gpui::{TextStyle, div, prelude::*};

    use crate::ui::theme::{self, Theme};

    struct FontProbe(Rc<RefCell<Option<(TextStyle, f32)>>>);

    impl Render for FontProbe {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            *self.0.borrow_mut() = Some((window.text_style(), window.scale_factor()));
            div().child("견본")
        }
    }

    let mut app = gpui::TestAppContext::single();
    let mut overlay_font_sizes = exile_core::settings::OverlayFontSizes::default();
    overlay_font_sizes.set(OverlayKind::Guide, Some(28));
    let initial = Theme::new(
        "Georgia".into(),
        &exile_core::settings::DisplaySettings {
            overlay_font_sizes,
            ..Default::default()
        },
    );
    app.update(|cx| cx.set_global(initial.clone()));

    let seen = Rc::new(RefCell::new(None));
    let window =
        OverlayWindow::test_window(&mut app, WindowTheme::Global, FontProbe(Rc::clone(&seen)));
    let cx = gpui::VisualTestContext::from_window(window.handle().into(), &app);
    cx.run_until_parked_with_frame();

    let (style, scale) = seen.borrow().clone().unwrap();
    assert_eq!(style.font_family.as_ref(), "Georgia");
    assert_eq!(style.font_size, initial.px(theme::FONT_SIZE, scale).into());

    let updated = Theme::new(
        "Batang".into(),
        &exile_core::settings::DisplaySettings {
            font_size: 18,
            overlay_font_sizes,
            ..Default::default()
        },
    );
    app.update(|cx| cx.set_global(updated.clone()));
    cx.run_until_parked_with_frame();

    let (style, scale) = seen.borrow().clone().unwrap();
    assert_eq!(style.font_family.as_ref(), "Batang");
    assert_eq!(style.font_size, updated.px(theme::FONT_SIZE, scale).into());
}
