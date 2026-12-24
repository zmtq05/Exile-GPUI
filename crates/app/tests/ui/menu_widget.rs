use exile_app::ui::{
    menu_widget::{MenuWidget, WidgetActive, WidgetModules},
    theme::Theme,
};
use gpui::{Modifiers, MouseButton, TestAppContext};

#[test]
fn only_buttons_with_right_click_actions_have_corner_marks() {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        })
    });
    let (_, cx) = app.add_window_view(|_, _| {
        MenuWidget::new(
            WidgetModules {
                guide: true,
                campaign_timer: true,
                cheatsheets: true,
                anoints: Some(exile_core::game::Game::Poe1),
                notepad: true,
                alarm: true,
                map_tracker: true,
            },
            WidgetActive::default(),
        )
    });
    let check = |cx: &mut gpui::VisualTestContext, label, marker, expected| {
        assert!(cx.debug_bounds(label).is_some(), "{label}");
        assert_eq!(cx.debug_bounds(marker).is_some(), expected, "{label}");
    };
    for (label, marker) in [
        ("화면 보정", "menu-corner-화면 보정"),
        ("성유 조합", "menu-corner-성유 조합"),
        ("치트시트", "menu-corner-치트시트"),
        ("맵 기록", "menu-corner-맵 기록"),
    ] {
        check(cx, label, marker, false);
    }
    for (label, marker, children) in [
        (
            "설정",
            "menu-corner-설정",
            &[
                ("재시작", "menu-corner-재시작"),
                ("스티커 메모", "menu-corner-스티커 메모"),
                ("알람", "menu-corner-알람"),
                ("종료", "menu-corner-종료"),
            ][..],
        ),
        (
            "액트 가이드",
            "menu-corner-액트 가이드",
            &[("슬롯 선택", "menu-corner-슬롯 선택")],
        ),
        (
            "타이머",
            "menu-corner-타이머",
            &[("초기화", "menu-corner-초기화")],
        ),
    ] {
        for pinned in [false, true] {
            check(cx, label, marker, true);
            if pinned {
                for &(child, mark) in children {
                    check(cx, child, mark, false);
                }
            }
            let center = cx.debug_bounds(label).unwrap().center();
            cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
            cx.run_until_parked();
        }
    }
}
