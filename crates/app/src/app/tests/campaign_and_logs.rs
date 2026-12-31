#[path = "../../../tests/race_stress/logs.rs"]
mod race_stress;

use super::*;
use crate::app::coordinator::LogCutoff;

#[test]
fn automatic_switch_preserves_playtime_through_login() {
    let mut session = reconnect_session(slot_with_saved_area("1_1_town"));
    session.track_character(1, "Alpha").unwrap();
    session.track_character(2, "Bravo").unwrap();
    session.set_slot_switch(true);
    session.set_campaign_timer_enabled(true);
    assert!(
        session
            .toggle_campaign_timer(|| "synthetic".into())
            .unwrap()
    );
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    session.sample_campaign_timer(start, true, Some(Duration::ZERO));
    session.sample_campaign_timer(at(800), true, Some(Duration::ZERO));
    apply_sampled_log_event(
        &mut session,
        &LogEvent::LoginServerConnected,
        0,
        None,
        Some((at(1300), true, Some(Duration::ZERO))),
    );
    session.sample_campaign_timer(at(2300), true, Some(Duration::ZERO));
    session.apply_log(
        &LogEvent::LevelUp {
            character: "Bravo".into(),
            level: 7,
        },
        0,
    );
    assert_eq!(session.active_slot(), 2);
    let mut expected = CampaignTimer::default();
    expected.start(|| "synthetic".into());
    expected.elapse(Duration::from_millis(1300));
    assert_eq!(session.slot_state(1).unwrap().campaign_timer, expected);
}

#[test]
fn log_replacement_keeps_controls_without_sending_them_back() {
    let (_, area, at) = campaign_before_queued_act_change();
    let (tx, rx) = async_channel::unbounded();
    let mut inbox = Inbox::new(rx);
    inbox
        .ready
        .push_back(MenuInput::Settings(7, SettingsEvent::Close));
    inbox
        .ready
        .push_back(MenuInput::Tracking(TrackingInput::StartPatch(None)));
    tx.try_send(area).unwrap();
    tx.try_send(MenuInput::Tracking(TrackingInput::LogStatus {
        attachment_id: 1,
        status: LogStatus::Healthy,
    }))
    .unwrap();
    tx.try_send(campaign_foreground_loss(at)).unwrap();
    tx.try_send(MenuInput::Tracking(TrackingInput::TogglePause {
        observed_at: at,
        foreground: false,
        input_age: None,
    }))
    .unwrap();
    tx.try_send(MenuInput::Apply(ApplyResult::Applied)).unwrap();
    inbox.discard_log();
    assert!(tx.is_empty(), "남은 명령을 발신 채널로 돌려보냈다");
    tx.try_send(MenuInput::GameSwitch).unwrap();
    let mut next = || inbox.next(None, || false);
    assert!(matches!(
        next(),
        Some(MenuInput::Settings(7, SettingsEvent::Close))
    ));
    assert!(matches!(
        next(),
        Some(MenuInput::Tracking(TrackingInput::Foreground { .. }))
    ));
    assert!(matches!(
        next(),
        Some(MenuInput::Tracking(TrackingInput::TogglePause { .. }))
    ));
    assert!(matches!(
        next(),
        Some(MenuInput::Apply(ApplyResult::Applied))
    ));
    assert!(matches!(next(), Some(MenuInput::GameSwitch)));
    assert!(next().is_none());
}

#[test]
fn tracking_scan_leaves_arrivals_after_its_snapshot_in_the_channel() {
    let (tx, rx) = async_channel::unbounded();
    let mut inbox = Inbox::new(rx);
    tx.try_send(MenuInput::Tracking(TrackingInput::StartPatch(None)))
        .unwrap();
    inbox.retain_commands(|_| {
        tx.try_send(MenuInput::GameSwitch).unwrap();
        false
    });
    assert_eq!(tx.len(), 1);
    assert!(matches!(
        inbox.next(None, || false),
        Some(MenuInput::GameSwitch)
    ));
    assert!(inbox.next(None, || false).is_none());
}

#[test]
fn departure_keeps_older_settings_commands_before_a_new_game_switch() {
    let (mut session, area, lost_at) = campaign_before_queued_act_change();
    let (tx, rx) = async_channel::unbounded();
    let mut inbox = Inbox::new(rx);
    tx.try_send(area).unwrap();
    tx.try_send(MenuInput::Apply(ApplyResult::Applied)).unwrap();
    inbox
        .ready
        .push_back(MenuInput::Settings(7, SettingsEvent::Close));
    LogCutoff {
        closed_at: lost_at,
        input_age: Some(Duration::ZERO),
    }
    .replay(&mut session, None, Some(SPLIT_ATTACHMENT), &mut inbox);
    tx.try_send(MenuInput::GameSwitch).unwrap();
    let mut next = || inbox.next(None, || false);
    assert!(matches!(
        next(),
        Some(MenuInput::Settings(7, SettingsEvent::Close))
    ));
    assert!(matches!(
        next(),
        Some(MenuInput::Apply(ApplyResult::Applied))
    ));
    assert!(matches!(next(), Some(MenuInput::GameSwitch)));
    assert!(next().is_none());
}

