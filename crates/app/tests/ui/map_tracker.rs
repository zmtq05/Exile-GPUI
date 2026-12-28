use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use exile_app::ui::{
    map_tracker::{MapTrackerEvent, MapTrackerView, format_delta, panel_rect},
    theme::{self, Theme},
};
use exile_core::{
    geometry::PhysicalRect,
    map_tracker::{
        ActiveMapSnapshot, MapHistoryStats, MapNote, MapRunRecord, MapSessionStats,
        MapTrackerSnapshot,
    },
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};

fn empty_snapshot() -> MapTrackerSnapshot {
    MapTrackerSnapshot {
        current: None,
        stats: MapSessionStats {
            completed_runs: 0,
            total_secs: 0,
            avg_secs: 0,
            total_deaths: 0,
            total_portals: 0,
        },
        recent_runs: Vec::new(),
        history: MapHistoryStats::default(),
        notes_revision: 0,
        notes: Vec::new(),
    }
}

fn active_snapshot() -> MapTrackerSnapshot {
    MapTrackerSnapshot {
        current: Some(ActiveMapSnapshot {
            generation: 1,
            area_id: "test-current".into(),
            name: "현재 견본\r\n지도".into(),
            level: 83,
            elapsed_secs: 73,
            deaths: 4,
            portals: 5,
            mechanics: Vec::new(),
            active: true,
        }),
        stats: MapSessionStats {
            completed_runs: 2,
            total_secs: 130,
            avg_secs: 65,
            total_deaths: 3,
            total_portals: 4,
        },
        recent_runs: vec![
            MapRunRecord {
                started_at: "2000-01-01T00:02:00Z".into(),
                area_id: "test-recent".into(),
                name: "최근 견본\n지도".into(),
                level: 82,
                elapsed_secs: 94,
                deaths: 2,
                portals: 3,
                mechanics: Vec::new(),
                note: String::new(),
            },
            MapRunRecord {
                started_at: "2000-01-01T00:00:00Z".into(),
                area_id: "test-earlier".into(),
                name: "이전 견본 지도".into(),
                level: 81,
                elapsed_secs: 36,
                deaths: 1,
                portals: 1,
                mechanics: Vec::new(),
                note: String::new(),
            },
        ],
        history: MapHistoryStats::default(),
        notes_revision: 0,
        notes: Vec::new(),
    }
}

fn open(
    app: &mut TestAppContext,
    snapshot: MapTrackerSnapshot,
) -> (Entity<MapTrackerView>, VisualTestContext) {
    app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
    let (view, cx) =
        app.add_window_view(|_, _| MapTrackerView::new(snapshot).with_game_in_front(|_| true));
    cx.simulate_resize(size(px(432.), px(440.)));
    cx.run_until_parked_with_frame();
    (view, cx)
}

#[test]
fn align_tracker_deepens_only_the_list_and_footer_to_88_percent() {
    use exile_core::settings::{DisplaySettings, ThemePreset};

    for theme_preset in ThemePreset::ALL {
        for opacity in [20, 60, 87, 88, 100] {
            let mut app = TestAppContext::single();
            app.update(|cx| {
                cx.set_global(Theme::new(
                    theme::FONT_FAMILY.into(),
                    &DisplaySettings {
                        theme_preset,
                        overlay_opacity: opacity,
                        ..Default::default()
                    },
                ))
            });
            let (_, mut cx) = app.add_window_view(|_, _| MapTrackerView::new(active_snapshot()));
            cx.simulate_scale_factor_change(1.);
            cx.simulate_resize(size(px(432.), px(440.)));
            cx.run_until_parked_with_frame();
            let list = cx.debug_bounds("map-tracker-runs").unwrap();
            let footer = cx.debug_bounds("map-tracker-actions").unwrap();
            let panel = cx.debug_bounds("map-tracker-panel").unwrap();
            let layers = cx.update(|window, _| window.painted_quads());
            let alpha = |area| {
                layers
                    .iter()
                    .find(|q| q.bounds == area)
                    .and_then(|q| q.background.as_solid())
                    .map_or(0., |c| c.a)
            };
            let base = alpha(panel.scale(1.));
            assert!((base - f32::from(opacity) / 100.).abs() < 0.001);
            let area = gpui::Bounds::from_corners(
                point(footer.left(), list.top()),
                point(footer.right(), footer.bottom()),
            );
            let combined = base + (1. - base) * alpha(area.scale(1.));
            assert!(
                (combined - base.max(0.88)).abs() < 0.001,
                "{theme_preset:?} {opacity}% {combined}"
            );
        }
    }
}

