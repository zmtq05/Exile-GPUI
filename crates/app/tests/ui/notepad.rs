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
fn alarm_preset_click_starts_countdown_and_cancel_removes_alarm() {
    let mut app = app();
    let model = app.new(|_| QolModel::default());
    let source = model.clone();
    let (_, cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
    cx.simulate_resize(size(px(380.), px(260.)));
    let preset = cx.debug_bounds("alarm-start-5").unwrap().center();
    cx.simulate_click(preset, Modifiers::default());
    cx.run_until_parked();
    model.read_with(cx, |data, _| {
        let active = data.clock.active();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].total_secs, 300);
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
    cx.simulate_resize(size(px(380.), px(260.)));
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
            data.clock.start(now, mins, None);
        }
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("alarm-running-count:진행 중 1/4").is_none());
    assert!(
        cx.debug_bounds(
            "alarm-running-count:진행 중 4/4 | 하나를 취소해야 새로 시작할 수 있습니다"
        )
        .is_some()
    );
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