#[test]
fn detach_replays_the_ready_area_before_queued_foreground_loss() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let before = session.area_generation();
    let (tx, rx) = async_channel::unbounded();
    let mut inbox = Inbox::new(rx);
    tx.try_send(campaign_foreground_loss(lost_at)).unwrap();
    inbox.ready.push_back(act_change);
    LogCutoff {
        closed_at: lost_at + Duration::from_secs(1),
        input_age: Some(Duration::from_secs(5)),
    }
    .replay(&mut session, None, Some(SPLIT_ATTACHMENT), &mut inbox);
    assert!(inbox.next(None, || false).is_none());
    assert_eq!(session.area_generation(), before + 1);
    assert_campaign_split_trace(&session);
}

#[test]
fn quit_replays_queued_area_and_foreground_before_closing_campaign_clock() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let before = session.area_generation();
    let (tx, rx) = async_channel::unbounded();
    let mut inbox = Inbox::new(rx);
    tx.try_send(act_change).unwrap();
    tx.try_send(campaign_foreground_loss(lost_at)).unwrap();
    LogCutoff {
        closed_at: lost_at + Duration::from_secs(1),
        input_age: Some(Duration::from_secs(5)),
    }
    .replay(&mut session, None, Some(SPLIT_ATTACHMENT), &mut inbox);
    assert!(inbox.next(None, || false).is_none());
    assert_eq!(session.area_generation(), before + 1);
    assert_campaign_split_trace(&session);
}

#[test]
fn departure_replay_saves_the_same_campaign_splits_after_a_slow_join() {
    for join_delay in [Duration::ZERO, Duration::from_secs(5)] {
        let (mut session, act_change, closed_at) = campaign_before_queued_act_change();
        let (tx, rx) = async_channel::unbounded();
        let mut inbox = Inbox::new(rx);
        tx.try_send(act_change).unwrap();
        LogCutoff {
            closed_at,
            input_age: Some(Duration::from_secs(4)),
        }
        .replay(&mut session, None, Some(SPLIT_ATTACHMENT), &mut inbox);

        tx.try_send(campaign_foreground_loss(closed_at + join_delay))
            .unwrap();
        LogCutoff {
            closed_at,
            input_age: Some(Duration::from_secs(4)),
        }
        .replay(&mut session, None, Some(SPLIT_ATTACHMENT), &mut inbox);

        assert!(inbox.next(None, || false).is_none());
        assert_campaign_split_trace(&session);
    }
}

#[test]
fn departure_applies_other_attachments_area_without_borrowing_its_clock() {
    for departing in [None, Some(SPLIT_ATTACHMENT + 1)] {
        let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
        let (_tx, rx) = async_channel::unbounded();
        let mut inbox = Inbox::new(rx);
        inbox.ready.push_back(act_change);
        inbox.ready.push_back(campaign_foreground_loss(lost_at));
        LogCutoff {
            closed_at: lost_at + Duration::from_secs(1),
            input_age: Some(Duration::ZERO),
        }
        .replay(&mut session, None, departing, &mut inbox);
        let timer = &session.active_state().campaign_timer;
        assert_eq!(timer.cumulative_splits(), [0]);
        assert_eq!(timer.display(Game::Poe1, true).total, 5);
        assert!(matches!(
            inbox.next(None, || false),
            Some(MenuInput::Tracking(TrackingInput::Foreground { .. }))
        ));
        assert!(inbox.next(None, || false).is_none());
    }
}

#[test]
fn campaign_departure_ignores_samples_observed_after_cutoff() {
    for late_area in [false, true] {
        let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
        let (_tx, rx) = async_channel::unbounded();
        let mut inbox = Inbox::new(rx);
        let late = if late_area {
            act_change
        } else {
            campaign_foreground_loss(lost_at)
        };
        let closed_at = lost_at - Duration::from_secs(2);
        inbox.ready.push_back(late);
        LogCutoff {
            closed_at,
            input_age: Some(Duration::from_secs(2)),
        }
        .replay(&mut session, None, Some(SPLIT_ATTACHMENT), &mut inbox);
        assert_eq!(session.campaign_timer_display().unwrap().total, 2);
        if late_area {
            assert_eq!(
                session.active_state().campaign_timer.cumulative_splits(),
                [2]
            );
        }
    }
}

#[test]
fn departure_replays_log_pause_before_the_act_split_and_preserves_the_toggle() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let start = lost_at - Duration::from_secs(4);
    let pause_at = start + Duration::from_secs(2);
    let cutoff = start + Duration::from_secs(5);
    let (tx, rx) = async_channel::unbounded();
    let mut inbox = Inbox::new(rx);
    tx.try_send(act_change).unwrap();
    tx.try_send(MenuInput::Tracking(TrackingInput::TogglePause {
        observed_at: cutoff + Duration::from_secs(1),
        foreground: true,
        input_age: Some(Duration::ZERO),
    }))
    .unwrap();
    inbox
        .ready
        .push_back(MenuInput::Tracking(TrackingInput::TogglePause {
            observed_at: pause_at,
            foreground: true,
            input_age: Some(Duration::ZERO),
        }));
    LogCutoff {
        closed_at: cutoff,
        input_age: Some(Duration::ZERO),
    }
    .replay(&mut session, None, Some(SPLIT_ATTACHMENT), &mut inbox);
    assert!(matches!(inbox.next(None, || false),
        Some(MenuInput::Tracking(TrackingInput::TogglePause { observed_at, .. })) if observed_at > cutoff));
    assert!(inbox.next(None, || false).is_none());
    assert!(session.log_paused());
    assert_eq!(session.campaign_timer_display().unwrap().total, 2);
    assert_eq!(
        session.active_state().campaign_timer.cumulative_splits(),
        [2]
    );
}

