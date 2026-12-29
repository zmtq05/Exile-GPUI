use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use exile_app::{
    session::{CopyNoticeAction, NoticeAction, NoticeLevel, UiNotice},
    ui::toast::{ChoiceClick, MeasuredSize, NoticeQueue, NoticeView, PublishedNotice},
};
use exile_core::geometry::{PhysicalPoint, PhysicalRect};
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};

fn notice(key: &str, level: NoticeLevel) -> UiNotice {
    UiNotice::new(key, "알림", level)
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysicalRect {
    PhysicalRect {
        x,
        y,
        width,
        height,
    }
}

fn client() -> PhysicalRect {
    rect(-1100, 100, 800, 600)
}

#[test]
fn notice_ttl_starts_when_first_visible() {
    let mut queue = NoticeQueue::default();
    let start = Instant::now();
    let success = queue.push(notice("success", NoticeLevel::Success), None);
    let info = queue.push(notice("info", NoticeLevel::Info), None);
    let warning = queue.push(notice("warning", NoticeLevel::Warning), None);
    let error = queue.push(notice("error", NoticeLevel::Error), None);
    let shown = start + Duration::from_secs(30);

    queue.expire(shown);
    for id in [success, info, warning, error] {
        assert!(queue.get(id).is_some());
    }

    for id in [success, info, warning, error] {
        queue.first_shown(id, shown);
    }
    queue.first_shown(error, shown + Duration::from_secs(10));
    queue.expire(shown + Duration::from_millis(1999));
    assert!(queue.get(success).is_some());
    assert!(queue.get(info).is_some());

    queue.expire(shown + Duration::from_secs(2));
    assert!(queue.get(success).is_none());
    assert!(queue.get(info).is_none());
    queue.expire(shown + Duration::from_millis(3999));
    assert!(queue.get(warning).is_some());
    assert!(queue.get(error).is_some());
    queue.expire(shown + Duration::from_secs(4));
    assert!(queue.get(warning).is_none());
    assert!(queue.get(error).is_none());
}

#[test]
fn a_settings_shortcut_notice_leaves_by_itself_but_a_choice_waits() {
    let mut queue = NoticeQueue::default();
    let shown = Instant::now();
    let mut push = |key: &str, actions| {
        let mut notice = notice(key, NoticeLevel::Info);
        notice.actions = actions;
        let id = queue.push(notice, None);
        queue.first_shown(id, shown);
        id
    };
    let shortcut = push("shortcut", vec![NoticeAction::OpenRegexSettings]);
    let choice = push("choice", vec![NoticeAction::OpenSlotSelect]);
    queue.expire(shown + Duration::from_millis(5999));
    assert!(queue.get(shortcut).is_some());
    queue.expire(shown + Duration::from_secs(6));
    assert!(queue.get(shortcut).is_none());
    assert!(queue.get(choice).is_some());
}

#[test]
fn notices_with_a_detail_line_stay_longer() {
    let mut queue = NoticeQueue::default();
    let shown = Instant::now();
    let cases = [
        (NoticeLevel::Success, 6),
        (NoticeLevel::Info, 6),
        (NoticeLevel::Warning, 8),
        (NoticeLevel::Error, 8),
    ];
    let ids: Vec<_> = cases
        .iter()
        .enumerate()
        .map(|(idx, &(level, secs))| {
            let id = queue.push(
                notice(&format!("detail-{idx}"), level).with_detail("세부 안내"),
                None,
            );
            queue.first_shown(id, shown);
            (id, level, secs)
        })
        .collect();
    for &(id, level, secs) in &ids {
        queue.expire(shown + Duration::from_secs(secs) - Duration::from_millis(1));
        assert!(queue.get(id).is_some(), "{level:?} expired early");
    }
    queue.expire(shown + Duration::from_secs(6));
    assert!(queue.get(ids[0].0).is_none());
    assert!(queue.get(ids[1].0).is_none());
    assert!(queue.get(ids[2].0).is_some());
    assert!(queue.get(ids[3].0).is_some());
    queue.expire(shown + Duration::from_secs(8));
    assert!(queue.get(ids[2].0).is_none());
    assert!(queue.get(ids[3].0).is_none());
}

#[test]
fn same_key_replaces_without_extending_other_notice() {
    let mut queue = NoticeQueue::default();
    let now = Instant::now();
    let cursor = Some(PhysicalPoint { x: -860, y: 360 });
    let other = queue.push(notice("other", NoticeLevel::Info), cursor);
    let old = queue.push(notice("repeated", NoticeLevel::Info), cursor);
    queue.first_shown(other, now);
    queue.first_shown(old, now);

    let replaced = queue.push(notice("repeated", NoticeLevel::Info), cursor);
    queue.first_shown(replaced, now + Duration::from_secs(1));
    assert!(queue.get(old).is_none());
    let mut rects = Vec::new();
    queue.layout(client(), 14, |_| Some((180, 24)), &mut rects);
    assert_eq!(rects.len(), 2);
    assert_eq!(rects[0], (other, rect(-860, 328, 180, 24)));
    assert_eq!(rects[1].0, replaced);
    assert!(rects[1].1.y + 24 <= rects[0].1.y);

    queue.expire(now + Duration::from_secs(2));
    assert!(queue.get(other).is_none());
    assert!(queue.get(replaced).is_some());
    queue.expire(now + Duration::from_secs(3));
    assert!(queue.get(replaced).is_none());
}

#[test]
fn short_notices_stay_inside_the_client_at_the_captured_cursor() {
    for (cursor, measured_size, expected) in [
        (
            PhysicalPoint { x: -950, y: 325 },
            (180, 24),
            rect(-950, 293, 180, 24),
        ),
        (
            PhysicalPoint { x: -320, y: 102 },
            (800, 48),
            rect(-780, 100, 480, 48),
        ),
        (
            PhysicalPoint { x: -1500, y: 800 },
            (180, 24),
            rect(-1100, 676, 180, 24),
        ),
        (
            PhysicalPoint { x: -950, y: 325 },
            (180, 900),
            rect(-950, 100, 180, 600),
        ),
    ] {
        let mut queue = NoticeQueue::default();
        let id = queue.push(notice("info", NoticeLevel::Info), Some(cursor));
        let mut rects = Vec::new();
        queue.layout(client(), 14, |_| Some(measured_size), &mut rects);
        assert_eq!(rects, [(id, expected)]);
    }
    let mut queue = NoticeQueue::default();
    let id = queue.push(
        notice("wide", NoticeLevel::Info),
        Some(PhysicalPoint { x: -1100, y: 200 }),
    );
    let mut rects = Vec::new();
    queue.layout(client(), 21, |_| Some((800, 48)), &mut rects);
    assert_eq!(rects[0].0, id);
    assert_eq!(rects[0].1.width, 720);
}

#[test]
fn short_stack_moves_inside_the_top_edge_without_overlapping() {
    let mut queue = NoticeQueue::default();
    let cursor = Some(PhysicalPoint { x: -960, y: 110 });
    let oldest = queue.push(notice("first", NoticeLevel::Info), cursor);
    let newest = queue.push(notice("second", NoticeLevel::Info), cursor);
    let mut rects = Vec::new();
    queue.layout(client(), 14, |_| Some((100, 20)), &mut rects);
    assert_eq!(rects[0].0, oldest);
    assert_eq!(rects[1], (newest, rect(-960, 100, 100, 20)));
    assert!(rects[0].1.y >= 128);
}

#[test]
fn top_center_notices_ignore_the_cursor_and_leave_the_cursor_stack_alone() {
    let mut queue = NoticeQueue::default();
    let cursor = Some(PhysicalPoint { x: -860, y: 360 });
    let top = queue.push(notice("top", NoticeLevel::Success).at_top_center(), cursor);
    let plain = queue.push(notice("plain", NoticeLevel::Info), cursor);
    let mut rects = Vec::new();
    queue.layout(client(), 14, |_| Some((300, 56)), &mut rects);
    rects.sort_by_key(|&(_, rect)| rect.y);
    assert_eq!(
        rects,
        [
            (top, rect(-850, 202, 300, 56)),
            (plain, rect(-860, 296, 300, 56)),
        ]
    );

    let mut alone = NoticeQueue::default();
    let id = alone.push(notice("top", NoticeLevel::Success).at_top_center(), None);
    alone.layout(rect(0, 0, 240, 50), 14, |_| Some((300, 56)), &mut rects);
    assert_eq!(rects, [(id, rect(0, 0, 240, 50))]);
}

#[test]
fn top_center_notices_move_below_the_notices_they_would_cover() {
    let mut queue = NoticeQueue::default();
    let top = queue.push(notice("top", NoticeLevel::Success).at_top_center(), None);
    let plain = queue.push(
        notice("plain", NoticeLevel::Error),
        Some(PhysicalPoint { x: -850, y: 266 }),
    );
    let mut rects = Vec::new();
    queue.layout(client(), 14, |_| Some((300, 56)), &mut rects);
    assert_eq!(
        rects,
        [
            (plain, rect(-850, 202, 300, 56)),
            (top, rect(-850, 266, 300, 56)),
        ]
    );

    // 좁은 화면에서 자리가 없으면 다른 알림이 사라진 뒤에 뜬다.
    let small = rect(0, 0, 300, 100);
    queue.layout(small, 14, |_| Some((300, 56)), &mut rects);
    assert_eq!(rects.iter().map(|&(id, _)| id).collect::<Vec<_>>(), [plain]);
    let now = Instant::now();
    queue.first_shown(plain, now);
    queue.expire(now + Duration::from_secs(4));
    queue.layout(small, 14, |_| Some((300, 56)), &mut rects);
    assert_eq!(rects, [(top, rect(0, 17, 300, 56))]);
}

fn reset_choice(act: u8) -> NoticeAction {
    NoticeAction::GuideCopy(CopyNoticeAction::ResetCopy {
        act,
        user_hash: [act; 32],
    })
}

fn choice(act: u8) -> UiNotice {
    UiNotice {
        key: format!("stale-copy-{act}"),
        text: "가이드 사본".into(),
        detail: None,
        detail_key_len: 0,
        level: NoticeLevel::Info,
        actions: vec![
            reset_choice(act),
            NoticeAction::GuideCopy(CopyNoticeAction::KeepCopy { act }),
        ],
        top_center: false,
        large: false,
        hold_secs: None,
    }
}

#[test]
fn choices_stack_at_twenty_two_percent_and_remain_until_selected() {
    for action in [
        reset_choice(3),
        NoticeAction::GuideCopy(CopyNoticeAction::KeepCopy { act: 3 }),
    ] {
        let mut queue = NoticeQueue::default();
        let first = queue.push(choice(3), Some(PhysicalPoint { x: -860, y: 360 }));
        let second = queue.push(choice(4), None);
        let now = Instant::now();
        queue.first_shown(first, now);
        queue.first_shown(second, now);
        queue.expire(now + Duration::from_secs(30));

        let mut rects = Vec::new();
        queue.layout(
            client(),
            14,
            |id| Some((300, if id == first { 80 } else { 55 })),
            &mut rects,
        );
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0], (first, rect(-600, 232, 300, 80)));
        assert_eq!(rects[1], (second, rect(-600, 320, 300, 55)));

        assert_eq!(queue.choose(second, action), None);
        assert_eq!(queue.choose(first, action), Some(action));
        assert_eq!(queue.choose(first, action), None);
        queue.layout(client(), 14, |_| Some((300, 55)), &mut rects);
        assert_eq!(rects, [(second, rect(-600, 232, 300, 55))]);
    }
}

