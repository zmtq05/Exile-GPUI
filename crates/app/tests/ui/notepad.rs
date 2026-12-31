use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    drag_handle::HandleEvent,
    notepad::{AlarmEvent, AlarmView, PinnedNotepadView, QolModel, QuickNoteView, QuickPanel},
    theme::{self, Theme},
};
use exile_core::colored_text::ColoredText;
use exile_platform::hook::TextKey;
use gpui::{
    AppContext, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, point, px, size,
};

fn app() -> TestAppContext {
    let app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme::new(
            theme::FONT_FAMILY.into(),
            &exile_core::settings::DisplaySettings {
                overlay_opacity: 75,
                ..Default::default()
            },
        ))
    });
    app
}

#[test]
fn pinned_view_renders_only_pinned_tabs_and_updates_on_edits() {
    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model.notes.rename_tab("목표");
        model.notes.set_body("저항 확인");
        model.notes.toggle_pin(model.notes.active_tab);
        model.notes.add_tab();
        model.notes.rename_tab("개인 메모");
        model
    });
    let source = model.clone();
    let (_, mut cx) = app.add_window_view(move |_, cx| PinnedNotepadView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(100.)));
    cx.run_frame();
    assert!(cx.debug_bounds("pinned-note:목표").is_some());
    assert!(cx.debug_bounds("pinned-line:저항 확인").is_some());
    assert!(cx.debug_bounds("pinned-note:개인 메모").is_none());
    model.update(&mut cx, |model, cx| {
        model.notes.select_tab(0);
        model.notes.set_body("보상 확인");
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("pinned-line:보상 확인").is_some());
    assert!(cx.debug_bounds("pinned-line:저항 확인").is_none());
}

#[test]
fn pinned_note_uses_its_tab_colors_and_painted_text() {
    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model.notes.rename_tab("색");
        let mut body = ColoredText::from("보스 불 저항 확인");
        body.set_color(7..17, Some(0xFF0000));
        model.notes.set_body(body);
        model.notes.toggle_pin(model.notes.active_tab);
        model
    });
    let source = model.clone();
    let (_, mut cx) = app.add_window_view(move |_, cx| PinnedNotepadView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(100.)));
    cx.run_frame();
    assert!(cx.debug_bounds("pinned-line-colored").is_some());
    assert!(cx.debug_bounds("pinned-note-background").is_none());
    model.update(&mut cx, |model, cx| {
        model.notes.set_tab_background(Some(0x202020));
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("pinned-note-background").is_some());
}

