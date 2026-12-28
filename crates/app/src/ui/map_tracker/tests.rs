use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use exile_core::map_tracker::ActiveMapSnapshot;
use gpui::{
    Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px, size,
};

use super::*;

fn open(
    app: &mut TestAppContext,
    snapshot: MapTrackerSnapshot,
) -> (gpui::Entity<MapTrackerView>, VisualTestContext) {
    app.update(|cx| {
        cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default()));
    });
    let (view, cx) = app.add_window_view(|_, cx| {
        MapTrackerView::observe_display(cx);
        MapTrackerView::new(snapshot).with_game_in_front(|_| true)
    });
    cx.simulate_resize(size(px(380.), px(460.)));
    cx.run_until_parked_with_frame();
    (view, cx)
}

#[test]
fn run_delta_distinguishes_faster_equal_and_slower_in_both_presets() {
    use exile_core::settings::{DisplaySettings, ThemePreset};

    for (theme_preset, faster, slower) in [
        (ThemePreset::Carbon, 0x5FD39A, 0xF2B84B),
        (ThemePreset::Obsidian, 0x83C98F, 0xF0B552),
    ] {
        let theme = Theme::new(
            theme::FONT_FAMILY.into(),
            &DisplaySettings {
                theme_preset,
                overlay_opacity: 100,
                ..Default::default()
            },
        )
        .for_overlay(OverlayKind::MapTracker);
        assert_eq!(delta_color(0, &theme), theme.colors.muted_text);
        assert_eq!(delta_color(-1, &theme), theme::color(faster));
        assert_eq!(delta_color(1, &theme), theme::color(slower));
    }
}

#[test]
fn published_notes_reach_the_open_tracker_and_cancel_a_hold() {
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(&mut app, MapTrackerSnapshot::default());
    press(cx, "map-tracker-reset", 0);
    assert!(cx.read(|cx| view.read(cx).hold.target().is_some()));
    let snapshot = Rc::new(MapTrackerSnapshot {
        notes: vec![MapNote::parse("fixture").unwrap()],
        ..Default::default()
    });
    cx.update(|_, cx| {
        cx.set_global(MapDisplay {
            enabled: true,
            notes_writable: true,
            snapshot: snapshot.clone(),
        })
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let view = view.read(cx);
        assert_eq!(view.snapshot().notes, snapshot.notes);
        assert!(view.hold.target().is_none());
    });
}

#[test]
fn layout_shift_tracker_window_keeps_its_screen_origin_as_history_height_changes() {
    let size = TrackerSize::default();
    let client = PhysicalRect {
        x: -1920,
        y: -300,
        width: 1920,
        height: 1080,
    };
    for font in [14, 21, 48] {
        let limits = panel_rect(client, font);
        for measured in [0, 260, 315, 440, 1400, 260] {
            size.height.set(measured);
            let rect = size.fitted_rect(limits);
            assert_eq!(
                (rect.x, rect.y, rect.width),
                (limits.x, limits.y, limits.width)
            );
            assert_eq!(
                rect.height,
                if measured == 0 {
                    limits.height
                } else {
                    measured.min(limits.height)
                }
            );
        }
    }
}

#[test]
fn tracker_size_requests_redraw_only_for_changed_limits() {
    let size = TrackerSize::default();
    let mut rect = PhysicalRect {
        x: 0,
        y: 0,
        width: 432,
        height: 460,
    };
    assert_eq!(size.limits.get(), None);
    for height in [460, 240, 460] {
        rect.height = height;
        assert!(size.resize(rect));
        assert_eq!(size.limits.get(), Some((432, height)));
        rect.x += 10;
        assert!(!size.resize(rect));
    }
    rect.width = 320;
    assert!(size.resize(rect));
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let center = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked_with_frame();
}

fn press(cx: &mut VisualTestContext, selector: &'static str, ms: u64) -> Point<Pixels> {
    let center = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.advance_clock(Duration::from_millis(ms));
    center
}

fn hold(cx: &mut VisualTestContext, selector: &'static str, ms: u64) {
    let center = press(cx, selector, ms);
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

fn events(
    view: &gpui::Entity<MapTrackerView>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<MapTrackerEvent>>> {
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    cx.update(|_, cx| {
        cx.subscribe(view, move |_, event: &MapTrackerEvent, _| {
            received.borrow_mut().push(event.clone());
        })
        .detach();
    });
    events
}

fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    mouse_click(cx, selector, MouseButton::Right, MouseButton::Right);
}

fn mouse_click(
    cx: &mut VisualTestContext,
    selector: &'static str,
    down: MouseButton,
    up: MouseButton,
) {
    let center = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_mouse_down(center, down, Modifiers::default());
    cx.simulate_mouse_up(center, up, Modifiers::default());
    cx.run_until_parked_with_frame();
}

fn completed_run() -> MapRunRecord {
    MapRunRecord {
        started_at: "2026-01-01T00:00:00Z".into(),
        area_id: "MapSyntheticSurvived".into(),
        name: "MapSyntheticSurvived".into(),
        level: 80,
        elapsed_secs: 60,
        deaths: 0,
        portals: 1,
        mechanics: Vec::new(),
        note: String::new(),
    }
}

#[test]
fn session_summary_contains_only_the_four_aggregate_metrics() {
    let mut snapshot = MapTrackerSnapshot {
        stats: MapSessionStats {
            completed_runs: 2,
            total_secs: 1800,
            avg_secs: 900,
            total_deaths: 3,
            total_portals: 4,
        },
        recent_runs: vec![completed_run()],
        ..Default::default()
    };
    assert_eq!(
        session_summary(&snapshot.stats),
        "완료 맵 2\n추적 시간 30:00\n속도 4맵/시간\n사망 3"
    );
    snapshot.stats.total_secs = 1_500;
    assert!(session_summary(&snapshot.stats).contains("속도 4.8맵/시간"));
    snapshot.stats.total_secs = 0;
    assert_eq!(
        session_summary(&snapshot.stats),
        "완료 맵 2\n추적 시간 0:00\n속도 —/시간\n사망 3"
    );
}

#[test]
fn hourly_stat_reads_maps_per_hour_and_a_dash_before_the_first_map() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            stats: MapSessionStats {
                completed_runs: 2,
                total_secs: 1800,
                avg_secs: 900,
                total_deaths: 0,
                total_portals: 2,
            },
            ..Default::default()
        },
    );
    assert!(cx.debug_bounds("시간당 4").is_some());

    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            stats: MapSessionStats {
                total_secs: 1800,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    assert!(cx.debug_bounds("시간당 —").is_some());
}