#[test]
fn oversized_first_choice_moves_up_and_releases_the_next_choice() {
    let mut queue = NoticeQueue::default();
    let first = queue.push(choice(1), None);
    let second = queue.push(choice(2), None);
    let mut rects = Vec::new();
    for (id, act) in [(first, 1), (second, 2)] {
        queue.layout(rect(0, 0, 240, 120), 14, |_| Some((240, 300)), &mut rects);
        assert_eq!(rects, [(id, rect(0, 0, 240, 120))]);
        let action = NoticeAction::GuideCopy(CopyNoticeAction::KeepCopy { act });
        assert_eq!(queue.choose(id, action), Some(action));
    }
}

type Clicks = Rc<RefCell<Vec<NoticeAction>>>;

fn open_notice(
    app: &mut TestAppContext,
    notice: &UiNotice,
    width: u32,
) -> (VisualTestContext, MeasuredSize, Clicks) {
    app.update(|cx| {
        cx.set_global(exile_app::ui::theme::Theme::new(
            "Malgun Gothic".into(),
            &Default::default(),
        ))
    });
    let mut queue = NoticeQueue::default();
    let id = queue.push(notice.clone(), None);
    let clicks: Clicks = Rc::default();
    let sink = Rc::clone(&clicks);
    let on_choice = (!notice.actions.is_empty())
        .then(|| Rc::new(move |click: ChoiceClick| sink.borrow_mut().push(click.action())) as _);
    let measured = Rc::new(Cell::new(None));
    let size = Rc::clone(&measured);
    let (_, cx) =
        app.add_window_view(|_, _| NoticeView::new(id, notice, on_choice, (width, 120), size));
    cx.run_until_parked_with_frame();
    (cx, measured, clicks)
}

