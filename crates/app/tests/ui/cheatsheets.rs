use std::{cell::RefCell, fs, rc::Rc};

use exile_app::presets::PresetChip;
use exile_app::ui::{
    cheatsheets::{
        CheatSheetEvent, CheatSheetView, ClipboardReader, MAX_USER_SHEETS, NO_CLIPBOARD_IMAGE,
        RankCell, UserSheetEntry, save_user_sheet, scan_user_sheets,
    },
    theme::{self, Theme},
};
use exile_core::{
    cheatsheets::{RewardRank, RewardRanks, SheetTab},
    game::Game,
};
use exile_platform::{clipboard::ClipboardImage, hook::TextKey};
use gpui::{
    Entity, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px, size,
};

fn open(
    app: &mut TestAppContext,
    game: Game,
    initial_tab: SheetTab,
) -> (Entity<CheatSheetView>, VisualTestContext) {
    open_with_user_sheets(app, game, initial_tab, Vec::new())
}

fn set_theme(app: &mut TestAppContext) {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
}

fn open_with_user_sheets(
    app: &mut TestAppContext,
    game: Game,
    initial_tab: SheetTab,
    sheets: Vec<UserSheetEntry>,
) -> (Entity<CheatSheetView>, VisualTestContext) {
    set_theme(app);
    let (view, cx) =
        app.add_window_view(|_, _| CheatSheetView::new(game, initial_tab).with_user_sheets(sheets));
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked_with_frame();
    (view, cx)
}

#[test]
fn the_paste_button_and_the_open_tab_stay_visible_with_many_sheets() {
    let mut app = TestAppContext::single();
    let sheets = (1..=16)
        .map(|n| UserSheetEntry {
            name: format!("붙여넣기 {n:02}"),
            path: format!("{n}.png").into(),
        })
        .collect();
    set_theme(&mut app);
    let (_, mut cx) = app.add_window_view(|_, _| {
        CheatSheetView::new(Game::Poe2, SheetTab::SocketAugments)
            .with_user_sheets(sheets)
            .with_user_dir("sheets".into())
    });
    let scale = cx.update(|window, _| window.scale_factor());
    cx.simulate_resize(size(px(760. / scale), px(540. / scale)));
    cx.run_until_parked_with_frame();
    let paste = cx.debug_bounds("cheat-sheet-paste").unwrap();
    assert!(paste.right() < cx.debug_bounds("cheat-sheet-close").unwrap().left());
    let first = cx.debug_bounds("cheat-sheet-user-tab-0").unwrap();
    for _ in 0..24 {
        cx.simulate_event(ScrollEvent {
            position: first.center(),
            delta: ScrollDelta::Lines(point(0., -1.)),
            ..Default::default()
        });
    }
    cx.run_until_parked_with_frame();
    let last = cx.debug_bounds("cheat-sheet-user-tab-15").unwrap();
    assert!(last.right() <= paste.left(), "{last:?} {paste:?}");
    assert!(last.size.width >= px(34. / scale), "{last:?}");
}

#[test]
fn a_cut_off_sheet_tab_shows_its_whole_name_in_a_tooltip() {
    let mut app = TestAppContext::single();
    let sheets = (1..=8)
        .map(|n| UserSheetEntry {
            name: format!("붙여넣기 {n:02}"),
            path: format!("{n}.png").into(),
        })
        .collect();
    let (_, mut cx) = open_with_user_sheets(&mut app, Game::Poe1, SheetTab::Betrayal, sheets);
    let tab = cx.debug_bounds("cheat-sheet-user-tab-6").unwrap().center();
    cx.simulate_mouse_move(tab, None, Modifiers::default());
    cx.run_until_parked_with_frame();
    cx.advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheatsheet-tooltip:붙여넣기 07").is_some());
}

#[test]
fn user_sheet_scan_filters_entries_and_sorts_before_truncating() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert!(scan_user_sheets(&dir.join("missing")).is_empty());
    for name in [
        "Alpha.PNG",
        "Alpha.jpg",
        "Beta.JpEg",
        "ignored.webp",
        "ignored.txt",
    ] {
        fs::write(dir.join(name), []).unwrap();
    }
    fs::create_dir(dir.join("folder.png")).unwrap();
    fs::write(dir.join("folder.png/nested.jpg"), []).unwrap();
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    for (name, size) in [
        ("00-too-large.png", MAX_BYTES + 1),
        ("Gamma.png", MAX_BYTES),
    ] {
        fs::File::create(dir.join(name))
            .unwrap()
            .set_len(size)
            .unwrap();
    }
    let names = || {
        scan_user_sheets(dir)
            .into_iter()
            .map(|sheet| sheet.path.file_name().unwrap().to_os_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(),
        ["Alpha.PNG", "Alpha.jpg", "Beta.JpEg", "Gamma.png"]
    );
    for index in (0..20).rev() {
        fs::write(dir.join(format!("sheet-{index:02}.jpeg")), []).unwrap();
    }
    let files = names();
    assert_eq!(files.len(), 16);
    for (index, file) in files[4..].iter().enumerate() {
        assert_eq!(file, format!("sheet-{index:02}.jpeg").as_str());
    }
}

#[cfg(windows)]
#[test]
fn user_sheet_scan_rejects_windows_file_symlinks() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("target.png");
    fs::write(&target, []).unwrap();
    let link = temp.path().join("link.png");
    if let Err(error) = std::os::windows::fs::symlink_file(&target, &link) {
        if error.raw_os_error() == Some(1314)
            || error.kind() == std::io::ErrorKind::PermissionDenied
        {
            eprintln!("Windows 심볼릭 링크 생성 권한 부족으로 검사 건너뜀");
            return;
        }
        panic!("심볼릭 링크 생성 실패: {error}");
    }
    let sheets = scan_user_sheets(temp.path());
    assert_eq!(sheets.len(), 1);
    assert_eq!(sheets[0].path, target);
}

