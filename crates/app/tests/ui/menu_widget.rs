use exile_app::ui::{
    menu_widget::{MenuWidget, WidgetActive, WidgetModules},
    theme::Theme,
};
use gpui::{Modifiers, MouseButton, TestAppContext};

#[test]
fn only_buttons_with_right_click_actions_have_trailing_chevrons() {
    let mut app = TestAppContext::single();
    app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
    let (_, cx) = app.add_window_view(|_, _| {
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
            check(cx, parent, true);
            if pinned {
                for &child in children {
                    check(cx, child, false);
                }
            }
            let label = parent.0;
            let center = cx.debug_bounds(label).unwrap().center();
            cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
            cx.run_until_parked();
        }
    }
}

#[gpui::test]
fn menu_card_matches_physical_size_and_centers_settings(app: &mut TestAppContext) {
    for font_size in [8, 14, 28, 48] {
        app.update(|cx| {
            let mut theme = Theme::new("Malgun Gothic".into(), &Default::default());
            theme.font_size = font_size;
            cx.set_global(theme);
        });
        let (_, cx) = app.add_window_view(|_, _| {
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
            cx.run_until_parked();
            let card = cx.debug_bounds("menu-card").unwrap();
            let settings = cx.debug_bounds("설정").unwrap();
            let first = cx.debug_bounds("스티커 메모").unwrap();
            let last = cx.debug_bounds("맵 기록").unwrap();
            let px = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
            let whole = |base: f32| (base * f32::from(font_size) / 14.).round() as u32;
            let edge = whole(8.) + 1;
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