const CHOICE_BUTTONS: [&str; 2] = ["notice-button:유지", "notice-button:기본으로"];

fn render_notice(notice: &UiNotice, width: u32) -> ((u32, u32), Clicks) {
    let mut app = TestAppContext::single();
    let (mut cx, measured, clicks) = open_notice(&mut app, notice, width);
    for (clicks_before, selector) in CHOICE_BUTTONS.into_iter().enumerate() {
        match cx.debug_bounds(selector) {
            Some(bounds) => {
                assert!(!notice.actions.is_empty());
                let center = bounds.center();
                let modifiers = Modifiers::default();
                cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
                cx.simulate_mouse_down(center, MouseButton::Right, modifiers);
                cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
                cx.simulate_mouse_up(center, MouseButton::Left, modifiers);
                assert_eq!(clicks.borrow().len(), clicks_before, "{selector}");
                cx.simulate_click(center, modifiers);
            }
            None => assert!(notice.actions.is_empty()),
        }
    }
    (measured.get().expect("measured notice"), clicks)
}

#[test]
fn align_toast_fits_short_actions_inline_and_stacks_when_narrow() {
    let item = choice(3);
    for width in [432, 180] {
        let mut app = TestAppContext::single();
        let (mut cx, measured, clicks) = open_notice(&mut app, &item, width);
        cx.simulate_scale_factor_change(1.);
        cx.run_until_parked_with_frame();
        let (actual_width, height) = measured.get().unwrap();
        let icon = cx.debug_bounds("notice-icon:info").unwrap();
        let title = cx.debug_bounds("notice-text").unwrap();
        let [last, first] = CHOICE_BUTTONS.map(|name| cx.debug_bounds(name).unwrap());
        assert!(actual_width <= width && last.right() <= px(actual_width as f32 - 12.));
        assert_eq!(last.left() - first.right(), px(8.));
        if width == 432 {
            assert_eq!(height, 48);
            assert!(actual_width < width);
            assert_eq!(icon.left(), px(15.));
            assert_eq!(title.left() - icon.right(), px(8.));
            assert_eq!(first.left() - title.right(), px(14.));
            assert!((title.center().y - first.center().y).abs() <= px(1.));
        } else {
            assert!(first.top() >= title.bottom());
        }
        cx.simulate_click(last.center(), Modifiers::default());
        assert_eq!(*clicks.borrow(), [item.actions[1]]);
    }
}

