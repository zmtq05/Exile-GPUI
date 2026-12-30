use super::*;
use crate::ui::{leak_check::LeakCheck, test_mouse::release_left};

#[gpui::test]
async fn image_paste_does_not_redirect_a_held_sheet_tab_after_resorting(app: &mut TestAppContext) {
    let _leaks = LeakCheck::new(app);
    for redraw in [false, true] {
        hold_tab_during_paste(app, redraw).await;
    }
}

async fn hold_tab_during_paste(app: &mut TestAppContext, redraw: bool) {
    let dir = tempfile::tempdir().unwrap();
    for name in ["붙여넣기 02.png", "붙여넣기 03.png", "붙여넣기 04.png"] {
        save_fixture(dir.path(), name);
    }
    let (view, ref mut cx, release) =
        open_with_initial_scan(app, dir.path().into(), clipboard_picture);
    cx.simulate_resize(size(px(1240.), px(540.)));
    assert!(release.try_send(scan_user_sheets(dir.path())).is_ok());
    cx.run_until_parked_with_frame();
    let tab = "cheat-sheet-user-tab-2";
    let button = cx.debug_bounds(tab).unwrap().center();
    view.update(cx, |view, cx| {
        view.paste(cx);
        view.select_user_digit(0, cx);
    });
    app.background_executor().simulate_random_delay().await;
    let pressed = view.read_with(app, |view, _| view.user_sheets[2].name.clone());
    cx.simulate_mouse_down(button, MouseButton::Left, Modifiers::default());
    let previous = view.read_with(app, |view, _| {
        assert_eq!(view.user_sheets[2].name, "붙여넣기 03");
        let ActiveTab::User(index) = view.active_tab else {
            panic!("사용자 그림이 닫힘")
        };
        assert_eq!(view.user_sheets[index].name, "붙여넣기 02");
        Arc::clone(&view.picture.as_ref().unwrap().as_ref().unwrap().image)
    });
    if redraw {
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds(tab).unwrap().contains(&button));
        assert!(
            cx.debug_bounds("cheatsheet-user-file:붙여넣기 02.png")
                .is_some()
        );
        assert!(cx.debug_bounds("cheatsheet-user-image").is_some());
        assert!(cx.update(|window, _| window.has_image_atlas_entry(&previous)));
    }
    release_left(cx, button);
    cx.run_until_parked_with_frame();
    let expected = match pressed.as_str() {
        "붙여넣기 04" => "붙여넣기 02",
        "붙여넣기 03" => "붙여넣기 03",
        _ => panic!("예상하지 않은 세 번째 탭 {pressed}"),
    };
    view.read_with(app, |view, _| {
        let ActiveTab::User(index) = view.active_tab else {
            panic!("사용자 그림이 닫힘");
        };
        assert_eq!(
            view.user_sheets[index].name, expected,
            "누른 탭 {pressed}, redraw={redraw}"
        );
    });
    click(cx, tab);
    assert!(
        cx.debug_bounds("cheatsheet-user-file:붙여넣기 03.png")
            .is_some()
    );
    assert!(cx.debug_bounds("cheatsheet-user-image").is_some());
    assert!(!cx.update(|window, _| window.has_image_atlas_entry(&previous)));
}
