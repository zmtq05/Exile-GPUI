use std::time::{Duration, Instant};

use exile_core::log::LogEvent;
use exile_platform::hook::{HookEvent, tick_ms};
use gpui::AsyncApp;

use super::Coordinator;
use crate::app::{TrackingInput, pumps::apply_sampled_log_event};

impl Coordinator {
    pub(super) async fn handle_tracking_input(&mut self, cx: &mut AsyncApp, input: TrackingInput) {
        self.track_input(cx, &input);
        let current = self.attached.as_ref().map(|a| a.attachment_id);
        match input {
            TrackingInput::LogStatus {
                attachment_id,
                status,
            } => {
                if current == Some(attachment_id) {
                    self.model.update(cx, |model, cx| {
                        if model.session.apply_log_status(status) {
                            cx.notify();
                        }
                    });
                }
            }
            TrackingInput::Log {
                event,
                attachment_id,
                observed_at,
                foreground,
                input_age,
            } => {
                self.handle_map_event_log(cx, &event, attachment_id);
                let sample = (current == Some(attachment_id)).then_some((
                    observed_at,
                    foreground,
                    input_age,
                ));
                self.handle_session_log(cx, &event, sample).await;
            }
            TrackingInput::Foreground {
                on,
                generation,
                attachment_id,
                observed_at,
                input_age,
            } => {
                if current != Some(attachment_id) {
                    return;
                }
                self.model.update(cx, |model, cx| {
                    if model
                        .session
                        .sample_campaign_timer(observed_at, on, input_age)
                    {
                        cx.notify();
                    }
                });
                if on {
                    self.handle_foreground_gained(cx, generation).await;
                } else {
                    self.dismiss_item_menu(cx, HookEvent::Foreground(on));
                    self.handle_foreground_lost(cx);
                }
            }
            TrackingInput::TogglePause { .. } => self.sync_log_pause(cx).await,
            TrackingInput::StartPatch(patch) => self.handle_start_patch(cx, patch.as_deref()),
            TrackingInput::InitialArea {
                attachment_id,
                area,
            } => {
                if current == Some(attachment_id) {
                    self.model.update(cx, |model, cx| {
                        if model.session.restore_guide_area(&area) {
                            cx.notify();
                        }
                    });
                }
            }
        }
    }

    async fn handle_session_log(
        &mut self,
        cx: &mut AsyncApp,
        event: &LogEvent,
        sample: Option<(Instant, bool, Option<Duration>)>,
    ) {
        // 가이드를 다시 켰을 때 배치도와 미궁이 지난 지역을 쓰지 않도록 꺼져 있어도 지역은 따라간다.
        self.lab.on_log(event);
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        let watch_tree = matches!(event, LogEvent::LevelUp { .. }) && self.overlays.tree.active();
        let (entered_coast, tree_before) = self.model.update(cx, |model, cx| {
            let paused = model.session.guide_paused();
            let tree_before = watch_tree.then(|| {
                (
                    model.session.active_slot(),
                    model.session.active_state().tree_stage,
                )
            });
            let entered =
                apply_sampled_log_event(&mut model.session, event, tick_ms(), hook, sample);
            // 슬롯을 기다리던 선택 창은 로그가 슬롯을 정하면 할 일이 없다. PoB를 가져오는 중이면 둔다.
            let mut slots = self.slots.borrow_mut();
            if paused
                && !model.session.guide_paused()
                && slots.pending_guide_import(&model.session).is_none()
            {
                slots.close(&mut model.session);
            }
            cx.notify();
            (entered, tree_before)
        });
        if let Some(before) = tree_before
            && let Some(target) = self.attached.as_ref().and_then(|a| {
                a.tree_target(
                    &self.app_state.saved.value,
                    self.settings_store
                        .read_with(cx, |s, _| s.live().ui.font_size),
                    self.foreground_epoch.current(),
                )
            })
        {
            let result = self
                .overlays
                .tree
                .on_level_up(cx, &self.model, before, &target)
                .await;
            self.finish_tree_request(cx, result);
        }
        if matches!(event, LogEvent::LevelUp { .. })
            && let Some(
                request @ (crate::omni::MenuRequest::All | crate::omni::MenuRequest::Detected(_)),
            ) = &self.menu_state.open
            && self.model.read_with(cx, |model, cx| {
                self.menu.read(cx).rows
                    != crate::ui::search_menu::rows_for(
                        model.session.search_context(),
                        request,
                        &self.search,
                        self.settings.guide.enabled,
                        &|_| false,
                    )
            })
        {
            self.menu_state.close_search();
        }
        self.yield_for_forced_redraw(cx).await;
        if entered_coast {
            self.sync_input_view(cx);
            self.select_guide(cx, crate::app::slots::GuideSelectInput::Start);
        }
    }