#[test]
fn choice_scrolls_its_explanation_while_the_actions_stay_visible() {
    let mut long = choice(3);
    long.text = format!("{}마지막 안내", "긴 안내\n".repeat(15));
    let mut app = TestAppContext::single();
    let (mut cx, _, clicks) = open_notice(&mut app, &long, 300);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(300.), px(120.)));
    cx.run_until_parked_with_frame();

    let body = cx.debug_bounds("notice-body").unwrap();
    let text = cx.debug_bounds("notice-text").unwrap();
    assert!(text.bottom() > body.bottom());
    let actions = CHOICE_BUTTONS.map(|selector| cx.debug_bounds(selector).unwrap());
    for button in actions {
        assert!(button.top() >= body.bottom() && button.bottom() <= px(120.));
    }
    let track = cx.debug_bounds("notice-scrollbar").unwrap();
    assert_eq!(track.top(), body.top());
    assert_eq!(track.bottom(), body.bottom());
    cx.simulate_click(
        point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_frame();
    let scrolled = cx.debug_bounds("notice-text").unwrap();
    assert!(scrolled.top() < text.top() && scrolled.bottom() <= body.bottom() + px(0.01));
    assert_eq!(
        CHOICE_BUTTONS.map(|selector| cx.debug_bounds(selector).unwrap()),
        actions
    );

    cx.simulate_click(
        point(track.center().x, track.top() + px(1.)),
        Modifiers::default(),
    );
    cx.run_frame();
    assert_eq!(cx.debug_bounds("notice-text"), Some(text));
    assert_eq!(
        CHOICE_BUTTONS.map(|selector| cx.debug_bounds(selector).unwrap()),
        actions
    );
    assert!(clicks.borrow().is_empty());
    cx.simulate_click(actions[0].center(), Modifiers::default());
    assert_eq!(
        *clicks.borrow(),
        [NoticeAction::GuideCopy(CopyNoticeAction::KeepCopy {
            act: 3
        })]
    );
}