#[test]
fn user_tabs_decode_images_and_keep_the_last_builtin_tab() {
    let temp = tempfile::Builder::new()
        .prefix("private-sheet-path-")
        .tempdir()
        .unwrap();
    for (filename, width, height) in [
        ("a.png", 2000, 500),
        ("b.jpg", 80, 40),
        ("wide.png", 4097, 1),
    ] {
        image::RgbImage::from_pixel(width, height, image::Rgb([18, 36, 72]))
            .save(temp.path().join(filename))
            .unwrap();
    }
    fs::write(temp.path().join("broken.png"), b"corrupt").unwrap();
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open_with_user_sheets(
        &mut app,
        Game::Poe1,
        SheetTab::VendorRecipes,
        scan_user_sheets(temp.path()),
    );
    let click = |cx: &mut VisualTestContext, selector| {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked_with_frame();
    };
    click(cx, "cheat-sheet-tab-배신");
    click(cx, "cheat-sheet-user-tab-0");
    let png = cx.debug_bounds("cheatsheet-user-image").unwrap().size;
    assert!(png.width > px(600.) && png.width < px(760.));
    assert!(
        (f32::from(png.height - png.width / 4.)).abs() <= 1.,
        "{png:?}"
    );
    assert!(cx.debug_bounds("cheatsheet-legend").is_none());
    assert!(cx.debug_bounds("cheatsheet-filter-high").is_none());
    click(cx, "cheat-sheet-user-tab-1");
    let jpeg = cx.debug_bounds("cheatsheet-user-image").unwrap().size;
    let scale = cx.update(|window, _| window.scale_factor());
    assert_eq!(jpeg, size(px(80. / scale), px(40. / scale)));
    for selector in ["cheat-sheet-user-tab-2", "cheat-sheet-user-tab-3"] {
        click(cx, selector);
        assert!(cx.debug_bounds("cheatsheet-user-error").is_some());
        assert!(cx.debug_bounds("사용자 시트 이미지 해석 실패").is_some());
        assert!(cx.debug_bounds("cheatsheet-user-image").is_none());
    }
    assert_eq!(cx.read(|cx| view.read(cx).active_tab()), SheetTab::Betrayal);
    click(cx, "cheat-sheet-tab-배신");
    assert!(cx.debug_bounds("cheatsheet-legend").is_some());
}

#[test]
fn rapid_user_tab_switch_keeps_the_last_image_and_reselection_refreshes_changed_files() {
    let temp = tempfile::tempdir().unwrap();
    let a_path = temp.path().join("a.png");
    let b_path = temp.path().join("b.png");
    image::RgbImage::from_pixel(24, 16, image::Rgb([18, 36, 72]))
        .save(&a_path)
        .unwrap();
    image::RgbImage::from_pixel(80, 40, image::Rgb([18, 36, 72]))
        .save(&b_path)
        .unwrap();
    let mut app = TestAppContext::single();
    let (_, ref mut cx) = open_with_user_sheets(
        &mut app,
        Game::Poe1,
        SheetTab::VendorRecipes,
        scan_user_sheets(temp.path()),
    );
    let a = cx.debug_bounds("cheat-sheet-user-tab-0").unwrap().center();
    let b = cx.debug_bounds("cheat-sheet-user-tab-1").unwrap().center();
    let modifiers = Modifiers::default();
    let scale = cx.update(|window, _| window.scale_factor());
    let image_size =
        |cx: &mut VisualTestContext| cx.debug_bounds("cheatsheet-user-image").unwrap().size;

    cx.simulate_click(a, modifiers);
    cx.simulate_click(b, modifiers);
    cx.run_until_parked_with_frame();
    let original = size(px(80. / scale), px(40. / scale));
    assert_eq!(image_size(cx), original);

    cx.simulate_click(a, modifiers);
    cx.run_until_parked_with_frame();
    assert_eq!(image_size(cx), size(px(24. / scale), px(16. / scale)));

    let metadata = fs::metadata(&b_path).unwrap();
    let original_len = metadata.len();
    fs::write(&b_path, vec![0; original_len as usize]).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&b_path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(metadata.modified().unwrap()))
        .unwrap();
    cx.simulate_click(b, modifiers);
    cx.run_until_parked_with_frame();
    assert_eq!(image_size(cx), original);

    image::RgbImage::from_pixel(160, 96, image::Rgb([72, 36, 18]))
        .save(&b_path)
        .unwrap();
    assert_ne!(fs::metadata(&b_path).unwrap().len(), original_len);
    cx.simulate_click(a, modifiers);
    cx.run_until_parked_with_frame();
    cx.simulate_click(b, modifiers);
    cx.run_until_parked_with_frame();
    assert_eq!(image_size(cx), size(px(160. / scale), px(96. / scale)));
}

#[test]
fn clicks_all_four_tabs_and_displays_the_selected_sheet() {
    let mut app = TestAppContext::single();
    let (view, mut cx) = open(&mut app, Game::Poe1, SheetTab::HeistExpedition);
    let mut previous = "cheat-sheet-row-투젠";
    assert_eq!(
        cx.read(|cx| view.read(cx).active_tab()),
        SheetTab::HeistExpedition
    );
    assert!(cx.debug_bounds(previous).is_some());

    for (tab, button, row) in [
        (
            SheetTab::Betrayal,
            "cheat-sheet-tab-배신",
            "cheat-sheet-row-그라비시우스",
        ),
        (
            SheetTab::Incursion,
            "cheat-sheet-tab-침공",
            "cheat-sheet-row-타락의 현장",
        ),
        (
            SheetTab::VendorRecipes,
            "cheat-sheet-tab-상인 레시피",
            "cheat-sheet-row-카오스 세트",
        ),
        (
            SheetTab::HeistExpedition,
            "cheat-sheet-tab-강탈 / 탐험",
            "cheat-sheet-row-투젠",
        ),
    ] {
        let center = cx.debug_bounds(button).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert_eq!(cx.read(|cx| view.read(cx).active_tab()), tab);
        assert!(cx.debug_bounds(previous).is_none(), "{previous}");
        let bounds = cx.debug_bounds(row).unwrap();
        assert!(bounds.size.height > px(0.) && bounds.bottom() <= px(540.));
        previous = row;
    }
}