#[test]
fn pinned_note_shows_one_page_at_a_time_and_the_wheel_turns_it() {
    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model.notes.add_tab();
        model.notes.rename_tab("한 쪽");
        model.notes.set_body("그대로");
        model.notes.toggle_pin(model.notes.active_tab);
        model.notes.add_tab();
        model.notes.rename_tab("막");
        model.notes.set_body("1막\n#\n2막");
        model.notes.toggle_pin(model.notes.active_tab);
        model
    });
    let source = model.clone();
    let (_, ref mut cx) = app.add_window_view(move |_, cx| PinnedNotepadView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(200.)));
    cx.run_frame();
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
        cx.run_until_parked_with_frame();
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
            model.notes.set_body(format!("{name}1\n#\n{name}2"));
            model.notes.toggle_pin(model.notes.active_tab);
        }
        model
    });
    let source = model.clone();
    let (_, ref mut cx) = app.add_window_view(move |_, cx| PinnedNotepadView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(300.)));
    let first = model.read_with(cx, |model, _| model.notes.tabs.len() - 2);
    // 가만 2쪽으로 넘긴 뒤 가를 지우면 나는 1쪽에 남는다.
    model.update(cx, |model, cx| {
        assert!(model.turn_page(0, false));
        model.notes.delete_tab(first);
        model.forget_tab_page(first);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("pinned-line:나1").is_some());
    assert!(cx.debug_bounds("pinned-line:나2").is_none());

    // 뒤의 다만 2쪽에 있을 때 앞의 나를 지워도 다는 2쪽에 남는다.
    model.update(cx, |model, cx| {
        model.notes.add_tab();
        model.notes.rename_tab("다");
        model.notes.set_body("다1\n#\n다2");
        model.notes.toggle_pin(model.notes.active_tab);
        assert!(model.turn_page(1, false));
        let second = model.notes.tabs.len() - 2;
        model.notes.delete_tab(second);
        model.forget_tab_page(second);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("pinned-line:다2").is_some());
    assert!(cx.debug_bounds("pinned-line:다1").is_none());
}

#[test]
fn quick_note_view_shows_the_single_line_it_was_given() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, ref mut cx) = app.add_window_view(move |_, cx| QuickNoteView::new(source, cx));
    cx.simulate_resize(size(px(300.), px(40.)));
    model.update(cx, |model, cx| {
        assert!(model.set_quick_note("포탈\r\n 열기 "));
        assert!(!model.set_quick_note("포탈 열기"));
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("quick-note:포탈 열기").is_some());
    model.update(cx, |model, cx| {
        assert!(model.set_quick_note("   "));
        assert_eq!(model.quick_note, None);
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("quick-note:포탈 열기").is_none());
}

#[test]
fn quick_note_is_typed_in_the_game_and_shown_taken_down_or_kept() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, ref mut cx) = app.add_window_view(move |_, cx| QuickNoteView::new(source, cx));
    cx.simulate_resize(size(px(460.), px(40.)));
    let open = |cx: &mut gpui::VisualTestContext| {
        let id = model.update(cx, |model, cx| {
            model.toggle_quick_draft();
            cx.notify();
            model.quick_draft_id()
        });
        cx.run_until_parked_with_frame();
        id
    };
    let press = |cx: &mut gpui::VisualTestContext, id: u64, keys: &[TextKey]| {
        model.update(cx, |model, cx| {
            for key in keys {
                model.type_quick_note(id, *key);
            }
            cx.notify();
        });
        cx.run_until_parked_with_frame();
    };
    let chars = |text: &str| text.chars().map(TextKey::Char).collect::<Vec<_>>();

    let first = open(cx).unwrap();
    assert!(cx.debug_bounds("quick-draft:한:").is_some());
    let last = cx.debug_bounds("hint:전환").unwrap();
    assert!(last.right() <= px(460.), "안내가 창 안에 들어가야 합니다");
    press(cx, first, &chars("vhxkf "));
    press(cx, first, &[TextKey::Language]);
    press(cx, first, &chars("T17x"));
    press(cx, first, &[TextKey::Backspace]);
    assert!(cx.debug_bounds("quick-draft:A:포탈 T17").is_some());
    press(cx, first, &[TextKey::Enter]);
    assert!(cx.debug_bounds("quick-note:포탈 T17").is_some());
    // 끝난 입력에 늦게 온 글쇠는 메모를 바꾸지 않는다.
    press(cx, first, &[TextKey::Escape]);
    assert!(cx.debug_bounds("quick-note:포탈 T17").is_some());

    // 단축키를 다시 누르면 입력만 그만두고 띄워 둔 메모는 남는다.
    let second = open(cx).unwrap();
    assert_ne!(first, second);
    press(cx, first, &chars("x"));
    assert!(cx.debug_bounds("quick-draft:한:").is_some());
    assert_eq!(open(cx), None);
    assert!(cx.debug_bounds("quick-note:포탈 T17").is_some());

    for end in [TextKey::Enter, TextKey::Escape] {
        model.update(cx, |model, _| model.set_quick_note("남은 메모"));
        let id = open(cx).unwrap();
        press(cx, id, &[end]);
        model.read_with(cx, |model, _| {
            assert_eq!(model.quick_panel(), QuickPanel::Hidden, "{end:?}");
        });
    }
}

#[test]
fn alarm_preset_click_starts_countdown_and_cancel_removes_alarm() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(420.), px(360.)));
    cx.run_frame();
    let preset = cx.debug_bounds("alarm-start-5").unwrap().center();
    cx.simulate_click(preset, Modifiers::default());
    cx.run_until_parked_with_frame();
    model.read_with(&cx, |data, _| {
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
    cx.run_until_parked_with_frame();
    assert!(model.read_with(&cx, |data, _| data.clock.active().is_empty()));
    assert!(cx.debug_bounds("alarm-cancel-1").is_none());
}

#[test]
fn alarm_window_shows_an_empty_state_and_counts_running_alarms() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(420.), px(360.)));
    cx.run_frame();
    assert!(cx.debug_bounds("진행 중인 알람 없음").is_some());
    assert!(cx.debug_bounds("alarm-running-count:진행 중 1/4").is_none());

    let preset = cx.debug_bounds("alarm-start-5").unwrap().center();
    cx.simulate_click(preset, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("진행 중인 알람 없음").is_none());
    assert!(cx.debug_bounds("alarm-running-count:진행 중 1/4").is_some());

    model.update(&mut cx, |data, cx| {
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
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("alarm-running-count:진행 중 1/4").is_none());
    assert!(cx.debug_bounds("alarm-running-count:진행 중 4/4").is_some());
    assert!(cx.debug_bounds("alarm-stopwatch").is_none());
    assert!(cx.debug_bounds("alarm-capacity-notice").is_some());
}