#[test]
fn rendered_notice_reports_its_wrapped_physical_size() {
    let short = notice("short", NoticeLevel::Info);
    let ((width, height), clicks) = render_notice(&short, 480);
    assert!((1..480).contains(&width) && height > 0);
    assert!(clicks.borrow().is_empty());

    let long = UiNotice::new("long", "긴 알림 ".repeat(80), NoticeLevel::Error);
    let ((wrapped_width, wrapped_height), _) = render_notice(&long, 480);
    assert_eq!(wrapped_width, 480);
    assert!(wrapped_height > height);
}

#[test]
fn toast_uses_pill_only_for_single_line_notices() {
    let mut card = notice("shortcut", NoticeLevel::Info).banner(7);
    card.actions.push(NoticeAction::OpenRegexSettings);
    for (item, radius) in [
        (notice("short", NoticeLevel::Success), 18.),
        (
            UiNotice::new("break", "첫 줄\n다음 줄", NoticeLevel::Info),
            12.,
        ),
        (
            UiNotice::new("long", "긴 알림 ".repeat(12), NoticeLevel::Info),
            12.,
        ),
        (notice("banner", NoticeLevel::Warning).banner(7), 12.),
        (card, 12.),
    ] {
        let mut app = TestAppContext::single();
        let (mut cx, measured, _) = open_notice(&mut app, &item, 240);
        cx.simulate_scale_factor_change(1.);
        cx.run_until_parked_with_frame();
        let (width, height) = measured.get().unwrap();
        let corner = cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .find(|q| q.bounds.size.width.0 == width as f32 && q.border_color.a > 0.)
                .unwrap()
                .corner_radii
                .top_left
                .0
        });
        assert_eq!(corner, radius, "{}", item.key);
        match item.key.as_str() {
            "short" => assert_eq!(height, 36),
            "long" | "break" => {
                assert!(cx.debug_bounds("notice-text").unwrap().size.height > px(19.))
            }
            "shortcut" => assert!(cx.debug_bounds("notice-body").is_some()),
            "banner" => assert!(height > 36),
            _ => unreachable!(),
        }
    }
}

