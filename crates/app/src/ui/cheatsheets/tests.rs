use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, size};

use super::*;
use crate::ui::test_mouse::click;

#[path = "../../../tests/race_stress/cheatsheet.rs"]
mod race_stress;

fn open_with_initial_scan(
    app: &mut TestAppContext,
    dir: PathBuf,
    clipboard: ClipboardReader,
) -> (
    Entity<CheatSheetView>,
    VisualTestContext,
    async_channel::Sender<Vec<UserSheetEntry>>,
) {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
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
    cx.run_until_parked_with_frame();
    (view, cx, release)
}

fn save_fixture(dir: &Path, filename: &str) {
    image::RgbImage::from_pixel(4, 2, image::Rgb([25, 80, 160]))
        .save(dir.join(filename))
        .unwrap();
}

fn user_popup(app: &mut TestAppContext, dir: &Path) -> CheatSheetWindow {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let view = CheatSheetView::new(Game::Poe1, SheetTab::VendorRecipes)
        .with_user_sheets(scan_user_sheets(dir));
    let digits = view.user_digits();
    CheatSheetWindow {
        window: OverlayWindow::test_window(
            app,
            crate::overlay::WindowTheme::Overlay(OverlayKind::CheatSheet),
            view,
        ),
        rank_hover: None,
        _subscription: Subscription::new(|| {}),
        generation: 0,
        position: SheetPosition::default(),
        placement: TransientPlacement::Shown(Some(PhysicalRect {
            x: 0,
            y: 0,
            width: 760,
            height: 540,
        })),
        digits,
        text: None,
    }
}

#[test]
fn drag_keeps_the_grab_point_and_stays_inside_the_game() {
    let client = PhysicalRect {
        x: -1200,
        y: 30,
        width: 1200,
        height: 800,
    };
    let mut position = SheetPosition::default();
    let initial = position.rect(client, 14);
    assert_eq!(initial, cheat_sheet_rect(client, 14));
    let press = PrimaryPress {
        point: PhysicalPoint {
            x: initial.x + 50,
            y: initial.y + 15,
        },
        time: 1,
    };
    position.drag.start(press, initial);
    let mut buttons = PrimaryButtons::default();
    buttons.held = Some(press);
    let rect = position.layout(
        client,
        14,
        Some(PhysicalPoint { x: -1050, y: 125 }),
        buttons,
    );
    assert_eq!((rect.x, rect.y), (-1100, 110));
    let outside = PhysicalPoint { x: 100, y: -100 };
    let edge = position.layout(client, 14, Some(outside), buttons);
    assert_eq!((edge.x, edge.y), (-760, 30));
    buttons.release(outside);
    assert_eq!(
        position.layout(client, 14, Some(PhysicalPoint { x: -950, y: 215 }), buttons),
        edge
    );
    assert!(!position.drag.active());
    assert_eq!(position.rect(client, 14), edge);
    let rect = position.rect(PhysicalRect { x: 50, ..client }, 14);
    assert_eq!((rect.x, rect.y), (490, 30));
    let small = PhysicalRect {
        width: 600,
        height: 400,
        ..client
    };
    assert_eq!(position.rect(small, 14), small);
}

#[gpui::test]
fn cheatsheet_uses_release_between_polls_until_closed(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut popup = user_popup(app, dir.path());
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1200,
        height: 800,
    };
    let initial = popup.position.rect(client, 14);
    popup.placement = TransientPlacement::Shown(Some(initial));
    let press = PrimaryPress {
        point: PhysicalPoint {
            x: initial.x + 20,
            y: initial.y + 10,
        },
        time: 1,
    };
    popup.start_drag(press);
    let mut buttons = PrimaryButtons::default();
    buttons.held = Some(press);
    buttons.release(PhysicalPoint { x: 120, y: 60 });
    let drop = popup
        .position
        .layout(client, 14, Some(press.point), buttons);
    assert_eq!((drop.x, drop.y), (100, 50));
    assert!(!popup.dragging());
    assert_eq!(popup.position.rect(client, 14), drop);
    popup.close(&mut app.to_async());
    let reopened = user_popup(app, dir.path());
    assert_eq!(reopened.position.rect(client, 14), initial);
    reopened.close(&mut app.to_async());
}