#[test]
fn alarm_window_builds_custom_repeating_countdowns_and_stopwatches() {
    use exile_core::notepad::{AlarmKind, Reading};

    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, ref mut cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(420.), px(360.)));
    cx.run_frame();
    let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        let at = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked_with_frame();
    };

    for selector in [
        "alarm-draft-cell-3600",
        "alarm-draft-cell-600",
        "alarm-draft-cell-60",
        "alarm-draft-cell-10",
        "alarm-draft-cell-1",
    ] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    let clear = cx.debug_bounds("alarm-draft-clear").unwrap();
    let start = cx.debug_bounds("alarm-draft-start").unwrap();
    let sec_cell = cx.debug_bounds("alarm-draft-cell-1").unwrap();
    assert_eq!(clear.top(), start.top());
    assert!(clear.right() <= start.left());
    assert!(start.right() <= px(420.));
    assert!(clear.center().y >= sec_cell.top() && clear.center().y <= sec_cell.bottom());

    click(cx, "alarm-draft-start");
    assert!(model.read_with(cx, |data, _| data.clock.active().is_empty()));
    for selector in [
        "alarm-draft-up-60",
        "alarm-draft-up-600",
        "alarm-draft-up-10",
        "alarm-draft-up-10",
        "alarm-draft-up-1",
        "alarm-draft-down-600",
        // 0에서는 더 내려가지 않는다.
        "alarm-draft-down-3600",
    ] {
        click(cx, selector);
    }
    assert!(cx.debug_bounds("alarm-draft:01:21").is_some());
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
                total_secs: 81,
                repeat: true
            }
        );
        assert_eq!(countdown.label, "1분 21초 알람");
        assert_eq!(watch.kind, AlarmKind::Stopwatch);
        assert_eq!(watch.label, "스톱워치");
    });
    assert!(cx.debug_bounds("alarm-label-1:1분 21초 알람").is_some());
    assert!(cx.debug_bounds("alarm-state-1:반복").is_some());

    // 00:59에서 1초를 올리면 01:00으로 받아올림하고, 다시 내리면 00:59로 돌아온다.
    for _ in 0..5 {
        click(cx, "alarm-draft-up-10");
    }
    for _ in 0..9 {
        click(cx, "alarm-draft-up-1");
    }
    assert!(cx.debug_bounds("alarm-draft:00:59").is_some());
    click(cx, "alarm-draft-up-1");
    assert!(cx.debug_bounds("alarm-draft:01:00").is_some());
    click(cx, "alarm-draft-down-1");
    assert!(cx.debug_bounds("alarm-draft:00:59").is_some());
    click(cx, "alarm-draft-clear");
    assert!(cx.debug_bounds("alarm-draft:00:00").is_some());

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
    cx.run_until_parked_with_frame();
    let reading = model.read_with(cx, |data, _| {
        data.clock.active()[0].reading(std::time::Instant::now())
    });
    assert!(matches!(reading, Reading::Overtime(4..)));
    assert_eq!(ended, 3);
    click(cx, "alarm-cancel-3");
    assert_eq!(model.read_with(cx, |data, _| data.clock.active().len()), 2);
}

#[test]
fn the_wheel_steps_only_the_digit_under_the_cursor() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let (_, ref mut cx) = app.add_window_view(move |_, cx| AlarmView::new(model, cx));
    // 본문이 넘치는 높이에서도 숫자 위의 휠은 본문을 밀지 않는다.
    cx.simulate_resize(size(px(420.), px(64.)));
    cx.run_frame();
    let top = cx.debug_bounds("alarm-start-5").unwrap().top();
    let wheel = |cx: &mut gpui::VisualTestContext, selector: &'static str, delta, modifiers| {
        let position = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_event(ScrollEvent {
            position,
            delta,
            modifiers,
            ..Default::default()
        });
        cx.run_until_parked_with_frame();
    };
    let lines = |y| ScrollDelta::Lines(point(0., y));
    let pixels = |y| ScrollDelta::Pixels(point(px(0.), px(y)));
    let none = Modifiers::default();
    wheel(cx, "alarm-draft-cell-1", pixels(20.), none);
    wheel(cx, "alarm-draft-cell-3600", pixels(20.), none);
    assert!(cx.debug_bounds("alarm-draft:00:00").is_some());
    wheel(cx, "alarm-draft-cell-1", pixels(20.), none);
    assert!(cx.debug_bounds("alarm-draft:00:00").is_some());
    for _ in 0..4 {
        wheel(cx, "alarm-draft-cell-600", lines(3.), none);
    }
    for _ in 0..5 {
        wheel(cx, "alarm-draft-cell-60", lines(3.), none);
    }
    assert!(cx.debug_bounds("alarm-draft:45:00").is_some());
    wheel(cx, "alarm-draft-cell-10", lines(-3.), none);
    assert!(cx.debug_bounds("alarm-draft:44:50").is_some());
    wheel(cx, "alarm-draft-cell-3600", lines(3.), none);
    assert!(cx.debug_bounds("alarm-draft:1:44:50").is_some());

    wheel(cx, "alarm-draft-cell-3600", pixels(-20.), none);
    assert!(cx.debug_bounds("alarm-draft:1:44:50").is_some());
    wheel(cx, "alarm-draft-cell-3600", pixels(-20.), none);
    assert!(cx.debug_bounds("alarm-draft:44:50").is_some());
    wheel(cx, "alarm-draft-cell-1", lines(-3.), none);
    assert!(cx.debug_bounds("alarm-draft:44:49").is_some());
    for _ in 0..11 {
        wheel(cx, "alarm-draft-cell-1", lines(3.), none);
    }
    assert!(cx.debug_bounds("alarm-draft:45:00").is_some());
    assert_eq!(cx.debug_bounds("alarm-start-5").unwrap().top(), top);
    wheel(cx, "alarm-draft-cell-600", lines(-3.), Modifiers::control());
    assert!(cx.debug_bounds("alarm-draft:45:00").is_some());
}