#[test]
fn align_tracker_uses_a_440px_cap_at_base_size() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1280,
        height: 900,
    };
    let panel = panel_rect(client, 14);
    assert_eq!((panel.width, panel.height, panel.y), (432, 440, 230));
}

#[test]
fn align_tracker_hover_keeps_run_visible_and_shows_the_full_note_outside_it() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let note = "북쪽 제단과 남쪽 제단을 모두 확인한 다음 보스 처치 후 귀환";
    snapshot.recent_runs[0].note = note.into();
    let (view, mut cx) = open(&mut app, snapshot);
    let row = cx.debug_bounds("map-tracker-run-0").unwrap();
    let deaths = cx.debug_bounds("map-deaths:2").unwrap();
    assert!(cx.debug_bounds("map-run-tooltip").is_none());
    cx.simulate_mouse_move(row.center(), None, Modifiers::default());
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked_with_frame();
    let tooltip = cx.debug_bounds("map-run-tooltip").expect("기록 상세");
    assert!(!tooltip.intersects(&row), "{tooltip:?} {row:?}");
    assert_eq!(cx.debug_bounds("map-tracker-run-0").unwrap(), row);
    assert_eq!(cx.debug_bounds("map-deaths:2").unwrap(), deaths);
    for selector in ["최근 견본 지도", "01/01 09:02", note] {
        let text = cx.debug_bounds(selector).unwrap();
        assert!(tooltip.contains(&text.center()), "{selector}");
    }

    let copied = Rc::new(Cell::new(false));
    let received = copied.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &MapTrackerEvent, _| {
            received.set(matches!(event, MapTrackerEvent::CopySession(_)));
        })
    });
    let copy = cx.debug_bounds("map-tracker-copy").unwrap().center();
    cx.simulate_mouse_move(copy, None, Modifiers::default());
    cx.simulate_click(copy, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(copied.get());
    assert!(cx.debug_bounds("map-run-tooltip").is_none());
}

#[test]
fn align_tracker_maximum_note_tooltip_fits_above_its_row() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    snapshot.recent_runs[0].note = "가".repeat(exile_core::map_tracker::RUN_NOTE_CHARS);
    let (_, mut cx) = open(&mut app, snapshot);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(432.), px(440.)));
    cx.run_until_parked_with_frame();
    let row = cx.debug_bounds("map-tracker-run-0").unwrap();
    cx.simulate_mouse_move(row.center(), None, Modifiers::default());
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked_with_frame();
    let tooltip = cx.debug_bounds("map-run-tooltip").unwrap();
    assert!(
        tooltip.left() >= px(0.) && tooltip.right() <= px(432.),
        "{tooltip:?}"
    );
    assert!(
        tooltip.top() >= px(0.) && tooltip.bottom() <= row.top(),
        "{tooltip:?} {row:?}"
    );
}

#[test]
fn align_tracker_large_font_scrolls_controls_without_losing_runs_or_finish() {
    let mut app = TestAppContext::single();
    let rect = panel_rect(
        PhysicalRect {
            x: 0,
            y: 0,
            width: 1366,
            height: 768,
        },
        48,
    );
    app.update(|cx| {
        cx.set_global(Theme::new(
            theme::FONT_FAMILY.into(),
            &exile_core::settings::DisplaySettings {
                font_size: 48,
                ..Default::default()
            },
        ))
    });
    let mut snapshot = active_snapshot();
    snapshot
        .recent_runs
        .resize(20, snapshot.recent_runs[0].clone());
    let (view, mut cx) = app.add_window_view(|_, _| MapTrackerView::new(snapshot));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(rect.width as f32), px(rect.height as f32)));
    cx.run_until_parked_with_frame();
    let panel = cx.debug_bounds("map-tracker-panel").unwrap();
    let footer = cx.debug_bounds("map-tracker-actions").unwrap();
    let list = cx.debug_bounds("map-tracker-runs").unwrap();
    let first = cx.debug_bounds("map-tracker-run-0").unwrap();
    assert!(footer.bottom() <= panel.bottom(), "{panel:?} {footer:?}");
    assert!(
        first.top() >= list.top()
            && first.bottom() <= list.bottom()
            && list.bottom() <= footer.top(),
        "{first:?} {list:?}"
    );
    for track in ["map-tracker-top-scrollbar", "map-tracker-scrollbar"] {
        let bar = cx.debug_bounds(track).unwrap();
        cx.simulate_click(
            point(bar.center().x, bar.bottom() - px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked_with_frame();
    }
    let tab = cx.debug_bounds("map-tracker-tab-maps").unwrap();
    let last = cx.debug_bounds("map-tracker-run-19").unwrap();
    assert!(
        tab.bottom() <= list.top() && tab.top() >= panel.top(),
        "{tab:?} {list:?}"
    );
    assert!(
        last.top() >= list.top() && last.bottom() <= list.bottom() + px(0.5),
        "{last:?} {list:?}"
    );
    let finished = Rc::new(Cell::new(false));
    let received = finished.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &MapTrackerEvent, _| {
            received.set(matches!(event, MapTrackerEvent::FinishCurrent(1)))
        })
    });
    let finish = cx.debug_bounds("map-tracker-finish-current").unwrap();
    assert!(footer.contains(&finish.center()));
    cx.simulate_click(finish.center(), Modifiers::default());
    cx.run_until_parked();
    assert!(finished.get());
}