#[test]
fn passive_notice_keeps_detail_without_life_bar() {
    let notice = notice("guide", NoticeLevel::Info).with_detail("1막 | 현재 해안지대");
    let mut app = TestAppContext::single();
    let (mut cx, _, _) = open_notice(&mut app, &notice, 440);
    let title = cx.debug_bounds("notice-text").unwrap();
    let detail = cx
        .debug_bounds("notice-detail:1막 | 현재 해안지대")
        .unwrap();
    assert!(detail.top() >= title.bottom());
    assert!(
        CHOICE_BUTTONS
            .into_iter()
            .all(|selector| cx.debug_bounds(selector).is_none())
    );
    assert!(cx.debug_bounds("notice-life").is_none());
    assert_eq!(
        cx.update(|window, cx| window.run_next_frame_callbacks(cx)),
        0
    );
}

#[test]
fn rendered_labels_trigger_their_own_actions() {
    let (_, clicks) = render_notice(&choice(3), 300);
    assert_eq!(
        *clicks.borrow(),
        [
            NoticeAction::GuideCopy(CopyNoticeAction::KeepCopy { act: 3 }),
            reset_choice(3)
        ]
    );
    let mut long = choice(3);
    long.text = "긴 안내\n".repeat(100);
    let ((_, height), clicks) = render_notice(&long, 300);
    assert!(height <= 120);
    assert_eq!(clicks.borrow().len(), 2);
}

fn current(notices: Vec<UiNotice>) -> Vec<PublishedNotice> {
    notices
        .into_iter()
        .map(|notice| PublishedNotice::new(notice, None))
        .collect()
}

#[test]
fn recheck_before_the_file_operation_finishes_does_not_restore_the_choice() {
    let mut queue = NoticeQueue::default();
    let copy = CopyNoticeAction::KeepCopy { act: 3 };
    let keep = NoticeAction::GuideCopy(copy);
    let id = queue.push(choice(3), None);
    assert_eq!(queue.choose(id, keep), Some(keep));

    queue.reconcile_copies(current(vec![choice(3)]), None);
    assert!(queue.keys().is_empty());

    queue.reconcile_copies(current(vec![choice(3)]), Some(copy));
    assert_eq!(queue.keys(), ["stale-copy-3"]);
}

#[test]
fn resolved_copy_choices_are_removed_and_unrelated_notices_stay() {
    let mut queue = NoticeQueue::default();
    queue.push(choice(3), None);
    queue.push(choice(4), None);
    queue.push(notice("save-error", NoticeLevel::Error), None);
    let mut ready = notice("datapack-update", NoticeLevel::Info);
    ready.actions = vec![NoticeAction::RestartToUpdate, NoticeAction::DismissUpdate];
    let update = queue.push(ready, None);

    queue.reconcile_copies(current(vec![choice(4)]), None);
    assert_eq!(
        queue.keys(),
        ["stale-copy-4", "save-error", "datapack-update"]
    );
    assert_eq!(
        queue.choose(update, NoticeAction::RestartToUpdate),
        Some(NoticeAction::RestartToUpdate)
    );
}