#[test]
fn stats_tab_shows_mechanic_averages_only_when_recent_runs_have_mechanics() {
    let mut app = TestAppContext::single();
    let (_, ref mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            recent_runs: vec![completed_run()],
            ..Default::default()
        },
    );
    click(cx, "map-tracker-tab-maps");
    assert!(cx.debug_bounds("map-tracker-mechanics").is_none());

    let mut app = TestAppContext::single();
    let with_mechanic = MapRunRecord {
        mechanics: vec![LeagueMechanic::Expedition],
        ..completed_run()
    };
    let (_, ref mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            recent_runs: vec![with_mechanic, completed_run()],
            ..Default::default()
        },
    );
    assert!(cx.debug_bounds("map-tracker-mechanics").is_none());
    click(cx, "map-tracker-tab-maps");
    assert!(cx.debug_bounds("map-tracker-mechanics").is_some());
    assert!(cx.debug_bounds("탐험 1회 | 평균 01:00").is_some());
}

fn current_map() -> ActiveMapSnapshot {
    ActiveMapSnapshot {
        generation: 1,
        area_id: "MapSyntheticSurvived".into(),
        name: "MapSyntheticSurvived".into(),
        level: 80,
        elapsed_secs: 20,
        deaths: 0,
        portals: 1,
        mechanics: Vec::new(),
        active: true,
    }
}

#[test]
fn current_map_shows_the_best_recent_time_on_the_same_map() {
    let current = current_map();
    let faster = MapRunRecord {
        elapsed_secs: 45,
        ..completed_run()
    };
    let other_map = MapRunRecord {
        area_id: "MapSyntheticOther".into(),
        elapsed_secs: 10,
        ..completed_run()
    };
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            current: Some(current.clone()),
            recent_runs: vec![completed_run(), faster, other_map],
            ..Default::default()
        },
    );
    assert!(
        cx.debug_bounds("map-tracker-current-best:45:false")
            .is_some()
    );

    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            current: Some(ActiveMapSnapshot {
                elapsed_secs: 61,
                ..current.clone()
            }),
            recent_runs: vec![completed_run()],
            ..Default::default()
        },
    );
    assert!(
        cx.debug_bounds("map-tracker-current-best:60:true")
            .is_some()
    );

    let mut app = TestAppContext::single();
    let (_, mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            current: Some(ActiveMapSnapshot {
                area_id: "MapSyntheticNew".into(),
                ..current
            }),
            recent_runs: vec![completed_run()],
            ..Default::default()
        },
    );
    assert!(
        cx.debug_bounds("map-tracker-current-best:60:false")
            .is_none()
    );
}

#[test]
fn copy_session_requires_a_left_click() {
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(&mut app, MapTrackerSnapshot::default());
    let events = events(&view, cx);
    let copy = "map-tracker-copy";
    right_click(cx, copy);
    mouse_click(cx, copy, MouseButton::Left, MouseButton::Right);
    mouse_click(cx, copy, MouseButton::Right, MouseButton::Left);
    assert!(events.borrow().is_empty());
    let before = exile_platform::clipboard::sequence();
    click(cx, copy);
    let after = exile_platform::clipboard::sequence();
    assert!(
        matches!(events.borrow().as_slice(), [MapTrackerEvent::CopySession(seq)] if seq.wrapping_sub(before) <= after.wrapping_sub(before))
    );
}

fn history_runs() -> Vec<MapRunRecord> {
    let noted = MapRunRecord {
        name: "견본 지도".into(),
        note: "견본 메모".into(),
        deaths: 1,
        ..completed_run()
    };
    vec![
        MapRunRecord {
            area_id: "MapSyntheticOther".into(),
            deaths: 2,
            ..noted.clone()
        },
        noted,
        MapRunRecord {
            deaths: 3,
            note: "　 \t".into(),
            ..completed_run()
        },
        MapRunRecord {
            note: "무사 통과".into(),
            ..completed_run()
        },
    ]
}