#[test]
fn align_tracker_active_clock_and_finish_fit_a_240px_window() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app, active_snapshot());
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(240.), px(440.)));
    cx.run_until_parked_with_frame();
    let panel = cx.debug_bounds("map-tracker-panel").unwrap();
    let clock = cx.debug_bounds("01:13").unwrap();
    let completed = cx.debug_bounds("완료 2").unwrap();
    assert!(!clock.intersects(&completed), "{clock:?} {completed:?}");
    // 36px 글자로 그린 다섯 자리 시계가 통계 칸에 가리지 않아야 한다.
    assert!(clock.size.width >= px(100.), "{clock:?}");
    for id in [
        "map-tracker-reset",
        "map-tracker-copy",
        "map-tracker-finish-current",
    ] {
        let button = cx.debug_bounds(id).unwrap();
        assert!(
            button.left() >= panel.left()
                && button.right() <= panel.right()
                && button.bottom() <= panel.bottom(),
            "{id} {button:?} {panel:?}"
        );
    }
}

#[test]
fn align_tracker_fits_five_single_line_runs_and_orders_footer_actions() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let mut run = snapshot.recent_runs[0].clone();
    run.note = "보스 처치".into();
    run.mechanics
        .push(exile_core::map_tracker::LeagueMechanic::Bestiary);
    snapshot.recent_runs = vec![run; 8];
    let (_, mut cx) = open(&mut app, snapshot);
    let scale = cx.update(|window, _| window.scale_factor());
    cx.simulate_resize(size(px(432. / scale), px(440. / scale)));
    cx.run_until_parked_with_frame();
    let first = cx.debug_bounds("map-tracker-run-0").unwrap();
    let fifth = cx.debug_bounds("map-tracker-run-4").unwrap();
    let footer = cx.debug_bounds("map-tracker-actions").unwrap();
    assert_eq!(first.size.height, px(30. / scale));
    assert!(fifth.bottom() <= footer.top());
    let copy = cx.debug_bounds("map-tracker-copy").unwrap();
    let finish = cx.debug_bounds("map-tracker-finish-current").unwrap();
    assert!(copy.right() < finish.left());
}

#[test]
fn layout_shift_tracker_tabs_stay_under_the_pointer() {
    let mut app = TestAppContext::single();
    let (_, ref mut cx) = open(&mut app, active_snapshot());
    cx.simulate_scale_factor_change(1.);
    cx.run_until_parked_with_frame();
    let tabs = |cx: &mut VisualTestContext| {
        ["map-tracker-tab-recent", "map-tracker-tab-maps"].map(|id| cx.debug_bounds(id).unwrap())
    };
    let before = tabs(cx);
    for i in [1, 0] {
        cx.simulate_click(before[i].center(), Modifiers::default());
        cx.run_until_parked_with_frame();
        assert_eq!(cx.debug_bounds("map-tracker-sort-runs").is_some(), i == 1);
        assert_eq!(tabs(cx), before);
    }
}

#[test]
fn layout_shift_tracker_tabs_stay_fixed_as_the_history_gains_a_digit() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let run = snapshot.recent_runs[0].clone();
    snapshot.recent_runs.resize(9, run.clone());
    let (view, ref mut cx) = open(&mut app, snapshot.clone());
    let tabs = |cx: &mut VisualTestContext| {
        ["map-tracker-tab-recent", "map-tracker-tab-maps"].map(|id| cx.debug_bounds(id).unwrap())
    };
    let before = tabs(cx);
    assert!(cx.debug_bounds("최근 9/9").is_some());
    snapshot.recent_runs.push(run);
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("최근 10/10").is_some());
    assert_eq!(tabs(cx), before);
}

