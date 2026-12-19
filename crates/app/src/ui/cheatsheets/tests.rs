use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, size};

use super::*;

fn open_with_initial_scan(
    app: &mut TestAppContext,
    dir: PathBuf,
    clipboard: ClipboardReader,
) -> (
    Entity<CheatSheetView>,
    &mut VisualTestContext,
    async_channel::Sender<Vec<UserSheetEntry>>,
) {
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
        })
    });
    let (release, gate) = async_channel::bounded(1);
    let (view, cx) = app.add_window_view(move |_, cx| {
        let mut view = CheatSheetView::new(Game::Poe1, SheetTab::VendorRecipes)
            .with_user_dir(dir)
            .with_clipboard(clipboard);
        let scan = cx
            .background_executor()
            .spawn(async move { gate.recv().await.unwrap_or_default() });
        view.await_initial_sheet_scan(scan, cx);
        view
    });
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked();
    (view, cx, release)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let center = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
}

fn save_fixture(dir: &Path, filename: &str) {
    image::RgbImage::from_pixel(4, 2, image::Rgb([25, 80, 160]))
        .save(dir.join(filename))
        .unwrap();
}

#[test]
fn builtin_paints_before_user_scan_and_keeps_its_tab_and_filter() {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "b.png");
    save_fixture(dir.path(), "a.png");
    let mut app = TestAppContext::single();
    let (view, cx, release) = open_with_initial_scan(&mut app, dir.path().into(), || Ok(None));

    assert!(cx.debug_bounds("cheat-sheet-row-카오스 세트").is_some());
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_none());
    click(cx, "cheat-sheet-tab-배신");
    click(cx, "cheatsheet-filter-2");
    assert!(cx.debug_bounds("cheatsheet-column-수송").is_none());

    assert!(release.try_send(scan_user_sheets(dir.path())).is_ok());
    cx.run_until_parked();
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_some());
    assert!(cx.debug_bounds("cheat-sheet-user-tab-1").is_some());
    assert!(cx.debug_bounds("cheatsheet-column-연구").is_some());
    assert!(cx.debug_bounds("cheatsheet-column-수송").is_none());
    assert_eq!(cx.read(|cx| view.read(cx).active_tab()), SheetTab::Betrayal);

    cx.update(|_, cx| view.update(cx, |view, cx| view.select_user_digit(0, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("cheatsheet-user-file:a.png").is_some());
    assert!(cx.debug_bounds("cheatsheet-user-image").is_some());
    click(cx, "cheat-sheet-user-tab-1");
    assert!(cx.debug_bounds("cheatsheet-user-file:b.png").is_some());
}

#[test]
fn successful_paste_wins_over_the_pending_initial_scan() {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "a.png");
    let older_sheets = scan_user_sheets(dir.path());
    let mut app = TestAppContext::single();
    let (view, cx, release) = open_with_initial_scan(&mut app, dir.path().into(), || {
        Ok(Some(ClipboardImage {
            width: 4,
            height: 2,
            rgba: [200, 100, 50, 255].repeat(8),
        }))
    });

    click(cx, "cheat-sheet-paste");
    let _ = release.try_send(older_sheets);
    cx.run_until_parked();
    assert!(cx.debug_bounds("cheat-sheet-user-tab-1").is_some());
    assert!(
        cx.debug_bounds("cheatsheet-user-file:붙여넣기 01.png")
            .is_some()
    );
    assert!(cx.debug_bounds("cheatsheet-user-image").is_some());
    assert_eq!(
        cx.read(|cx| view.read(cx).active_tab()),
        SheetTab::VendorRecipes
    );
}

#[test]
fn failed_paste_keeps_the_pending_initial_scan_and_its_error() {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "a.png");
    let mut app = TestAppContext::single();
    let (_, cx, release) = open_with_initial_scan(&mut app, dir.path().into(), || Ok(None));

    click(cx, "cheat-sheet-paste");
    assert!(cx.debug_bounds("cheatsheet-paste-error").is_some());
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_none());
    assert!(release.try_send(scan_user_sheets(dir.path())).is_ok());
    cx.run_until_parked();
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_some());
    assert!(cx.debug_bounds("cheatsheet-paste-error").is_some());
}

#[test]
fn reopening_does_not_receive_the_closed_windows_scan() {
    let old_dir = tempfile::tempdir().unwrap();
    save_fixture(old_dir.path(), "old.png");
    let new_dir = tempfile::tempdir().unwrap();
    save_fixture(new_dir.path(), "new.png");
    let mut app = TestAppContext::single();
    let (old_view, cx, old_release) =
        open_with_initial_scan(&mut app, old_dir.path().into(), || Ok(None));
    let closed = old_view.downgrade();
    cx.update(|window, _| window.remove_window());
    drop(old_view);
    app.run_until_parked();
    assert!(closed.upgrade().is_none());

    let new_path = new_dir.path().to_owned();
    let (_, cx) = app.add_window_view(move |_, cx| {
        let mut view =
            CheatSheetView::new(Game::Poe1, SheetTab::VendorRecipes).with_user_dir(new_path);
        view.start_initial_sheet_scan(cx);
        view
    });
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked();
    click(cx, "cheat-sheet-user-tab-0");
    assert!(cx.debug_bounds("cheatsheet-user-file:new.png").is_some());

    let _ = old_release.try_send(scan_user_sheets(old_dir.path()));
    cx.run_until_parked();
    assert!(cx.debug_bounds("cheat-sheet-user-tab-1").is_none());
    assert!(cx.debug_bounds("cheatsheet-user-file:new.png").is_some());
    assert!(cx.debug_bounds("cheatsheet-user-file:old.png").is_none());
}
