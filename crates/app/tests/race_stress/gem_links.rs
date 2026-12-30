use super::{
    super::{Coordinator, user_window_tests::coordinator},
    tests::{LINKS_RECT, links_popup},
};
use crate::{
    app::{
        MenuInput, OverlayInput,
        pumps::apply_log_event,
        windows::{Panel, PanelMap},
    },
    overlay::TestHwnd,
    ui::leak_check::LeakCheck,
};
use exile_core::{
    geometry::PhysicalRect,
    input::scene::{SurfaceKind, WheelTo},
    log::LogEvent,
};
use exile_platform::{
    Hwnd,
    hook::{HookEvent, MouseEvent},
    window::{self, WindowMode},
};
use gpui::{
    AsyncApp, Modifiers, TestAppContext, TestBackgroundExecutorExt as _, VisualTestContext, px,
    size,
};

fn show(hwnd: Hwnd, kind: SurfaceKind, rect: PhysicalRect) {
    window::adopt(hwnd, WindowMode::Interactive, Some(kind)).unwrap();
    window::place_now(hwnd, rect).unwrap();
    window::try_show(hwnd).unwrap();
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let button = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(button, Modifiers::default());
    cx.run_until_parked_with_frame();
}

async fn drain(c: &mut Coordinator, cx: &mut AsyncApp) {
    assert!(!c.drain_inputs(cx, None, &mut false, &mut false).await);
}

#[gpui::test]
async fn reopened_gem_links_ignore_queued_close_and_wheel_as_notes_and_levels_change(
    app: &mut TestAppContext,
) {
    let _leaks = LeakCheck::new(app);
    let links = TestHwnd::hidden();
    let notes = TestHwnd::hidden();
    let mut c = coordinator(app);
    let mut cx = app.to_async();
    drain(&mut c, &mut cx).await;
    let rect = PhysicalRect {
        x: -4000,
        y: -4000,
        ..LINKS_RECT
    };
    let button = PhysicalRect {
        x: -3500,
        width: 48,
        height: 32,
        ..rect
    };
    let at = button.center();
    show(links.hwnd(), SurfaceKind::GemLinks, rect);
    show(notes.hwnd(), SurfaceKind::PobNotes, button);
    c.windows.hwnds = PanelMap::new(|panel| {
        if panel == Panel::PobNotes {
            notes.hwnd()
        } else {
            Hwnd(0)
        }
    });
    let mut pob = VisualTestContext::from_window(c.guide_window, app);
    pob.run_until_parked_with_frame();
    let generation = c.foreground_epoch.current();
    let next_set = move |id| MenuInput::Hook {
        generation,
        event: HookEvent::Mouse(MouseEvent::LinksWheel { id, up: false }),
    };
    let (tx, close) = async_channel::bounded(1);
    let (old, _old_model) = links_popup(app, links.hwnd(), move |id| tx.try_send(id).unwrap());
    let previous_window = old.id();
    let mut old_ui = VisualTestContext::from_window(old.test_handle(), app);
    old_ui.simulate_resize(size(px(360.), px(240.)));
    old_ui.run_until_parked_with_frame();
    c.overlays.gem_links = Some(old);
    let WheelTo::Sets(previous) = c.scene(&cx).wheel(at) else {
        panic!("접힌 메모 위 휠이 젬 링크에 전달되지 않음");
    };
    click(&mut old_ui, "gem-links-close");
    let closed = close.try_recv().unwrap();
    assert_eq!(closed, previous_window);
    drop(old_ui);
    c.close_gem_links_for_replacement(&mut cx);
    assert!(!links.is_visible());
    assert_eq!(c.scene(&cx).wheel(at), WheelTo::Pass);

    show(links.hwnd(), SurfaceKind::GemLinks, rect);
    let queue = c.menu_tx.clone();
    let (new, model) = links_popup(app, links.hwnd(), move |id| {
        queue
            .try_send(MenuInput::Overlay(OverlayInput::GemLinksClose(id)))
            .unwrap();
    });
    let window = new.id();
    assert_ne!(window, previous_window);
    let mut ui = VisualTestContext::from_window(new.test_handle(), app);
    ui.simulate_resize(size(px(360.), px(240.)));
    ui.run_until_parked_with_frame();
    c.overlays.gem_links = Some(new);
    let WheelTo::Sets(current) = c.scene(&cx).wheel(at) else {
        panic!("다시 연 젬 링크가 휠을 받지 못함");
    };
    assert_ne!(current, previous);
    let queue = c.menu_tx.clone();
    let stale = app.spawn(async move |cx| {
        cx.background_executor().simulate_random_delay().await;
        queue.try_send(next_set(previous)).unwrap();
        cx.background_executor().simulate_random_delay().await;
        queue
            .try_send(MenuInput::Overlay(OverlayInput::GemLinksClose(closed)))
            .unwrap();
    });
    let updating = model.clone();
    let level = app.spawn(async move |mut cx| {
        cx.background_executor().simulate_random_delay().await;
        updating.update(&mut cx, |model, cx| {
            let event = LogEvent::LevelUp {
                character: "FixtureWitch".into(),
                level: 18,
            };
            apply_log_event(&mut model.session, &event, 1, None);
            cx.notify();
        });
    });
    app.background_executor().simulate_random_delay().await;
    drain(&mut c, &mut cx).await;
    click(&mut pob, "pob-notes-toggle");
    assert_eq!(c.scene(&cx).wheel(at), WheelTo::Pass);
    stale.await;
    level.await;
    assert_eq!(
        model.read_with(app, |m, _| m.session.active_state().last_level),
        Some(18)
    );
    drain(&mut c, &mut cx).await;
    assert_eq!(
        c.overlays.gem_links.as_ref().map(|popup| popup.id()),
        Some(window)
    );
    ui.run_until_parked_with_frame();
    assert!(ui.debug_bounds("gem-links-required-31").is_none());

    click(&mut pob, "pob-notes-toggle");
    assert_eq!(c.scene(&cx).wheel(at), WheelTo::Sets(current));
    c.menu_tx.try_send(next_set(current)).unwrap();
    drain(&mut c, &mut cx).await;
    ui.run_until_parked_with_frame();
    assert!(
        ui.debug_bounds("gem-links-gem-치명타 시 권능 충전 보조")
            .is_some()
    );
    assert!(ui.debug_bounds("gem-links-required-18").is_none());
    assert!(ui.debug_bounds("gem-links-required-31").is_some());
    click(&mut ui, "gem-links-close");
    drain(&mut c, &mut cx).await;
    assert!(c.overlays.gem_links.is_none());
    assert!(!links.is_visible());
    assert_eq!(c.scene(&cx).wheel(at), WheelTo::Pass);
}