#[test]
fn layout_shift_tracker_other_filters_stay_in_place_after_finishing() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let (view, ref mut cx) = open(&mut app, snapshot.clone());
    let filters = |cx: &mut VisualTestContext| {
        ["map-tracker-deaths-only", "map-tracker-notes-only"].map(|id| cx.debug_bounds(id).unwrap())
    };
    let before = filters(cx);
    snapshot.current = None;
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("map-tracker-same-map").is_none());
    assert_eq!(filters(cx), before);
}

#[test]
fn layout_shift_tracker_copy_does_not_move_under_a_finished_map_click() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let (view, mut cx) = open(&mut app, snapshot.clone());
    let copy = cx.debug_bounds("map-tracker-copy").unwrap();
    let finish = cx.debug_bounds("map-tracker-finish-current").unwrap();
    snapshot.current = None;
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("map-tracker-finish-current").is_none());
    assert_eq!(cx.debug_bounds("map-tracker-copy"), Some(copy));
    assert!(!copy.intersects(&finish));
}

#[test]
fn layout_shift_tracker_note_edit_and_clipboard_keep_their_targets() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let (view, ref mut cx) = open(&mut app, snapshot.clone());
    let targets = |cx: &mut VisualTestContext| {
        [
            "map-tracker-edit-notes",
            "map-tracker-attach-note",
            "map-tracker-runs",
        ]
        .map(|id| cx.debug_bounds(id).unwrap())
    };
    let before = targets(cx);
    snapshot.notes.push(MapNote::parse("견본 메모").unwrap());
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx)));
    cx.run_until_parked_with_frame();
    let delete = cx.debug_bounds("map-tracker-clear-notes").unwrap();
    assert_eq!(targets(cx), before);
    cx.simulate_click(delete.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.notes_cleared(std::mem::take(&mut snapshot.notes), cx);
            view.set_snapshot(snapshot, cx)
        })
    });
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds("map-tracker-restore-notes"), Some(delete));
    assert_eq!(targets(cx), before);
}

#[test]
fn layout_shift_tracker_filters_keep_their_targets_when_counts_shrink() {
    for width in [432., 380.] {
        let mut app = TestAppContext::single();
        let mut snapshot = active_snapshot();
        let mut run = snapshot.recent_runs[0].clone();
        run.deaths = 0;
        snapshot.recent_runs.extend((0..10).map(|i| MapRunRecord {
            area_id: format!("run-{i}"),
            ..run.clone()
        }));
        let (_, ref mut cx) = open(&mut app, snapshot);
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(width), px(440.)));
        cx.run_until_parked_with_frame();
        let targets = |cx: &mut VisualTestContext| {
            [
                "map-tracker-tab-maps",
                "map-tracker-deaths-only",
                "map-tracker-notes-only",
                "map-tracker-same-map",
                "map-tracker-runs",
            ]
            .map(|id| cx.debug_bounds(id).unwrap())
        };
        let before = targets(cx);
        cx.simulate_click(before[1].center(), Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("최근 2/12").is_some());
        assert_eq!(targets(cx), before, "width={width}");
        cx.simulate_click(before[1].center(), Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("최근 12/12").is_some());
        assert_eq!(targets(cx), before);
    }
}

#[test]
fn align_tracker_joins_short_tabs_and_keeps_filters_on_the_same_line() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app, active_snapshot());
    let recent = cx.debug_bounds("최근 2/2").expect("짧은 최근 탭");
    let maps = cx.debug_bounds("맵별").expect("짧은 맵별 탭");
    let filter = cx.debug_bounds("map-tracker-same-map").unwrap();
    assert!(recent.right() >= maps.left());
    assert_eq!(maps.center().y, filter.center().y);
    assert!(cx.debug_bounds("완료 2").is_some());
}

#[test]
fn panel_uses_a_scaled_left_margin_and_stays_vertically_centered() {
    let client = PhysicalRect {
        x: -1200,
        y: 100,
        width: 1200,
        height: 900,
    };
    assert_eq!(
        panel_rect(client, 14),
        PhysicalRect {
            x: -1188,
            y: 330,
            width: 432,
            height: 440,
        }
    );
    assert_eq!(
        panel_rect(client, 21),
        PhysicalRect {
            x: -1182,
            y: 220,
            width: 648,
            height: 660,
        }
    );
}

#[test]
fn panel_clamps_both_dimensions_inside_a_small_client() {
    let client = PhysicalRect {
        x: 100,
        y: 50,
        width: 320,
        height: 240,
    };
    assert_eq!(
        panel_rect(client, 21),
        PhysicalRect {
            x: 118,
            y: 68,
            width: 284,
            height: 204,
        }
    );
    assert_eq!(
        panel_rect(
            PhysicalRect {
                width: 8,
                height: 10,
                ..client
            },
            14,
        ),
        PhysicalRect {
            x: 104,
            y: 55,
            width: 0,
            height: 0,
        }
    );
}