#[test]
fn long_alarm_names_leave_both_states_visible_after_pausing() {
    use exile_core::notepad::AlarmKind;

    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model
            .clock
            .restart(
                std::time::Instant::now(),
                AlarmKind::Countdown {
                    total_secs: 300,
                    repeat: true,
                },
                "보스 패턴 쿨타임 확인용 아주 긴 타이머01".into(),
            )
            .unwrap();
        model
    });
    let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(model, cx));
    cx.simulate_resize(size(px(420.), px(360.)));
    cx.run_until_parked_with_frame();
    let pause = cx.debug_bounds("alarm-pause-1").unwrap().center();
    cx.simulate_click(pause, Modifiers::default());
    cx.run_until_parked_with_frame();
    let name = cx
        .debug_bounds("alarm-label-1:보스 패턴 쿨타임 확인용 아주 긴 타이머01")
        .unwrap();
    let repeat = cx.debug_bounds("alarm-state-1:반복").unwrap();
    let paused = cx.debug_bounds("alarm-state-1:일시정지").unwrap();
    assert!(name.size.width > px(0.) && name.right() <= repeat.left());
    assert!(repeat.right() <= paused.left());
    assert!(paused.right() <= cx.debug_bounds("alarm-pause-1").unwrap().left());
    assert!(cx.debug_bounds("alarm-cancel-1").unwrap().right() <= px(420.));
}

#[test]
fn long_alarm_name_tooltip_wraps_inside_a_narrow_window() {
    use exile_core::notepad::AlarmKind;

    let mut app = app();
    app.update(|cx| cx.global_mut::<Theme>().font_size = 48);
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model
            .clock
            .restart(
                std::time::Instant::now(),
                AlarmKind::Stopwatch,
                "WWWW WWWW WWWW WWWW WWWW".into(),
            )
            .unwrap();
        model
    });
    let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(model, cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(560.), px(1280.)));
    cx.run_until_parked_with_frame();
    let name = cx
        .debug_bounds("alarm-label-1:WWWW WWWW WWWW WWWW WWWW")
        .unwrap();
    cx.simulate_mouse_move(name.center(), None, Modifiers::default());
    cx.advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked_with_frame();
    let hint = cx.debug_bounds("alarm-timer-hint").unwrap();
    assert!(
        hint.left() >= px(0.) && hint.right() <= px(560.),
        "{hint:?}"
    );
    assert!(
        hint.size.height >= name.size.height * 2.,
        "{hint:?} {name:?}"
    );
}

#[test]
fn large_alarm_text_keeps_the_name_states_and_time_separate_in_a_narrow_window() {
    use exile_core::notepad::{AlarmKind, MAX_ALARM_SECS};

    let mut app = app();
    app.update(|cx| cx.global_mut::<Theme>().font_size = 48);
    let model = app.new(|_| {
        let mut model = QolModel::default();
        let now = std::time::Instant::now();
        let id = model
            .clock
            .restart(
                now,
                AlarmKind::Countdown {
                    total_secs: MAX_ALARM_SECS,
                    repeat: true,
                },
                "보스 패턴 쿨타임 확인용 아주 긴 타이머01".into(),
            )
            .unwrap();
        assert!(model.clock.toggle_pause(id, now));
        model
    });
    let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(model, cx));
    cx.simulate_scale_factor_change(1.);
    for (width, height) in [(1024., 768.), (1280., 720.)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked_with_frame();
        cx.simulate_event(ScrollEvent {
            position: point(px(200.), px(220.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-5000.))),
            ..Default::default()
        });
        cx.run_until_parked_with_frame();
        let row = cx.debug_bounds("alarm-row-1").unwrap();
        let list = cx.debug_bounds("alarm-list").unwrap();
        assert!(list.size.height >= row.size.height, "{list:?} {row:?}");
        assert!(row.bottom() <= px(height) && row.top() >= px(0.), "{row:?}");
        let parts = [
            "alarm-label-1:보스 패턴 쿨타임 확인용 아주 긴 타이머01",
            "alarm-state-1:반복",
            "alarm-state-1:일시정지",
            "alarm-time-1:12:00:00",
            "alarm-pause-1",
            "alarm-cancel-1",
        ]
        .map(|id| cx.debug_bounds(id).unwrap());
        for (index, part) in parts.iter().enumerate() {
            assert!(
                part.left() >= row.left() && part.right() <= row.right(),
                "{parts:?}"
            );
            assert!(
                part.top() >= row.top() && part.bottom() <= row.bottom(),
                "{parts:?}"
            );
            for other in &parts[..index] {
                assert!(!part.intersects(other), "{parts:?}");
            }
        }
        assert!(parts[0].size.width >= px(48.), "{parts:?}");
    }
}

