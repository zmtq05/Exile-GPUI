use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    drag_handle::HandleEvent,
    notepad::{AlarmEvent, AlarmView, PinnedNotepadView, QolModel, QuickNoteView},
    theme::{self, Theme},
};
use gpui::{AppContext, Modifiers, MouseButton, TestAppContext, px, size};

fn app() -> TestAppContext {
    let app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
            overlay_opacity: 75,
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        })
    });
    app
}

#[test]
fn pinned_view_renders_only_pinned_tabs_and_updates_on_edits() {
    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model.notes.rename_tab("목표");
        model.notes.edit_line(0, "저항 확인");
        model.notes.toggle_pin(model.notes.active_tab);
        model.notes.add_tab();
        model.notes.rename_tab("개인 메모");
        model
    });
    let source = model.clone();
    let (_, cx) = app.add_window_view(move |_, cx| PinnedNotepadView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(100.)));
    assert!(cx.debug_bounds("pinned-note:목표").is_some());
    assert!(cx.debug_bounds("pinned-line:저항 확인").is_some());
    assert!(cx.debug_bounds("pinned-note:개인 메모").is_none());
    model.update(cx, |model, cx| {
        model.notes.select_tab(0);
        model.notes.edit_line(0, "보상 확인");
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("pinned-line:보상 확인").is_some());
    assert!(cx.debug_bounds("pinned-line:저항 확인").is_none());
}

#[test]
fn pinned_note_uses_its_tab_colors_and_inline_color_marks() {
    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model.notes.rename_tab("색");
        model.notes.edit_line(0, "보스 §FF0000: 불 저항§ 확인");
        model.notes.toggle_pin(model.notes.active_tab);
        model
    });
    let source = model.clone();
    let (_, cx) = app.add_window_view(move |_, cx| PinnedNotepadView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(100.)));
    assert!(cx.debug_bounds("pinned-line-colored").is_some());
    assert!(cx.debug_bounds("pinned-note-color").is_none());
    assert!(cx.debug_bounds("pinned-note-background").is_none());
    model.update(cx, |model, cx| {
        model.notes.set_tab_colors(Some(0xFFD700), Some(0x202020));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("pinned-note-color").is_some());
    assert!(cx.debug_bounds("pinned-note-background").is_some());
}

#[test]
fn pinned_note_shows_one_page_at_a_time_and_the_wheel_turns_it() {
    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model.notes.add_tab();
        model.notes.rename_tab("한 쪽");
        model.notes.edit_line(0, "그대로");
        model.notes.toggle_pin(model.notes.active_tab);
        model.notes.add_tab();
        model.notes.rename_tab("막");
        for (index, line) in ["1막", "#", "2막"].into_iter().enumerate() {
            if index > 0 {
                model.notes.add_line();
            }
            model.notes.edit_line(index, line);
        }
        model.notes.toggle_pin(model.notes.active_tab);
        model
    });
    let source = model.clone();
    let (_, cx) = app.add_window_view(move |_, cx| PinnedNotepadView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(200.)));
    assert!(cx.debug_bounds("pinned-line:1막").is_some());
    assert!(cx.debug_bounds("pinned-line:2막").is_none());
    assert!(cx.debug_bounds("pinned-line:#").is_none());
    assert!(cx.debug_bounds("pinned-line:그대로").is_some());

    // 휠 순번은 페이지가 여럿인 메모만 센다.
    let turn = |cx: &mut gpui::VisualTestContext, up| {
        let turned = model.update(cx, |model, cx| {
            let turned = model.turn_page(0, up);
            cx.notify();
            turned
        });
        cx.run_until_parked();
        turned
    };
    assert!(turn(cx, false));
    assert!(cx.debug_bounds("pinned-line:2막").is_some());
    assert!(cx.debug_bounds("pinned-line:1막").is_none());
    assert!(!turn(cx, false));
    assert!(turn(cx, true));
    assert!(cx.debug_bounds("pinned-line:1막").is_some());
    assert!(!turn(cx, true));
    assert!(!model.update(cx, |model, _| model.turn_page(1, false)));
}