    fn handle_start_patch(&mut self, cx: &mut AsyncApp, patch: Option<&str>) {
        self.model.update(cx, |model, cx| {
            model.session.apply_start_patch(patch);
            cx.notify();
        });
        log::info!("start patch={}", patch.unwrap_or("unknown"));
    }
}

#[test]
fn log_status_waits_for_the_queued_event() {
    use super::super::user_window_tests::{attached, coordinator};
    use crate::app::{MenuInput, pumps::log_pump};
    use exile_platform::log_reader::{LogMessage, LogStatus};

    let mut app = gpui::TestAppContext::single();
    let mut c = coordinator(&mut app);
    c.attached = Some(attached());
    let (logs, rx) = async_channel::unbounded();
    let (notices, _rx) = async_channel::unbounded();
    let _pump =
        app.update(|cx| log_pump(cx, c.model.clone(), 1, 0, rx, notices, c.menu_tx.clone()));
    logs.try_send(LogMessage::Event(LogEvent::LevelUp {
        character: "Synthetic".into(),
        level: 7,
    }))
    .unwrap();
    let stale = LogStatus::Stale {
        path: "synthetic.log".into(),
    };
    logs.try_send(LogMessage::Status(stale.clone())).unwrap();
    app.run_until_parked();

    let mut cx = app.to_async();
    let model = c.model.clone();
    let state = |cx: &AsyncApp| {
        model.read_with(cx, |m, _| {
            (
                m.session.search_context().level,
                m.session.log_status().clone(),
            )
        })
    };
    let drain_one = |c: &mut Coordinator, cx: &mut AsyncApp| {
        let Some(MenuInput::Tracking(input)) = c.inbox.next(None, || false) else {
            panic!("expected tracking input");
        };
        futures::executor::block_on(c.handle_tracking_input(cx, input));
    };
    assert_eq!(state(&cx), (None, LogStatus::Healthy));
    drain_one(&mut c, &mut cx);
    assert_eq!(state(&cx), (Some(7), LogStatus::Healthy));
    drain_one(&mut c, &mut cx);
    assert_eq!(state(&cx), (Some(7), stale));
}

#[test]
fn initial_area_waits_for_earlier_log_status_recovery() {
    use super::super::user_window_tests::{attached, coordinator};
    use crate::app::{MenuInput, pumps::log_pump};
    use exile_platform::log_reader::{LogMessage, LogStatus};
    use std::io;

    let mut app = gpui::TestAppContext::single();
    let mut c = coordinator(&mut app);
    let mut cx = app.to_async();
    c.model.update(&mut cx, |m, _| m.session.attach_log());
    c.attached = Some(attached());
    let (logs, rx) = async_channel::unbounded();
    let (notices, _rx) = async_channel::unbounded();
    let _pump =
        app.update(|cx| log_pump(cx, c.model.clone(), 1, 0, rx, notices, c.menu_tx.clone()));
    logs.try_send(LogMessage::Status(LogStatus::Unreadable {
        path: "synthetic.log".into(),
        kind: io::ErrorKind::NotFound,
        reason: "missing".into(),
    }))
    .unwrap();
    logs.try_send(LogMessage::Status(LogStatus::Healthy))
        .unwrap();
    logs.try_send(LogMessage::InitialArea("1_1_town".into()))
        .unwrap();
    app.run_until_parked();

    while let Some(MenuInput::Tracking(input)) = c.inbox.next(None, || false) {
        futures::executor::block_on(c.handle_tracking_input(&mut cx, input));
    }
    assert!(c.model.read_with(&cx, |m, _| m.session.town_confirmed()));
}