#[test]
fn a_running_countdown_pauses_and_resumes_from_its_row() {
    use exile_core::notepad::Reading;

    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, ref mut cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
    cx.simulate_resize(size(px(420.), px(400.)));
    cx.run_frame();
    let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        let at = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked_with_frame();
    };
    let paused = |cx: &mut gpui::VisualTestContext| {
        model.read_with(cx, |data, _| {
            let later = std::time::Instant::now() + std::time::Duration::from_secs(900);
            matches!(
                data.clock.active()[0].reading(later),
                Reading::Paused(1..=300)
            )
        })
    };
    click(cx, "alarm-start-5");
    click(cx, "alarm-stopwatch");
    assert!(cx.debug_bounds("alarm-pause-2").is_none());
    click(cx, "alarm-pause-1");
    assert!(paused(cx));
    assert!(cx.debug_bounds("alarm-label-1:5분 알람").is_some());
    assert!(cx.debug_bounds("alarm-state-1:일시정지").is_some());
    click(cx, "alarm-pause-1");
    assert!(!paused(cx));
    assert!(cx.debug_bounds("alarm-state-1:일시정지").is_none());
    assert!(cx.debug_bounds("alarm-label-1:5분 알람").is_some());
    click(cx, "alarm-pause-1");
    click(cx, "alarm-cancel-1");
    assert_eq!(model.read_with(cx, |data, _| data.clock.active().len()), 1);
}

#[test]
fn notepad_scrollbar_click_moves_only_the_alarm_list() {
    let mut app = app();
    let model = app.new(|_| {
        use exile_core::notepad::AlarmKind;
        let mut model = QolModel::default();
        let now = std::time::Instant::now();
        for mins in [1, 5, 10, 30] {
            model.clock.start(
                now,
                AlarmKind::Countdown {
                    total_secs: mins * 60,
                    repeat: false,
                },
                None,
            );
        }
        model
    });
    let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(model, cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(420.), px(360.)));
    cx.run_until_parked_with_frame();

    let preset_top = cx.debug_bounds("alarm-start-5").unwrap().top();
    let draft_top = cx.debug_bounds("alarm-draft-cell-1").unwrap().top();
    let repeat_top = cx.debug_bounds("alarm-repeat:false").unwrap().top();
    let count_top = cx
        .debug_bounds("alarm-running-count:진행 중 4/4")
        .unwrap()
        .top();
    let row = "alarm-label-1:1분 알람";
    let row_top = cx.debug_bounds(row).unwrap().top();
    let track = cx.debug_bounds("alarm-scrollbar").unwrap();
    let cancel = cx.debug_bounds("alarm-cancel-1").unwrap();
    assert!(
        cancel.right() <= track.left(),
        "cancel {cancel:?} overlaps scrollbar {track:?}"
    );

    cx.simulate_click(
        gpui::point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_until_parked_with_frame();
    assert!(
        cx.debug_bounds(row).unwrap().top() < row_top,
        "alarm list did not scroll: {track:?} {row_top:?}"
    );
    assert_eq!(cx.debug_bounds("alarm-start-5").unwrap().top(), preset_top);
    assert_eq!(
        cx.debug_bounds("alarm-draft-cell-1").unwrap().top(),
        draft_top
    );
    assert_eq!(
        cx.debug_bounds("alarm-repeat:false").unwrap().top(),
        repeat_top
    );
    assert_eq!(
        cx.debug_bounds("alarm-running-count:진행 중 4/4")
            .unwrap()
            .top(),
        count_top
    );

    // 11px 글자 크기에서도 스크롤바가 취소 버튼을 덮지 않는다.
    cx.update(|window, cx| {
        cx.set_global(Theme::new(
            theme::FONT_FAMILY.into(),
            &exile_core::settings::DisplaySettings {
                font_size: 11,
                overlay_opacity: 75,
                ..Default::default()
            },
        ));
        window.refresh();
    });
    cx.simulate_resize(size(px(330.), px(283.)));
    cx.run_until_parked_with_frame();
    let small_track = cx.debug_bounds("alarm-scrollbar").unwrap();
    let small_cancel = cx.debug_bounds("alarm-cancel-1").unwrap();
    assert!(
        small_cancel.right() <= small_track.left(),
        "at 11px cancel {small_cancel:?} overlaps scrollbar {small_track:?}"
    );
}