#[test]
fn deleting_a_tab_keeps_each_remaining_note_on_its_own_page() {
    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        for name in ["가", "나"] {
            model.notes.add_tab();
            model.notes.rename_tab(name);
            for (index, line) in [format!("{name}1"), "#".into(), format!("{name}2")]
                .iter()
                .enumerate()
            {
                if index > 0 {
                    model.notes.add_line();
                }
                model.notes.edit_line(index, line);
            }
            model.notes.toggle_pin(model.notes.active_tab);
        }
        model
    });
    let source = model.clone();
    let (_, cx) = app.add_window_view(move |_, cx| PinnedNotepadView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(300.)));
    let first = model.read_with(cx, |model, _| model.notes.tabs.len() - 2);
    // 가만 2쪽으로 넘긴 뒤 가를 지우면 나는 1쪽에 남는다.
    model.update(cx, |model, cx| {
        assert!(model.turn_page(0, false));
        model.notes.delete_tab(first);
        model.forget_tab_page(first);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("pinned-line:나1").is_some());
    assert!(cx.debug_bounds("pinned-line:나2").is_none());

    // 뒤의 다만 2쪽에 있을 때 앞의 나를 지워도 다는 2쪽에 남는다.
    model.update(cx, |model, cx| {
        model.notes.add_tab();
        model.notes.rename_tab("다");
        for (index, line) in ["다1", "#", "다2"].into_iter().enumerate() {
            if index > 0 {
                model.notes.add_line();
            }
            model.notes.edit_line(index, line);
        }
        model.notes.toggle_pin(model.notes.active_tab);
        assert!(model.turn_page(1, false));
        let second = model.notes.tabs.len() - 2;
        model.notes.delete_tab(second);
        model.forget_tab_page(second);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("pinned-line:다2").is_some());
    assert!(cx.debug_bounds("pinned-line:다1").is_none());
}

#[test]
fn quick_note_view_shows_the_single_line_it_was_given() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, cx) = app.add_window_view(move |_, cx| QuickNoteView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(40.)));
    model.update(cx, |model, cx| {
        assert!(model.set_quick_note("포탈\r\n 열기 "));
        assert!(!model.set_quick_note("포탈 열기"));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("quick-note:포탈 열기").is_some());
    model.update(cx, |model, cx| {
        assert!(model.set_quick_note("   "));
        assert_eq!(model.quick_note, None);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("quick-note:포탈 열기").is_none());
}

#[test]
fn alarm_preset_click_starts_countdown_and_cancel_removes_alarm() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
    cx.simulate_resize(size(px(420.), px(360.)));
    let preset = cx.debug_bounds("alarm-start-5").unwrap().center();
    cx.simulate_click(preset, Modifiers::default());
    cx.run_until_parked();
    model.read_with(cx, |data, _| {
        let active = data.clock.active();
        assert_eq!(active.len(), 1);
        assert_eq!(
            active[0].kind,
            exile_core::notepad::AlarmKind::Countdown {
                total_secs: 300,
                repeat: false
            }
        );
        assert_eq!(active[0].label, "5분 알람");
    });
    let cancel = cx.debug_bounds("alarm-cancel-1").unwrap().center();
    cx.simulate_click(cancel, Modifiers::default());
    cx.run_until_parked();
    assert!(model.read_with(cx, |data, _| data.clock.active().is_empty()));
    assert!(cx.debug_bounds("alarm-cancel-1").is_none());
}

#[test]
fn alarm_window_shows_an_empty_state_and_counts_running_alarms() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
    cx.simulate_resize(size(px(420.), px(360.)));
    assert!(cx.debug_bounds("진행 중인 알람 없음").is_some());
    assert!(cx.debug_bounds("alarm-running-count:진행 중 1/4").is_none());

    let preset = cx.debug_bounds("alarm-start-5").unwrap().center();
    cx.simulate_click(preset, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("진행 중인 알람 없음").is_none());
    assert!(cx.debug_bounds("alarm-running-count:진행 중 1/4").is_some());

    model.update(cx, |data, cx| {
        let now = std::time::Instant::now();
        for mins in [1, 10, 30] {
            let kind = exile_core::notepad::AlarmKind::Countdown {
                total_secs: mins * 60,
                repeat: false,
            };
            data.clock.start(now, kind, None);
        }
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("alarm-running-count:진행 중 1/4").is_none());
    assert!(
        cx.debug_bounds(
            "alarm-running-count:진행 중 4/4 | 하나를 끄거나 취소해야 새로 시작할 수 있습니다"
        )
        .is_some()
    );
}