#[test]
fn history_filters_require_matching_area_id_nonblank_notes_and_deaths() {
    let runs = history_runs();
    let selected = |filters: HistoryFilters| {
        runs.iter()
            .filter(|run| filters.matches(run, Some("MapSyntheticSurvived")))
            .map(|run| run.deaths)
            .collect::<Vec<_>>()
    };
    let mut filters = HistoryFilters::default();
    assert_eq!(selected(filters), [2, 1, 3, 0]);
    filters.notes_only = true;
    assert_eq!(selected(filters), [2, 1, 0]);
    filters.same_map = true;
    assert_eq!(selected(filters), [1, 0]);
    filters.deaths_only = true;
    assert_eq!(selected(filters), [1]);
}

#[test]
fn history_chips_combine_follow_the_current_map_and_clear_together() {
    let mut app = TestAppContext::single();
    let mut snapshot = MapTrackerSnapshot {
        current: Some(current_map()),
        stats: MapSessionStats {
            completed_runs: 4,
            ..Default::default()
        },
        recent_runs: history_runs(),
        ..Default::default()
    };
    let (view, ref mut cx) = open(&mut app, snapshot.clone());
    let notes = "map-tracker-notes-only";
    let same = "map-tracker-same-map";
    right_click(cx, notes);
    assert!(cx.debug_bounds("최근 4/4").is_some());
    click(cx, notes);
    assert!(cx.debug_bounds("최근 3/4").is_some());
    click(cx, "map-tracker-deaths-only");
    assert!(cx.debug_bounds("최근 2/4").is_some());
    click(cx, same);
    assert!(cx.debug_bounds("최근 1/4").is_some());
    assert!(cx.debug_bounds("map-deaths:1").is_some());
    assert!(cx.debug_bounds("완료 4").is_some());

    let current = snapshot.current.as_mut().unwrap();
    current.area_id = "MapSyntheticOther".into();
    current.generation += 1;
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("map-deaths:2").is_some());
    assert!(cx.debug_bounds("map-deaths:1").is_none());

    snapshot.current.as_mut().unwrap().area_id = "MapSyntheticEmpty".into();
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("최근 0/4").is_some());
    assert!(cx.debug_bounds("조건에 맞는 기록 없음").is_some());

    snapshot.current = None;
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(same).is_none());
    assert!(cx.debug_bounds("최근 2/4").is_some());
    click(cx, "map-tracker-all");
    assert!(cx.debug_bounds("최근 4/4").is_some());
    assert!(cx.debug_bounds("map-tracker-run-3").is_some());
}

#[test]
fn deaths_only_filters_recent_runs_and_resets_scroll() {
    let mut app = TestAppContext::single();
    let run = completed_run();
    let mut snapshot = MapTrackerSnapshot {
        recent_runs: vec![run.clone(); 30],
        ..Default::default()
    };
    let (view, ref mut cx) = open(&mut app, snapshot.clone());
    let normal_top = cx.debug_bounds("map-tracker-run-0").unwrap().top();
    let track = cx.debug_bounds("map-tracker-scrollbar").unwrap();
    cx.simulate_click(
        point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("map-tracker-run-0").unwrap().top() < normal_top);

    right_click(cx, "map-tracker-deaths-only");
    assert!(cx.debug_bounds("map-tracker-run-0").is_some());

    click(cx, "map-tracker-deaths-only");
    assert!(cx.debug_bounds("사망 기록 없음").is_some());
    assert!(cx.debug_bounds("map-tracker-run-0").is_none());
    assert_eq!(
        cx.update(|_, cx| view.read(cx).scroll.offset()),
        gpui::Point::default()
    );

    snapshot.recent_runs.push(MapRunRecord { deaths: 2, ..run });
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("사망 기록 없음").is_none());
    assert!(cx.debug_bounds("map-deaths:2").is_some());
    assert!(cx.debug_bounds("map-tracker-run-1").is_none());

    click(cx, "map-tracker-deaths-only");
    assert_eq!(
        cx.debug_bounds("map-tracker-run-0").unwrap().top(),
        normal_top
    );
    assert!(cx.debug_bounds("map-tracker-run-30").is_some());
}