#[test]
fn alarm_capacity_notice_replaces_stopwatch_without_moving_rows_below() {
    let mut app = app();
    let model = app.new(|_| {
        use exile_core::notepad::AlarmKind;
        let mut model = QolModel::default();
        let now = std::time::Instant::now();
        for mins in [5, 10, 30] {
            model.clock.start(
                now,
                AlarmKind::Countdown {
                    total_secs: mins * 60,
                    repeat: false,
                },
                None,
            );
        }
        model
    });
    let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(model, cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(420.), px(360.)));
    cx.run_until_parked_with_frame();

    let repeat_before = cx.debug_bounds("alarm-repeat:false").unwrap();
    let stopwatch_before = cx.debug_bounds("alarm-stopwatch").unwrap();
    let count_before = cx.debug_bounds("alarm-running-count:진행 중 3/4").unwrap();
    let list_before = cx.debug_bounds("alarm-list").unwrap();
    let row_tops_before = [
        "alarm-label-1:5분 알람",
        "alarm-label-2:10분 알람",
        "alarm-label-3:30분 알람",
    ]
    .map(|selector| cx.debug_bounds(selector).unwrap().top());

    // 4번째 알람으로 스톱워치를 시작하면 기존 카운트다운 3개 뒤에 붙고 정원 안내가 스톱워치 자리에 뜬다.
    cx.simulate_click(stopwatch_before.center(), Modifiers::default());
    cx.run_until_parked_with_frame();

    assert!(cx.debug_bounds("alarm-stopwatch").is_none());
    let notice = cx.debug_bounds("alarm-capacity-notice").unwrap();
    let repeat_after = cx.debug_bounds("alarm-repeat:false").unwrap();
    let count_after = cx.debug_bounds("alarm-running-count:진행 중 4/4").unwrap();
    let list_after = cx.debug_bounds("alarm-list").unwrap();

    assert_eq!(repeat_after, repeat_before);
    assert_eq!(notice.top(), stopwatch_before.top());
    assert_eq!(notice.bottom(), stopwatch_before.bottom());
    assert!(notice.left() >= repeat_after.right());
    assert!(notice.right() <= px(420.));
    assert_eq!(count_after.top(), count_before.top());
    assert_eq!(count_after.bottom(), count_before.bottom());
    assert_eq!(list_after.top(), list_before.top());
    for (selector, before) in [
        "alarm-label-1:5분 알람",
        "alarm-label-2:10분 알람",
        "alarm-label-3:30분 알람",
    ]
    .into_iter()
    .zip(row_tops_before)
    {
        assert_eq!(
            cx.debug_bounds(selector).unwrap().top(),
            before,
            "{selector}"
        );
    }

    // 4개가 가득 차 있어도 반복 체크는 계속 눌린다.
    cx.simulate_click(repeat_after.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("alarm-repeat:true").is_some());
}