#[test]
fn panel_geometry_uses_live_font_size_after_shrinking_to_an_empty_rect() {
    let client = PhysicalRect {
        x: 100,
        y: 50,
        width: 1000,
        height: 800,
    };
    let original = panel_rect(client, 14);
    let scaled = panel_rect(client, 28);
    assert_eq!((original.width, original.height), (432, 440));
    assert_eq!(
        (scaled.x, scaled.y, scaled.width, scaled.height),
        (124, 74, 864, 752)
    );

    let narrow = panel_rect(
        PhysicalRect {
            width: 48,
            ..client
        },
        28,
    );
    assert_eq!((narrow.width, narrow.height), (0, scaled.height));
    let short = panel_rect(
        PhysicalRect {
            height: 48,
            ..client
        },
        28,
    );
    assert_eq!((short.width, short.height), (scaled.width, 0));
    assert_eq!(panel_rect(client, 28), scaled);
}

#[test]
fn short_history_fits_content_and_long_history_caps_at_viewport_height() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let (view, mut cx) = open(&mut app, snapshot.clone());
    let panel = "map-tracker-panel";
    let short = cx.debug_bounds(panel).unwrap();
    let last = cx.debug_bounds("map-tracker-run-1").unwrap();
    let list = cx.debug_bounds("map-tracker-runs").unwrap();
    assert_eq!(list.bottom(), last.bottom());
    assert!(short.size.height < px(440.));

    snapshot
        .recent_runs
        .resize(30, snapshot.recent_runs[0].clone());
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(panel).unwrap().size.height, px(440.));
    assert!(cx.debug_bounds("map-tracker-run-29").unwrap().top() > px(440.));
}

#[test]
fn full_window_shows_four_detailed_runs() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let mechanics = vec![exile_core::map_tracker::LeagueMechanic::Blight];
    snapshot.current.as_mut().unwrap().mechanics = vec![
        exile_core::map_tracker::LeagueMechanic::Blight,
        exile_core::map_tracker::LeagueMechanic::Expedition,
    ];
    snapshot.notes = vec![MapNote {
        text: "보스".into(),
        runs_left: None,
    }];
    let run = MapRunRecord {
        mechanics,
        note: "보스".into(),
        ..snapshot.recent_runs[0].clone()
    };
    snapshot.recent_runs = vec![run; 8];
    let (_, mut cx) = open(&mut app, snapshot);
    let scale = cx.update(|window, _| window.scale_factor());
    cx.simulate_resize(size(px(432. / scale), px(440. / scale)));
    cx.run_until_parked_with_frame();
    let fourth = cx.debug_bounds("map-tracker-run-3").unwrap();
    let actions = cx.debug_bounds("map-tracker-actions").unwrap();
    assert!(fourth.bottom() <= actions.top());
}

#[test]
fn current_mechanics_are_separate_and_fit_both_history_tabs() {
    use exile_core::map_tracker::LeagueMechanic;

    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let (view, mut cx) = open(&mut app, snapshot.clone());
    let scale = cx.update(|window, _| window.scale_factor());
    cx.simulate_resize(size(px(432. / scale), px(440. / scale)));
    cx.run_until_parked_with_frame();
    let group = "map-tracker-current-mechanics";
    assert!(cx.debug_bounds(group).is_none());

    snapshot.current.as_mut().unwrap().mechanics = LeagueMechanic::ALL.to_vec();
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx)));
    cx.run_until_parked_with_frame();
    for recent in [true, false] {
        if !recent {
            let tab = cx.debug_bounds("map-tracker-tab-maps").unwrap().center();
            cx.simulate_click(tab, Modifiers::default());
            cx.run_until_parked_with_frame();
        }
        let panel = cx.debug_bounds("map-tracker-panel").unwrap();
        let mechanics = cx.debug_bounds(group).unwrap();
        let portals = cx.debug_bounds("포털 4").unwrap();
        assert!(mechanics.top() >= portals.bottom() || mechanics.left() > portals.right());
        assert!(mechanics.left() >= panel.left() && mechanics.right() <= panel.right());
        assert!(cx.debug_bounds("map-tracker-summary").is_some());
        for mechanic in LeagueMechanic::ALL {
            let name = cx.debug_bounds(mechanic.label()).unwrap();
            assert!(name.left() >= mechanics.left() && name.right() <= mechanics.right());
            assert!(name.top() >= mechanics.top() && name.bottom() <= mechanics.bottom());
        }
    }
    snapshot.current.as_mut().unwrap().mechanics.clear();
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(group).is_none());
}

