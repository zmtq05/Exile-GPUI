use exile_app::ui::{
    notepad::{AlarmView, PinnedNotepadView, QolModel},
    theme::{self, Theme},
};
use gpui::{AppContext, Modifiers, TestAppContext, px, size};

fn app() -> TestAppContext {
    let app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: theme::FONT_FAMILY.into(),
            font_size: 14,
            overlay_opacity: 75,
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
