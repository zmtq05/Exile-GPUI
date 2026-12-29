use std::time::Instant;

use exile_core::input::ActionPhase;
use exile_platform::hook::HookEvent;
use gpui::{AsyncApp, TestAppContext, TestBackgroundExecutorExt as _};

use super::{
    super::{
        overlays::MapInfoOrigin,
        user_window_tests::{attached, coordinator},
    },
    Coordinator, MenuInput, StashTab,
    tests::show,
};
use crate::{
    app::{OverlayInput, TrackingInput},
    ui::{
        leak_check::LeakCheck,
        map_info::{MapInfoEvent, MapInfoWindow},
    },
};

async fn drain(c: &mut Coordinator, cx: &mut AsyncApp) {
    assert!(!c.drain_inputs(cx, None, &mut false, &mut false).await);
}

#[gpui::test]
async fn old_game_events_cannot_close_reopened_map_stash_or_quick_view(app: &mut TestAppContext) {
    let _leaks = LeakCheck::new(app);
    let mut c = coordinator(app);
    let mut cx = app.to_async();
    let fixed = app.windows();
    c.attached = Some(attached());
    drain(&mut c, &mut cx).await;
    let first = c.foreground_epoch.current();
    c.hold_view_key(&mut cx, ActionPhase::Long, first).await;
    assert!(c.overlays.hold_view.is_some());
    let map = MapInfoWindow::test_open(app);
    let old_map = map.id();
    c.overlays.map_info = Some((map, MapInfoOrigin::Hold));
    let tab = StashTab {
        index: 0,
        raised: None,
    };
    let _old_hwnd = show(&mut cx, &mut c.stash, tab).await;
    let old_stash = c.stash.surface().unwrap().id;
    assert!(c.scene(&cx).contains(old_stash));
    c.overlays.alarm.queue();

    let lost = move || {
        MenuInput::Tracking(TrackingInput::Foreground {
            attachment_id: 1,
            generation: first,
            on: false,
            observed_at: Instant::now(),
            input_age: None,
        })
    };
    let tx = c.menu_tx.clone();
    let loss = app.spawn(async move |cx| {
        cx.background_executor().simulate_random_delay().await;
        tx.try_send(lost()).unwrap();
    });
    app.background_executor().simulate_random_delay().await;
    let already_lost = !c.menu_tx.is_empty();
    drain(&mut c, &mut cx).await;
    assert_eq!(c.stash.suspended.is_some(), already_lost);
    assert_eq!(c.overlays.map_info.is_none(), already_lost);
    assert_eq!(c.scene(&cx).contains(old_stash), !already_lost);

    c.detach_game(&mut cx).await;
    assert!(c.attached.is_none());
    assert!(!c.overlays.alarm.is_queued());
    assert!(c.overlays.map_info.is_none());
    assert!(c.overlays.hold_view.is_none());
    assert!(c.stash.suspended.is_none());
    assert!(c.stash.surface().is_none());
    assert_eq!(app.windows(), fixed);

    let mut next = attached();
    next.attachment_id = 2;
    c.attached = Some(next);
    let current = c.foreground_epoch.current();
    assert_ne!(current, first);
    c.hold_view_key(&mut cx, ActionPhase::Long, current).await;
    let map = MapInfoWindow::test_open(app);
    let new_map = map.id();
    c.overlays.map_info = Some((map, MapInfoOrigin::Recall));
    let _new_hwnd = show(&mut cx, &mut c.stash, tab).await;
    let new_stash = c.stash.surface().unwrap().id;
    assert_ne!(old_stash, new_stash);
    assert_ne!(old_map, new_map);

    let escape = |id| MenuInput::Hook {
        event: HookEvent::Close(id),
        generation: current,
    };
    let dismiss = |window, epoch| {
        MenuInput::Overlay(OverlayInput::MapInfo(window, epoch, MapInfoEvent::Close))
    };
    loss.await;
    for stale in [
        lost(),
        escape(old_stash),
        dismiss(old_map, current),
        dismiss(new_map, first),
    ] {
        c.menu_tx.try_send(stale).unwrap();
    }
    drain(&mut c, &mut cx).await;
    assert!(c.overlays.hold_view.is_some());
    assert!(c.scene(&cx).contains(new_stash));
    c.hold_view_key(&mut cx, ActionPhase::Release, current)
        .await;
    assert!(c.overlays.hold_view.is_none());
    assert_eq!(c.overlays.map_info.as_ref().unwrap().0.id(), new_map);

    c.menu_tx.try_send(escape(new_stash)).unwrap();
    c.menu_tx.try_send(dismiss(new_map, current)).unwrap();
    drain(&mut c, &mut cx).await;
    assert!(c.stash.surface().is_none());
    assert!(c.overlays.map_info.is_none());
    c.detach_game(&mut cx).await;
    assert_eq!(app.windows(), fixed);
}