#[test]
fn scrollbar_track_clicks_scroll_and_switching_tabs_resets_to_top() {
    let mut app = TestAppContext::single();
    let (_, ref mut cx) = open(&mut app, Game::Poe1, SheetTab::VendorRecipes);
    cx.simulate_resize(size(px(760.), px(320.)));
    cx.run_until_parked_with_frame();
    let click = |cx: &mut VisualTestContext, selector| {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked_with_frame();
    };
    let first_recipe = "cheat-sheet-row-카오스 세트";
    let recipe_top = cx.debug_bounds(first_recipe).unwrap().origin.y;
    click(cx, "cheat-sheet-tab-배신");

    let first_member = "cheat-sheet-row-그라비시우스";
    let member_top = cx.debug_bounds(first_member).unwrap().origin.y;
    let track = cx.debug_bounds("cheatsheet-scrollbar").unwrap();
    let down = point(track.center().x, track.bottom() - px(1.));
    let up = point(track.center().x, track.top() + px(1.));
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(down, MouseButton::Right, modifiers);
    cx.simulate_mouse_up(down, MouseButton::Right, modifiers);
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(first_member).unwrap().origin.y, member_top);

    cx.simulate_click(down, modifiers);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(first_member).unwrap().origin.y < member_top);
    cx.simulate_click(up, modifiers);
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(first_member).unwrap().origin.y, member_top);

    cx.simulate_click(down, modifiers);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(first_member).unwrap().origin.y < member_top);
    click(cx, "cheat-sheet-tab-상인 레시피");
    assert_eq!(cx.debug_bounds(first_recipe).unwrap().origin.y, recipe_top);
}

#[test]
fn toggling_filters_resets_scroll_to_top() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    cx.simulate_resize(size(px(760.), px(320.)));
    cx.run_until_parked_with_frame();
    let click = |cx: &mut VisualTestContext, selector| {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked_with_frame();
    };
    let first_member = "cheat-sheet-row-그라비시우스";
    let top = cx.debug_bounds(first_member).unwrap().origin.y;

    for filter in [
        "cheatsheet-filter-high",
        "cheatsheet-filter-high",
        "cheatsheet-filter-0",
        "cheatsheet-filter-all",
    ] {
        let track = cx.debug_bounds("cheatsheet-scrollbar").unwrap();
        cx.simulate_click(
            point(track.center().x, track.bottom() - px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked_with_frame();
        assert!(
            cx.debug_bounds(first_member).unwrap().origin.y < top,
            "{filter}"
        );
        click(&mut cx, filter);
        assert_eq!(
            cx.debug_bounds(first_member).unwrap().origin.y,
            top,
            "{filter}"
        );
    }
}

#[test]
fn close_button_emits_close() {
    let mut app = TestAppContext::single();
    let (view, mut cx) = open(&mut app, Game::Poe1, SheetTab::VendorRecipes);
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &CheatSheetEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });
    let center = cx.debug_bounds("cheat-sheet-close").unwrap().center();
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
    assert!(events.borrow().is_empty());
    cx.simulate_click(center, modifiers);
    assert_eq!(*events.borrow(), [CheatSheetEvent::Close]);
}

#[test]
fn recommendation_and_quick_filter_chips_filter_rows() {
    let mut app = TestAppContext::single();
    let (_, ref mut cx) = open(&mut app, Game::Poe1, SheetTab::HeistExpedition);
    let click = |cx: &mut VisualTestContext, selector| {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked_with_frame();
    };
    let recommended_expedition = "cheat-sheet-row-투젠";
    let regular_expedition = "cheat-sheet-row-그위넨";
    let recommended_heist = "cheat-sheet-row-카르스트";
    assert!(cx.debug_bounds(regular_expedition).is_some());

    click(cx, "cheatsheet-filter-high");
    assert!(cx.debug_bounds(regular_expedition).is_none());
    assert!(cx.debug_bounds(recommended_expedition).is_some());
    assert!(cx.debug_bounds(recommended_heist).is_some());

    click(cx, "cheatsheet-filter-1");
    assert!(cx.debug_bounds(recommended_expedition).is_none());
    assert!(cx.debug_bounds(recommended_heist).is_some());

    click(cx, "cheatsheet-filter-all");
    assert!(cx.debug_bounds(recommended_expedition).is_some());
    assert!(cx.debug_bounds(regular_expedition).is_none());

    click(cx, "cheatsheet-filter-high");
    assert!(cx.debug_bounds(regular_expedition).is_some());
    click(cx, "cheatsheet-filter-1");
    click(cx, "cheat-sheet-tab-배신");
    assert!(cx.debug_bounds("cheat-sheet-row-그라비시우스").is_some());
}

#[test]
fn chaos_trial_warnings_are_important_without_being_recommended() {
    let mut app = TestAppContext::single();
    let (_, ref mut cx) = open(&mut app, Game::Poe2, SheetTab::AscendancyTrials);
    click_left(cx, "cheatsheet-filter-1");
    assert!(cx.debug_bounds("cheat-sheet-row-명예 회복 금지").is_none());
    click_left(cx, "cheatsheet-filter-high");
    assert!(
        cx.debug_bounds("cheatsheet-rank-shape-추적하는 그림자-위험-star")
            .is_some()
    );
    assert!(
        cx.debug_bounds("cheatsheet-rank-shape-석화 석상과 누적 피해-위험-star")
            .is_some()
    );
    assert!(cx.debug_bounds("cheatsheet-legend-중요:star").is_some());
    assert!(cx.debug_bounds("cheatsheet-filter:중요 항목만").is_some());

    let (_, mut cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    assert!(cx.debug_bounds("cheatsheet-legend-1순위:star").is_some());
    assert!(cx.debug_bounds("cheatsheet-filter:추천만").is_some());
}

#[test]
fn game_switch_falls_back_and_poe2_slot_filters_hide_unrelated_rows() {
    let mut app = TestAppContext::single();
    let (view, mut cx) = open(&mut app, Game::Poe2, SheetTab::HeistExpedition);
    assert_eq!(
        cx.read(|cx| view.read(cx).active_tab()),
        SheetTab::SocketAugments
    );
    assert!(cx.debug_bounds("cheat-sheet-tab-강탈 / 탐험").is_none());
    let boots = cx.debug_bounds("cheatsheet-filter-5").unwrap().center();
    cx.simulate_click(boots, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("cheat-sheet-row-에스타준티의 요양의 영혼 핵")
            .is_some()
    );
    assert!(cx.debug_bounds("cheat-sheet-row-멧돼지 우상").is_none());

    for (selector, tab) in [
        ("cheat-sheet-tab-전직 시련", SheetTab::AscendancyTrials),
        (
            "cheat-sheet-tab-캠페인 선택 보상",
            SheetTab::CampaignRewards,
        ),
    ] {
        let tab_button = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(tab_button, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| view.read(cx).active_tab()), tab);
    }
}