#[test]
fn alarm_window_with_twelve_long_timers_and_four_alarms_keeps_list_usable() {
    use exile_core::notepad::{AlarmKind, MAX_SAVED_TIMERS, MAX_TIMER_NAME_CHARS};

    const LONG_TIMERS: [(&str, &str); MAX_SAVED_TIMERS] = [
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머01",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머01",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머02",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머02",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머03",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머03",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머04",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머04",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머05",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머05",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머06",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머06",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머07",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머07",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머08",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머08",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머09",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머09",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머10",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머10",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머11",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머11",
        ),
        (
            "보스 패턴 쿨타임 확인용 아주 긴 타이머12",
            "alarm-timer-보스 패턴 쿨타임 확인용 아주 긴 타이머12",
        ),
    ];

    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model.notes.timers.clear();
        for &(name, _) in &LONG_TIMERS {
            assert_eq!(name.chars().count(), MAX_TIMER_NAME_CHARS);
            assert!(model.notes.save_timer(name, 90 * 60));
        }
        let now = std::time::Instant::now();
        for mins in [1, 5, 10] {
            model.clock.start(
                now,
                AlarmKind::Countdown {
                    total_secs: mins * 60,
                    repeat: false,
                },
                None,
            );
        }
        model.clock.start(now, AlarmKind::Stopwatch, None);
        model
    });
    let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(model, cx));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(420.), px(360.)));
    cx.run_until_parked_with_frame();

    let timers_box = cx.debug_bounds("alarm-timers").unwrap();
    let first = cx.debug_bounds(LONG_TIMERS[0].1).unwrap().center();
    cx.simulate_mouse_move(first, None, Modifiers::default());
    cx.advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked_with_frame();
    let hint = cx
        .debug_bounds("alarm-timer-hint")
        .expect("잘린 이름은 커서를 올리면 모두 보인다");
    assert!(hint.size.width > cx.debug_bounds(LONG_TIMERS[0].1).unwrap().size.width);
    cx.simulate_mouse_move(gpui::point(px(1.), px(1.)), None, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(timers_box.right() <= px(420.));
    for &(_, selector) in &LONG_TIMERS {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
        assert!(
            bounds.left() >= px(0.) && bounds.right() <= px(420.),
            "timer cut horizontally: {selector} {bounds:?}"
        );
    }

    let draft_cell = cx.debug_bounds("alarm-draft-cell-1").unwrap();
    let clear = cx.debug_bounds("alarm-draft-clear").unwrap();
    let start = cx.debug_bounds("alarm-draft-start").unwrap();
    let repeat = cx.debug_bounds("alarm-repeat:false").unwrap();
    let notice = cx.debug_bounds("alarm-capacity-notice").unwrap();
    let count = cx.debug_bounds("alarm-running-count:진행 중 4/4").unwrap();
    let list = cx.debug_bounds("alarm-list").unwrap();
    let track = cx.debug_bounds("alarm-scrollbar").unwrap();
    let first_row = cx.debug_bounds("alarm-row-1").unwrap();
    let first_cancel = cx.debug_bounds("alarm-cancel-1").unwrap();

    assert!(timers_box.bottom() <= draft_cell.top());
    assert_eq!(clear.top(), start.top());
    assert!(start.right() <= px(420.));
    assert!(draft_cell.bottom() <= repeat.top());
    assert!(repeat.right() <= notice.left());
    assert!(notice.right() <= px(420.));
    assert!(notice.bottom() <= count.top());
    assert!(count.bottom() <= list.top());
    assert!(list.bottom() <= px(360.));
    assert!(
        list.size.height >= first_row.size.height,
        "alarm list too short ({:?}) for one alarm row ({:?})",
        list.size.height,
        first_row.size.height
    );
    assert!(
        first_cancel.right() <= track.left(),
        "cancel {first_cancel:?} overlaps scrollbar {track:?}"
    );

    // 맨 아래로 스크롤하면 4번째 알람이 목록 안에 완전히 들어온다.
    cx.simulate_click(
        gpui::point(track.center().x, track.bottom() - px(1.)),
        Modifiers::default(),
    );
    cx.run_until_parked_with_frame();
    let fourth_row = cx.debug_bounds("alarm-row-4").unwrap();
    assert!(
        fourth_row.bottom() <= list.bottom() + px(1.),
        "4th row {fourth_row:?} cut below list {list:?}"
    );
    assert!(
        fourth_row.top() >= list.top() - px(1.),
        "4th row {fourth_row:?} cut above list {list:?}"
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
            model.notes.set_body(format!("{name}1"));
            model.notes.toggle_pin(model.notes.active_tab);
        }
        model
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let (view, ref mut cx) = app.add_window_view(move |_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &HandleEvent, _| {
            seen.borrow_mut().push(*event);
        })
        .detach();
        PinnedNotepadView::new(model, cx)
    });
    cx.simulate_resize(size(px(300.), px(100.)));
    cx.run_frame();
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

    let frame = cx.debug_bounds("pinned-frame").unwrap();
    assert_eq!(frame.size, size(px(300.), px(100.)));
    let bordered = cx.update(|window, _| {
        let frame = frame.scale(window.scale_factor());
        window.painted_quads().iter().any(|quad| {
            quad.bounds == frame
                && quad.border_color == theme::Palette::of(Default::default()).line_strong.into()
                && quad.border_widths.top.0 == 1.
        })
    });
    assert!(bordered);
    // 첫 메모의 위쪽과 마지막 메모의 아래쪽만 둥글어야 붙은 면 사이가 비지 않는다.
    let quads = cx.update(|window, _| window.painted_quads());
    let fill = cx.read(|cx| cx.global::<Theme>().background().into());
    for (label, first) in [("pinned-note:가", true), ("pinned-note:나", false)] {
        let center = cx.debug_bounds(label).unwrap().center().scale(scale);
        // GPUI는 둥근 면의 중앙과 가장자리를 서로 다른 쿼드로 그린다.
        assert!(
            quads.iter().any(|quad| {
                let r = quad.corner_radii;
                quad.background.as_solid() == Some(fill)
                    && quad.bounds.contains(&center)
                    && (r.top_left.0 > 0., r.top_right.0 > 0.) == (first, first)
                    && (r.bottom_left.0 > 0., r.bottom_right.0 > 0.) == (!first, !first)
            }),
            "{label}"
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
    cx.simulate_click(drawn.center(), Modifiers::default());
    assert!(matches!(
        &events.borrow()[..],
        [HandleEvent::ResetPosition, HandleEvent::DragStart(_)]
    ));
}

#[test]
fn alarm_handle_resets_the_position_without_closing_the_window() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let (_, mut cx) = app.add_window_view(move |_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &AlarmEvent, _| {
            seen.borrow_mut().push(*event);
        })
        .detach();
        AlarmView::new(model, cx)
    });
    cx.simulate_resize(size(px(420.), px(360.)));
    cx.run_frame();
    let handle = cx.debug_bounds("alarm-drag-handle").unwrap();
    let close = cx.debug_bounds("alarm-close").unwrap();
    assert!(handle.right() <= close.left());
    cx.simulate_click(handle.center(), Modifiers::default());
    assert!(matches!(
        &events.borrow()[..],
        [AlarmEvent::Handle(HandleEvent::DragStart(_))]
    ));
    events.borrow_mut().clear();
    right_click(&mut cx, "alarm-drag-handle");
    cx.simulate_click(close.center(), Modifiers::default());
    assert_eq!(
        *events.borrow(),
        [
            AlarmEvent::Handle(HandleEvent::ResetPosition),
            AlarmEvent::Close
        ]
    );
}

