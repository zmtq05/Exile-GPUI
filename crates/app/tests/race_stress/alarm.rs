use super::TimerList;
use crate::ui::{
    leak_check::LeakCheck,
    notepad::{AlarmView, QolModel},
    test_mouse::release_left,
    text_input::TextInputClipboard,
    theme,
};
use exile_core::notepad::AlarmKind;
use gpui::{
    AppContext as _, Modifiers, MouseButton, TestAppContext, TestBackgroundExecutorExt as _,
    VisualTestContext, px, size,
};

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let position = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(position, Modifiers::default());
    cx.run_until_parked_with_frame();
}

fn queue_timer(settings: &mut VisualTestContext, minutes: &str) {
    click(settings, "qol-timer-time-input");
    settings.simulate_input(minutes);
    click(settings, "qol-timer-name-input");
    settings.simulate_input("임시");
    settings.simulate_keystrokes("ctrl-a ctrl-c ctrl-v enter");
}

#[gpui::test]
async fn held_buttons_do_not_start_or_delete_a_timer_replaced_by_a_delayed_paste(
    app: &mut TestAppContext,
) {
    let _leaks = LeakCheck::new(app);
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let (release, gate) = async_channel::bounded(1);
    app.update(|cx| {
        cx.set_global(TextInputClipboard::new(
            || Ok((2, Some("지도".to_owned()))),
            move |_| {
                let gate = gate.clone();
                async move {
                    gate.recv().await.unwrap();
                    Some(1)
                }
            },
        ));
    });
    for redraw in [true, false] {
        race_timer_edit(app, &release, redraw).await;
    }
}

async fn race_timer_edit(
    app: &mut TestAppContext,
    release: &async_channel::Sender<()>,
    redraw: bool,
) {
    let model = app.new(|_| {
        let mut model = QolModel::default();
        model.notes.timers.clear();
        assert!(model.notes.save_timer("지도", 60));
        assert!(model.notes.save_timer("보스", 300));
        model
    });
    let (_, mut settings) = app.add_window_view(|_, cx| TimerList::new(model.clone(), cx));
    let (_, mut alarm) = app.add_window_view(|_, cx| AlarmView::new(model.clone(), cx));
    settings.simulate_resize(size(px(800.), px(600.)));
    alarm.simulate_resize(size(px(440.), px(360.)));
    settings.run_until_parked_with_frame();
    alarm.run_until_parked_with_frame();
    queue_timer(&mut settings, "2");
    assert_eq!(
        model.read_with(app, |m, _| m.notes.timers[0].total_secs),
        60
    );

    let button = alarm.debug_bounds("alarm-timer-지도").unwrap().center();
    alarm.simulate_mouse_down(button, MouseButton::Left, Modifiers::default());
    let first = release.clone();
    let paste = app.spawn(async move |cx| {
        cx.background_executor().simulate_random_delay().await;
        first.try_send(()).unwrap();
    });
    app.background_executor().simulate_random_delay().await;
    if !redraw {
        alarm.run_until_parked();
    }
    let saved_before_release = model.read_with(app, |m, _| m.notes.timers[0].total_secs == 120);
    if redraw {
        alarm.simulate_mouse_up(button, MouseButton::Left, Modifiers::default());
    } else {
        assert!(saved_before_release);
        release_left(&mut alarm, button);
    }
    paste.await;
    alarm.run_until_parked_with_frame();
    model.read_with(app, |m, _| {
        assert_eq!(m.notes.timers[0].total_secs, 120);
        if saved_before_release {
            assert_eq!(m.clock.active().first().map(|alarm| alarm.kind), None);
        } else {
            assert_eq!(
                m.clock.active()[0].kind,
                AlarmKind::Countdown {
                    total_secs: 60,
                    repeat: false
                }
            );
        }
    });

    click(&mut alarm, "alarm-timer-지도");
    let end = model.read_with(app, |m, _| {
        let [running] = m.clock.active() else {
            panic!("지도 알람 하나만 실행되어야 함")
        };
        assert_eq!(
            running.kind,
            AlarmKind::Countdown {
                total_secs: 120,
                repeat: false
            }
        );
        running.at
    });
    settings.run_until_parked_with_frame();
    alarm.run_until_parked_with_frame();
    let button = alarm.debug_bounds("alarm-timer-지도").unwrap().center();
    let delete = settings
        .debug_bounds("qol-delete-timer-지도")
        .unwrap()
        .center();
    alarm.simulate_mouse_down(button, MouseButton::Left, Modifiers::default());
    settings.simulate_click(delete, Modifiers::default());
    assert!(model.read_with(app, |m, _| m.clock.active().is_empty()));
    if redraw {
        alarm.run_until_parked_with_frame();
        assert!(
            alarm
                .debug_bounds("alarm-timer-보스")
                .unwrap()
                .contains(&button)
        );
    }
    release_left(&mut alarm, button);
    model.read_with(app, |m, _| {
        assert_eq!(
            m.clock.active().first().map(|alarm| &alarm.label),
            None,
            "redraw={redraw}"
        );
        assert!(m.notes.alarms.is_empty());
    });
    settings.run_until_parked_with_frame();
    click(&mut settings, "settings-undo");
    model.read_with(app, |m, _| {
        assert_eq!(m.clock.active().len(), 1);
        assert!(m.clock.runs_timer("지도"));
        assert_eq!(m.clock.active()[0].at, end);
        assert_eq!(m.notes.alarms.len(), 1);
    });

    queue_timer(&mut settings, "3");
    let delete = settings
        .debug_bounds("qol-delete-timer-지도")
        .unwrap()
        .center();
    settings.simulate_mouse_down(delete, MouseButton::Left, Modifiers::default());
    assert_eq!(
        model.read_with(app, |m, _| m.notes.timers[0].total_secs),
        120
    );
    release.try_send(()).unwrap();
    if redraw {
        settings.run_until_parked_with_frame();
    } else {
        settings.run_until_parked();
    }
    assert_eq!(
        model.read_with(app, |m, _| m.notes.timers[0].total_secs),
        180
    );
    assert!(
        settings
            .debug_bounds("qol-delete-timer-지도")
            .unwrap()
            .contains(&delete)
    );
    release_left(&mut settings, delete);
    model.read_with(app, |m, _| {
        assert_eq!(
            m.notes.timers[0].name, "지도",
            "붙여넣기로 갱신된 타이머가 삭제됨"
        );
        assert_eq!(m.notes.timers[0].total_secs, 180, "redraw={redraw}");
        assert_eq!(m.notes.alarms.len(), 1);
        assert_eq!(m.clock.active()[0].at, end);
    });
    settings.update(|window, _| window.remove_window());
    alarm.update(|window, _| window.remove_window());
}