#[test]
fn betrayal_division_focus_hides_other_columns_and_resets_on_all() {
    let mut app = TestAppContext::single();
    let (_, ref mut cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    let click = |cx: &mut VisualTestContext, selector| {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked_with_frame();
    };
    let research = "cheatsheet-column-연구";
    let transport = "cheatsheet-column-수송";
    let member = "cheat-sheet-row-그라비시우스";
    let width = cx.debug_bounds(research).unwrap().size.width;
    click(cx, "cheatsheet-filter-2");
    assert!(cx.debug_bounds(transport).is_none());
    assert!(
        cx.debug_bounds("cheatsheet-cell-그라비시우스-수송")
            .is_none()
    );
    assert!(
        cx.debug_bounds("cheatsheet-cell-그라비시우스-연구")
            .is_some()
    );
    assert!(cx.debug_bounds(research).unwrap().size.width > width);
    assert!(cx.debug_bounds(member).is_some());
    click(cx, "cheatsheet-filter-high");
    assert!(cx.debug_bounds(member).is_none());
    assert!(cx.debug_bounds("cheat-sheet-row-아이슬링").is_some());
    click(cx, "cheatsheet-filter-all");
    assert!(cx.debug_bounds(transport).is_some());
    assert_eq!(cx.debug_bounds(research).unwrap().size.width, width);
    assert!(cx.debug_bounds(member).is_some());
}

#[test]
fn socket_focus_shows_only_matching_effects_and_recovers_from_empty_recommendations() {
    let mut app = TestAppContext::single();
    let (_, ref mut cx) = open(&mut app, Game::Poe2, SheetTab::SocketAugments);
    let click = |cx: &mut VisualTestContext, selector| {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked_with_frame();
    };
    let weapon = "cheatsheet-cell-철 룬-무도 무기";
    let armour = "cheatsheet-cell-철 룬-방어구";
    let body_rune = "cheat-sheet-row-육신 룬";
    let hint = "추천 항목이 없습니다. ‘추천만’을 끄세요.";
    cx.simulate_resize(size(px(440.), px(540.)));
    cx.run_until_parked_with_frame();
    let last_chip = cx.debug_bounds("cheatsheet-filter-8").unwrap();
    assert!(last_chip.right() <= px(440.));
    assert!(last_chip.bottom() <= cx.debug_bounds(weapon).unwrap().top());
    click(cx, "cheatsheet-filter-0");
    assert!(cx.debug_bounds(weapon).is_some());
    assert!(cx.debug_bounds(armour).is_none());
    assert!(cx.debug_bounds(body_rune).is_some());
    click(cx, "cheatsheet-filter-high");
    assert!(cx.debug_bounds(body_rune).is_none());
    click(cx, "cheatsheet-filter-5");
    assert!(cx.debug_bounds(hint).is_some());
    click(cx, "cheatsheet-filter-high");
    assert!(cx.debug_bounds(hint).is_none());
    assert!(
        cx.debug_bounds("cheatsheet-cell-에스타준티의 요양의 영혼 핵-장화")
            .is_some()
    );
    click(cx, "cheatsheet-filter-7");
    assert!(
        cx.debug_bounds("cheatsheet-cell-철 룬-마법봉, 지팡이")
            .is_some()
    );
    assert!(cx.debug_bounds(weapon).is_none());
    click(cx, "cheatsheet-filter-all");
    assert!(cx.debug_bounds(armour).is_some());
    assert!(cx.debug_bounds(weapon).is_some());
}

#[test]
fn betrayal_columns_align_and_legend_stays_below_the_table() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    let header = cx.debug_bounds("cheatsheet-matrix-header").unwrap();
    let legend = cx.debug_bounds("cheatsheet-legend").unwrap();
    let mut left = header.left();
    for selector in [
        "cheatsheet-column-수송",
        "cheatsheet-column-방어",
        "cheatsheet-column-연구",
        "cheatsheet-column-개입",
    ] {
        let bounds = cx.debug_bounds(selector).unwrap();
        assert!(bounds.left() > left);
        left = bounds.left();
    }
    assert!(legend.top() > header.bottom());
    assert!(cx.debug_bounds("cheatsheet-data-3.30").is_some());
}

#[test]
fn pasted_images_get_the_next_free_name_and_never_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("cheatsheets");
    let pixel = |a| [10, 20, 30, a].repeat(6);
    let first = save_user_sheet(&dir, 3, 2, pixel(255)).unwrap();
    assert_eq!(first, dir.join("붙여넣기 01.png"));
    let saved = image::open(&first).unwrap().to_rgba8();
    assert_eq!((saved.width(), saved.height()), (3, 2));
    assert!(saved.pixels().all(|p| p.0 == [10, 20, 30, 255]));

    fs::write(dir.join("붙여넣기 02.jpg"), b"x").unwrap();
    let third = save_user_sheet(&dir, 3, 2, pixel(128)).unwrap();
    assert_eq!(third, dir.join("붙여넣기 03.png"));
    let saved = image::open(&third).unwrap().to_rgba8();
    assert!(saved.pixels().all(|p| p.0 == [10, 20, 30, 128]));
}

#[test]
fn sheet_save_error_hides_os_details() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("private-dir-xyz");
    fs::write(&file, []).unwrap();
    let message = save_user_sheet(&file, 1, 1, vec![0; 4]).unwrap_err();
    assert_eq!(
        message,
        "그림을 저장하지 못했습니다. 이미지 폴더의 쓰기 권한과 여유 공간을 확인하세요"
    );
}

#[test]
fn pasting_rejects_bad_sizes_and_a_full_folder() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let error = save_user_sheet(dir, 4097, 1, vec![0; 4097 * 4]).unwrap_err();
    assert!(error.contains("4097×1"), "{error}");
    assert!(save_user_sheet(dir, 2, 2, vec![0; 4]).is_err());
    assert!(save_user_sheet(dir, 0, 0, Vec::new()).is_err());
    assert!(fs::read_dir(dir).unwrap().next().is_none());

    for index in 0..MAX_USER_SHEETS {
        image::RgbImage::new(1, 1)
            .save(dir.join(format!("{index:02}.png")))
            .unwrap();
    }
    let error = save_user_sheet(dir, 1, 1, vec![1, 2, 3, 255]).unwrap_err();
    assert!(error.contains("16개"), "{error}");
    assert_eq!(fs::read_dir(dir).unwrap().count(), MAX_USER_SHEETS);
}