#[test]
fn leaving_the_tracker_cancels_reset_without_a_mouse_move() {
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(&mut app, MapTrackerSnapshot::default());
    let events = events(&view, cx);
    let center = cx.debug_bounds("map-tracker-reset").unwrap().center();
    cx.simulate_mouse_move(center, None, Modifiers::default());
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    assert_eq!(cx.read(|cx| view.read(cx).hold.target()), Some(()));
    cx.simulate_event(gpui::MouseExitEvent {
        position: center,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(501));
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(events.borrow().is_empty());
}

#[test]
fn reset_needs_a_hold_with_the_game_in_front() {
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(&mut app, MapTrackerSnapshot::default());
    let in_front = Rc::new(Cell::new(true));
    cx.update(|_, cx| {
        let in_front = in_front.clone();
        view.update(cx, |view, _| {
            view.game_in_front = Box::new(move |_| in_front.get());
        });
    });
    let events = events(&view, cx);
    let reset = "map-tracker-reset";
    click(cx, reset);
    click(cx, reset);
    hold(cx, reset, 499);
    assert!(events.borrow().is_empty(), "짧은 누름");

    in_front.set(false);
    hold(cx, reset, 500);
    in_front.set(true);
    let center = press(cx, reset, 500);
    in_front.set(false);
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(events.borrow().is_empty(), "게임이 뒤에 있음");

    in_front.set(true);
    hold(cx, reset, 500);
    assert_eq!(*events.borrow(), [MapTrackerEvent::ResetSession]);
}

#[test]
fn one_click_finishes_only_the_map_it_was_pressed_on() {
    let mut app = TestAppContext::single();
    let on_map = |generation| MapTrackerSnapshot {
        current: Some(ActiveMapSnapshot {
            generation,
            ..current_map()
        }),
        ..Default::default()
    };
    let (view, ref mut cx) = open(&mut app, on_map(1));
    let events = events(&view, cx);
    let publish = |cx: &mut VisualTestContext, snapshot: MapTrackerSnapshot| {
        cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
        cx.run_until_parked_with_frame();
    };
    let click_at = |cx: &mut VisualTestContext, position, click_count| {
        cx.simulate_event(gpui::MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        cx.run_until_parked();
    };
    let finish = "map-tracker-finish-current";
    let place = cx.debug_bounds(finish).unwrap().center();

    click_at(cx, place, 1);
    assert_eq!(*events.borrow(), [MapTrackerEvent::FinishCurrent(1)]);
    // 두 번째 빠른 클릭은 기록이 바뀌기 전에도, 단추가 사라진 뒤에도, 다음 맵이 뜬 뒤에도 아무것도
    // 하지 않는다.
    for snapshot in [on_map(1), MapTrackerSnapshot::default(), on_map(2)] {
        publish(cx, snapshot);
        click_at(cx, place, 2);
        assert_eq!(events.borrow().len(), 1);
    }
    events.borrow_mut().clear();

    // 누른 사이에 다음 맵으로 바뀌었으면 놓아도 끝내지 않는다.
    let center = press(cx, finish, 0);
    publish(cx, on_map(3));
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(events.borrow().is_empty());

    click_at(cx, center, 1);
    assert_eq!(*events.borrow(), [MapTrackerEvent::FinishCurrent(3)]);
}

#[test]
fn clipboard_note_press_survives_a_tick_but_not_a_new_map() {
    let mut app = TestAppContext::single();
    let mut snapshot = MapTrackerSnapshot {
        current: Some(current_map()),
        ..Default::default()
    };
    let (view, ref mut cx) = open(&mut app, snapshot.clone());
    let events = events(&view, cx);
    let attach = "map-tracker-attach-note";
    let release_after_update = |cx: &mut VisualTestContext, snapshot: &MapTrackerSnapshot| {
        let center = press(cx, attach, 0);
        cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx)));
        cx.run_until_parked_with_frame();
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };

    snapshot.current.as_mut().unwrap().generation = 2;
    release_after_update(cx, &snapshot);
    assert!(events.borrow().is_empty());

    let is_note = |events: &[MapTrackerEvent]| {
        matches!(
            events,
            [MapTrackerEvent::AttachClipboardNote { run: Some(2), .. }]
        )
    };
    click(cx, attach);
    assert!(is_note(&events.borrow()));
    events.borrow_mut().clear();
    snapshot.current.as_mut().unwrap().elapsed_secs += 1;
    release_after_update(cx, &snapshot);
    assert!(is_note(&events.borrow()));
}

#[test]
fn a_hold_survives_the_clock_but_not_a_changed_record() {
    let mut app = TestAppContext::single();
    let mut snapshot = MapTrackerSnapshot {
        current: Some(current_map()),
        ..Default::default()
    };
    let (view, ref mut cx) = open(&mut app, snapshot.clone());
    let events = events(&view, cx);
    let publish = |cx: &mut VisualTestContext, snapshot: &MapTrackerSnapshot| {
        cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx)));
        cx.run_until_parked_with_frame();
    };
    let reset = "map-tracker-reset";
    let center = press(cx, reset, 500);
    snapshot.current.as_mut().unwrap().elapsed_secs += 1;
    publish(cx, &snapshot);
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(*events.borrow(), [MapTrackerEvent::ResetSession]);
    events.borrow_mut().clear();

    let changes: [fn(&mut MapTrackerSnapshot); 4] = [
        |snapshot| snapshot.current.as_mut().unwrap().generation += 1,
        |snapshot| snapshot.current.as_mut().unwrap().deaths += 1,
        |snapshot| snapshot.stats.total_secs += 60,
        |snapshot| snapshot.current = None,
    ];
    for change in changes {
        let center = press(cx, reset, 500);
        change(&mut snapshot);
        publish(cx, &snapshot);
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert!(events.borrow().is_empty());
    }
    assert!(cx.debug_bounds("map-tracker-finish-current").is_none());
}