#[test]
fn renders_both_empty_states() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app, empty_snapshot());
    let scale = cx.update(|window, _| window.scale_factor());
    let summary = cx.debug_bounds("map-tracker-summary").unwrap();
    let runs = cx.debug_bounds("map-tracker-runs").unwrap();
    for (region, selector) in [
        ("map-tracker-empty-current", "진행 중인 맵 없음"),
        ("map-tracker-runs", "완료된 맵 기록이 없습니다"),
    ] {
        let region = cx.debug_bounds(region).unwrap();
        let message = cx.debug_bounds(selector).unwrap();
        assert!(message.top() >= region.top() && message.bottom() <= region.bottom());
        assert!(message.left() >= region.left() && message.right() <= region.right());
        assert!(message.size.height > px(32. / scale), "{selector}");
    }
    for (message, hint) in [
        ("진행 중인 맵 없음", "맵에 들어가면 시간 측정을 시작합니다"),
        (
            "완료된 맵 기록이 없습니다",
            "첫 맵을 완료하면 기록이 표시됩니다",
        ),
    ] {
        let message = cx.debug_bounds(message).unwrap();
        let hint = cx.debug_bounds(hint).unwrap();
        assert!(hint.top() >= message.top() && hint.bottom() <= message.bottom());
    }
    assert!(
        cx.debug_bounds("다음 맵에 들어가거나 ‘현재 맵 완료’를 누르세요")
            .is_none()
    );
    let current = cx.debug_bounds("진행 중인 맵 없음").unwrap();
    assert!(current.bottom() <= summary.top() && summary.bottom() <= runs.top());
    assert!(cx.debug_bounds("map-tracker-run-0").is_none());
}

#[test]
fn first_map_in_progress_points_to_the_finish_button() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    snapshot.recent_runs.clear();
    let (_, mut cx) = open(&mut app, snapshot);
    let message = cx.debug_bounds("완료된 맵 기록이 없습니다").unwrap();
    let hint = cx
        .debug_bounds("다음 맵에 들어가거나 ‘현재 맵 완료’를 누르세요")
        .unwrap();
    assert!(hint.top() >= message.top() && hint.bottom() <= message.bottom());
    assert!(
        cx.debug_bounds("첫 맵을 완료하면 기록이 표시됩니다")
            .is_none()
    );
    assert!(cx.debug_bounds("진행 중인 맵 없음").is_none());
}

#[test]
fn renders_current_summary_and_recent_runs_after_snapshot_update() {
    let mut app = TestAppContext::single();
    let (view, mut cx) = open(&mut app, empty_snapshot());
    let notifications = Rc::new(Cell::new(0));
    let observed = Rc::clone(&notifications);
    let _observation =
        cx.update(|_, app| app.observe(&view, move |_, _| observed.set(observed.get() + 1)));
    assert!(
        cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(active_snapshot(), cx)))
    );
    cx.run_until_parked_with_frame();
    assert_eq!(notifications.get(), 1);
    assert!(cx.read(|cx| view.read(cx).snapshot() == &active_snapshot()));

    for selector in [
        "map-tracker-current-name",
        "Lv.83",
        "map-tracker-current-time",
        "01:13",
        "map-deaths:4",
        "| 입장 5회",
        "map-tracker-summary",
        "완료 2",
        "총 2:10",
        "평균 01:05",
        "사망 3",
        "포털 4",
        "Lv.82",
        "01:34",
        "map-deaths:2",
        "+0:29",
        "Lv.81",
        "00:36",
        "map-deaths:1",
        "−0:29",
    ] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    assert!(cx.debug_bounds("map-tracker-empty-current").is_none());
    assert!(cx.debug_bounds("진행 중").is_none());
    assert!(cx.debug_bounds("대기").is_none());
    assert!(cx.debug_bounds("완료된 맵 기록이 없습니다").is_none());
    let first = cx.debug_bounds("map-tracker-run-0").unwrap();
    let second = cx.debug_bounds("map-tracker-run-1").unwrap();
    assert!(first.bottom() <= second.top());

    assert!(
        !cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(active_snapshot(), cx)))
    );
    cx.run_until_parked();
    assert_eq!(notifications.get(), 1);

    let mut waiting = active_snapshot();
    waiting.current.as_mut().unwrap().active = false;
    assert!(cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(waiting, cx))));
    cx.run_until_parked_with_frame();
    assert_eq!(notifications.get(), 2);
    assert!(cx.debug_bounds("대기").is_some());
    assert!(cx.debug_bounds("진행 중").is_none());
}

