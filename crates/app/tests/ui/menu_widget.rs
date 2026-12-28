use exile_app::ui::{
    menu_widget::{MenuWidget, WidgetActive, WidgetModules},
    theme::Theme,
};
use gpui::{Modifiers, MouseButton, TestAppContext};

#[test]
fn only_buttons_with_right_click_actions_have_trailing_chevrons() {
    let mut app = TestAppContext::single();
    app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
    let (_, ref mut cx) = app.add_window_view(|_, _| {
        MenuWidget::new(
            WidgetModules {
                guide: true,
                cheatsheets: true,
                anoints: Some(exile_core::game::Game::Poe1),
                notepad: true,
                alarm: true,
                map_tracker: true,
            },
            WidgetActive::default(),
        )
    });
    macro_rules! tile {
        ($label:literal) => {
            (
                $label,
                concat!("menu-icon-", $label),
                concat!("menu-label-", $label),
                concat!("menu-chevron-", $label),
            )
        };
    }
    let check = |cx: &mut gpui::VisualTestContext, (label, icon, caption, marker), expected| {
        let tile = cx.debug_bounds(label).unwrap();
        let icon = cx.debug_bounds(icon).unwrap();
        let caption = cx.debug_bounds(caption).unwrap();
        assert!(
            icon.bottom() <= caption.top() && caption.bottom() <= tile.bottom(),
            "{label}"
        );
        if let Some(mark) = cx.debug_bounds(marker) {
            assert!(
                mark.left() >= caption.right() && mark.right() < tile.right(),
                "{label}"
            );
        }
        assert_eq!(cx.debug_bounds(marker).is_some(), expected, "{label}");
    };
    for item in [
        tile!("화면 보정"),
        tile!("성유 조합"),
        tile!("치트시트"),
        tile!("맵 기록"),
        tile!("스티커 메모"),
        tile!("빠른 메모"),
        tile!("알람"),
    ] {
        check(cx, item, false);
    }
    for (parent, children) in [
        (tile!("설정"), &[tile!("재시작"), tile!("종료")][..]),
        (tile!("액트 가이드"), &[tile!("슬롯 선택")][..]),
    ] {
        for pinned in [false, true] {
            if pinned {
                check(cx, (parent.0, parent.1, "menu-label-뒤로", parent.3), false);
                for &child in children {
                    check(cx, child, false);
                }
            } else {
                check(cx, parent, true);
                assert!(cx.debug_bounds("menu-label-뒤로").is_none());
            }
            let label = parent.0;
            let center = cx.debug_bounds(label).unwrap().center();
            cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
            cx.run_until_parked_with_frame();
        }
    }
}

#[gpui::test]
fn align_menu_card_matches_physical_size_and_centers_settings(app: &mut TestAppContext) {
    for font_size in [8, 14, 28, 48] {
        app.update(|cx| {
            let mut theme = Theme::new("Malgun Gothic".into(), &Default::default());
            theme.font_size = font_size;
            cx.set_global(theme);
        });
        let (_, mut cx) = app.add_window_view(|_, _| {
            MenuWidget::new(
                WidgetModules {
                    notepad: true,
                    map_tracker: true,
                    ..Default::default()
                },
                WidgetActive::default(),
            )
        });
        let (w, h) = MenuWidget::physical_size(font_size);
        for scale in [1., 1.5] {
            cx.simulate_scale_factor_change(scale);
            cx.simulate_resize(gpui::size(
                gpui::px(w as f32 / scale),
                gpui::px(h as f32 / scale),
            ));
            cx.run_until_parked_with_frame();
            let card = cx.debug_bounds("menu-card").unwrap();
            let settings = cx.debug_bounds("설정").unwrap();
            let first = cx.debug_bounds("스티커 메모").unwrap();
            let last = cx.debug_bounds("맵 기록").unwrap();
            let px = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
            let whole = |base: f32| (base * f32::from(font_size) / 14.).round() as u32;
            let edge = whole(7.) + 1;
            if font_size == 14 {
                assert_eq!((w, h), (296, 188));
                assert_eq!((px(first.size.width), px(first.size.height)), (91, 55));
                assert_eq!(
                    (px(settings.size.width), px(settings.size.height)),
                    (90, 54)
                );
            }
            assert_eq!(px(first.size.width), px(last.size.width));
            assert_eq!(px(first.size.height), px(last.size.height));
            for inset in [
                first.left() - card.left(),
                first.top() - card.top(),
                card.right() - last.right(),
                card.bottom() - last.bottom(),
            ] {
                assert_eq!(px(inset), edge);
            }
            assert_eq!(px(settings.left() - first.right()), whole(4.));
            assert_eq!(px(settings.top() - first.bottom()), whole(4.));
            assert_eq!((f32::from(card.size.width) * scale).round() as u32, w);
            assert_eq!((f32::from(card.size.height) * scale).round() as u32, h);
            assert!((f32::from(card.center().x - settings.center().x) * scale).abs() < 0.01);
            assert!((f32::from(card.center().y - settings.center().y) * scale).abs() < 0.01);
        }
    }
}

#[gpui::test]
fn align_menu_only_active_tiles_keep_accent_border_on_hover(app: &mut TestAppContext) {
    app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
    let (_, mut cx) = app.add_window_view(|_, _| {
        MenuWidget::new(
            WidgetModules {
                guide: true,
                ..Default::default()
            },
            WidgetActive {
                guide: true,
                ..Default::default()
            },
        )
    });
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(gpui::size(gpui::px(296.), gpui::px(188.)));
    cx.run_until_parked_with_frame();
    let guide = cx.debug_bounds("액트 가이드").unwrap();
    let settings = cx.debug_bounds("설정").unwrap();
    for tile in [settings, guide] {
        cx.simulate_mouse_move(tile.center(), None, Modifiers::default());
        cx.run_until_parked_with_frame();
        cx.update(|window, _| {
            let accent = exile_app::ui::theme::Palette::of(Default::default()).accent;
            let quads = window.painted_quads();
            for (bounds, active) in [(guide, true), (settings, false)] {
                assert_eq!(
                    quads
                        .iter()
                        .any(|q| q.bounds == bounds.scale(window.scale_factor())
                            && q.border_color == gpui::Hsla::from(accent)),
                    active
                );
            }
        });
    }
}