#[gpui::test]
fn clear_notes_does_not_expand_from_one_to_eight_during_a_click(app: &mut TestAppContext) {
    let mut snapshot = MapTrackerSnapshot {
        notes: vec![MapNote::parse("fixture 1").unwrap()],
        ..Default::default()
    };
    let (view, ref mut cx) = open(app, snapshot.clone());
    let events = events(&view, cx);
    assert!(cx.debug_bounds("1개 모두 삭제").is_some());
    let center = press(cx, "map-tracker-clear-notes", 0);
    for i in 2..=MAX_MAP_NOTES {
        snapshot
            .notes
            .push(MapNote::parse(&format!("fixture {i}")).unwrap());
    }
    cx.update(|_, cx| {
        cx.set_global(MapDisplay {
            snapshot: Rc::new(snapshot.clone()),
            ..Default::default()
        })
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("8개 모두 삭제").is_some());
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();

    assert!(events.borrow().is_empty(), "{:?}", events.borrow());
    cx.read(|cx| {
        let view = view.read(cx);
        assert_eq!(view.snapshot().notes, snapshot.notes);
        assert!(view.cleared_notes.is_empty());
    });
}

#[gpui::test]
fn clear_notes_cancels_on_removal_replacement_or_remaining_runs_change(app: &mut TestAppContext) {
    let mut snapshot = MapTrackerSnapshot {
        notes: vec![
            MapNote::parse("first").unwrap(),
            MapNote::parse("3#second").unwrap(),
        ],
        ..Default::default()
    };
    let (view, ref mut cx) = open(app, snapshot.clone());
    let events = events(&view, cx);
    for latest in [
        vec!["first", "2#second"],
        vec!["first", "2#other"],
        vec!["first"],
        vec![],
    ] {
        let center = press(cx, "map-tracker-clear-notes", 0);
        snapshot.notes = latest
            .iter()
            .map(|raw| MapNote::parse(raw).unwrap())
            .collect();
        cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx)));
        cx.run_until_parked_with_frame();
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert!(events.borrow().is_empty(), "{latest:?}");
        assert_eq!(
            cx.read(|cx| view.read(cx).snapshot().notes.clone()),
            snapshot.notes
        );
    }
    assert!(cx.debug_bounds("map-tracker-restore-notes").is_none());
}

#[gpui::test]
fn clear_notes_cancels_if_a_note_was_reinserted_between_frames(app: &mut TestAppContext) {
    let mut tracker = exile_core::map_tracker::MapTracker::new();
    let note = MapNote::parse("fixture").unwrap();
    assert!(tracker.add_note(note.clone()));
    let (view, ref mut cx) = open(app, tracker.snapshot());
    let events = events(&view, cx);
    let center = press(cx, "map-tracker-clear-notes", 0);
    assert!(tracker.remove_note(&note.text));
    assert!(tracker.insert_note(0, note));
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(tracker.snapshot(), cx)));
    cx.run_until_parked_with_frame();
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(events.borrow().is_empty());
}

#[gpui::test]
fn clear_notes_counts_and_restores_all_eight_across_a_tick(app: &mut TestAppContext) {
    use futures::{FutureExt, StreamExt};
    let notes: Vec<_> = (1..=MAX_MAP_NOTES)
        .map(|i| MapNote::parse(&format!("{i}#fixture {i} {}", "x".repeat(90))).unwrap())
        .collect();
    let mut snapshot = MapTrackerSnapshot {
        current: Some(current_map()),
        notes: notes.clone(),
        ..Default::default()
    };
    let (view, ref mut cx) = open(app, snapshot.clone());
    let mut events = cx.events(&view);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(240.), px(440.)));
    cx.run_until_parked_with_frame();
    let button = cx.debug_bounds("map-tracker-clear-notes").unwrap();
    let scope = cx.debug_bounds("8개 모두 삭제").unwrap();
    assert!(
        button.left() >= px(0.) && button.right() <= px(240.),
        "{button:?}"
    );
    assert!(
        scope.left() >= button.left() && scope.right() <= button.right(),
        "{scope:?}"
    );
    let center = press(cx, "map-tracker-clear-notes", 0);
    snapshot.current.as_mut().unwrap().elapsed_secs += 1;
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx)));
    cx.run_until_parked_with_frame();
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let Some(MapTrackerEvent::ClearNotes { notes: target, .. }) =
        events.next().now_or_never().flatten()
    else {
        panic!("삭제 요청이 필요합니다");
    };
    assert_eq!(target, notes);
    assert!(cx.read(|cx| view.read(cx).cleared_notes.is_empty()));

    snapshot.notes.clear();
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.notes_cleared(target, cx);
            view.set_snapshot(snapshot.clone(), cx);
        })
    });
    // 뒤늦은 중복 삭제가 거절되어 빈 목록을 다시 받아도 직전 되돌리기는 남는다.
    snapshot.current.as_mut().unwrap().elapsed_secs += 1;
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    click(cx, "map-tracker-restore-notes");
    assert_eq!(
        events.next().now_or_never().flatten(),
        Some(MapTrackerEvent::RestoreNotes(notes))
    );
}