#[test]
fn delayed_initial_area_after_log_pause_resume_is_ignored() {
    use super::super::user_window_tests::{attached, coordinator};
    use crate::app::{MenuInput, pumps::log_pump};
    use exile_platform::log_reader::LogMessage;

    let mut app = gpui::TestAppContext::single();
    let mut c = coordinator(&mut app);
    let mut cx = app.to_async();
    c.model.update(&mut cx, |m, _| m.session.attach_log());
    c.attached = Some(attached());
    let (logs, rx) = async_channel::unbounded();
    let (notices, _rx) = async_channel::unbounded();
    let _pump =
        app.update(|cx| log_pump(cx, c.model.clone(), 1, 0, rx, notices, c.menu_tx.clone()));
    for _ in 0..2 {
        c.model.update(&mut cx, |m, _| {
            m.session.toggle_log_pause(Instant::now(), None)
        });
    }
    logs.try_send(LogMessage::InitialArea("1_1_town".into()))
        .unwrap();
    app.run_until_parked();

    while let Some(MenuInput::Tracking(input)) = c.inbox.next(None, || false) {
        futures::executor::block_on(c.handle_tracking_input(&mut cx, input));
    }
    assert!(!c.model.read_with(&cx, |m, _| m.session.town_confirmed()));
}

#[test]
fn level_up_dismisses_only_an_obsolete_vendor_menu() {
    use crate::{
        omni::MenuRequest,
        ui::search_menu::{MenuRow, rows_for},
    };
    use exile_core::{
        game::Game,
        search_strings::{SearchStrings, default_toml},
    };
    let mut app = gpui::TestAppContext::single();
    let mut c = super::super::user_window_tests::coordinator(&mut app);
    let mut cx = app.to_async();
    c.search = SearchStrings::parse(
        std::path::Path::new("search.toml"),
        default_toml(Game::Poe2),
    )
    .unwrap();
    let level_up = |c: &mut Coordinator, cx: &mut AsyncApp, level| {
        futures::executor::block_on(c.handle_session_log(
            cx,
            &LogEvent::LevelUp {
                character: "Synthetic".into(),
                level,
            },
            None,
        ));
    };
    let rows = |c: &Coordinator, cx: &AsyncApp| {
        c.model.read_with(cx, |m, _| {
            rows_for(
                m.session.search_context(),
                &MenuRequest::All,
                &c.search,
                c.settings.guide.enabled,
                &|_| false,
            )
        })
    };
    level_up(&mut c, &mut cx, 20);
    let initial = rows(&c, &cx);
    assert!(matches!(initial[0], MenuRow::Item { entry_index: 0, .. }));
    c.menu
        .update(&mut cx, |view, cx| view.set_rows(initial, cx));
    c.menu_state.open = Some(MenuRequest::All);
    c.menu_state.arm_search_dismissal(42, || {});
    level_up(&mut c, &mut cx, 21);
    assert_eq!(c.menu_state.open, Some(MenuRequest::All));
    level_up(&mut c, &mut cx, 22);
    assert_eq!(c.menu_state.open, None);
    assert_eq!(c.menu_state.search_dismissal(), None);
    assert!(matches!(
        rows(&c, &cx)[0],
        MenuRow::Item { entry_index: 1, .. }
    ));
}
