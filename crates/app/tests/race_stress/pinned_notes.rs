use super::{super::user_window_tests::coordinator, Coordinator, MenuInput, Panel, PanelMap};
use crate::{overlay::TestHwnd, ui::leak_check::LeakCheck};
use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    input::scene::{SurfaceKind, WheelTo},
    notepad::NotepadStore,
};
use exile_platform::{
    Hwnd,
    hook::{HookEvent, MouseEvent},
    window::{self, WindowMode},
};
use gpui::{AsyncApp, TestAppContext, TestBackgroundExecutorExt as _};

fn wheel(c: &Coordinator, cx: &AsyncApp, at: PhysicalPoint, up: bool) -> MouseEvent {
    let WheelTo::Note { id, index } = c.scene(cx).wheel(at) else {
        panic!("고정 메모 위에 휠 대상이 없음")
    };
    MouseEvent::NotepadWheel { id, index, up }
}

async fn deliver(c: &mut Coordinator, cx: &mut AsyncApp, event: MouseEvent) {
    c.menu_tx
        .try_send(MenuInput::Hook {
            event: HookEvent::Mouse(event),
            generation: c.foreground_epoch.current(),
        })
        .unwrap();
    assert!(!c.drain_inputs(cx, None, &mut false, &mut false).await);
}

fn edit(c: &Coordinator, app: &mut TestAppContext, change: impl FnOnce(&mut NotepadStore)) {
    c.qol.model.update(app, |model, cx| {
        let mut notes = model.notes.clone();
        change(&mut notes);
        assert!(model.save(notes).unwrap());
        cx.notify();
    });
}

#[gpui::test]
async fn queued_wheel_cannot_turn_the_note_that_replaces_the_unpinned_one(
    app: &mut TestAppContext,
) {
    let _leaks = LeakCheck::new(app);
    let native = TestHwnd::hidden();
    let mut c = coordinator(app);
    let mut cx = app.to_async();
    let rect = PhysicalRect {
        x: -4000,
        y: -4000,
        width: 360,
        height: 400,
    };
    let at = PhysicalPoint {
        x: rect.x + 20,
        y: rect.y + 24,
    };
    window::adopt(
        native.hwnd(),
        WindowMode::Passive,
        Some(SurfaceKind::StickyNote),
    )
    .unwrap();
    window::place_now(native.hwnd(), rect).unwrap();
    window::try_show(native.hwnd()).unwrap();
    c.windows.hwnds = PanelMap::new(|panel| {
        if panel == Panel::Notepad {
            native.hwnd()
        } else {
            Hwnd(0)
        }
    });

    let mut notes = NotepadStore::default();
    notes.rename_tab("첫 메모");
    notes.set_body("a\n#\nb");
    notes.toggle_pin(0);
    notes.add_tab();
    notes.rename_tab("둘째 메모");
    notes.set_body("c\n#\nd");
    notes.toggle_pin(1);
    c.qol.model.update(app, |model, cx| {
        assert!(model.save(notes.clone()).unwrap());
        cx.notify();
    });
    let old = wheel(&c, &cx, at, false);
    let queued = wheel(&c, &cx, at, false);
    let model = c.qol.model.clone();
    let unpin = app.spawn(async move |mut cx| {
        cx.background_executor().simulate_random_delay().await;
        notes.toggle_pin(0);
        model.update(&mut cx, |model, cx| {
            assert!(model.save(notes).unwrap());
            cx.notify();
        });
    });
    app.background_executor().simulate_random_delay().await;
    deliver(&mut c, &mut cx, old).await;
    unpin.await;
    deliver(&mut c, &mut cx, queued).await;
    let visible = |cx: &AsyncApp, c: &Coordinator| {
        c.qol.model.read_with(cx, |model, _| {
            let pages = model.pinned_pages();
            assert_eq!(pages.len(), 1);
            pages[0].lines[0].text().to_owned()
        })
    };
    assert_eq!(visible(&cx, &c), "c");
    let fresh = wheel(&c, &cx, at, false);
    edit(&c, app, |notes| notes.rename_tab("제목만 변경"));
    deliver(&mut c, &mut cx, fresh).await;
    assert_eq!(visible(&cx, &c), "d");

    let before_hide = wheel(&c, &cx, at, true);
    window::hide(native.hwnd());
    assert_eq!(c.scene(&cx).wheel(at), WheelTo::Pass);
    window::place_now(native.hwnd(), rect).unwrap();
    window::try_show(native.hwnd()).unwrap();
    deliver(&mut c, &mut cx, before_hide).await;
    assert_eq!(visible(&cx, &c), "d");
    let current = wheel(&c, &cx, at, true);
    deliver(&mut c, &mut cx, current).await;
    assert_eq!(visible(&cx, &c), "c");

    edit(&c, app, |notes| notes.toggle_pin(0));
    let before_edit = wheel(&c, &cx, at, false);
    edit(&c, app, |notes| {
        notes.select_tab(0);
        notes.set_body("한 페이지");
    });
    deliver(&mut c, &mut cx, before_edit).await;
    c.qol.model.read_with(&cx, |model, _| {
        assert_eq!(model.pinned_pages()[1].lines[0].text(), "c");
    });
}