#[test]
fn departure_replays_log_resume_before_foreground_and_keeps_the_existing_split() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let (tx, rx) = async_channel::unbounded();
    let mut inbox = Inbox::new(rx);
    let at = |secs| lost_at + Duration::from_secs(secs);
    for secs in [0, 3] {
        tx.try_send(MenuInput::Tracking(TrackingInput::TogglePause {
            observed_at: at(secs),
            foreground: true,
            input_age: Some(Duration::ZERO),
        }))
        .unwrap();
    }
    tx.try_send(MenuInput::Tracking(TrackingInput::Foreground {
        generation: 0,
        attachment_id: SPLIT_ATTACHMENT,
        on: true,
        observed_at: at(4),
        input_age: Some(Duration::ZERO),
    }))
    .unwrap();
    inbox.ready.push_back(act_change);
    LogCutoff {
        closed_at: at(6),
        input_age: Some(Duration::ZERO),
    }
    .replay(&mut session, None, Some(SPLIT_ATTACHMENT), &mut inbox);
    assert!(!session.log_paused());
    assert_eq!(session.campaign_timer_display().unwrap().total, 6);
    assert_eq!(
        session.active_state().campaign_timer.cumulative_splits(),
        [3]
    );
}

#[test]
fn campaign_log_pause_closes_the_interval_and_resumes_with_a_fresh_sample() {
    let (mut session, _, lost_at) = campaign_before_queued_act_change();
    let at = |seconds| lost_at + Duration::from_secs(seconds);
    session.toggle_log_pause(at(0), Some(Duration::ZERO));
    let paused_total = session.campaign_timer_display().unwrap().total;
    assert_eq!(paused_total, 4);
    assert!(!session.sample_campaign_timer(at(1), true, Some(Duration::ZERO)));
    assert!(!session.sample_campaign_timer(at(2), false, Some(Duration::ZERO)));
    assert_eq!(
        session.campaign_timer_display().unwrap().total,
        paused_total
    );
    session.toggle_log_pause(at(3), Some(Duration::ZERO));
    assert!(!session.sample_campaign_timer(at(3), true, Some(Duration::ZERO)));
    assert!(session.sample_campaign_timer(at(4), true, Some(Duration::ZERO)));
    assert_eq!(
        session.campaign_timer_display().unwrap().total,
        paused_total + 1
    );
}

#[test]
fn hookless_foreground_loss_queues_one_sample_after_the_act_change() {
    let (mut session, act_change, lost_at) = campaign_before_queued_act_change();
    let (tx, rx) = async_channel::unbounded();
    tx.try_send(act_change).unwrap();
    let epoch = omni::ForegroundEpoch::default();
    let mut foreground = true;
    let mut poll = || {
        queue_fallback_foreground(
            &tx,
            &epoch,
            &mut foreground,
            SPLIT_ATTACHMENT,
            false,
            lost_at,
            Some(Duration::from_secs(4)),
        )
    };
    assert!(poll());
    assert!(!poll());
    assert!(!foreground);
    assert_eq!(epoch.current(), 1);
    assert_eq!(rx.len(), 2);

    let mut inbox = Inbox::new(rx);
    while let Some(input) = inbox.next(None, || false) {
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "이 시험이 다루는 입력만 고른다"
        )]
        match input {
            MenuInput::Tracking(TrackingInput::Log {
                event,
                observed_at,
                foreground,
                input_age,
                ..
            }) => {
                apply_sampled_log_event(
                    &mut session,
                    &event,
                    0,
                    None,
                    Some((observed_at, foreground, input_age)),
                );
            }
            MenuInput::Tracking(TrackingInput::Foreground {
                attachment_id,
                generation,
                observed_at,
                on,
                input_age,
            }) => {
                assert_eq!(attachment_id, SPLIT_ATTACHMENT);
                assert_eq!(generation, epoch.current());
                assert!(session.sample_campaign_timer(observed_at, on, input_age));
            }
            _ => unreachable!(),
        }
    }
    assert_campaign_split_trace(&session);
}