#[test]
fn deleted_notes_can_be_restored_until_a_note_is_added_or_the_map_changes() {
    let mut app = TestAppContext::single();
    let notes = vec![
        MapNote::parse("하나").unwrap(),
        MapNote::parse("3#둘").unwrap(),
    ];
    let with = |notes: &[MapNote], generation| MapTrackerSnapshot {
        current: Some(ActiveMapSnapshot {
            generation,
            ..current_map()
        }),
        notes: notes.to_vec(),
        ..Default::default()
    };
    let (view, ref mut cx) = open(&mut app, with(&notes, 1));
    let events = events(&view, cx);
    let publish = |cx: &mut VisualTestContext, snapshot: MapTrackerSnapshot| {
        cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
        cx.run_until_parked_with_frame();
    };
    let (delete, restore) = ("map-tracker-clear-notes", "map-tracker-restore-notes");
    let clear = |cx: &mut VisualTestContext| {
        click(cx, delete);
        cx.update(|_, cx| view.update(cx, |view, cx| view.notes_cleared(notes.clone(), cx)));
        publish(cx, with(&[], 1));
    };
    let place = cx.debug_bounds(delete).unwrap().top_right();

    clear(cx);
    assert!(cx.debug_bounds(delete).is_none());
    assert_eq!(cx.debug_bounds(restore).unwrap().top_right(), place);
    click(cx, restore);
    assert_eq!(
        *events.borrow(),
        [
            MapTrackerEvent::ClearNotes {
                revision: 0,
                notes: notes.clone()
            },
            MapTrackerEvent::RestoreNotes(notes.clone()),
        ]
    );
    publish(cx, with(&notes, 1));

    // 새 메모를 적은 뒤에는 그 메모까지 없어져도 옛 메모를 되살리지 않는다.
    clear(cx);
    publish(cx, with(&notes[..1], 1));
    publish(cx, with(&[], 1));
    assert!(cx.debug_bounds(restore).is_none());

    // 요청이 거절되면 다른 곳에서 전부 지운 메모를 되살리지 않는다.
    publish(cx, with(&notes, 1));
    click(cx, delete);
    publish(cx, with(&[], 1));
    assert!(cx.debug_bounds(restore).is_none());

    // 지우기가 받아들여지지 않은 뒤 설정 창에서 하나씩 지운 메모는 되살리지 않는다.
    publish(cx, with(&notes, 1));
    click(cx, delete);
    publish(cx, with(&notes[1..], 1));
    publish(cx, with(&[], 1));
    assert!(cx.debug_bounds(restore).is_none());

    publish(cx, with(&notes, 1));
    clear(cx);
    assert!(cx.debug_bounds(restore).is_some());
    publish(cx, with(&[], 2));
    assert!(cx.debug_bounds(restore).is_none());
}

#[test]
fn reset_copy_scrollbar_and_close_fit_the_240px_viewport() {
    let mut app = TestAppContext::single();
    let snapshot = MapTrackerSnapshot {
        recent_runs: vec![completed_run(); 30],
        ..Default::default()
    };
    let (view, ref mut cx) = open(&mut app, snapshot);
    let events = events(&view, cx);
    let viewport = size(px(240.), px(460.));
    cx.simulate_resize(viewport);
    cx.run_until_parked_with_frame();

    let controls = [
        "map-tracker-reset",
        "map-tracker-scrollbar",
        "map-tracker-close",
        "map-tracker-copy",
        "map-tracker-tab-recent",
        "map-tracker-notes-only",
        "map-tracker-deaths-only",
    ];
    let bounds = controls.map(|selector| cx.debug_bounds(selector).unwrap());
    for (index, control) in bounds.iter().enumerate() {
        assert!(control.size.width > px(0.) && control.size.height > px(0.));
        assert!(control.left() >= px(0.) && control.right() <= viewport.width);
        assert!(control.top() >= px(0.) && control.bottom() <= viewport.height);
        assert!(
            bounds[..index]
                .iter()
                .all(|other| !control.intersects(other))
        );
    }

    let offset = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).scroll.offset().y);
    let track = bounds[1];
    cx.simulate_click(
        point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_until_parked_with_frame();
    assert!(offset(cx) < px(0.));
    cx.simulate_click(
        point(track.center().x, track.top() + px(1.)),
        Modifiers::default(),
    );
    cx.run_until_parked_with_frame();
    assert_eq!(offset(cx), px(0.));
    click(cx, controls[3]);
    hold(cx, controls[0], 500);
    click(cx, controls[2]);
    assert!(matches!(
        events.borrow().as_slice(),
        [
            MapTrackerEvent::CopySession(_),
            MapTrackerEvent::ResetSession,
            MapTrackerEvent::Close,
        ]
    ));
}

#[test]
fn map_stats_tab_lists_every_saved_map_and_sorts_by_choice() {
    use exile_core::map_tracker::MapHistoryStats;
    let run = |area_id: &str, elapsed_secs, deaths| MapRunRecord {
        area_id: area_id.into(),
        name: format!("{area_id}이름"),
        elapsed_secs,
        deaths,
        ..completed_run()
    };
    let runs = [
        run("MapSyntheticMany", 300, 0),
        run("MapSyntheticMany", 200, 0),
        run("MapSyntheticMany", 250, 1),
        run("MapSyntheticFast", 90, 0),
        run("MapSyntheticDeadly", 400, 2),
        run("MapSyntheticDeadly", 500, 1),
    ];
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            history: MapHistoryStats::from_oldest_first(&runs),
            ..Default::default()
        },
    );
    assert!(cx.debug_bounds("map-tracker-maps-total").is_none());
    click(cx, "map-tracker-tab-maps");
    assert!(cx.debug_bounds("map-tracker-all").is_none());
    assert!(cx.debug_bounds("map-tracker-maps-header").is_some());
    assert!(cx.debug_bounds("map-tracker-summary").is_some());
    assert!(cx.debug_bounds("완료 0").is_some());
    assert!(cx.debug_bounds("누적 3종").is_some());
    assert!(cx.debug_bounds("6판").is_some());
    let order = |cx: &mut VisualTestContext, ids: [&str; 3]| {
        for (idx, id) in ids.into_iter().enumerate() {
            let selector: &'static str = format!("map-tracker-map-{idx}:{id}").leak();
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
    };
    order(
        cx,
        ["MapSyntheticMany", "MapSyntheticDeadly", "MapSyntheticFast"],
    );
    assert!(cx.debug_bounds("04:10").is_some());
    assert!(cx.debug_bounds("03:20").is_some());
    let rate = cx.debug_bounds("33%").unwrap();
    let header = cx.debug_bounds("사망률").unwrap();
    assert!(
        (rate.right() - header.right()).abs() <= px(1.),
        "{rate:?} {header:?}"
    );
    assert!(cx.debug_bounds("100%").is_some());

    click(cx, "map-tracker-sort-fastest");
    order(
        cx,
        ["MapSyntheticFast", "MapSyntheticMany", "MapSyntheticDeadly"],
    );
    click(cx, "map-tracker-sort-deaths");
    order(
        cx,
        ["MapSyntheticDeadly", "MapSyntheticMany", "MapSyntheticFast"],
    );

    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.set_snapshot(MapTrackerSnapshot::default(), cx)
        })
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("map-tracker-maps-header").is_none());
    assert!(cx.debug_bounds("완료된 맵 기록이 없습니다").is_some());
    click(cx, "map-tracker-tab-recent");
    assert!(cx.debug_bounds("map-tracker-deaths-only").is_some());
}

