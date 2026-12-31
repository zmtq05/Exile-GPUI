use super::*;
use crate::ui::leak_check::LeakCheck;
use exile_core::map_tracker::MapTracker;
use gpui::{AppContext as _, TestAppContext, TestBackgroundExecutorExt as _};

const WAVES: u64 = 8;
const BURSTS: u32 = 4;
const DEATHS_PER_BURST: u32 = 16;

fn death() -> LogMessage {
    LogMessage::Event(LogEvent::PlayerDeath {
        character: "가짜인물".into(),
    })
}

fn toggle(observed_at: Instant) -> MenuInput {
    MenuInput::Tracking(TrackingInput::TogglePause {
        observed_at,
        foreground: true,
        input_age: Some(Duration::ZERO),
    })
}

fn replay(
    model: &gpui::Entity<SessionModel>,
    app: &mut TestAppContext,
    tracker: &mut MapTracker,
    inbox: &mut Inbox,
    at: Instant,
) {
    model.update(app, |model, _| {
        LogCutoff {
            closed_at: at,
            input_age: Some(Duration::ZERO),
        }
        .replay(
            &mut model.session,
            Some(tracker),
            Some(SPLIT_ATTACHMENT),
            inbox,
        );
    });
}

fn queue_burst(
    events: &async_channel::Receiver<MenuInput>,
    queue: &async_channel::Sender<MenuInput>,
    start: Instant,
    pause: Instant,
) -> u32 {
    let mut deaths = 0;
    let mut before_pause = None;
    while let Ok(mut event) = events.try_recv() {
        let MenuInput::Tracking(input) = &mut event else {
            panic!("로그 펌프 외부의 입력")
        };
        match input {
            TrackingInput::Log {
                event,
                attachment_id,
                observed_at,
                foreground,
                input_age,
            } => {
                assert_eq!(*attachment_id, SPLIT_ATTACHMENT);
                *observed_at = if before_pause.is_some() { pause } else { start };
                *foreground = true;
                *input_age = Some(Duration::ZERO);
                if matches!(event, LogEvent::PlayerDeath { .. }) {
                    deaths += 1;
                }
            }
            TrackingInput::TogglePause { observed_at, .. } => {
                assert_eq!(*observed_at, pause);
                assert!(before_pause.replace(deaths).is_none());
            }
            TrackingInput::Foreground { .. }
            | TrackingInput::LogStatus { .. }
            | TrackingInput::InitialArea { .. }
            | TrackingInput::StartPatch(_) => panic!("예상하지 않은 로그 입력"),
        }
        queue.try_send(event).unwrap();
    }
    assert_eq!(deaths, BURSTS * DEATHS_PER_BURST + 2);
    let counted = before_pause.unwrap();
    assert!((1..deaths).contains(&counted));
    counted
}

#[gpui::test]
async fn log_bursts_and_repeated_pause_replays_count_each_map_and_split_once(
    app: &mut TestAppContext,
) {
    let _leaks = LeakCheck::new(app);
    let (session, act_change, lost) = campaign_before_queued_act_change();
    let initial = session.area_generation();
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (logs, lines) = async_channel::unbounded();
    let (send, events) = async_channel::unbounded();
    let (notices, warnings) = async_channel::unbounded();
    let pump = app.update(|cx| {
        log_pump(
            cx,
            model.clone(),
            SPLIT_ATTACHMENT,
            0,
            lines,
            notices,
            send.clone(),
        )
    });
    let mut tracker = MapTracker::new();
    let (queue, commands) = async_channel::unbounded();
    let mut inbox = Inbox::new(commands);
    inbox.ready.push_back(act_change);
    queue.try_send(campaign_foreground_loss(lost)).unwrap();
    replay(&model, app, &mut tracker, &mut inbox, lost);
    model.read_with(app, |model, _| assert_campaign_split_trace(&model.session));

    let mut expected = Vec::new();
    for wave in 0..WAVES {
        let start = lost + Duration::from_secs(wave * 3);
        let pause = start + Duration::from_secs(1);
        let resume = start + Duration::from_secs(2);
        let area = format!("MapSyntheticBurst{wave}");
        logs.try_send(LogMessage::Event(LogEvent::AreaGenerated {
            area: AreaId(area.clone()),
            level: 80,
            seed: Some(wave + 1),
        }))
        .unwrap();
        logs.try_send(death()).unwrap();
        app.run_until_parked();

        let tx = logs.clone();
        let burst = app.spawn(async move |cx| {
            for _ in 0..BURSTS {
                cx.background_executor().simulate_random_delay().await;
                for _ in 0..DEATHS_PER_BURST {
                    tx.try_send(death()).unwrap();
                }
            }
        });
        let tx = send.clone();
        let stop = app.spawn(async move |cx| {
            cx.background_executor().simulate_random_delay().await;
            tx.try_send(toggle(pause)).unwrap();
        });
        futures::join!(burst, stop);
        logs.try_send(death()).unwrap();
        app.run_until_parked();

        let counted = queue_burst(&events, &queue, start, pause);
        expected.push((area, counted));
        queue.try_send(toggle(resume)).unwrap();
        queue
            .try_send(MenuInput::Tracking(TrackingInput::Foreground {
                attachment_id: SPLIT_ATTACHMENT + 1,
                generation: wave,
                on: false,
                observed_at: pause,
                input_age: None,
            }))
            .unwrap();
        replay(&model, app, &mut tracker, &mut inbox, pause);
        assert!(model.read_with(app, |model, _| model.session.log_paused()));
        replay(&model, app, &mut tracker, &mut inbox, resume);
        replay(&model, app, &mut tracker, &mut inbox, resume);
        assert!(matches!(
            inbox.next(None, || false),
            Some(MenuInput::Tracking(TrackingInput::Foreground { attachment_id, generation, .. }))
                if attachment_id == SPLIT_ATTACHMENT + 1 && generation == wave
        ));
        assert!(inbox.next(None, || false).is_none());
        model.read_with(app, |model, _| {
            let session = &model.session;
            assert!(!session.log_paused());
            assert_eq!(session.area_generation(), initial + wave + 2);
            assert_eq!(
                session.active_state().campaign_timer.cumulative_splits(),
                [3]
            );
            assert_eq!(session.campaign_timer_display().unwrap().total, 5 + wave);
        });
    }
    drop(logs);
    drop(send);
    pump.await;
    assert!(events.is_closed() && events.is_empty());
    assert!(warnings.is_closed() && warnings.is_empty());
    assert!(tracker.finish_active(lost + Duration::from_secs(WAVES * 3), false, None));
    let runs = tracker.take_run_changes().finished;
    assert_eq!(runs.len(), expected.len());
    for (run, (area, deaths)) in runs.iter().zip(expected) {
        assert_eq!(run.area_id, area);
        assert_eq!(run.elapsed_secs, 1);
        assert_eq!(run.deaths, deaths);
        assert_eq!(run.portals, 1);
    }
    assert!(tracker.take_run_changes().finished.is_empty());
    let released = model.downgrade();
    drop(model);
    app.update(|_| {});
    app.run_until_parked();
    released.assert_released();
}