#[test]
fn log_timestamp_invalidates_only_debug_unless_status_changes() {
    use crate::ui::{DebugPanel, GuidePanel, icon_set::IconSet, theme::Theme};
    use exile_core::log::LogTime;
    use gpui::TestAppContext;

    let session = reconnect_session(SlotState::default());
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default()));
        cx.set_global(IconSet::load(&session.pack().dir));
    });
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (guide, _) = cx.add_window_view(|_, cx| GuidePanel::new(model.clone(), cx));
    let (debug, _) = cx.add_window_view(|_, cx| DebugPanel::new(model.clone(), cx));
    cx.run_until_parked();

    let guide_updates = Rc::new(Cell::new(0));
    let debug_updates = Rc::new(Cell::new(0));
    let _guide_observation = cx.update(|cx| {
        let count = Rc::clone(&guide_updates);
        cx.observe(&guide, move |_, _| count.set(count.get() + 1))
    });
    let _debug_observation = cx.update(|cx| {
        let count = Rc::clone(&debug_updates);
        cx.observe(&debug, move |_, _| count.set(count.get() + 1))
    });

    let (logs, log_rx) = async_channel::unbounded();
    let (menus, menu_rx) = async_channel::unbounded();
    let (notices, _notice_rx) = async_channel::unbounded();
    let _pump = cx.update(|cx| log_pump(cx, model.clone(), 1, 0, log_rx, notices, menus));
    let time = |second| LogTime {
        year: 2026,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second,
    };
    let timestamp = |second| logs.try_send(LogMessage::LastLine(time(second))).unwrap();
    let counts = || (guide_updates.get(), debug_updates.get());

    timestamp(1);
    cx.run_until_parked();
    assert_eq!(counts(), (0, 1));
    timestamp(1);
    cx.run_until_parked();
    assert_eq!(counts(), (0, 1));

    let entered = LogEvent::AreaEntered {
        name: "가상의 회랑".into(),
    };
    logs.try_send(LogMessage::Event(entered.clone())).unwrap();
    timestamp(2);
    timestamp(3);
    cx.run_until_parked();
    assert_eq!(counts(), (0, 2));
    assert!(matches!(
        menu_rx.try_recv().unwrap(),
        MenuInput::Tracking(TrackingInput::Log { attachment_id: 1, event, .. }) if event == entered
    ));
    assert_eq!(
        model.read_with(&cx, |model, _| model.debug.last_log_line),
        Some(time(3))
    );

    timestamp(4);
    logs.try_send(LogMessage::Status(LogStatus::Stale {
        path: PathBuf::from("synthetic.log"),
    }))
    .unwrap();
    cx.run_until_parked();
    assert_eq!(counts(), (0, 3));
    assert!(matches!(
        menu_rx.try_recv().unwrap(),
        MenuInput::Tracking(TrackingInput::LogStatus {
            attachment_id: 1,
            status: LogStatus::Stale { .. },
        })
    ));
    assert_eq!(
        model.read_with(&cx, |model, _| (
            model.debug.last_log_line,
            model.session.log_status().clone()
        )),
        (Some(time(4)), LogStatus::Healthy)
    );

    model.update(&mut cx, |model, _| model.force_redraw = true);
    timestamp(5);
    cx.run_until_parked();
    assert_eq!(counts(), (1, 4));
    timestamp(5);
    cx.advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    assert_eq!(counts(), (1, 4));
}

#[test]
fn hidden_guide_keeps_log_progress() {
    use exile_core::input::Action;
    use gpui::TestAppContext;
    let key = |phase| HookEvent::Action {
        action: Action {
            key: ActionKey::ToggleGuide,
            phase,
        },
        at: 0,
        mode_ticket: 0,
        alt: false,
    };
    let (pack, guide) = app_fixtures();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let path = home.join("state/app.json");
    let restore = || {
        restore_startup_session(
            home,
            &path,
            pack.clone(),
            guide.clone(),
            &Settings::default(),
        )
        .unwrap()
    };
    let (mut state, session) = restore();
    let mut cx = TestAppContext::single();
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let (hooks, hook_rx) = async_channel::unbounded();
    let (menus, menu_rx) = async_channel::unbounded();
    let (logs, log_rx) = async_channel::unbounded();
    let (notices, _notices_rx) = async_channel::unbounded();
    let (worker, _outcomes) = PasteWorker::start(Win32Backend, 0);
    let epoch = Rc::new(omni::ForegroundEpoch::default());
    let _hook_task = cx.update(|cx| {
        hook_pump(
            cx,
            model.clone(),
            hook_rx,
            menus.clone(),
            Rc::new(worker),
            epoch.clone(),
            unused_hook_feedback(),
        )
    });
    let _log_task =
        cx.update(|cx| log_pump(cx, model.clone(), 1, 0, log_rx, notices, menus.clone()));
    let mut observe = |state: &mut RuntimeAppState| {
        cx.run_until_parked();
        let foreground = model.read_with(&cx, |m, _| m.debug.game_foreground);
        while let Ok(event) = menu_rx.try_recv() {
            #[expect(
                clippy::wildcard_enum_match_arm,
                reason = "이 시험이 다루는 입력만 고른다"
            )]
            match event {
                MenuInput::Tracking(TrackingInput::Log { event, .. }) => {
                    model.update(&mut cx, |m, _| {
                        apply_log_event(&mut m.session, &event, tick_ms(), None);
                    });
                }
                MenuInput::Hook {
                    event: HookEvent::Action { action, .. },
                    generation,
                } if accepts_action(
                    action,
                    Some(&Settings::default()),
                    &epoch,
                    generation,
                    || foreground,
                ) =>
                {
                    assert_eq!(action.key, ActionKey::ToggleGuide);
                    state.toggle_window(SavedWindow::Guide, 1, &path, None);
                }
                _ => {}
            }
        }
        let visible = panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground,
            guide_open: model.read_with(&cx, |m, _| state.guide_visible(&m.session)),
            ..Default::default()
        });
        visible
            .guide
            .then(|| model.read_with(&cx, |m, _| m.session.displayed().step_id))
    };
    hooks.try_send(HookEvent::Foreground(true)).unwrap();
    assert_eq!(observe(&mut state), None);
    logs.try_send(LogMessage::InitialArea("1_1_2".into()))
        .unwrap();
    assert_eq!(observe(&mut state).as_deref(), Some("a1-001"));
    menus
        .try_send(MenuInput::Hook {
            event: key(ActionPhase::Press),
            generation: epoch.current().wrapping_sub(1),
        })
        .unwrap();
    assert_eq!(
        observe(&mut state).as_deref(),
        Some("a1-001"),
        "stale press must not hide"
    );
    hooks.try_send(key(ActionPhase::Press)).unwrap();
    assert_eq!(observe(&mut state), None);
    hooks.try_send(key(ActionPhase::Release)).unwrap();
    assert_eq!(observe(&mut state), None);
    logs.try_send(LogMessage::Event(LogEvent::AreaGenerated {
        area: "1_1_town".into(),
        level: 1,
        seed: None,
    }))
    .unwrap();
    assert_eq!(observe(&mut state), None);
    hooks.try_send(key(ActionPhase::Press)).unwrap();
    assert_eq!(observe(&mut state).as_deref(), Some("a1-003"));
    hooks.try_send(key(ActionPhase::Press)).unwrap();
    assert_eq!(observe(&mut state), None);
    drop((hooks, logs));
    cx.run_until_parked();

    let (done, done_rx) = async_channel::unbounded();
    let queue = SaveQueue::start(done);
    cx.update(|cx| {
        model.update(cx, |m, _| {
            state.enqueue_shutdown(
                &mut m.session,
                &[],
                home,
                &path,
                &queue,
                &mut SaveTracker::default(),
            )
        })
    });
    queue.shutdown();
    while let Ok(done) = done_rx.try_recv() {
        done.result.unwrap();
    }
    let (fresh, mut resumed) = restore();
    assert!(!fresh.saved.value.guide_open);
    resumed.restore_guide_area(&"1_1_town".into());
    assert!(
        !panel_visibility(PanelVisibilityInput {
            attached: true,
            foreground: true,
            guide_open: fresh.guide_visible(&resumed),
            ..Default::default()
        })
        .guide
    );
    assert_eq!(resumed.displayed().step_id, "a1-003");
}