#[test]
fn digits_pick_user_images_and_tab_wheel_steps_through_all_tabs() {
    let temp = tempfile::tempdir().unwrap();
    for name in ["a.png", "b.png"] {
        image::RgbImage::from_pixel(40, 20, image::Rgb([1, 2, 3]))
            .save(temp.path().join(name))
            .unwrap();
    }
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open_with_user_sheets(
        &mut app,
        Game::Poe2,
        SheetTab::for_game(Game::Poe2)[0],
        scan_user_sheets(temp.path()),
    );
    let shown = |cx: &mut VisualTestContext, file: &str| {
        let selector: &str = format!("cheatsheet-user-file:{file}").leak();
        cx.debug_bounds(selector).is_some() && cx.debug_bounds("cheatsheet-user-image").is_some()
    };
    cx.update(|_, app| view.update(app, |view, cx| view.select_user_digit(1, cx)));
    cx.run_until_parked_with_frame();
    assert!(shown(cx, "b.png"));
    assert!(cx.debug_bounds("cheatsheet-user-hint").is_some());
    cx.update(|_, app| view.update(app, |view, cx| view.select_user_digit(5, cx)));
    cx.run_until_parked_with_frame();
    assert!(shown(cx, "b.png"));

    let wheel = |cx: &mut VisualTestContext, delta| {
        let position = cx.debug_bounds("cheat-sheet-user-tab-0").unwrap().center();
        cx.simulate_event(ScrollEvent {
            position,
            delta,
            ..Default::default()
        });
        cx.run_until_parked_with_frame();
    };
    let lines = |y| ScrollDelta::Lines(point(0., y));
    wheel(cx, lines(-3.));
    assert!(shown(cx, "b.png"));
    wheel(cx, ScrollDelta::Pixels(point(px(80.), px(0.))));
    assert!(shown(cx, "b.png"));
    wheel(cx, ScrollDelta::Pixels(point(px(0.), px(20.))));
    assert!(shown(cx, "b.png"));
    wheel(cx, ScrollDelta::Pixels(point(px(0.), px(20.))));
    assert!(shown(cx, "a.png"));
    wheel(cx, ScrollDelta::Pages(point(0., -3.)));
    assert!(shown(cx, "b.png"));
    wheel(cx, lines(3.));
    assert!(shown(cx, "a.png"));
    wheel(cx, lines(0.4));
    assert!(shown(cx, "a.png"));
    wheel(cx, lines(0.6));
    assert!(cx.debug_bounds("cheatsheet-user-image").is_none());
    assert!(cx.debug_bounds("cheatsheet-legend").is_some());
    let last_builtin = *SheetTab::for_game(Game::Poe2).last().unwrap();
    assert_eq!(cx.read(|cx| view.read(cx).active_tab()), last_builtin);
}

fn open_with_clipboard(
    app: &mut TestAppContext,
    dir: std::path::PathBuf,
    read: ClipboardReader,
) -> (Entity<CheatSheetView>, VisualTestContext) {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let (view, cx) = app.add_window_view(|_, _| {
        CheatSheetView::new(Game::Poe1, SheetTab::Betrayal)
            .with_game_in_front(|_| true)
            .with_user_dir(dir)
            .with_clipboard(read)
    });
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked_with_frame();
    (view, cx)
}

fn click_paste(cx: &mut VisualTestContext) {
    let center = cx.debug_bounds("cheat-sheet-paste").unwrap().center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked_with_frame();
}

#[test]
fn paste_button_saves_the_clipboard_picture_and_opens_its_tab() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    assert!(cx.debug_bounds("cheat-sheet-paste").is_none());

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("cheatsheets");
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open_with_clipboard(&mut app, dir.clone(), || {
        Ok(Some(ClipboardImage {
            width: 40,
            height: 20,
            rgba: [200, 100, 50, 255].repeat(800),
        }))
    });
    click_paste(cx);
    let saved = scan_user_sheets(&dir);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].path, dir.join("붙여넣기 01.png"));
    assert!(cx.debug_bounds("cheat-sheet-user-tab-0").is_some());
    assert!(
        cx.debug_bounds("cheatsheet-user-file:붙여넣기 01.png")
            .is_some()
    );
    assert!(cx.debug_bounds("cheatsheet-user-image").is_some());
    assert!(cx.read(|cx| view.read(cx).paste_error().is_none()));
    click_paste(cx);
    assert_eq!(scan_user_sheets(&dir).len(), 2);
    assert!(
        cx.debug_bounds("cheatsheet-user-file:붙여넣기 02.png")
            .is_some()
    );
}

#[test]
fn paste_without_a_picture_or_clipboard_reports_inline_and_saves_nothing() {
    for (read, expected) in [
        ((|| Ok(None)) as ClipboardReader, NO_CLIPBOARD_IMAGE),
        (
            || Err("클립보드를 열 수 없습니다".to_owned()),
            "클립보드를 열 수 없습니다",
        ),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("cheatsheets");
        let mut app = TestAppContext::single();
        let (view, mut cx) = open_with_clipboard(&mut app, dir.clone(), read);
        click_paste(&mut cx);
        let message = cx.debug_bounds("overlay-message").unwrap();
        let mut left = message.left();
        for key in [
            "keycap:Win+Shift+S:Win",
            "keycap:Win+Shift+S:Shift",
            "keycap:Win+Shift+S:S",
        ] {
            let cap = cx.debug_bounds(key);
            if expected == NO_CLIPBOARD_IMAGE {
                let cap = cap.unwrap_or_else(|| panic!("화면 캡처 키캡 {key}"));
                assert!(cap.left() >= left && cap.right() <= message.right());
                assert!(cap.top() >= message.top() && cap.bottom() <= message.bottom());
                left = cap.right();
            } else {
                assert!(cap.is_none());
            }
        }
        assert_eq!(
            cx.read(|cx| view.read(cx).paste_error().map(str::to_owned)),
            Some(expected.to_owned())
        );
        assert!(scan_user_sheets(&dir).is_empty());
        let tab = cx.debug_bounds("cheat-sheet-tab-침공").unwrap().center();
        cx.simulate_click(tab, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("overlay-message").is_none());
    }
}