#[test]
fn large_history_reaches_the_last_map_and_refreshes_sorted_totals_after_a_finish() {
    use std::fmt::Write as _;

    let mut csv = String::new();
    for i in 0..16_384 {
        let area = i % 1024;
        let secs = if area == 1022 { 10 } else { 100 };
        let deaths = u32::from(area == 1023);
        writeln!(
            csv,
            "2026-12-19T22:31:00+09:00,Map{area},아주 긴 지도 이름 Long Map Name \
             매우 긴 지도 이름 Long Map Name {area},80,{secs},{deaths},1,,"
        )
        .unwrap();
    }
    let (recent_runs, history) = exile_core::map_tracker::parse_map_history_csv(&csv);
    let mut snapshot = MapTrackerSnapshot {
        current: Some(current_map()),
        recent_runs,
        history,
        ..Default::default()
    };
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(&mut app, snapshot.clone());
    click(cx, "map-tracker-deaths-only");
    assert!(cx.debug_bounds("최근 1/50").is_some());
    click(cx, "map-tracker-tab-maps");
    assert!(cx.debug_bounds("누적 1024종").is_some());
    assert!(cx.debug_bounds("16384판").is_some());
    assert!(cx.debug_bounds("map-tracker-map-0:Map0").is_some());

    let last = "map-tracker-map-1023:Map1023";
    let scroll_last = |cx: &mut VisualTestContext| {
        let footer = cx.debug_bounds("map-tracker-actions").unwrap();
        let first = cx.debug_bounds("map-tracker-maps-total").unwrap();
        let track = cx.debug_bounds("map-tracker-scrollbar").unwrap();
        cx.simulate_click(
            point(track.center().x, track.bottom() - px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked_with_frame();
        let row = cx.debug_bounds(last).unwrap();
        assert!(row.top() >= track.top() && row.bottom() <= footer.top() + px(0.5));
        assert!((row.size.height - first.size.height).abs() <= px(0.5));
        assert_eq!(cx.debug_bounds("map-tracker-actions"), Some(footer));
        (row, footer)
    };
    let (row, footer) = scroll_last(cx);

    snapshot.current.as_mut().unwrap().elapsed_secs += 1;
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx)));
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(last), Some(row));

    click(cx, "map-tracker-sort-fastest");
    assert!(cx.debug_bounds("map-tracker-map-0:Map1022").is_some());
    click(cx, "map-tracker-sort-deaths");
    assert!(cx.debug_bounds("map-tracker-map-0:Map1023").is_some());
    click(cx, "map-tracker-sort-runs");
    assert!(cx.debug_bounds("map-tracker-map-0:Map0").is_some());

    snapshot.history.add(&MapRunRecord {
        area_id: "Map511".into(),
        name: "새 지도 이름".into(),
        ..completed_run()
    });
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("map-tracker-map-0:Map511").is_some());
    assert!(cx.debug_bounds("새 지도 이름").is_some());
    assert!(cx.debug_bounds("16385판").is_some());
    assert_eq!(cx.debug_bounds("map-tracker-actions"), Some(footer));
    click(cx, "map-tracker-tab-recent");
    assert!(cx.debug_bounds("최근 1/50").is_some());

    cx.simulate_scale_factor_change(1.25);
    cx.simulate_resize(size(px(720.), px(672.)));
    cx.update(|window, cx| {
        cx.set_global(Theme::new(
            theme::FONT_FAMILY.into(),
            &exile_core::settings::DisplaySettings {
                font_size: 24,
                ..Default::default()
            },
        ));
        window.refresh();
    });
    cx.run_until_parked_with_frame();
    click(cx, "map-tracker-tab-maps");
    scroll_last(cx);
}