#[test]
fn file_diagnostic_is_shown_once_per_appearance() {
    let mut queue = NoticeQueue::default();
    let diagnostic = || notice("copies-diagnostic", NoticeLevel::Error);
    let shown = Instant::now();

    queue.reconcile_copies(current(vec![diagnostic()]), None);
    queue.first_shown(queue.find("copies-diagnostic").unwrap(), shown);
    assert_eq!(queue.keys(), ["copies-diagnostic"]);
    queue.expire(shown + Duration::from_secs(4));
    assert!(queue.keys().is_empty());

    queue.reconcile_copies(current(vec![diagnostic()]), None);
    assert!(queue.keys().is_empty(), "same diagnostic must not reappear");

    queue.reconcile_copies(current(vec![]), None);
    queue.reconcile_copies(current(vec![diagnostic()]), None);
    assert_eq!(queue.keys(), ["copies-diagnostic"]);
}

#[test]
fn toast_renders_level_icons_without_rail_or_life_bar() {
    let cases = [
        (NoticeLevel::Success, "notice-icon:success"),
        (NoticeLevel::Info, "notice-icon:info"),
        (NoticeLevel::Warning, "notice-icon:warning"),
        (NoticeLevel::Error, "notice-icon:error"),
    ];
    for interactive in [false, true] {
        for (level, icon_selector) in cases {
            let mut item = notice("level-check", level);
            if interactive {
                item.actions = vec![
                    NoticeAction::OpenSlotSelect,
                    NoticeAction::DismissMissingPob,
                ];
            }
            let mut app = TestAppContext::single();
            let (mut cx, _, _) = open_notice(&mut app, &item, 360);
            cx.simulate_scale_factor_change(1.);
            cx.run_until_parked_with_frame();

            let icon_bounds = cx
                .debug_bounds(icon_selector)
                .unwrap_or_else(|| panic!("missing {icon_selector} (interactive={interactive})"));
            assert!(
                icon_bounds.size.width > px(0.) && icon_bounds.size.height > px(0.),
                "{icon_selector} must have visible size"
            );

            assert!(cx.debug_bounds("notice-rail").is_none());
            assert!(cx.debug_bounds("notice-life").is_none());
        }
    }
}

#[test]
fn align_toast_dismiss_and_close_buttons_use_quiet_style() {
    let cases = [
        (
            NoticeAction::RestartToUpdate,
            "notice-button:지금 재시작",
            NoticeAction::DismissUpdate,
            "notice-button:나중에",
        ),
        (
            NoticeAction::OpenSlotSelect,
            "notice-button:슬롯 선택",
            NoticeAction::DismissMissingPob,
            "notice-button:닫기",
        ),
        (
            NoticeAction::ResetBrokenGuide,
            "notice-button:기본 가이드로 되돌리기",
            NoticeAction::DismissGuideError,
            "notice-button:닫기",
        ),
    ];
    for (normal_action, normal_selector, quiet_action, quiet_selector) in cases {
        let mut item = notice("buttons", NoticeLevel::Error);
        item.actions = vec![normal_action, quiet_action];
        let mut app = TestAppContext::single();
        let (ref mut cx, _, _) = open_notice(&mut app, &item, 360);
        cx.simulate_scale_factor_change(1.);
        cx.run_until_parked_with_frame();

        let has_border = |cx: &mut VisualTestContext, selector: &'static str| {
            let bounds = cx.debug_bounds(selector).expect(selector);
            cx.update(|window, _| {
                let bounds = bounds.scale(window.scale_factor());
                window.painted_quads().into_iter().any(|quad| {
                    quad.bounds == bounds
                        && quad.border_color.a > 0.
                        && quad.border_widths.top.0 == 1.
                })
            })
        };

        assert!(
            has_border(cx, normal_selector),
            "{normal_action:?} should be outlined (ButtonKind::Normal)"
        );
        assert!(
            !has_border(cx, quiet_selector),
            "{quiet_action:?} should not paint a border (ButtonKind::Quiet)"
        );
    }
}