fn open_ranked(
    app: &mut TestAppContext,
    ranks: Option<RewardRanks>,
) -> (Entity<CheatSheetView>, VisualTestContext) {
    open_sheet_view(
        app,
        CheatSheetView::new(Game::Poe1, SheetTab::Betrayal)
            .with_betrayal_ranks(ranks)
            .with_game_in_front(|_| true),
    )
}

fn open_sheet_view(
    app: &mut TestAppContext,
    view: CheatSheetView,
) -> (Entity<CheatSheetView>, VisualTestContext) {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let (view, cx) = app.add_window_view(|_, _| view);
    cx.simulate_resize(size(px(760.), px(540.)));
    cx.run_until_parked_with_frame();
    (view, cx)
}

fn hold_left(cx: &mut VisualTestContext, selector: &'static str, ms: u64) {
    let center = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.advance_clock(std::time::Duration::from_millis(ms));
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

#[test]
fn betrayal_cells_show_the_character_ranking_instead_of_the_built_in_marks() {
    let mut app = TestAppContext::single();
    let ranks = RewardRanks::from([
        ("Aisling/intervention".into(), RewardRank::Third),
        ("Tora/research".into(), RewardRank::Second),
        ("Hillock/intervention".into(), RewardRank::Avoid),
    ]);
    let (view, mut cx) = open_ranked(&mut app, Some(ranks));
    assert!(cx.debug_bounds("cheatsheet-rank-아이슬링-개입-3").is_some());
    assert!(
        cx.debug_bounds("cheatsheet-rank-shape-아이슬링-개입-circle")
            .is_some()
    );
    assert!(cx.debug_bounds("cheatsheet-rank-토라-연구-2").is_some());
    assert!(
        cx.debug_bounds("cheatsheet-rank-shape-토라-연구-diamond")
            .is_some()
    );
    assert!(cx.debug_bounds("cheatsheet-rank-힐록-개입-4").is_some());
    assert!(
        cx.debug_bounds("cheatsheet-rank-shape-힐록-개입-avoid")
            .is_some()
    );
    assert!(
        cx.debug_bounds("cheatsheet-rank-그라비시우스-수송-1")
            .is_none()
    );
    assert!(cx.debug_bounds("cheatsheet-rank-hint").is_some());
    assert!(cx.debug_bounds("cheatsheet-legend-1순위:star").is_some());
    assert!(cx.debug_bounds("cheatsheet-legend-2순위:diamond").is_some());
    assert!(cx.debug_bounds("cheatsheet-legend-3순위:circle").is_some());
    assert!(cx.debug_bounds("cheatsheet-legend-기피:avoid").is_some());
    assert!(cx.debug_bounds("cheatsheet-legend-4순위:avoid").is_none());

    let high = cx.debug_bounds("cheatsheet-filter-high").unwrap().center();
    cx.simulate_click(high, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheat-sheet-row-그라비시우스").is_none());
    assert!(
        cx.debug_bounds("cheat-sheet-row-힐록").is_none(),
        "기피(4)만 있는 행은 추천만 필터에서 빠져야 합니다"
    );
    assert!(cx.debug_bounds("cheat-sheet-row-아이슬링").is_some());

    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &CheatSheetEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });
    hold_left(&mut cx, "cheatsheet-rank-reset", 500);
    assert_eq!(
        *events.borrow(),
        [CheatSheetEvent::ResetRanks { revision: 0 }]
    );

    cx.update(|_, app| view.update(app, |view, cx| view.set_betrayal_ranks(None, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheatsheet-rank-reset").is_none());
    assert!(
        cx.debug_bounds("cheatsheet-rank-그라비시우스-수송-1")
            .is_some()
    );
    assert!(
        cx.debug_bounds("cheatsheet-rank-shape-그라비시우스-수송-star")
            .is_some()
    );
    assert!(
        cx.debug_bounds("cheatsheet-rank-그라비시우스-개입-4")
            .is_some()
    );
}

// The hover half (`CheatSheetEvent::Hover`) needs `Window::is_window_hovered`, which the GPUI
// test platform always reports as false, so only the click half is checked here.
#[test]
fn right_clicking_a_betrayal_reward_clears_its_rank() {
    let mut app = TestAppContext::single();
    let (view, mut cx) = open_ranked(&mut app, None);
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &CheatSheetEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });
    let gravicius_transport = RankCell { row: 0, col: 0 };
    assert_eq!(
        gravicius_transport.key().as_deref(),
        Some("Gravicius/transportation")
    );
    let cell = cx
        .debug_bounds("cheatsheet-cell-그라비시우스-수송")
        .unwrap()
        .center();
    cx.simulate_mouse_down(cell, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(cell, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        *events.borrow(),
        [CheatSheetEvent::ClearRank {
            cell: gravicius_transport,
            revision: 0
        }]
    );
}

#[test]
fn a_reward_hidden_by_its_rank_being_cleared_stops_taking_the_rank_keys() {
    let mut app = TestAppContext::single();
    let tora_research = RankCell { row: 2, col: 2 };
    let ranks = RewardRanks::from([("Tora/research".into(), RewardRank::First)]);
    let (view, mut cx) = open_ranked(&mut app, Some(ranks));
    let high = cx.debug_bounds("cheatsheet-filter-high").unwrap().center();
    cx.simulate_click(high, Modifiers::default());
    cx.run_until_parked_with_frame();
    let cell = cx
        .debug_bounds("cheatsheet-cell-토라-연구")
        .unwrap()
        .center();
    cx.simulate_mouse_move(cell, None, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_eq!(
        view.read_with(&cx, |view, _| view.rank_target()),
        Some(tora_research)
    );

    cx.update(|_, app| {
        view.update(app, |view, cx| {
            view.set_betrayal_ranks(Some(RewardRanks::new()), cx);
        })
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("cheat-sheet-row-토라").is_none());
    assert_eq!(view.read_with(&cx, |view, _| view.rank_target()), None);
}

fn betrayal_chips(count: usize) -> Vec<PresetChip> {
    (0..count)
        .map(|index| PresetChip {
            id: if index == 0 {
                "default".into()
            } else {
                format!("p{index}")
            },
            name: format!("이름 {index}"),
            active: index == 0,
        })
        .collect()
}

fn open_with_presets(
    app: &mut TestAppContext,
    game: Game,
    tab: SheetTab,
    presets: Vec<PresetChip>,
) -> (Entity<CheatSheetView>, VisualTestContext) {
    open_sheet_view(
        app,
        CheatSheetView::new(game, tab)
            .with_presets(presets, 0)
            .with_game_in_front(|_| true),
    )
}

#[test]
fn betrayal_resets_distinguish_a_preset_switch_and_return() {
    let mut app = TestAppContext::single();
    let ranks = RewardRanks::from([("Gravicius/transportation".into(), RewardRank::Third)]);
    let view = CheatSheetView::new(Game::Poe1, SheetTab::Betrayal)
        .with_game_in_front(|_| true)
        .with_presets(betrayal_chips(2), 0)
        .with_betrayal_ranks(Some(ranks));
    let (view, mut cx) = open_sheet_view(&mut app, view);
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &CheatSheetEvent, _| {
            received.borrow_mut().push(event.clone());
        })
    });
    for (revision, active) in [(0, 0), (1, 1), (2, 0)] {
        if revision != 0 {
            let mut chips = betrayal_chips(2);
            for (index, chip) in chips.iter_mut().enumerate() {
                chip.active = index == active;
            }
            cx.update(|_, app| {
                view.update(app, |view, cx| {
                    assert!(view.set_betrayal_presets(chips, revision));
                    cx.notify();
                })
            });
            cx.run_until_parked_with_frame();
        }
        let cell = cx
            .debug_bounds("cheatsheet-cell-그라비시우스-수송")
            .unwrap()
            .center();
        cx.simulate_mouse_down(cell, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(cell, MouseButton::Right, Modifiers::default());
        hold_left(&mut cx, "cheatsheet-rank-reset", 500);
        assert_eq!(
            events.take(),
            [
                CheatSheetEvent::ClearRank {
                    cell: RankCell { row: 0, col: 0 },
                    revision
                },
                CheatSheetEvent::ResetRanks { revision },
            ]
        );
    }
}

#[test]
fn betrayal_preset_chips_show_only_on_the_poe1_betrayal_tab_with_two_or_more_presets() {
    let mut app = TestAppContext::single();
    for (game, tab, count, shown) in [
        (Game::Poe1, SheetTab::Betrayal, 0, false),
        (Game::Poe1, SheetTab::Betrayal, 1, false),
        (Game::Poe1, SheetTab::Betrayal, 2, true),
        (Game::Poe1, SheetTab::Incursion, 3, false),
        (Game::Poe2, SheetTab::for_game(Game::Poe2)[0], 3, false),
    ] {
        let (_, mut cx) = open_with_presets(&mut app, game, tab, betrayal_chips(count));
        assert_eq!(
            cx.debug_bounds("betrayal-preset-default").is_some(),
            shown,
            "{game:?} {tab:?} {count}"
        );
    }
}

#[test]
fn clicking_a_betrayal_preset_chip_selects_only_an_inactive_one_with_the_left_button() {
    let mut app = TestAppContext::single();
    let (view, mut cx) =
        open_with_presets(&mut app, Game::Poe1, SheetTab::Betrayal, betrayal_chips(3));
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &CheatSheetEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });
    let active = cx.debug_bounds("betrayal-preset-default").unwrap().center();
    cx.simulate_click(active, Modifiers::default());
    let other = cx.debug_bounds("betrayal-preset-p2").unwrap().center();
    cx.simulate_mouse_down(other, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(other, MouseButton::Right, Modifiers::default());
    assert!(events.borrow().is_empty());
    cx.simulate_click(other, Modifiers::default());
    assert_eq!(
        *events.borrow(),
        [CheatSheetEvent::SelectPreset("p2".into())]
    );
}

fn click_left(cx: &mut VisualTestContext, selector: &'static str) {
    let center = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked_with_frame();
}

#[test]
fn clicking_the_search_field_takes_keys_until_enter_and_filters_rows() {
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&events);
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &CheatSheetEvent, _| {
            if let CheatSheetEvent::TextKeys(id) = event {
                seen.borrow_mut().push(*id);
            }
        })
    });
    let press = |cx: &mut VisualTestContext, id, key| {
        view.update(cx, |view, cx| view.type_key(id, key, cx));
        cx.run_until_parked_with_frame();
    };
    let other = "cheat-sheet-row-토라";
    assert!(cx.debug_bounds(other).is_some());

    click_left(cx, "cheatsheet-search");
    let id = view.read_with(cx, |view, _| view.typing()).unwrap();
    assert!(cx.debug_bounds("cheatsheet-search-caret").is_some());
    for key in "rfq".chars() {
        press(cx, id, TextKey::Char(key));
    }
    assert!(cx.debug_bounds("cheatsheet-search-text:ㄱㄹㅂ").is_some());
    assert!(cx.debug_bounds("cheat-sheet-row-그라비시우스").is_some());
    assert!(cx.debug_bounds(other).is_none());

    press(cx, id, TextKey::Enter);
    assert_eq!(*events.borrow(), [Some(id), None]);
    assert!(cx.debug_bounds("cheatsheet-search-caret").is_none());
    // 끝난 입력에 늦게 온 글쇠는 버리고 찾은 결과는 남긴다.
    press(cx, id, TextKey::Char('z'));
    assert!(cx.debug_bounds("cheatsheet-search-text:ㄱㄹㅂ").is_some());

    click_left(cx, "cheatsheet-search-clear");
    assert!(cx.debug_bounds(other).is_some());
}

