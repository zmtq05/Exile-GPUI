use super::{
    super::user_window_tests::{attached, coordinator},
    Batch, Coordinator, GroupId, MenuInput, PriceGroup, PriceInput,
};
use crate::{
    app::{
        TrackingInput,
        windows::{Panel, PanelMap},
    },
    omni::{MenuRequest, PasteState},
    overlay::TestHwnd,
    paste::PasteOutcome,
    ui::leak_check::LeakCheck,
};
use exile_core::{geometry::PhysicalRect, input::scene::SurfaceKind, stash_ninja::Price};
use exile_platform::{
    Hwnd,
    hook::{EndedMode, HookEvent},
    window::{self, WindowMode},
};
use gpui::{AsyncApp, TestAppContext, TestBackgroundExecutorExt as _};
use std::{sync::Arc, time::Instant};

fn scroll(paste: &mut PasteState, epoch: u32) -> u64 {
    let pick = paste
        .pick_generated("검색".into(), vec!["A".into(), "B".into()])
        .unwrap()
        .unwrap();
    paste.set_mode_ticket(&pick, 11);
    let done = PasteOutcome::Done {
        id: pick.id,
        restored: true,
    };
    let ticket = paste.wheel_ticket(&done);
    assert!(paste.outcome(done).is_some());
    assert!(paste.start_wheel(ticket, |_| Some(epoch)));
    paste
        .step_for_epoch(false, epoch, Default::default())
        .unwrap()
        .unwrap()
        .id
}

fn prices(batch: Batch, name: &str, time: u64) -> MenuInput {
    let price = Price {
        name: name.into(),
        units: [Some(1.); 3],
        trend: vec![],
    };
    MenuInput::Prices(PriceInput::Fetched {
        groups: batch.groups,
        league: batch.league,
        leagues: None,
        results: vec![Ok(Some(PriceGroup {
            fetched_unix_secs: time,
            prices: [("orb".to_owned(), price)].into(),
            ..Default::default()
        }))],
    })
}

async fn drain(c: &mut Coordinator, cx: &mut AsyncApp) {
    assert!(!c.drain_inputs(cx, None, &mut false, &mut false).await);
}

#[gpui::test]
async fn omni_old_escape_wheel_end_and_prices_leave_the_new_search_intact(
    app: &mut TestAppContext,
) {
    let _leaks = LeakCheck::new(app);
    let search = TestHwnd::hidden();
    window::adopt(
        search.hwnd(),
        WindowMode::Interactive,
        Some(SurfaceKind::Search),
    )
    .unwrap();
    window::place_now(
        search.hwnd(),
        PhysicalRect {
            x: -4000,
            y: -4000,
            width: 320,
            height: 180,
        },
    )
    .unwrap();
    window::try_show(search.hwnd()).unwrap();

    let mut c = coordinator(app);
    let mut cx = app.to_async();
    c.attached = Some(attached());
    c.windows.hwnds = PanelMap::new(|p| {
        if p == Panel::Search {
            search.hwnd()
        } else {
            Hwnd(0)
        }
    });
    Arc::make_mut(&mut c.settings).prices.league_poe1 = "A".into();
    let (saves, saved) = async_channel::bounded(2);
    c.prices.saves = Some(saves);
    drain(&mut c, &mut cx).await;

    let group = GroupId::Currency;
    let old = c.prices.begin(&[group], "A", 100).unwrap();
    let generation = c.foreground_epoch.current();
    c.menu_state.open = Some(MenuRequest::All);
    c.menu_state.set_search_opening(41);
    let old_esc = c.scene(&cx).escape(false).unwrap();
    let pending = scroll(&mut c.paste_state, 7);
    c.foreground_epoch.foreground(false);
    c.menu_tx
        .try_send(MenuInput::Tracking(TrackingInput::Foreground {
            attachment_id: 1,
            generation,
            on: false,
            observed_at: Instant::now(),
            input_age: None,
        }))
        .unwrap();
    c.prices.cancel(&mut c.windows.notices);
    drain(&mut c, &mut cx).await;
    assert!(c.menu_state.open.is_none());
    assert!(c.paste_state.pending_id().is_none());
    assert!(c.paste_state.wheel.is_none());

    c.foreground_epoch.foreground(true);
    c.menu_state.open = Some(MenuRequest::Universal);
    c.menu_state.set_search_opening(42);
    let fresh_esc = c.scene(&cx).escape(false).unwrap();
    assert_ne!(old_esc, fresh_esc);
    let current = scroll(&mut c.paste_state, 8);
    let fresh = c.prices.begin(&[group], "A", 101).unwrap();
    let hook = |event, generation| MenuInput::Hook { event, generation };
    let end = |epoch| HookEvent::ModeEnded(EndedMode::Wheel { epoch });
    let inputs = [
        hook(HookEvent::Close(old_esc), generation),
        hook(end(7), generation),
        prices(old, "이전", 103),
        prices(fresh, "현재", 102),
    ];
    let sends = inputs.map(|input| {
        let tx = c.menu_tx.clone();
        app.spawn(async move |cx| {
            cx.background_executor().simulate_random_delay().await;
            tx.try_send(input).unwrap();
        })
    });
    futures::future::join_all(sends).await;
    drain(&mut c, &mut cx).await;
    assert!(
        c.paste_state
            .outcome(PasteOutcome::Done {
                id: pending,
                restored: true
            })
            .is_none()
    );
    assert_eq!(c.menu_state.search_opening(), Some(42));
    assert_eq!(c.paste_state.pending_id(), Some(current));
    assert_eq!(
        saved.try_recv().unwrap().groups[&group].prices["orb"].name,
        "현재"
    );
    assert_eq!(c.prices.cache.groups[&group].prices["orb"].name, "현재");
    assert!(saved.is_empty());
    assert!(c.prices.requests.idle());

    let generation = c.foreground_epoch.current();
    c.menu_tx
        .try_send(hook(HookEvent::Close(fresh_esc), generation))
        .unwrap();
    c.menu_tx.try_send(hook(end(8), generation)).unwrap();
    drain(&mut c, &mut cx).await;
    assert!(c.menu_state.open.is_none());
    assert!(c.paste_state.pending_id().is_none());
    assert!(c.paste_state.wheel.is_none());
    c.detach_game(&mut cx).await;
}