#[test]
fn alarm_window_builds_custom_repeating_countdowns_and_stopwatches() {
    use exile_core::notepad::{AlarmKind, Reading};

    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
    cx.simulate_resize(size(px(420.), px(360.)));
    let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        let at = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    };

    click(cx, "alarm-draft-start");
    assert!(model.read_with(cx, |data, _| data.clock.active().is_empty()));
    for selector in [
        "alarm-draft-add-60",
        "alarm-draft-add-10",
        "alarm-draft-add-10",
    ] {
        click(cx, selector);
    }
    assert!(cx.debug_bounds("alarm-draft:01:20").is_some());
    click(cx, "alarm-repeat:false");
    assert!(cx.debug_bounds("alarm-repeat:true").is_some());
    click(cx, "alarm-draft-start");
    assert!(cx.debug_bounds("alarm-draft:00:00").is_some());
    click(cx, "alarm-stopwatch");
    model.read_with(cx, |data, _| {
        let [countdown, watch] = data.clock.active() else {
            panic!("expected a countdown and a stopwatch");
        };
        assert_eq!(
            countdown.kind,
            AlarmKind::Countdown {
                total_secs: 80,
                repeat: true
            }
        );
        assert_eq!(countdown.label, "1분 20초 알람");
        assert_eq!(watch.kind, AlarmKind::Stopwatch);
        assert_eq!(watch.label, "스톱워치");
    });
    assert!(
        cx.debug_bounds("alarm-label-1:1분 20초 알람 | 반복")
            .is_some()
    );

    let ended = model.update(cx, |data, cx| {
        let ago = std::time::Instant::now() - std::time::Duration::from_secs(5);
        let id = data
            .clock
            .start(
                ago,
                AlarmKind::Countdown {
                    total_secs: 1,
                    repeat: false,
                },
                None,
            )
            .unwrap();
        data.clock.expired(std::time::Instant::now());
        cx.notify();
        id
    });
    cx.run_until_parked();
    let reading = model.read_with(cx, |data, _| {
        data.clock.active()[0].reading(std::time::Instant::now())
    });
    assert!(matches!(reading, Reading::Overtime(4..)));
    assert_eq!(ended, 3);
    click(cx, "alarm-cancel-3");
    assert_eq!(model.read_with(cx, |data, _| data.clock.active().len()), 2);
}

#[test]
fn notepad_scrollbar_click_moves_content() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let (_, cx) = app.add_window_view(move |_, cx| AlarmView::new(model, cx));
    cx.simulate_resize(size(px(190.), px(55.)));

    cx.run_until_parked();
    let (bar, row) = ("alarm-scrollbar", "alarm-start-5");
    let top = cx.debug_bounds(row).unwrap().top();
    let track = cx.debug_bounds(bar).unwrap();
    cx.simulate_click(
        gpui::point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert!(
        cx.debug_bounds(row).unwrap().top() < top,
        "{bar} {track:?} {top:?}"
    );
}

fn right_click(cx: &mut gpui::VisualTestContext, selector: &'static str) {
    let center = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
}

#[test]
fn pinned_notes_share_one_handle_that_keeps_every_row_in_place() {
    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        for name in ["가", "나"] {
            model.notes.add_tab();
            model.notes.rename_tab(name);
            model.notes.edit_line(0, &format!("{name}1"));
            model.notes.toggle_pin(model.notes.active_tab);
        }
        model
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let (view, cx) = app.add_window_view(move |_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &HandleEvent, _| {
            seen.borrow_mut().push(*event);
        })
        .detach();
        PinnedNotepadView::new(model, cx)
    });
    cx.simulate_resize(size(px(300.), px(100.)));
    let scale = cx.update(|window, _| window.scale_factor());
    let top = |cx: &mut gpui::VisualTestContext, name| cx.debug_bounds(name).unwrap().top();
    let first = top(cx, "pinned-note:가");
    for (row, name) in ["pinned-line:가1", "pinned-note:나", "pinned-line:나1"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            top(cx, name) - first,
            px(20. * (row + 1) as f32 / scale),
            "{name}"
        );
    }

    let drawn = cx.debug_bounds("pinned-drag-handle").unwrap();
    let title = cx.debug_bounds("pinned-note:가").unwrap();
    assert!(drawn.right() <= px(300.) && drawn.left() >= title.right());
    let area = view.read_with(cx, |view, _| view.hit_areas().grip.get().unwrap());
    assert_eq!(area.x, (f32::from(drawn.left()) * scale).ceil() as i32);
    assert_eq!(area.y, (f32::from(drawn.top()) * scale).ceil() as i32);
    assert!(area.width > 0 && area.height > 0);

    right_click(cx, "pinned-note:가");
    assert!(events.borrow().is_empty());
    right_click(cx, "pinned-drag-handle");
    assert_eq!(*events.borrow(), [HandleEvent::ResetPosition]);
}

#[test]
fn alarm_handle_resets_the_position_without_closing_the_window() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let (_, cx) = app.add_window_view(move |_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &AlarmEvent, _| {
            seen.borrow_mut().push(*event);
        })
        .detach();
        AlarmView::new(model, cx)
    });
    cx.simulate_resize(size(px(420.), px(360.)));
    let handle = cx.debug_bounds("alarm-drag-handle").unwrap();
    let close = cx.debug_bounds("alarm-close").unwrap();
    assert!(handle.right() <= close.left());
    right_click(cx, "alarm-drag-handle");
    cx.simulate_click(close.center(), Modifiers::default());
    assert_eq!(
        *events.borrow(),
        [
            AlarmEvent::Handle(HandleEvent::ResetPosition),
            AlarmEvent::Close
        ]
    );
}
