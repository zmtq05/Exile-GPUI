use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use exile_app::{
    session::{NoticeAction, NoticeLevel, UiNotice},
    ui::toast::{ChoiceClick, NoticeQueue, NoticeView, PublishedNotice},
};
use exile_core::geometry::{PhysicalPoint, PhysicalRect};
use gpui::{Modifiers, TestAppContext};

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
    let info = queue.push(notice("info", NoticeLevel::Info), None);
    let error = queue.push(notice("error", NoticeLevel::Error), None);
    let shown = start + Duration::from_secs(30);

    queue.expire(shown);
    assert!(queue.get(info).is_some());
    assert!(queue.get(error).is_some());

    queue.first_shown(info, shown);
    queue.first_shown(error, shown);
    queue.first_shown(error, shown + Duration::from_secs(10));
    queue.expire(shown + Duration::from_millis(1999));
    assert!(queue.get(info).is_some());

    queue.expire(shown + Duration::from_secs(2));
    assert!(queue.get(info).is_none());
    queue.expire(shown + Duration::from_millis(3999));
    assert!(queue.get(error).is_some());
    queue.expire(shown + Duration::from_secs(4));
    assert!(queue.get(error).is_none());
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
    queue.layout(client(), |_| Some((180, 24)), &mut rects);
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
    ] {
        let mut queue = NoticeQueue::default();
        let id = queue.push(notice("info", NoticeLevel::Info), Some(cursor));
        let mut rects = Vec::new();
        queue.layout(client(), |_| Some(measured_size), &mut rects);
        assert_eq!(rects, [(id, expected)]);
    }
}

#[test]
fn short_stack_moves_inside_the_top_edge_without_overlapping() {
    let mut queue = NoticeQueue::default();
    let cursor = Some(PhysicalPoint { x: -960, y: 110 });
    let oldest = queue.push(notice("first", NoticeLevel::Info), cursor);
    let newest = queue.push(notice("second", NoticeLevel::Info), cursor);
    let mut rects = Vec::new();
    queue.layout(client(), |_| Some((100, 20)), &mut rects);
    assert_eq!(rects[0].0, oldest);
    assert_eq!(rects[1], (newest, rect(-960, 100, 100, 20)));
    assert!(rects[0].1.y >= 128);
}

fn choice(act: u8) -> UiNotice {
    UiNotice {
        key: format!("stale-copy-{act}"),
        text: "가이드 사본".into(),
        level: NoticeLevel::Info,
        actions: vec![
            NoticeAction::ResetCopy { act },
            NoticeAction::KeepCopy { act },
        ],
    }
}

#[test]
fn choices_stack_at_twenty_two_percent_and_remain_until_selected() {
    for action in [
        NoticeAction::ResetCopy { act: 3 },
        NoticeAction::KeepCopy { act: 3 },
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
            |id| Some((300, if id == first { 80 } else { 55 })),
            &mut rects,
        );
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0], (first, rect(-600, 232, 300, 80)));
        assert_eq!(rects[1], (second, rect(-600, 320, 300, 55)));

        assert_eq!(queue.choose(second, action), None);
        assert_eq!(queue.choose(first, action), Some(action));
        assert_eq!(queue.choose(first, action), None);
        queue.layout(client(), |_| Some((300, 55)), &mut rects);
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
        queue.layout(rect(0, 0, 240, 120), |_| Some((240, 300)), &mut rects);
        assert_eq!(rects, [(id, rect(0, 0, 240, 120))]);
        let action = NoticeAction::KeepCopy { act };
        assert_eq!(queue.choose(id, action), Some(action));
    }
}

type Clicks = Rc<RefCell<Vec<NoticeAction>>>;

fn render_notice(notice: &UiNotice, width: u32) -> ((u32, u32), Clicks) {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(exile_app::ui::theme::Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
        })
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
    cx.run_until_parked();
    const RESET: &str = "notice-button:기본으로 되돌리기";
    const KEEP: &str = "notice-button:사본 유지";
    for selector in [KEEP, RESET] {
        match cx.debug_bounds(selector) {
            Some(bounds) => {
                assert!(!notice.actions.is_empty());
                cx.simulate_click(bounds.center(), Modifiers::default());
            }
            None => assert!(notice.actions.is_empty()),
        }
    }
    (measured.get().expect("measured notice"), clicks)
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
fn rendered_labels_trigger_their_own_actions() {
    let (_, clicks) = render_notice(&choice(3), 300);
    // The rendered "사본 유지" button was clicked first, then "기본으로 되돌리기".
    assert_eq!(
        *clicks.borrow(),
        [
            NoticeAction::KeepCopy { act: 3 },
            NoticeAction::ResetCopy { act: 3 }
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
    let keep = NoticeAction::KeepCopy { act: 3 };
    let id = queue.push(choice(3), None);
    assert_eq!(queue.choose(id, keep), Some(keep));

    queue.reconcile_copies(current(vec![choice(3)]), None);
    assert!(queue.keys().is_empty());

    // The operation failed: the copy is still stale, so the choice comes back.
    queue.reconcile_copies(current(vec![choice(3)]), Some(keep));
    assert_eq!(queue.keys(), ["stale-copy-3"]);
}

#[test]
fn resolved_copy_choices_are_removed_and_unrelated_notices_stay() {
    let mut queue = NoticeQueue::default();
    queue.push(choice(3), None);
    queue.push(choice(4), None);
    queue.push(notice("save-error", NoticeLevel::Error), None);

    queue.reconcile_copies(current(vec![choice(4)]), None);
    assert_eq!(queue.keys(), ["stale-copy-4", "save-error"]);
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