#[test]
fn cheatsheet_search_stops_when_the_tree_or_quick_note_takes_keys() {
    use exile_core::input::Mode;
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    for (mode, note) in [
        (Some(Mode::Tree), false),
        (Some(Mode::Wheel), false),
        (None, false),
        (Some(Mode::Default), true),
    ] {
        view.update(cx, |view, cx| {
            view.set_search_input(Some(Mode::Default), false, cx)
        });
        cx.run_until_parked_with_frame();
        click_left(cx, "cheatsheet-search");
        let id = view.read_with(cx, |view, _| view.typing()).unwrap();
        view.update(cx, |view, cx| view.set_search_input(mode, note, cx));
        cx.run_until_parked_with_frame();
        assert_eq!(view.read_with(cx, |view, _| view.typing()), None);
        click_left(cx, "cheatsheet-search");
        view.update(cx, |view, cx| view.type_key(id, TextKey::Char('e'), cx));
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("cheatsheet-search-caret").is_none());
        assert!(cx.debug_bounds("cheatsheet-search-clear").is_none());
        assert!(cx.debug_bounds("cheatsheet-search-unavailable").is_some());
    }
}

#[test]
fn switching_tabs_ends_typing_and_clears_the_search() {
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(&mut app, Game::Poe1, SheetTab::Betrayal);
    click_left(cx, "cheatsheet-search");
    view.update(cx, |view, cx| {
        let id = view.typing().unwrap();
        view.type_key(id, TextKey::Char('z'), cx);
    });
    cx.run_until_parked_with_frame();
    click_left(cx, "cheat-sheet-tab-침공");
    assert_eq!(view.read_with(cx, |view, _| view.typing()), None);
    assert!(cx.debug_bounds("cheatsheet-search-clear").is_none());
}