#[test]
fn clock_sits_left_of_three_session_metrics_above_totals() {
    let mut app = TestAppContext::single();
    let (_, mut cx) = open(&mut app, active_snapshot());
    let clock = cx.debug_bounds("map-tracker-current-time").unwrap();
    let mut bottom = clock.top();
    for selector in ["완료 2", "평균 01:05", "시간당"] {
        let metric = cx.debug_bounds(selector).unwrap();
        assert!(clock.right() < metric.left(), "{selector}");
        assert!(bottom <= metric.top(), "{selector}");
        bottom = metric.bottom();
    }
    assert!(bottom <= cx.debug_bounds("총 2:10").unwrap().top());
    let panel = cx.debug_bounds("map-tracker-panel").unwrap();
    cx.simulate_mouse_move(panel.center(), None, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds("map-tracker-panel").unwrap(), panel);
}

#[test]
fn scrollbar_track_clicks_scroll_a_long_run_list() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    snapshot
        .recent_runs
        .resize(30, snapshot.recent_runs[0].clone());
    let (_, mut cx) = open(&mut app, snapshot);
    let first = "map-tracker-run-0";
    let top = cx.debug_bounds(first).unwrap().origin.y;
    let track = cx.debug_bounds("map-tracker-scrollbar").unwrap();
    let down = point(track.center().x, track.bottom() - px(1.));
    let up = point(track.center().x, track.top() + px(1.));
    let modifiers = Modifiers::default();

    cx.simulate_mouse_down(down, MouseButton::Right, modifiers);
    cx.simulate_mouse_up(down, MouseButton::Right, modifiers);
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(first).unwrap().origin.y, top);

    cx.simulate_click(down, modifiers);
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds(first).unwrap().origin.y < top);

    cx.simulate_click(up, modifiers);
    cx.run_until_parked_with_frame();
    assert_eq!(cx.debug_bounds(first).unwrap().origin.y, top);
}

#[test]
fn reset_and_close_emit_only_for_left_clicks() {
    let mut app = TestAppContext::single();
    let (view, mut cx) = open(&mut app, empty_snapshot());
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &MapTrackerEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });

    let modifiers = Modifiers::default();
    for selector in ["map-tracker-reset", "map-tracker-close"] {
        let center = cx.debug_bounds(selector).unwrap().center();
        for (down, up) in [
            (MouseButton::Right, MouseButton::Right),
            (MouseButton::Middle, MouseButton::Middle),
            (MouseButton::Left, MouseButton::Right),
        ] {
            cx.simulate_mouse_down(center, down, modifiers);
            cx.simulate_mouse_up(center, up, modifiers);
        }
        assert!(events.borrow().is_empty(), "{selector}");
    }

    let actions = cx.debug_bounds("map-tracker-actions").unwrap();
    let reset = cx.debug_bounds("map-tracker-reset").unwrap();
    let copy = cx.debug_bounds("map-tracker-copy").unwrap();
    let close = cx.debug_bounds("map-tracker-close").unwrap();
    let runs = cx.debug_bounds("map-tracker-runs").unwrap();
    assert!(actions.top() >= runs.bottom() && actions.top() > close.bottom());
    assert!(actions.contains(&reset.center()) && actions.contains(&copy.center()));
    assert!(reset.right() < copy.left());
    let scale = cx.update(|window, _| window.scale_factor());
    assert_eq!(reset.size.height, px(26. / scale));
    cx.simulate_click(reset.center(), modifiers);
    assert!(events.borrow().is_empty(), "한 번 눌러서는 지우지 않는다");
    cx.simulate_mouse_down(reset.center(), MouseButton::Left, modifiers);
    cx.run_until_parked();
    cx.advance_clock(Duration::from_millis(500));
    cx.simulate_mouse_up(reset.center(), MouseButton::Left, modifiers);
    cx.run_until_parked_with_frame();
    let close_center = cx.debug_bounds("map-tracker-close").unwrap().center();
    cx.simulate_click(close_center, modifiers);
    assert_eq!(
        *events.borrow(),
        [MapTrackerEvent::ResetSession, MapTrackerEvent::Close]
    );
}