fn save_on_shutdown(home: &Path, path: &Path, mut state: RuntimeAppState, mut session: Session) {
    let (done, done_rx) = async_channel::unbounded();
    let queue = SaveQueue::start(done);
    let mut tracker = SaveTracker::default();
    state
        .enqueue_shutdown(&mut session, &[], home, path, &queue, &mut tracker)
        .unwrap();
    queue.shutdown();
    while let Ok(done) = done_rx.try_recv() {
        done.result.unwrap();
    }
}

#[test]
fn deferred_slot_selection_protects_progress_and_rewards_across_restart() {
    use exile_core::state::{PobRaw, save_atomic};

    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::new(dir.path().to_owned(), Game::Poe1);
    dirs.ensure().unwrap();
    let home = &dirs.game_home;
    let path = dirs.state.join("app.json");
    let slot = SlotState {
        character_name: "Fixture".into(),
        pob: Some(PobRaw {
            raw: r#"<PathOfBuilding><Build className="Witch"/><Skills><SkillSet id="1"><Skill><Gem nameSpec="Freezing Pulse"/></Skill></SkillSet></Skills></PathOfBuilding>"#.into(),
            imported_at: "synthetic".into(),
        }),
        skill_set_selection: vec![true],
        ..SlotState::default()
    };
    save_atomic(&slot_path(home, 1).unwrap(), &slot).unwrap();
    let (pack, guide) = app_fixtures();
    let settings = Settings::default();
    let restore =
        || restore_startup_session(home, &path, pack.clone(), guide.clone(), &settings).unwrap();

    let (state, mut session) = restore();
    sample_area(&mut session, "1_1_town", 1);
    assert_eq!(session.displayed().step_id, "a1-003");
    let progress = session.active_state().progress.clone();
    assert!(sample_area(&mut session, "1_1_1", 2));

    save_on_shutdown(home, &path, state, session);

    // 가이드 파일이 깨진 채로 한 번 켰다 꺼도 선택 대기는 남는다.
    let act = dirs.user_guide.join("act-1.toml");
    std::fs::write(&act, "[meta]\nact = [\n").unwrap();
    let prepared = pack_startup::PreparedPack {
        pack: (*pack).clone(),
        pack_source: "테스트",
        notices: Vec::new(),
        check_for_update: false,
    };
    let broken = load_startup(&dirs, settings.clone(), Vec::new(), prepared).unwrap();
    assert!(broken.files.guide_off_by_error && !broken.session.guide_enabled());
    std::fs::remove_file(act).unwrap();
    save_on_shutdown(home, &path, broken.app_state, broken.session);

    let (state, mut session) = restore();
    sample_area(&mut session, "1_1_town", 3);
    sample_area(&mut session, "1_1_2", 4);
    assert_eq!(session.active_state().progress, progress);
    assert!(session.active_state().acquired.is_empty());

    session.select_slot(1).unwrap();
    save_on_shutdown(home, &path, state, session);
    let (_, mut session) = restore();
    sample_area(&mut session, "1_1_2", 5);
    assert_eq!(session.displayed().step_id, "a1-007");
    assert_eq!(
        session.active_state().acquired,
        ["Metadata/Items/Gems/SkillGemFreezingPulse".into()]
    );
}