#[test]
fn alarms_stay_reachable_when_saved_timers_fill_the_window() {
    use exile_core::notepad::AlarmKind;

    let mut app = app();
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model.notes.timers.clear();
        for index in 0..exile_core::notepad::MAX_SAVED_TIMERS {
            let name = format!("보스 패턴 쿨타임 확인용 아주 긴 타이머{index:02}");
            assert!(model.notes.save_timer(&name, 90 * 60));
        }
        model
            .clock
            .start(std::time::Instant::now(), AlarmKind::Stopwatch, None);
        model
    });
    let source = model.clone();
    let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
    cx.simulate_scale_factor_change(1.);
    let window = size(px(420.), px(360.));
    cx.simulate_resize(window);
    cx.run_until_parked_with_frame();

    cx.simulate_event(ScrollEvent {
        position: gpui::point(px(200.), px(80.)),
        delta: ScrollDelta::Pixels(gpui::point(px(0.), px(-5000.))),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    let row = cx.debug_bounds("alarm-row-1").unwrap();
    let list = cx.debug_bounds("alarm-list").unwrap();
    assert!(row.bottom() <= window.height, "{row:?}");
    assert!(list.size.height >= row.size.height, "{list:?} {row:?}");
    let cancel = cx.debug_bounds("alarm-cancel-1").unwrap().center();
    cx.simulate_click(cancel, Modifiers::default());
    assert!(model.read_with(&cx, |data, _| data.clock.active().is_empty()));
}

#[test]
fn a_stopped_quick_note_keeps_its_draft_and_takes_no_keys() {
    type Stop = fn(&mut QolModel) -> bool;
    let stops: [Stop; 2] = [QolModel::stop_quick_draft, QolModel::toggle_quick_draft];
    for stop in stops {
        let mut app = app();
        let model = app.new(|_| QolModel::default());
        let source = model.clone();
        let (_, ref mut cx) = app.add_window_view(move |_, cx| QuickNoteView::new(source, cx));
        cx.simulate_resize(size(px(460.), px(40.)));
        let edit = |cx: &mut gpui::VisualTestContext, edit: &dyn Fn(&mut QolModel) -> bool| {
            let changed = model.update(cx, |model, cx| {
                cx.notify();
                edit(model)
            });
            cx.run_until_parked_with_frame();
            changed
        };
        let id = |cx: &mut gpui::VisualTestContext| {
            model.read_with(cx, |model, _| model.quick_draft_id())
        };
        edit(cx, &QolModel::toggle_quick_draft);
        let first = id(cx).unwrap();
        for key in "vhx".chars() {
            edit(cx, &|model| {
                model.type_quick_note(first, TextKey::Char(key))
            });
        }
        assert!(cx.debug_bounds("quick-draft:한:퐅").is_some());
        let caret = cx.debug_bounds("quick-draft-caret").unwrap();
        let typed = cx.debug_bounds("quick-draft-text").unwrap();
        assert!(caret.left() > typed.right(), "커서가 끝 글자에 붙었다");

        assert!(edit(cx, &stop));
        assert_eq!(id(cx), None);
        for key in [TextKey::Char('w'), TextKey::Escape, TextKey::Enter] {
            assert!(!edit(cx, &|model| model.type_quick_note(first, key)));
        }
        assert!(cx.debug_bounds("quick-draft:한:퐅").is_some());
        assert!(cx.debug_bounds("quick-draft-caret").is_none());
        let stopped = cx.debug_bounds("quick-draft-stopped:입력 멈춤").unwrap();
        assert!(stopped.right() <= cx.debug_bounds("quick-draft-text").unwrap().left());
        // 전경을 거듭 잃어도 글은 그대로다.
        assert!(!edit(cx, &QolModel::stop_quick_draft));
        assert!(cx.debug_bounds("quick-draft:한:퐅").is_some());

        edit(cx, &QolModel::toggle_quick_draft);
        let second = id(cx).unwrap();
        assert_ne!(first, second);
        assert!(cx.debug_bounds("quick-draft-stopped:입력 멈춤").is_none());
        assert!(cx.debug_bounds("quick-draft-caret").is_some());
        edit(cx, &|model| {
            model.type_quick_note(second, TextKey::Char('k'))
        });
        assert!(cx.debug_bounds("quick-draft:한:포타").is_some());
        edit(cx, &|model| model.type_quick_note(second, TextKey::Escape));
        model.read_with(cx, |model, _| {
            assert_eq!(model.quick_panel(), QuickPanel::Hidden)
        });
    }
}

#[test]
fn quick_note_does_not_spend_the_game_input_limit_on_leading_spaces() {
    let mut model = QolModel::default();
    model.toggle_quick_draft();
    let id = model.quick_draft_id().unwrap();
    let note = format!("{}10", "가".repeat(198));
    for key in format!("  {}10", "rk".repeat(198)).chars() {
        model.type_quick_note(id, TextKey::Char(key));
    }
    model.type_quick_note(id, TextKey::Enter);
    assert_eq!(model.quick_panel(), QuickPanel::Note(note));
}

#[test]
fn a_stopped_quick_note_of_only_spaces_closes() {
    let mut model = QolModel::default();
    model.toggle_quick_draft();
    let id = model.quick_draft_id().unwrap();
    model.type_quick_note(id, TextKey::Char(' '));
    model.stop_quick_draft();
    assert_eq!(model.quick_panel(), QuickPanel::Hidden);
}

#[test]
fn a_note_shown_from_the_settings_replaces_a_stopped_draft() {
    let mut model = QolModel::default();
    model.toggle_quick_draft();
    let id = model.quick_draft_id().unwrap();
    model.type_quick_note(id, TextKey::Char('r'));
    model.stop_quick_draft();
    assert!(model.set_quick_note("새 메모"));
    assert_eq!(model.quick_panel(), QuickPanel::Note("새 메모".into()));
}
