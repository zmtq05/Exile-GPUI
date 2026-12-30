use super::{
    super::{Coordinator, user_window_tests::coordinator},
    CalibrateView, CalibrationPhase, CalibrationTarget, CaptureContext, PhysicalRect,
};
use crate::{
    app::MenuInput,
    ui::{calibrate::CalibrateEvent, leak_check::LeakCheck},
};
use exile_core::detect::{CaptureMethod, Image};
use exile_platform::hook::{CalibrationKey, HookEvent};
use gpui::{AsyncApp, Modifiers, MouseButton, TestAppContext, TestBackgroundExecutorExt as _};

fn show_capture(c: &mut Coordinator, cx: &mut AsyncApp, id: u64) {
    c.calibration.view.update(cx, |view, cx| {
        view.set_image(
            Image::new(32, 32, vec![0; 32 * 32 * 4]).unwrap(),
            &CalibrationTarget {
                id: "vendor".into(),
                name: "상인".into(),
            },
            cx,
        );
        view.state.as_mut().unwrap().rect = Some(PhysicalRect {
            x: 1,
            y: 2,
            width: 10,
            height: 12,
        });
    });
    c.calibration.phase = CalibrationPhase::Editing {
        id,
        context: CaptureContext {
            method: CaptureMethod::GraphicsCapture,
            client_size: (32, 32),
            scale: 1.,
            hdr: false,
        },
    };
}

async fn drain(c: &mut Coordinator, cx: &mut AsyncApp) {
    assert!(!c.drain_inputs(cx, None, &mut false, &mut false).await);
}

#[gpui::test]
async fn recapturing_after_escape_drops_the_old_press_and_keyboard_adjustments(
    app: &mut TestAppContext,
) {
    let _leaks = LeakCheck::new(app);
    let mut c = coordinator(app);
    let mut cx = app.to_async();
    drain(&mut c, &mut cx).await;
    let (view, mut editor) = app.add_window_view(|_, _| CalibrateView::default());
    c.calibration.view = view.clone();
    let (tx, events) = async_channel::unbounded();
    let _subscription = app.update(|cx| {
        cx.subscribe(&view, move |_, event: &CalibrateEvent, _| {
            let action = match event {
                CalibrateEvent::Save => "save",
                CalibrateEvent::Cancel => "cancel",
            };
            tx.try_send(action).unwrap();
        })
    });
    let generation = c.foreground_epoch.current();
    let key = move |id, key| MenuInput::Hook {
        event: HookEvent::Calibration { id, key },
        generation,
    };
    let adjust = |x| CalibrationKey::Adjust {
        x,
        y: 0,
        resize: false,
    };
    show_capture(&mut c, &mut cx, 1);
    let mut old = 1;
    for redraw in [false, true] {
        for selector in ["calibrate-save", "calibrate-close", "calibrate-move"] {
            editor.run_until_parked_with_frame();
            let button = editor.debug_bounds(selector).unwrap().center();
            editor.simulate_mouse_down(button, MouseButton::Left, Modifiers::default());
            c.menu_tx
                .try_send(key(old, CalibrationKey::Cancel))
                .unwrap();
            drain(&mut c, &mut cx).await;
            assert!(view.read_with(app, |v, _| v.state.is_none()));

            let queue = c.menu_tx.clone();
            let late = app.spawn(async move |cx| {
                cx.background_executor().simulate_random_delay().await;
                queue.try_send(key(old, adjust(10))).unwrap();
                queue.try_send(key(old, CalibrationKey::Cancel)).unwrap();
            });
            let current = old + 1;
            show_capture(&mut c, &mut cx, current);
            app.background_executor().simulate_random_delay().await;
            c.menu_tx.try_send(key(current, adjust(1))).unwrap();
            drain(&mut c, &mut cx).await;
            if redraw {
                editor.run_until_parked_with_frame();
            }
            editor.update(|window, cx| {
                window.dispatch_event(
                    gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                        position: button,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            });
            late.await;
            drain(&mut c, &mut cx).await;
            editor.run_until_parked_with_frame();
            assert_eq!(c.calibration.phase.editor_id(), Some(current));
            assert_eq!(
                view.read_with(app, |v, _| v.state.as_ref().unwrap().rect.unwrap().x),
                2
            );
            assert_eq!(
                events.try_recv().ok(),
                None,
                "이전 캡처의 {selector} 입력이 전달됨 (redraw={redraw})"
            );
            assert!(
                editor.debug_bounds(selector).unwrap().contains(&button),
                "이전 캡처의 {selector} 입력으로 패널이 이동함 (redraw={redraw})"
            );
            old = current;
        }
    }

    let toggle = editor.debug_bounds("calibrate-move").unwrap().center();
    editor.simulate_click(toggle, Modifiers::default());
    editor.run_until_parked_with_frame();
    assert!(
        !editor
            .debug_bounds("calibrate-move")
            .unwrap()
            .contains(&toggle)
    );
    let save = editor.debug_bounds("calibrate-save").unwrap().center();
    editor.simulate_click(save, Modifiers::default());
    assert_eq!(events.try_recv().unwrap(), "save");
    let close = editor.debug_bounds("calibrate-close").unwrap().center();
    editor.simulate_click(close, Modifiers::default());
    assert_eq!(events.try_recv().unwrap(), "cancel");
    assert!(events.is_empty());
}