#[test]
fn rc01_guide_pause_survives_placement_without_shutdown_and_clears_on_reselection() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let path = home.join("state/app.json");
    let (pack, guide) = app_fixtures();
    let settings = Settings::default();
    let restore =
        || restore_startup_session(home, &path, pack.clone(), guide.clone(), &settings).unwrap();
    let slot = SlotState {
        character_name: "Fixture".into(),
        ..SlotState::default()
    };
    exile_core::state::save_atomic(&slot_path(home, 1).unwrap(), &slot).unwrap();
    let save = |state: &mut RuntimeAppState| {
        let (done, results) = async_channel::unbounded();
        let queue = SaveQueue::start(done);
        state
            .toggle_window(SavedWindow::Notepad, 1, &path, Some(&queue))
            .unwrap();
        queue.shutdown();
        results.recv_blocking().unwrap().result.unwrap();
    };

    let (mut state, mut session) = restore();
    assert!(sample_area(&mut session, "1_1_1", 1));
    assert!(state.sync_slot_state(&session));
    save(&mut state);
    let (mut state, session) = restore();
    assert!(session.guide_paused());
    save(&mut state);
    let (mut state, mut session) = restore();
    assert!(session.guide_paused());
    session.select_slot(1).unwrap();
    assert!(state.sync_slot_state(&session));
    save(&mut state);
    assert!(!restore().1.guide_paused());
}

#[test]
fn matching_level_keeps_guide_paused_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let path = home.join("state/app.json");
    let (pack, guide) = app_fixtures();
    let restore = || {
        restore_startup_session(
            home,
            &path,
            pack.clone(),
            guide.clone(),
            &Settings::default(),
        )
        .unwrap()
    };
    let (state, mut session) = restore();
    let slot = session.add_slot().unwrap();
    let level_up = |level| LogEvent::LevelUp {
        character: "Fixture".into(),
        level,
    };
    session.apply_log(&level_up(5), 0);
    assert!(sample_area(&mut session, "1_1_1", 1));
    session.apply_log(&level_up(6), 2);
    assert!(session.guide_paused());
    assert!(session.can_use_slot_for_omni());
    assert_eq!(session.search_context().level, Some(6));
    save_on_shutdown(home, &path, state, session);
    let (_, mut session) = restore();
    assert_eq!(session.active_slot(), slot);
    assert!(session.guide_paused());
    assert_eq!(session.search_context().level, None);
    assert_eq!(session.active_state().last_level, Some(5));
    session.select_slot(slot).unwrap();
    assert!(!session.guide_paused());
}

#[test]
fn disabled_guide_preserves_unconfirmed_rewards_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let path = home.join("state/app.json");
    let (mut pack, guide) = app_fixtures();
    let mut settings = Settings {
        game: Game::Poe2,
        ..Settings::default()
    };
    settings.guide.enabled = false;
    Arc::get_mut(&mut pack).unwrap().meta.game = settings.game;
    let restore =
        || restore_startup_session(home, &path, pack.clone(), guide.clone(), &settings).unwrap();
    let level_up = |level| LogEvent::LevelUp {
        character: "Fixture".into(),
        level,
    };
    let reward = LogEvent::PermanentReward {
        character: None,
        kind: exile_core::permanent_bonuses::RewardKind::ColdResistance,
        delta: 10,
        gained: true,
    };

    let (state, mut session) = restore();
    let slot = session.add_slot().unwrap();
    session.apply_log(&level_up(5), 0);
    assert!(!sample_area(&mut session, "G1_1", 1));
    assert!(!sample_area(&mut session, "G1_town", 2));
    save_on_shutdown(home, &path, state, session);

    let (_, mut session) = restore();
    assert_eq!(session.active_slot(), slot);
    assert_eq!(session.active_state().character_name, "Fixture");
    assert!(!sample_area(&mut session, "G1_2", 3));
    session.apply_log(&reward, 0);
    assert!(session.active_state().permanent_bonuses.is_empty());

    session.apply_log(&level_up(6), 0);
    session.apply_log(&reward, 0);
    assert!(session.active_state().permanent_bonuses.contains("beira"));
}

fn start_with_campaign_history(csv: &[u8]) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let (pack, guide) = app_fixtures();
    std::fs::write(home.join(exile_core::timer::runs_filename(Game::Poe1)), csv).unwrap();
    let (_, mut session) = restore_startup_session(
        home,
        &home.join("state/app.json"),
        pack,
        guide,
        &Settings::default(),
    )
    .unwrap();
    session.set_campaign_timer_enabled(true);
    assert!(
        session
            .toggle_campaign_timer(|| "synthetic".into())
            .unwrap()
    );
    session
}

#[test]
fn rc01_torn_utf8_tail_keeps_the_previous_campaign_record() {
    let mut csv = format!("header\nrun,0:01,{}0:01\n", "0:00,".repeat(9)).into_bytes();
    csv.extend_from_slice(&[0xef, 0xbb]);
    let session = start_with_campaign_history(&csv);
    assert_eq!(session.campaign_target(), Some(1));
    assert!(!session.campaign_history_unreadable);
}