#[test]
fn betrayal_reset_requires_hold_and_filters_use_joined_group_with_info_icon() {
    let mut app = TestAppContext::single();
    let ranks = RewardRanks::from([("Gravicius/transportation".into(), RewardRank::First)]);
    let (view, ref mut cx) = open_ranked(&mut app, Some(ranks));

    assert!(
        cx.debug_bounds("cheatsheet-filter-group").is_some(),
        "전체~개입 필터는 하나의 묶음이어야 합니다"
    );
    let group = cx.debug_bounds("cheatsheet-filter-group").unwrap();
    let high = cx.debug_bounds("cheatsheet-filter-high").unwrap();
    assert!(!group.intersects(&high));
    let info = cx
        .debug_bounds("cheatsheet-info")
        .expect("긴 안내 문구는 검색칸 옆 정보 아이콘 툴팁으로 옮겨야 합니다");
    let search = cx.debug_bounds("cheatsheet-search").unwrap();
    assert!((info.center().y - search.center().y).abs() <= px(4.));

    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &CheatSheetEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });
    let reset = cx.debug_bounds("cheatsheet-rank-reset").unwrap().center();
    cx.simulate_click(reset, Modifiers::default());
    cx.run_until_parked();
    assert!(
        events.borrow().is_empty(),
        "기본값으로 복원은 한 번 클릭으로 실행되면 안 됩니다"
    );
    hold_left(cx, "cheatsheet-rank-reset", 499);
    assert!(
        events.borrow().is_empty(),
        "0.5초 미만 길게 누르기는 실행되면 안 됩니다"
    );
    hold_left(cx, "cheatsheet-rank-reset", 500);
    assert_eq!(
        *events.borrow(),
        [CheatSheetEvent::ResetRanks { revision: 0 }]
    );
}

#[test]
fn betrayal_reset_hold_checks_game_in_front_instead_of_window_activation() {
    use std::cell::Cell;

    let mut app = TestAppContext::single();
    let in_front = Rc::new(Cell::new(false));
    let check = Rc::clone(&in_front);
    let ranks = RewardRanks::from([("Gravicius/transportation".into(), RewardRank::First)]);
    let view = CheatSheetView::new(Game::Poe1, SheetTab::Betrayal)
        .with_betrayal_ranks(Some(ranks))
        .with_game_in_front(move |_| check.get());
    let (view, ref mut cx) = open_sheet_view(&mut app, view);

    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &CheatSheetEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });

    // 게임이 뒤에 있으면 500ms 길게 눌러도 실행되지 않는다.
    hold_left(cx, "cheatsheet-rank-reset", 500);
    assert!(events.borrow().is_empty());

    // 누르는 도중 게임이 뒤로 가면 취소된다.
    in_front.set(true);
    let center = cx.debug_bounds("cheatsheet-rank-reset").unwrap().center();
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.advance_clock(std::time::Duration::from_millis(500));
    in_front.set(false);
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(events.borrow().is_empty());

    // 오버레이 창이 비활성 상태여도 게임이 앞에 있으면 500ms 길게 누르기가 확정된다.
    in_front.set(true);
    hold_left(cx, "cheatsheet-rank-reset", 500);
    assert_eq!(
        *events.borrow(),
        [CheatSheetEvent::ResetRanks { revision: 0 }]
    );
}

#[test]
fn clearing_a_built_in_avoid_cell_removes_its_rank_mark() {
    let mut app = TestAppContext::single();
    let (view, mut cx) = open_ranked(&mut app, None);
    assert!(
        cx.debug_bounds("cheatsheet-rank-그라비시우스-개입-4")
            .is_some()
    );
    let mut ranks = exile_core::cheatsheets::default_reward_ranks();
    ranks.remove("Gravicius/intervention");
    cx.update(|_, app| view.update(app, |view, cx| view.set_betrayal_ranks(Some(ranks), cx)));
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds("cheatsheet-rank-그라비시우스-개입-4")
            .is_none()
    );
}

#[test]
fn retry_reads_only_the_selected_user_picture_after_a_repair() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("배신 보상.png");
    fs::write(&path, b"corrupt").unwrap();
    let mut app = TestAppContext::single();
    let (_, mut cx) = open_with_user_sheets(
        &mut app,
        Game::Poe1,
        SheetTab::VendorRecipes,
        scan_user_sheets(dir.path()),
    );
    for trigger in ["cheatsheet-user-retry", "cheat-sheet-user-tab-0"] {
        let tab = cx.debug_bounds("cheat-sheet-user-tab-0").unwrap().center();
        cx.simulate_click(tab, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("cheatsheet-user-error").is_some());
        image::RgbImage::new(80, 40).save(&path).unwrap();
        let pos = cx.debug_bounds(trigger).expect(trigger).center();
        cx.simulate_click(pos, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("cheatsheet-user-image").is_some());
        assert!(cx.debug_bounds("cheatsheet-user-error").is_none());
        fs::write(&path, b"broken again").unwrap();
        let first = cx.debug_bounds("cheat-sheet-tab-배신").unwrap().center();
        cx.simulate_click(first, Modifiers::default());
        cx.run_until_parked_with_frame();
    }
}