fn watch_drag(
    view: &Entity<CheatSheetView>,
    cx: &mut VisualTestContext,
) -> async_channel::Receiver<PrimaryPress> {
    let (tx, rx) = async_channel::unbounded();
    cx.update(|_, app| {
        app.subscribe(view, move |_, event: &CheatSheetEvent, _| {
            if let CheatSheetEvent::DragStart(press) = event {
                tx.try_send(*press).unwrap();
            }
        })
        .detach();
    });
    rx
}

fn enable_drag(view: &Entity<CheatSheetView>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.drag_enabled = true;
            cx.notify();
        })
    });
    cx.run_until_parked_with_frame();
}

#[gpui::test]
fn second_title_press_before_dispatch_never_moves_the_sheet(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, mut cx, release) = open_with_initial_scan(app, dir.path().into(), clipboard_picture);
    assert!(release.try_send(Vec::new()).is_ok());
    enable_drag(&view, &mut cx);
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1200,
        height: 800,
    };
    let starts = watch_drag(&view, &mut cx);
    let mut position = SheetPosition::default();
    let initial = position.rect(client, 14);
    let header = cx.debug_bounds("overlay-header").unwrap();
    let first = point(px(20.), header.center().y);
    let second = point(px(50.), header.center().y);
    cx.simulate_mouse_down(first, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(first, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_down(second, MouseButton::Left, Modifiers::default());
    let first_press = starts.try_recv().unwrap();
    let second_press = starts.try_recv().unwrap();
    let scale = cx.update(|window, _| window.scale_factor());
    assert_eq!(
        second_press.point.x - first_press.point.x,
        (30. * scale).round() as i32
    );
    let mut buttons = PrimaryButtons::default();
    buttons.held = Some(first_press);
    buttons.release(first_press.point);
    buttons.held = Some(second_press);
    position.drag.start(first_press, initial);
    position.drag.start(second_press, initial);
    assert_eq!(
        position.layout(client, 14, Some(second_press.point), buttons),
        initial
    );
    let mut cursor = second_press.point;
    cursor.x += 8;
    assert_eq!(
        position.layout(client, 14, Some(cursor), buttons).x,
        initial.x + 8
    );
    cx.simulate_mouse_up(second, MouseButton::Left, Modifiers::default());
}

#[gpui::test]
fn no_drag_without_a_hook_even_before_mouse_exit_arrives(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, mut cx, release) = open_with_initial_scan(app, dir.path().into(), clipboard_picture);
    assert!(release.try_send(Vec::new()).is_ok());
    cx.run_until_parked_with_frame();
    let title = point(
        px(20.),
        cx.debug_bounds("overlay-header").unwrap().center().y,
    );
    let starts = watch_drag(&view, &mut cx);
    cx.simulate_mouse_move(title, None, Modifiers::default());
    cx.simulate_mouse_down(title, MouseButton::Left, Modifiers::default());
    let tab = cx.debug_bounds("cheat-sheet-tab-배신").unwrap().center();
    cx.simulate_mouse_down(tab, MouseButton::Left, Modifiers::default());
    assert!(starts.is_empty());
    cx.simulate_mouse_up(tab, MouseButton::Left, Modifiers::default());
    assert_eq!(cx.read(|cx| view.read(cx).active_tab()), SheetTab::Betrayal);
    cx.simulate_event(gpui::MouseExitEvent {
        position: title,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    assert!(starts.is_empty());
}

#[gpui::test]
fn only_the_header_background_starts_a_drag(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "sheet.png");
    let (view, mut cx, release) = open_with_initial_scan(app, dir.path().into(), clipboard_picture);
    assert!(release.try_send(scan_user_sheets(dir.path())).is_ok());
    enable_drag(&view, &mut cx);
    let starts = watch_drag(&view, &mut cx);
    for selector in [
        "cheat-sheet-tab-배신",
        "cheat-sheet-user-tab-0",
        "cheat-sheet-paste",
        "cheat-sheet-close",
    ] {
        let at = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        assert!(starts.is_empty(), "{selector}");
    }
    let header = cx.debug_bounds("overlay-header").unwrap();
    let title = point(header.left() + px(24.), header.center().y);
    cx.simulate_mouse_down(title, MouseButton::Left, Modifiers::default());
    assert!(starts.try_recv().is_ok());
    let tab = cx.debug_bounds("cheat-sheet-tab-배신").unwrap().center();
    cx.simulate_mouse_up(title, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_down(tab, MouseButton::Left, Modifiers::default());
    assert!(starts.is_empty());
    cx.simulate_mouse_up(tab, MouseButton::Left, Modifiers::default());
    assert!(starts.is_empty());
    cx.simulate_mouse_down(title, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(
        point(px(50.), px(200.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert_eq!(starts.len(), 1);
}

fn selected(popup: &CheatSheetWindow, cx: &AsyncApp, index: usize) -> bool {
    popup
        .window
        .handle()
        .read_with(cx, |view, _| view.active_tab == ActiveTab::User(index))
        .unwrap()
}

#[test]
fn hovering_a_reward_keeps_the_fifth_image_key_out_of_the_game() {
    let mut app = TestAppContext::single();
    let mut cx = app.to_async();
    let dir = tempfile::tempdir().unwrap();
    for n in 1..=5 {
        save_fixture(dir.path(), &format!("{n}.png"));
    }
    let mut popup = user_popup(&mut app, dir.path());
    let (count, list) = popup.digits.unwrap();
    assert_eq!(count, 5);
    popup.show_tab(&mut cx, SheetTab::Betrayal);
    let presets = crate::presets::PresetModel::default();
    popup.set_betrayal_presets(&mut cx, presets.betrayal_chips(), 0, None);
    let handle = popup.window.handle();
    let mut ui = VisualTestContext::from_window(handle.into(), &app);
    ui.simulate_resize(size(px(760.), px(540.)));
    ui.run_until_parked_with_frame();
    let cell = ui
        .debug_bounds("cheatsheet-cell-그라비시우스-수송")
        .unwrap()
        .center();
    ui.simulate_mouse_move(cell, None, Modifiers::default());
    ui.run_frame();
    let id = handle
        .read_with(&cx, |view, _| view.rank_digit_id())
        .unwrap()
        .unwrap();
    popup.hover_rank(&mut cx, Some(id));
    let keys = popup.digit_keys().unwrap();
    assert_eq!(keys.target, DigitTarget::Rank(id));
    assert!(keys.needs_cursor);
    assert_eq!(keys.keys, DigitRow::first(5));
    popup.select_user_digit(&mut cx, list, 4);
    assert!(!selected(&popup, &cx, 4));
    for (images, blocked) in [(1, 4), (4, 4), (5, 5), (9, 9)] {
        popup.digits = Some((images, list));
        assert_eq!(popup.digit_keys().unwrap().keys, DigitRow::first(blocked));
    }
    popup.close(&mut cx);
}

#[test]
fn leaving_betrayal_cancels_rank_reset_without_a_mouse_move() {
    let mut app = TestAppContext::single();
    theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
    let (view, mut cx) = app.add_window_view(|_, _| {
        CheatSheetView::new(Game::Poe1, SheetTab::Betrayal)
            .with_betrayal_ranks(Some(RewardRanks::from([(
                "Tora/research".into(),
                RewardRank::Second,
            )])))
            .with_game_in_front(|_| true)
    });
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked_with_frame();
    let center = cx.debug_bounds("cheatsheet-rank-reset").unwrap().center();
    cx.simulate_mouse_move(center, None, Modifiers::default());
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_eq!(cx.read(|cx| view.read(cx).reset_hold.target()), Some(()));
    cx.simulate_event(gpui::MouseExitEvent {
        position: center,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    assert_eq!(cx.read(|cx| view.read(cx).reset_hold.target()), None);
}

#[test]
fn queued_digit_cannot_select_a_new_image_after_pasting_reorders_the_tabs() {
    let mut app = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    for n in 2..=10 {
        save_fixture(dir.path(), &format!("붙여넣기 {n:02}.png"));
    }
    let mut popup = user_popup(&mut app, dir.path());
    let mut cx = app.to_async();
    let (count, old) = popup.digits.unwrap();
    assert_eq!(count, 9);
    let saved = save_user_sheet(dir.path(), 1, 1, vec![0; 4]).unwrap();
    let updated = popup
        .window
        .handle()
        .update(&mut cx, |view, _, cx| {
            assert_eq!(view.user_sheets[1].name, "붙여넣기 03");
            let sheets = scan_user_sheets(dir.path());
            view.show_pasted(&saved, sheets, view.selection_revision, cx);
            assert_eq!(view.user_sheets[1].name, "붙여넣기 02");
            view.user_digits()
        })
        .unwrap();
    assert!(selected(&popup, &cx, 0));
    // 새 목록이 이미 그려졌지만 훅의 게시 정보는 아직 갱신되지 않았다.
    popup.select_user_digit(&mut cx, old, 1);
    assert!(selected(&popup, &cx, 0));
    popup.digits = updated;
    let (count, current) = updated.unwrap();
    assert_eq!(count, 9);
    assert_ne!(current, old);
    popup.select_user_digit(&mut cx, old, 1);
    assert!(selected(&popup, &cx, 0));
    popup.select_user_digit(&mut cx, current, 1);
    assert!(selected(&popup, &cx, 1));
    popup.close(&mut cx);
}

#[test]
fn reopening_a_sheet_with_the_same_images_invalidates_queued_digits() {
    let mut app = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "sheet.png");
    let first = user_popup(&mut app, dir.path());
    let mut cx = app.to_async();
    let DigitTarget::CheatSheet(old) = first.digit_keys().unwrap().target else {
        panic!()
    };
    first.close(&mut cx);
    let reopened = user_popup(&mut app, dir.path());
    reopened.select_user_digit(&mut cx, old, 0);
    assert!(!selected(&reopened, &cx, 0));
    let DigitTarget::CheatSheet(current) = reopened.digit_keys().unwrap().target else {
        panic!()
    };
    reopened.select_user_digit(&mut cx, current, 0);
    assert!(selected(&reopened, &cx, 0));
    reopened.close(&mut cx);
}

#[test]
fn unmeasurable_move_clears_the_cheatsheet_digit_area() {
    let mut app = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "sheet.png");
    let mut popup = user_popup(&mut app, dir.path());
    let (count, id) = popup.digits.unwrap();
    let moved = PhysicalRect {
        x: 200,
        ..popup.placement.rect().unwrap()
    };
    assert!(!popup.place(&mut app.to_async(), None, false, moved, 14, || true));
    assert_eq!(popup.digit_keys(), None);
    assert!(popup.placement.is_visible());
    let mut cx = app.to_async();
    popup.select_user_digit(&mut cx, id, 0);
    assert!(!selected(&popup, &cx, 0));
    popup.placement = TransientPlacement::Shown(Some(moved));
    assert_eq!(
        popup.digit_keys(),
        Some(Digits {
            keys: DigitRow::first(count),
            target: DigitTarget::CheatSheet(id),
            needs_cursor: true
        })
    );
    popup.select_user_digit(&mut cx, id, 0);
    assert!(selected(&popup, &cx, 0));

    assert_eq!(popup.text_claim(), None);
    popup.text = Some(9);
    assert_eq!(popup.text_claim(), Some(9));
    popup.placement = TransientPlacement::Shown(None);
    assert_eq!(popup.text_claim(), None);
    popup.close(&mut cx);
}

#[test]
fn incomplete_directory_listing_is_only_usable_for_the_overlay() {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "a.png");
    let entries = || {
        std::iter::once(Err(std::io::Error::other("목록 읽기 실패")))
            .chain(fs::read_dir(dir.path()).unwrap())
    };
    assert!(collect_user_sheets(entries(), SheetScan::Complete).is_err());
    let visible = collect_user_sheets(entries(), SheetScan::BestEffort).unwrap();
    assert_eq!(visible[0].name, "a");
}

#[test]
fn builtin_paints_before_user_scan_and_keeps_its_tab_and_filter() {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "b.png");
    save_fixture(dir.path(), "a.png");
    let mut app = TestAppContext::single();
    let (view, ref mut cx, release) =
        open_with_initial_scan(&mut app, dir.path().into(), || Ok(None));

    assert!(cx.debug_bounds("cheat-sheet-row-카오스 세트").is_some());
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_none());
    click(cx, "cheat-sheet-tab-배신");
    click(cx, "cheatsheet-filter-2");
    assert!(cx.debug_bounds("cheatsheet-column-수송").is_none());

    assert!(release.try_send(scan_user_sheets(dir.path())).is_ok());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_some());
    assert!(cx.debug_bounds("cheat-sheet-user-tab-1").is_some());
    assert!(cx.debug_bounds("cheatsheet-column-연구").is_some());
    assert!(cx.debug_bounds("cheatsheet-column-수송").is_none());
    assert_eq!(cx.read(|cx| view.read(cx).active_tab()), SheetTab::Betrayal);

    cx.update(|_, cx| view.update(cx, |view, cx| view.select_user_digit(0, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheatsheet-user-file:a.png").is_some());
    assert!(cx.debug_bounds("cheatsheet-user-image").is_some());
    click(cx, "cheat-sheet-user-tab-1");
    assert!(cx.debug_bounds("cheatsheet-user-file:b.png").is_some());
}

#[test]
fn leaving_a_user_sheet_releases_its_image_from_the_atlas() {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "a.png");
    save_fixture(dir.path(), "b.png");
    let mut app = TestAppContext::single();
    let (view, ref mut cx, release) =
        open_with_initial_scan(&mut app, dir.path().into(), || Ok(None));
    assert!(release.try_send(scan_user_sheets(dir.path())).is_ok());
    cx.run_until_parked_with_frame();

    for next in ["cheat-sheet-user-tab-1", "cheat-sheet-tab-배신"] {
        click(cx, "cheat-sheet-user-tab-0");
        let image = cx.update(|window, cx| {
            let Some(Ok(picture)) = &view.read(cx).picture else {
                panic!("사용자 시트 이미지가 로드되지 않음");
            };
            assert!(window.has_image_atlas_entry(&picture.image));
            Arc::clone(&picture.image)
        });
        click(cx, next);
        assert!(!cx.update(|window, _| window.has_image_atlas_entry(&image)));
    }
}

fn clipboard_picture() -> Result<Option<ClipboardImage>, String> {
    Ok(Some(ClipboardImage {
        width: 4,
        height: 2,
        rgba: [200, 100, 50, 255].repeat(8),
    }))
}

#[gpui::test]
fn late_paste_adds_the_tab_without_interrupting_a_new_search(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, ref mut cx, _release) =
        open_with_initial_scan(app, dir.path().into(), clipboard_picture);
    let id = view.update(cx, |view, cx| {
        view.paste(cx);
        view.select_tab(SheetTab::Betrayal, cx);
        let id = view.start_typing(cx).unwrap();
        view.type_key(id, TextKey::Char('e'), cx);
        id
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_some());
    assert!(cx.debug_bounds("cheatsheet-search").is_some());
    cx.read(|cx| {
        let view = view.read(cx);
        assert_eq!(view.active_tab(), SheetTab::Betrayal);
        assert_eq!(view.typing(), Some(id));
        assert!(!view.search.is_empty());
    });
}

#[gpui::test]
fn late_paste_keeps_the_chosen_image_when_its_tab_moves(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "붙여넣기 02.png");
    let (view, ref mut cx, release) =
        open_with_initial_scan(app, dir.path().into(), clipboard_picture);
    assert!(release.try_send(scan_user_sheets(dir.path())).is_ok());
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        view.paste(cx);
        view.select_user_digit(0, cx);
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheat-sheet-user-tab-1").is_some());
    assert!(
        cx.debug_bounds("cheatsheet-user-file:붙여넣기 02.png")
            .is_some()
    );
    assert!(cx.debug_bounds("cheatsheet-user-image").is_some());
}

#[test]
fn successful_paste_wins_over_the_pending_initial_scan() {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "a.png");
    let older_sheets = scan_user_sheets(dir.path());
    let mut app = TestAppContext::single();
    let (view, ref mut cx, release) =
        open_with_initial_scan(&mut app, dir.path().into(), clipboard_picture);

    click(cx, "cheat-sheet-paste");
    let _ = release.try_send(older_sheets);
    cx.run_until_parked_with_frame();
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
fn missing_paste_in_the_new_listing_keeps_the_visible_picture() {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "a.png");
    let mut app = TestAppContext::single();
    let (view, ref mut cx, release) =
        open_with_initial_scan(&mut app, dir.path().into(), || Ok(None));
    assert!(release.try_send(scan_user_sheets(dir.path())).is_ok());
    cx.run_until_parked_with_frame();
    click(cx, "cheat-sheet-user-tab-0");
    let saved = dir.path().join("붙여넣기 01.png");
    view.update(cx, |view, cx| {
        view.show_pasted(&saved, Vec::new(), view.selection_revision, cx);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheatsheet-user-file:a.png").is_some());
    assert!(cx.debug_bounds("cheatsheet-user-image").is_some());
    assert!(cx.debug_bounds("overlay-message").is_some());
}

#[test]
fn failed_paste_keeps_the_pending_initial_scan_and_its_error() {
    let dir = tempfile::tempdir().unwrap();
    save_fixture(dir.path(), "a.png");
    let mut app = TestAppContext::single();
    let (_, ref mut cx, release) = open_with_initial_scan(&mut app, dir.path().into(), || Ok(None));

    click(cx, "cheat-sheet-paste");
    assert!(cx.debug_bounds("overlay-message").is_some());
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_none());
    assert!(release.try_send(scan_user_sheets(dir.path())).is_ok());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_some());
    assert!(cx.debug_bounds("overlay-message").is_some());
}

#[test]
fn reopening_does_not_receive_the_closed_windows_scan() {
    let old_dir = tempfile::tempdir().unwrap();
    save_fixture(old_dir.path(), "old.png");
    let new_dir = tempfile::tempdir().unwrap();
    save_fixture(new_dir.path(), "new.png");
    let mut app = TestAppContext::single();
    let (old_view, mut cx, old_release) =
        open_with_initial_scan(&mut app, old_dir.path().into(), || Ok(None));
    let closed = old_view.downgrade();
    cx.update(|window, _| window.remove_window());
    drop(old_view);
    app.run_until_parked();
    assert!(closed.upgrade().is_none());

    let new_path = new_dir.path().to_owned();
    let (_, ref mut cx) = app.add_window_view(move |_, cx| {
        let mut view =
            CheatSheetView::new(Game::Poe1, SheetTab::VendorRecipes).with_user_dir(new_path);
        view.start_initial_sheet_scan(cx);
        view
    });
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked_with_frame();
    click(cx, "cheat-sheet-user-tab-0");
    assert!(cx.debug_bounds("cheatsheet-user-file:new.png").is_some());

    let _ = old_release.try_send(scan_user_sheets(old_dir.path()));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheat-sheet-user-tab-1").is_none());
    assert!(cx.debug_bounds("cheatsheet-user-file:new.png").is_some());
    assert!(cx.debug_bounds("cheatsheet-user-file:old.png").is_none());
}

#[test]
fn betrayal_board_moves_an_open_sheet_once_and_then_asks_to_close() {
    let mut app = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let popup = user_popup(&mut app, dir.path());
    let mut cx = app.to_async();
    assert!(popup.show_tab(&mut cx, SheetTab::Betrayal));
    assert_eq!(popup.active_tab(&mut cx), Some(SheetTab::Betrayal));
    assert!(!popup.show_tab(&mut cx, SheetTab::Betrayal));
    popup.close(&mut cx);
}