#[test]
fn layout_shift_tracker_filter_preserves_short_history_with_day_headers() {
    let mut app = TestAppContext::single();
    let (view, ref mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            recent_runs: vec![
                MapRunRecord {
                    started_at: "2026-12-19T22:31:00+09:00".into(),
                    deaths: 1,
                    ..completed_run()
                },
                MapRunRecord {
                    started_at: "2026-12-18T14:59:00Z".into(),
                    deaths: 0,
                    ..completed_run()
                },
            ],
            ..Default::default()
        },
    );
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.now = || SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_688_800);
            cx.notify();
        })
    });
    cx.run_until_parked_with_frame();
    let targets = |cx: &mut VisualTestContext| {
        [
            "map-tracker-actions",
            "map-tracker-panel",
            "map-tracker-runs",
        ]
        .map(|id| cx.debug_bounds(id).unwrap())
    };
    let before = targets(cx);
    assert!(cx.debug_bounds("어제").is_some());
    click(cx, "map-tracker-deaths-only");
    assert!(cx.debug_bounds("어제").is_none());
    assert_eq!(targets(cx), before);
    click(cx, "map-tracker-notes-only");
    assert!(cx.debug_bounds("최근 0/2").is_some());
    assert_eq!(targets(cx), before);
}

#[test]
fn layout_shift_tracker_repeated_day_groups_keep_unfiltered_height_at_each_scale() {
    for scale in [1., 1.25, 1.5] {
        let mut app = TestAppContext::single();
        let today = "2026-12-19T22:31:00+09:00";
        let yesterday = "2026-12-18T14:59:00Z";
        let run = |started_at: &str, deaths, note: &str| MapRunRecord {
            started_at: started_at.into(),
            deaths,
            note: note.into(),
            ..completed_run()
        };
        let (view, ref mut cx) = open(
            &mut app,
            MapTrackerSnapshot {
                recent_runs: vec![
                    run(today, 1, ""),
                    run(yesterday, 1, ""),
                    run(today, 1, ""),
                    run("2026-12-17T21:00:00+09:00", 0, "보스"),
                    run("invalid", 0, "제단"),
                ],
                ..Default::default()
            },
        );
        cx.simulate_scale_factor_change(scale);
        cx.simulate_resize(size(px(432. / scale), px(640. / scale)));
        view.update(cx, |view, cx| {
            view.now = || SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_688_800);
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        let bounds = |cx: &mut VisualTestContext| {
            [
                "map-tracker-runs",
                "map-tracker-actions",
                "map-tracker-panel",
            ]
            .map(|id| cx.debug_bounds(id).unwrap())
        };
        let before = bounds(cx);
        let middle = cx.debug_bounds("map-tracker-run-1").unwrap();
        let repeated = cx.debug_bounds("map-tracker-run-2").unwrap();
        assert!(repeated.top() > middle.bottom());
        assert_eq!(
            before[0].bottom(),
            cx.debug_bounds("map-tracker-run-4").unwrap().bottom()
        );
        click(cx, "map-tracker-deaths-only");
        assert_eq!(bounds(cx), before, "scale={scale}");
        assert_eq!(cx.debug_bounds("map-tracker-run-2"), Some(repeated));
        assert!(cx.debug_bounds("이전").is_none());
        click(cx, "map-tracker-notes-only");
        assert_eq!(bounds(cx), before, "scale={scale}");
        assert!(cx.debug_bounds("조건에 맞는 기록 없음").is_some());
        click(cx, "map-tracker-deaths-only");
        assert_eq!(bounds(cx), before, "scale={scale}");
        assert!(cx.debug_bounds("이전").is_none());
        assert_eq!(
            cx.debug_bounds("map-tracker-run-0").unwrap().top(),
            before[0].top()
        );
        click(cx, "map-tracker-notes-only");
        assert_eq!(bounds(cx), before, "scale={scale}");
    }
}

#[test]
fn recent_runs_show_start_times_under_one_header_per_korean_day() {
    let mut app = TestAppContext::single();
    let run = |started_at: &str| MapRunRecord {
        started_at: started_at.into(),
        ..completed_run()
    };
    let (view, ref mut cx) = open(
        &mut app,
        MapTrackerSnapshot {
            recent_runs: vec![
                run("2026-12-19T22:31:00+09:00"),
                run("2026-12-19T00:05:00+09:00"),
                run("2026-12-18T14:59:00Z"),
                run("2026-12-17T21:00:00+09:00"),
            ],
            ..Default::default()
        },
    );
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.now = || SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_688_800);
            cx.notify();
        })
    });
    cx.run_until_parked_with_frame();
    let top = |cx: &mut VisualTestContext, selector| cx.debug_bounds(selector).unwrap().top();
    cx.simulate_resize(size(px(380.), px(640.)));
    cx.run_until_parked_with_frame();
    let order = [
        "오늘",
        "map-tracker-run-0",
        "map-tracker-run-1",
        "어제",
        "map-tracker-run-2",
        "이전",
        "map-tracker-run-3",
    ]
    .map(|selector| top(cx, selector));
    assert!(order.is_sorted_by(|a, b| a < b), "{order:?}");
    for (row, time) in [
        ("map-tracker-run-0", "12/19 22:31"),
        ("map-tracker-run-1", "12/19 00:05"),
        ("map-tracker-run-2", "12/18 23:59"),
        ("map-tracker-run-3", "12/17 21:00"),
    ] {
        let bounds = cx.debug_bounds(row).unwrap();
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.run_until_parked_with_frame();
        cx.advance_clock(Duration::from_secs(1));
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds(time).is_some(), "{row} {time}");
    }
}