#[test]
fn recording_warning_appears_in_the_footer_and_clears() {
    const STATUS: &str = "게임 로그를 읽지 못해 맵을 기록하지 않습니다";
    let mut app = TestAppContext::single();
    let (view, mut cx) = open(&mut app, active_snapshot());
    assert!(cx.debug_bounds("overlay-message").is_none());
    let notifications = Rc::new(Cell::new(0));
    let observed = Rc::clone(&notifications);
    let _observation =
        cx.update(|_, app| app.observe(&view, move |_, _| observed.set(observed.get() + 1)));
    for status in [Some(STATUS), Some(STATUS), None] {
        cx.update(|_, cx| view.update(cx, |view, cx| view.set_status(status, cx)));
        cx.run_until_parked_with_frame();
        let warning = cx.debug_bounds("overlay-message");
        assert_eq!(warning.is_some(), status.is_some());
        let actions = cx.debug_bounds("map-tracker-actions").unwrap();
        let highlighted = cx.update(|window, _| {
            let border = theme::Palette::of(Default::default()).warning;
            window.painted_quads().iter().any(|quad| {
                quad.bounds == actions.scale(window.scale_factor())
                    && quad.border_color == border.into()
            })
        });
        assert_eq!(highlighted, status.is_some());
        if let Some(warning) = warning {
            assert!(warning.left() > cx.debug_bounds("map-tracker-reset").unwrap().right());
            assert_eq!(notifications.get(), 1);
        }
    }
    assert_eq!(notifications.get(), 2);
}

#[test]
fn delta_formats_sign_minutes_and_zero_padded_seconds() {
    assert_eq!(format_delta(-63), "−1:03");
    assert_eq!(format_delta(63), "+1:03");
    assert_eq!(format_delta(0), "+0:00");
    assert_eq!(format_delta(i64::MIN), "−153722867280912930:08");
}

#[test]
fn map_tracker_shows_mechanics_and_notes_and_emits_note_actions() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    let current = snapshot.current.as_mut().unwrap();
    current.mechanics = vec![exile_core::map_tracker::LeagueMechanic::Blight];
    snapshot.notes = vec![
        MapNote {
            text: "키락 모드".into(),
            runs_left: None,
        },
        MapNote {
            text: "보스".into(),
            runs_left: Some(2),
        },
    ];
    let (view, mut cx) = open(&mut app, snapshot.clone());
    let events = Rc::new(RefCell::new(Vec::new()));
    let received = Rc::clone(&events);
    let _subscription = cx.update(|_, app| {
        app.subscribe(&view, move |_, event: &MapTrackerEvent, _| {
            received.borrow_mut().push(event.clone())
        })
    });
    assert!(cx.debug_bounds("map-tracker-current-mechanics").is_some());
    assert!(
        cx.debug_bounds("map-tracker-notes:키락 모드 | 보스 (2판)")
            .is_some()
    );
    let before = exile_platform::clipboard::sequence();
    for selector in [
        "map-tracker-edit-notes",
        "map-tracker-attach-note",
        "map-tracker-clear-notes",
    ] {
        let center = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(center, Modifiers::default());
        cx.run_until_parked();
    }
    let after = exile_platform::clipboard::sequence();
    assert!(matches!(
        events.borrow().as_slice(),
        [
            MapTrackerEvent::EditNotes,
            MapTrackerEvent::AttachClipboardNote { run: Some(1), seq },
            MapTrackerEvent::ClearNotes { revision, notes },
        ] if *revision == snapshot.notes_revision && *notes == snapshot.notes && seq.wrapping_sub(before) <= after.wrapping_sub(before)
    ));
    snapshot.notes.clear();
    snapshot.current = None;
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_snapshot(snapshot, cx)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("map-tracker-notes:메모 없음").is_some());
    assert!(
        cx.debug_bounds("map-tracker-edit-notes").is_some(),
        "맵 밖에서도 입력"
    );
    assert!(cx.debug_bounds("map-tracker-clear-notes").is_none());
}

#[test]
fn summary_and_tabs_distinguish_session_runs_from_cumulative_history() {
    let mut app = TestAppContext::single();
    let mut snapshot = active_snapshot();
    snapshot.stats.completed_runs = 8;
    snapshot.recent_runs = vec![snapshot.recent_runs[0].clone(); 8];
    let history_runs: Vec<_> = (0..12)
        .map(|i| MapRunRecord {
            area_id: format!("area-{}", i % 4),
            name: format!("지도 {}", i % 4),
            ..snapshot.recent_runs[0].clone()
        })
        .collect();
    snapshot.history = MapHistoryStats::from_oldest_first(&history_runs);

    let (_, mut cx) = open(&mut app, snapshot);
    assert!(cx.debug_bounds("완료 8").is_some());
    assert!(cx.debug_bounds("최근 8/8").is_some());
    assert!(cx.debug_bounds("맵별").is_some());

    let tab = cx.debug_bounds("map-tracker-tab-maps").unwrap().center();
    cx.simulate_click(tab, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("누적 4종").is_some());
    assert!(cx.debug_bounds("12판").is_some());
}