#[test]
fn torn_utf8_header_keeps_the_following_campaign_record() {
    let mut csv = b"header\xef\xbb\n".to_vec();
    csv.extend_from_slice(format!("run,0:01,{}0:01\n", "0:00,".repeat(9)).as_bytes());
    let session = start_with_campaign_history(&csv);
    assert_eq!(session.campaign_target(), Some(1));
    assert!(!session.campaign_history_unreadable);
}

#[test]
fn utf16_campaign_history_is_unreadable_instead_of_empty() {
    let csv = format!("\u{feff}header\nrun,0:01,{}0:01\n", "0:00,".repeat(9));
    let utf16: Vec<_> = csv.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let session = start_with_campaign_history(&utf16);
    assert_eq!(session.campaign_target(), None);
    assert!(session.campaign_history_unreadable);
    assert!(!start_with_campaign_history(b"header\n").campaign_history_unreadable);
}

#[test]
fn unreadable_history_keeps_the_run_without_claiming_a_record() {
    let (mut pack, guide) = app_fixtures();
    let areas = &mut Arc::get_mut(&mut pack).unwrap().names.areas;
    let mut town = areas[&AreaId::from("1_2_town")].clone();
    for act in 2..=11 {
        town.act = act;
        areas.insert(AreaId(format!("act{act}")), town.clone());
    }
    for (unreadable, finish, target) in [
        (true, "10막 완료 | 0:02", None),
        (false, "10막 완료 | 0:02 | 새 최고 기록", Some(2)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let history = home.join(exile_core::timer::runs_filename(Game::Poe1));
        if unreadable {
            std::fs::create_dir(&history).unwrap();
        }
        let (_, mut session) = restore_startup_session(
            home,
            &home.join("state/app.json"),
            pack.clone(),
            guide.clone(),
            &Settings::default(),
        )
        .unwrap();
        if unreadable {
            std::fs::remove_dir(&history).unwrap();
            let faster = format!("header\nrun,0:01,{}0:01\n", "0:00,".repeat(9));
            std::fs::write(history, faster).unwrap();
        }
        session.set_campaign_timer_enabled(true);
        let start = || "synthetic".into();
        assert!(session.toggle_campaign_timer(start).unwrap());
        let timer = &mut session.bank.current_mut().state.campaign_timer;
        timer.elapse(Duration::from_secs(2));
        for act in 2..=11 {
            sample_area(&mut session, &format!("act{act}"), act);
        }
        let notices = session.take_notices();
        assert!(notices.iter().any(|notice| notice.text == finish));
        let runs = session.take_campaign_runs();
        assert_eq!(runs.len(), 1);
        assert!(runs[0].row.ends_with(",0:02\n"));

        let view = session.view_generation();
        assert!(session.reset_campaign_timer(view).unwrap());
        sample_area(&mut session, "1_1_town", 12);
        assert!(session.toggle_campaign_timer(start).unwrap());
        assert_eq!(session.campaign_target(), target);
    }
}

#[test]
fn campaign_timer_start_follows_the_selected_slot_before_first_log() {
    let mut session = reconnect_session(slot_with_saved_area("1_2_town"));
    session.set_campaign_timer_enabled(true);
    let stamp = || "2026-01-01T00:00:00Z".into();

    let result = session.toggle_campaign_timer(stamp);
    assert!(
        !session.campaign_timer_running(),
        "2막에서 앱을 다시 켠 직후 새 캠페인 타이머가 시작됐습니다"
    );
    assert_eq!(
        result.unwrap_err().text,
        "새 캠페인 타이머는 1막에서만 시작할 수 있습니다"
    );

    session.select_slot(2).unwrap();
    assert!(session.toggle_campaign_timer(stamp).unwrap());
}

#[test]
fn fresh_hook_uses_saved_area_before_first_log() {
    let mut session = reconnect_session(slot_with_gem_to_buy("1_3_17_1"));
    assert_eq!(hook_profile(&session), OmniProfile::ShortLong);
    session
        .bank
        .current_mut()
        .build
        .as_mut()
        .unwrap()
        .skips_library = true;
    assert_eq!(session.purchase_act(), 3);
    assert_eq!(hook_profile(&session), OmniProfile::ShortLong);

    session.select_slot(2).unwrap();
    assert_eq!(hook_profile(&session), OmniProfile::Immediate);
    session.select_slot(1).unwrap();
    session.reset_log_status();
    assert_eq!(hook_profile(&session), OmniProfile::Immediate);
    assert_eq!(session.purchase_act(), 2);
    assert!(session.purchase_targets().is_empty());
    sample_area(&mut session, "1_3_17_1", 1);
    assert_eq!(hook_profile(&session), OmniProfile::ShortLong);
    assert_eq!(session.purchase_act(), 3);
}

#[test]
fn pausing_the_log_stops_library_purchases_until_a_new_area() {
    let mut session = reconnect_session(slot_with_gem_to_buy("1_3_17_1"));
    let now = gpui::TestAppContext::single().background_executor().now();
    session.toggle_log_pause(now, None);
    assert_eq!(hook_profile(&session), OmniProfile::Immediate);
    session.toggle_log_pause(now, None);
    assert_eq!(hook_profile(&session), OmniProfile::Immediate);
    sample_area(&mut session, "1_3_17_1", 1);
    assert_eq!(hook_profile(&session), OmniProfile::ShortLong);
}

#[test]
fn a_long_omni_buys_only_while_the_guide_is_on_and_a_gem_is_left() {
    use crate::omni::{MenuRequest, join_tests::long_press_without_item};

    let searches = |session: &Session| {
        matches!(
            long_press_without_item(hook_profile(session)),
            MenuEffect::Open(MenuRequest::All)
        )
    };
    for area in ["1_2_town", "HideoutFelled"] {
        let session = reconnect_session(slot_with_gem_to_buy(area));
        assert!(!searches(&session), "{area}: 살 젬이 있다");
        assert!(
            crate::omni::PasteState::default()
                .purchase(&session)
                .is_ok()
        );

        let mut settings = Settings::default();
        settings.guide.enabled = false;
        let guide_off = reconnect_session_with(slot_with_gem_to_buy(area), &settings);
        assert!(searches(&guide_off), "{area}: 가이드를 껐다");
    }

    let nothing_to_buy = reconnect_session(slot_with_saved_area("1_2_town"));
    assert!(searches(&nothing_to_buy));
}

#[test]
fn slot_change_before_first_log_switches_long_omni_from_purchase_to_search() {
    use crate::omni::{MenuRequest, join_tests::long_press_without_item};

    let mut cx = gpui::TestAppContext::single();
    let session = reconnect_session(slot_with_gem_to_buy("1_3_17_1"));
    let profile = Rc::new(Cell::new(hook_profile(&session)));
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let _observer = cx.update(|cx| {
        let profile = Rc::clone(&profile);
        observe_hook_profile(cx, &model, move |next| profile.set(next))
    });
    assert!(matches!(
        long_press_without_item(profile.get()),
        MenuEffect::Purchase
    ));
    let (tx, _rx) = async_channel::unbounded();
    model.update(&mut cx, |model, cx| {
        apply_slot_event(
            model,
            cx,
            &mut SlotOverlay::default(),
            &CharacterEvent::Select(2),
            ImportOrigin::Settings(1),
            &tx,
        )
        .unwrap();
    });
    assert!(
        matches!(
            long_press_without_item(profile.get()),
            MenuEffect::Open(MenuRequest::All)
        ),
        "첫 지역 로그 전에 필드 슬롯으로 바꾼 뒤 Omni를 길게 누르면 전체 검색 메뉴가 열려야 한다"
    );
}

#[test]
fn last_logged_area_not_displayed_act_controls_profile() {
    let (pack, guide) = app_fixtures();
    let second_act_town = StepPos {
        step: StepId("a2-001".into()),
        act: 2,
    };
    let loaded = Loaded {
        value: SlotState {
            progress: exile_core::progress::Progress {
                max: second_act_town.clone(),
                display: second_act_town,
                last_area: None,
                last_manual_at: None,
            },
            ..slot_with_gem_to_buy("1_2_town")
        },
        writable: true,
        notices: Vec::new(),
    };
    let bank = SlotBank::new([(1, loaded)].into(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let shown = session.displayed();
    assert_eq!(shown.act, 2);
    assert_eq!(shown.step_id, "a2-001");
    assert!(shown.area.is_some());
    assert_eq!(
        omni::omni_profile(
            Game::Poe1,
            Some(&AreaId("1_2_town".into())),
            &session.pack().names,
        ),
        OmniProfile::ShortLong,
    );

    for (time, id, expected) in [
        (1000, "1_1_9a", OmniProfile::Immediate),
        (1001, "1_3_17_1", OmniProfile::ShortLong),
    ] {
        let area = AreaId(id.into());
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 1,
                area: area.clone(),
                seed: None,
            },
            time,
        );
        assert_eq!(session.last_area(), Some(&area));
        assert_eq!(session.displayed().step_id, "a2-001");
        assert_eq!(hook_profile(&session), expected);
    }
}

#[test]
fn reconnect_keeps_observed_town_after_slot_selection() {
    check_reconnect_after_slot_edit(|session| {
        session.select_slot(2).unwrap();
        assert_eq!(session.last_area().unwrap().as_str(), "1_1_9a");
    });
}

#[test]
fn reconnect_keeps_observed_town_after_conditions_reset() {
    use exile_core::guide::Conditions;

    check_reconnect_after_slot_edit(|session| {
        session
            .set_conditions(Conditions {
                library: true,
                ..Conditions::default()
            })
            .unwrap();
        assert!(session.last_area().is_none());
    });
}

#[test]
fn reconnect_keeps_observed_town_after_current_slot_import() {
    check_reconnect_after_slot_edit(|session| {
        let raw = include_str!("../../../../core/tests/fixtures/pob/fixed_build.xml");
        let imported = ImportedPob::parse(raw.into(), session.pack()).unwrap();
        let before = session.last_area().cloned();
        let token = session.begin_import(ImportTarget::Current).unwrap();
        assert!(session.finish_import(token, Ok(imported), "synthetic"));
        assert_eq!(session.last_area(), before.as_ref());
    });
}
