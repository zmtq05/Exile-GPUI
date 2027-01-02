use std::{
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use exile_core::settings::OverlayKind;
use exile_platform::{game, instance::WakeReceiver, keys::last_input_age, window};
use gpui::AsyncApp;

use super::{
    Coordinator, LOG_TARGET, LogCutoff, attachment::FIRST_CONNECT_NOTICE,
    map_tracker::enqueue_map_runs,
};
use crate::{
    app::pumps::sample_campaign_timer,
    app_update::{APP_NOTICE, ReadyUpdate},
    datapack_update::UPDATE_NOTICE,
    presets::PresetSaveFollowUp,
    restart,
    save_queue::{CSV_EDIT_SKIPPED, SaveQueue, SaveTarget},
    session::{NoticeLevel, Session, SlotSaveFollowUp, UiNotice},
    ui::{
        guide_select,
        notepad::QolModel,
        settings_window::{ExitKind, SettingsSection, Unsettled},
        theme,
        toast::PublishedNotice,
    },
};

pub(super) fn enqueue_campaign_runs(session: &mut Session, path: &Path, queue: &SaveQueue) {
    for csv in session.take_campaign_runs() {
        queue.append_csv(path.to_owned(), csv);
    }
}

pub(super) fn is_update_notice(key: &str) -> bool {
    matches!(
        key,
        crate::app::startup::FORMAT_NOTICE | UPDATE_NOTICE | APP_NOTICE
    )
}

fn save_failure_notice(message: String) -> UiNotice {
    UiNotice::new("save-error", message, NoticeLevel::Error)
}

fn shutdown_save_failure_message(message: &str) -> String {
    format!("종료 중 {message}")
}

fn automatic_exit_blocked(
    exit: ExitKind,
    notes: &QolModel,
    reasons: impl IntoIterator<Item = (Unsettled, bool)>,
) -> bool {
    notes.blocks_exit(exit)
        || reasons
            .into_iter()
            .any(|(reason, present)| present && exit.blocks(reason))
}

fn auto_close_blocked(editor_open: bool, session: &Session, notes: &QolModel) -> bool {
    automatic_exit_blocked(
        ExitKind::AutoClose,
        notes,
        [
            (Unsettled::EditorOpen, editor_open),
            (Unsettled::Slots, session.slots_unsettled()),
        ],
    )
}

const LIVENESS_PROBE_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Default)]
struct AutoCloseTimer {
    ever_attached: bool,
    disconnected_since: Option<Instant>,
    last_liveness_probe: Option<Instant>,
    probing_process: bool,
}

impl AutoCloseTimer {
    pub(super) fn tick(
        &mut self,
        now: Instant,
        game_alive: bool,
        minutes: u16,
        blocked: bool,
    ) -> bool {
        if game_alive {
            self.ever_attached = true;
            self.disconnected_since = None;
            return false;
        }
        if !self.ever_attached || minutes == 0 || blocked {
            self.disconnected_since = None;
            return false;
        }
        let since = *self.disconnected_since.get_or_insert(now);
        now.duration_since(since) >= Duration::from_secs(u64::from(minutes) * 60)
    }

    fn should_quit(
        &mut self,
        now: Instant,
        attached: bool,
        minutes: u16,
        blocked: bool,
        attachment_unreliable: bool,
        mut is_process_running: impl FnMut() -> bool,
    ) -> bool {
        if attached {
            self.last_liveness_probe = None;
            self.probing_process = false;
            return self.tick(now, true, minutes, blocked);
        }
        if !self.ever_attached || minutes == 0 || blocked {
            self.last_liveness_probe = None;
            return self.tick(now, false, minutes, blocked);
        }

        let probe_due = (attachment_unreliable || self.probing_process)
            && self
                .last_liveness_probe
                .is_none_or(|last| now.duration_since(last) >= LIVENESS_PROBE_INTERVAL);
        if probe_due {
            self.last_liveness_probe = Some(now);
            if is_process_running() {
                return self.tick(now, true, minutes, blocked);
            }
        } else if self.probing_process && self.disconnected_since.is_none() {
            return false;
        }
        if !self.tick(now, false, minutes, blocked) {
            return false;
        }
        if !probe_due {
            self.last_liveness_probe = Some(now);
            if is_process_running() {
                self.probing_process = true;
                return self.tick(now, true, minutes, blocked);
            }
        }
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum UpdateRestart {
    #[default]
    Idle,
    Ready {
        update: ReadyUpdate,
        notice_shown: bool,
    },
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum UpdateRestartAction {
    None,
    ShowReadyNotice(ReadyUpdate),
    RestartNow(ReadyUpdate),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct UpdateRestartBlockers {
    user_window_open: bool,
    settings_busy: bool,
    stock_failed: bool,
    slots_busy: bool,
    calibration_busy: bool,
    lab_importing: bool,
    paste_busy: bool,
    map_run_active: bool,
    campaign_timer_running: bool,
    active_notices: bool,
    log_paused: bool,
}

impl UpdateRestartBlockers {
    fn is_blocked(self, notes: &QolModel) -> bool {
        let active_session = self.stock_failed
            || self.lab_importing
            || self.paste_busy
            || self.map_run_active
            || self.campaign_timer_running
            || self.active_notices
            || self.log_paused;
        self.settings_busy
            || automatic_exit_blocked(
                ExitKind::AutoRestart,
                notes,
                [
                    (Unsettled::EditorOpen, self.user_window_open),
                    (Unsettled::Slots, self.slots_busy),
                    (Unsettled::Calibration, self.calibration_busy),
                    (Unsettled::ActiveSession, active_session),
                ],
            )
    }
}

impl UpdateRestart {
    pub(super) fn on_ready(
        &mut self,
        update: ReadyUpdate,
        auto_restart: bool,
    ) -> UpdateRestartAction {
        if auto_restart {
            *self = Self::Ready {
                update,
                notice_shown: false,
            };
            UpdateRestartAction::None
        } else {
            *self = Self::Ready {
                update: update.clone(),
                notice_shown: true,
            };
            UpdateRestartAction::ShowReadyNotice(update)
        }
    }

    fn poll(&mut self, auto_restart: bool, blocked: bool) -> UpdateRestartAction {
        if blocked {
            return UpdateRestartAction::None;
        }
        match self {
            Self::Idle | Self::Failed => UpdateRestartAction::None,
            Self::Ready {
                update,
                notice_shown,
            } => {
                if auto_restart {
                    let update = std::mem::take(update);
                    *self = Self::Idle;
                    UpdateRestartAction::RestartNow(update)
                } else if !*notice_shown {
                    *notice_shown = true;
                    UpdateRestartAction::ShowReadyNotice(update.clone())
                } else {
                    UpdateRestartAction::None
                }
            }
        }
    }

    fn mark_failed(&mut self) {
        *self = Self::Failed;
    }
}

impl Coordinator {
    fn update_restart_blockers(&self, cx: &AsyncApp) -> UpdateRestartBlockers {
        let can_show_notice = self.foreground_game(cx).is_some();
        let (campaign_timer_running, log_paused, slots_unsettled) =
            self.model.read_with(cx, |model, _| {
                (
                    model.session.campaign_timer_running(),
                    model.session.log_paused(),
                    model.session.slots_unsettled(),
                )
            });
        UpdateRestartBlockers {
            user_window_open: self.any_user_window(cx, true),
            settings_busy: self
                .settings_store
                .read_with(cx, |s, _| s.blocks_exit(ExitKind::AutoRestart)),
            // 재고는 조합 창에서만 다시 저장할 수 있어 직접 재시작과 게임 전환은 막지 않는다.
            stock_failed: self.qol.anoints_stock_failed,
            slots_busy: slots_unsettled,
            calibration_busy: self.calibration.is_active() || self.calibration.save.is_some(),
            lab_importing: self.lab.is_importing(),
            paste_busy: self.worker.has_pending() || !self.outcomes.is_empty(),
            map_run_active: self.settings.map_tracker.enabled && self.map.tracker.has_active(),
            campaign_timer_running,
            // 이번 바퀴에 끝난 캠페인의 알림은 다음 바퀴에 게시되므로 아직 채널에 있다.
            active_notices: !self.notices.rx.is_empty()
                || !self.qol.pending_alarm_notices.is_empty()
                || self.windows.notices.has_passive_notice_except(
                    can_show_notice,
                    is_update_notice,
                    super::qol::is_alarm_notice_key,
                ),
            log_paused,
        }
    }

    fn auto_close_blocked(&self, cx: &AsyncApp) -> bool {
        self.model.read_with(cx, |model, cx| {
            self.settings_store
                .read(cx)
                .blocks_exit(ExitKind::AutoClose)
                || auto_close_blocked(
                    self.settings_door.open.is_some() || self.slots.borrow().is_open(),
                    &model.session,
                    self.qol.model.read(cx),
                )
        })
    }

    fn update_restart_blocked(&self, cx: &AsyncApp) -> bool {
        let blockers = self.update_restart_blockers(cx);
        self.qol
            .model
            .read_with(cx, |notes, _| blockers.is_blocked(notes))
    }

    fn poll_update_restart(&mut self, cx: &mut AsyncApp) -> bool {
        match self.update_restart {
            UpdateRestart::Idle | UpdateRestart::Failed => return false,
            UpdateRestart::Ready { .. } => {}
        }
        let auto_restart = self
            .settings_store
            .read_with(cx, |s, _| s.live().app.datapack_auto_restart);
        let blocked = self.update_restart_blocked(cx);
        match self.update_restart.poll(auto_restart, blocked) {
            UpdateRestartAction::None => false,
            UpdateRestartAction::ShowReadyNotice(update) => {
                self.windows.notices.push(update.notice());
                false
            }
            UpdateRestartAction::RestartNow(update) => match restart::spawn_without_settings() {
                Ok(()) => {
                    log::info!(target: LOG_TARGET, "업데이트를 적용하려고 자동으로 재시작합니다 ({update:?})");
                    true
                }
                Err(error) => {
                    log::warn!(target: LOG_TARGET, "업데이트 자동 재시작 실패 ({:?})", error.kind());
                    self.update_restart.mark_failed();
                    self.settings_store
                        .update(cx, |s, cx| s.set_update_restart_failed(cx));
                    self.windows.notices.push(UiNotice::new(
                        UPDATE_NOTICE,
                        "업데이트를 적용하려다 재시작하지 못했습니다. 직접 재시작하세요",
                        NoticeLevel::Error,
                    ));
                    false
                }
            },
        }
    }

    pub(super) async fn run(
        mut self,
        cx: &mut AsyncApp,
        mut tray: super::Tray,
        startup_notices: Vec<PublishedNotice>,
        restart_section: Option<SettingsSection>,
        wake: Option<WakeReceiver>,
    ) {
        let mut pending_crash_marker = false;
        for notice in startup_notices {
            pending_crash_marker |= notice.key() == crate::app::CRASH_NOTICE_KEY;
            self.windows.notices.publish(notice);
        }
        log::info!(target: LOG_TARGET, "startup ready; waiting for game");
        if let Some(section) = restart_section {
            let game = game::find_game(&self.settings.paths.game_exe_names);
            self.open_settings(cx, section, game.as_ref()).await;
        }
        let mut select_size_key = None;
        let mut completed = None;
        let mut auto_close = AutoCloseTimer::default();
        loop {
            let prev_select_size = self.windows.select_size;
            let prev_font_sizes = self.windows.font_sizes;
            let font_sizes = cx.update(|cx| cx.global::<theme::Theme>().font_sizes());
            self.windows.font_sizes = font_sizes;
            let prev_guide_size = self.windows.guide_size;
            let prev_debug_height = self.windows.debug_height;
            self.poll_fallback_foreground(cx);
            if self.poll_tray(cx, &tray).await {
                break;
            }
            if wake.as_ref().is_some_and(WakeReceiver::try_take) {
                let game = game::find_game(&self.settings.paths.game_exe_names);
                self.open_settings(cx, self.settings_door.last_section(), game.as_ref())
                    .await;
            }
            self.drain_save_and_notices(cx);
            let now = Instant::now();
            let (mut refresh_targets, mut guide_client_changed) =
                self.poll_attachment(cx, now).await;
            guide_client_changed |= prev_font_sizes != font_sizes;
            let restarting = self
                .drain_inputs(
                    cx,
                    completed,
                    &mut refresh_targets,
                    &mut guide_client_changed,
                )
                .await;
            if restarting {
                break;
            }
            if self.poll_update_restart(cx) {
                break;
            }
            let minutes = self
                .settings_store
                .read_with(cx, |settings, _| settings.live().app.auto_close_minutes);
            let blocked = self.auto_close_blocked(cx);
            if auto_close.should_quit(
                Instant::now(),
                self.attached.is_some(),
                minutes,
                blocked,
                self.health.blocks_reliable_attachment(),
                || game::is_process_running(&self.settings.paths.game_exe_names),
            ) {
                log::info!(target: LOG_TARGET, "auto-close after {minutes}m disconnected");
                break;
            }
            completed = self
                .inbox
                .wait(
                    self.attached.as_ref().map(|a| &a.captures),
                    &self.outcomes,
                    std::future::ready(()),
                )
                .await;
            self.poll_settings_calibration(cx);
            self.poll_campaign_timer(cx);
            self.expire_rune_prices(cx);
            self.sync_alarm_foreground(cx);
            if self.shown.search
                && self.menu_state.open.is_some()
                && self.menu_state.exit.left(
                    exile_platform::mouse_pos::cursor_physical(),
                    self.windows.menu_rect,
                )
            {
                self.menu_state.close_search();
            }
            if refresh_targets {
                self.refresh_calibration_targets(cx);
            }
            self.sync_lab(cx);
            guide_client_changed |= self.poll_movers(cx);
            let guide_font = font_sizes.of(OverlayKind::Guide);
            let (rows, paused) = self.model.read_with(cx, |m, _| {
                (m.session.occupied_slots(), m.session.guide_paused())
            });
            let key = (guide_font, rows, paused);
            if select_size_key != Some(key) {
                self.windows.select_size = guide_select::physical_size(guide_font, rows, paused);
                select_size_key = Some(key);
            }
            let (next_fade_check, item_menu_waiting) = self
                .sync_panels(
                    cx,
                    prev_select_size,
                    prev_guide_size,
                    prev_debug_height,
                    guide_client_changed,
                )
                .await;
            if pending_crash_marker
                && self
                    .windows
                    .notices
                    .is_shown_or_gone(crate::app::CRASH_NOTICE_KEY)
            {
                crate::logging::clear_crash_marker(&self.dirs.logs);
                pending_crash_marker = false;
            }
            self.record_first_connect_notice(cx);
            self.poll_debug_stats(cx, now);
            self.sync_tray(cx, &mut tray);
            if completed.is_none() {
                let delay = self.next_wait_delay(next_fade_check, item_menu_waiting);
                completed = self
                    .inbox
                    .wait(
                        self.attached.as_ref().map(|a| &a.captures),
                        &self.outcomes,
                        cx.background_executor().timer(delay),
                    )
                    .await;
            }
        }
        drop(wake);
        self.graceful_quit(cx).await;
        drop(tray);
    }

    /// 첫 연결 알림이 실제로 보인 뒤에만 본 것으로 남긴다. 보기 전에 앱이나 게임을 끄면 다음 연결 때 다시 띄운다.
    fn record_first_connect_notice(&mut self, cx: &AsyncApp) {
        let delivery = self.windows.notices.delivery(FIRST_CONNECT_NOTICE);
        if !self.health.take_first_connect_shown(delivery) {
            return;
        }
        let active_slot = self.model.read_with(cx, |m, _| m.session.active_slot());
        if let Some(generation) = self.app_state.save_notice_seen(
            FIRST_CONNECT_NOTICE,
            active_slot,
            &self.app_file,
            self.saves.queue.borrow().as_ref(),
        ) {
            self.saves.placement_save = Some(generation);
        }
    }

    fn poll_campaign_timer(&mut self, cx: &mut AsyncApp) {
        let now = Instant::now();
        if now < self.schedule.next_campaign_tick {
            return;
        }
        self.schedule.next_campaign_tick = now + Duration::from_secs(1);
        self.tick_alarms(now, cx);
        if self
            .presets
            .model
            .read_with(cx, |p, _| p.has_due_retry(now))
            && let Some(queue) = self.saves.queue.borrow().as_ref()
        {
            self.presets
                .model
                .update(cx, |p, _| p.enqueue_dirty(queue, now));
        }
        let foreground = self.model.update(cx, |model, cx| {
            let campaign_changed =
                model.debug.game_foreground && sample_campaign_timer(model, true);
            if campaign_changed || model.session.slot_retry_due(now) {
                cx.notify();
            }
            (!model.session.log_paused()).then_some(model.debug.game_foreground)
        });
        if let Some(foreground) = foreground
            && self.attached.is_some()
            && self.settings.map_tracker.enabled
            && self.map.tracker.sample(now, foreground, last_input_age())
            && self.overlays.map_tracker.is_some()
        {
            cx.update(|cx| self.map.publish(cx, true));
        }
    }

    pub(super) fn close_transient_overlays(&mut self, cx: &mut AsyncApp) {
        self.rune_ninja.cancel(cx);
        self.close_stash(cx);
        self.close_cheatsheet(cx);
        self.close_current_alarm(cx);
        self.close_anoints(cx);
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        self.overlays.close_transient(cx, hook);
        self.publish_scene(cx);
        self.calibration.cancel(cx);
    }

    fn drain_save_and_notices(&mut self, cx: &mut AsyncApp) {
        let enabled = self.settings.map_tracker.enabled;
        if self
            .map
            .poll_history(cx, enabled, &mut self.windows.notices)
        {
            self.flush_map_tracker(cx);
        }

        while let Ok(done) = self.saves.done_rx.try_recv() {
            let current = match done.target {
                SaveTarget::Safety => {
                    self.safety.finish_save(&done, Instant::now());
                    continue;
                }
                SaveTarget::MapPresets | SaveTarget::BetrayalPresets => {
                    let follow_up = self
                        .presets
                        .model
                        .update(cx, |p, cx| p.finish_and_notify(&done, Instant::now(), cx));
                    if follow_up == PresetSaveFollowUp::ReportFailure
                        && let Err(error) = done.result
                    {
                        self.windows.notices.push(save_failure_notice(error));
                    }
                    continue;
                }
                SaveTarget::CampaignRuns => {
                    if let Err(reason) = done.result {
                        self.windows.notices.push(UiNotice::new(
                            "campaign-save",
                            format!(
                                "캠페인 기록을 저장하지 못했습니다. 다음 기록 때 다시 시도합니다. {reason}"
                            ),
                            NoticeLevel::Error,
                        ));
                    }
                    continue;
                }
                SaveTarget::MapRuns => {
                    if done
                        .result
                        .as_ref()
                        .is_err_and(|error| error == CSV_EDIT_SKIPPED)
                    {
                        self.windows.notices.push(UiNotice::new(
                            "map-tracker-run-note",
                            "어느 맵 기록에 저장할지 확인할 수 없어 일부 메모를 저장하지 못했습니다. 앱을 재시작하면 해당 메모는 파일에 저장된 내용으로 돌아갑니다",
                            NoticeLevel::Error,
                        ));
                    } else if let Err(reason) = done.result {
                        self.windows.notices.push(UiNotice::new(
                            "map-tracker-save",
                            format!(
                                "맵 기록을 저장하지 못했습니다. 다음 기록 때 다시 시도합니다. {reason}"
                            ),
                            NoticeLevel::Error,
                        ));
                    }
                    continue;
                }
                SaveTarget::Notes => {
                    let failed = self.qol.model.update(cx, |model, cx| {
                        if model.finish_save(&done) {
                            cx.notify();
                        }
                        model.save_failed()
                    });
                    if failed && self.settings_door.open.is_none() {
                        self.windows.notices.push(UiNotice::new(
                            "qol-save",
                            "메모와 알람을 저장하지 못했습니다. 다음에 변경하면 다시 시도합니다",
                            NoticeLevel::Error,
                        ));
                    }
                    continue;
                }
                SaveTarget::Stock => {
                    let failed = done.result.is_err();
                    self.qol.anoints_stock_failed = failed;
                    if let Some(popup) = self.overlays.anoints.as_ref() {
                        popup.set_save_failed(cx, failed);
                    } else if failed {
                        self.windows.notices.push(UiNotice::new(
                            "anoints-stock",
                            "재고를 저장하지 못했습니다. 다음에 변경하면 다시 시도합니다",
                            NoticeLevel::Error,
                        ));
                    }
                    continue;
                }
                SaveTarget::StashConfig => {
                    if let Err(reason) = done.result {
                        self.windows.notices.push(UiNotice::new(
                            "stash-config-save",
                            format!(
                                "보관함 시세 설정과 북마크를 저장하지 못했습니다. 다음에 변경하면 다시 시도합니다. {reason}"
                            ),
                            NoticeLevel::Error,
                        ));
                    }
                    continue;
                }
                SaveTarget::AppState => self.saves.placement_save == Some(done.generation),
                SaveTarget::Slot { .. } => {
                    let slot = self.model.read_with(cx, |model, _| {
                        self.saves
                            .tracker
                            .borrow()
                            .current_slot(&done, |slot| model.session.slot_epoch(slot))
                    });
                    let Some(slot) = slot else { continue };
                    self.model.update(cx, |model, cx| {
                        match model
                            .session
                            .finish_slot_save(slot, &done.result, Instant::now())
                        {
                            SlotSaveFollowUp::None => false,
                            SlotSaveFollowUp::ReportFailure => true,
                            SlotSaveFollowUp::FlushPending => {
                                cx.notify();
                                false
                            }
                        }
                    })
                }
            };
            if current && let Err(error) = done.result {
                if matches!(done.target, SaveTarget::Slot { .. })
                    && let Some((_, window)) = &self.settings_door.open
                {
                    window
                        .character
                        .update(cx, |v, cx| v.set_error(Some(error), cx));
                    continue;
                }
                self.windows.notices.push(save_failure_notice(error));
            }
        }
        while let Ok(notice) = self.notices.rx.try_recv() {
            self.windows.notices.publish(notice);
        }
    }

    pub(super) async fn graceful_quit(mut self, cx: &mut AsyncApp) {
        self.overlays.close_lab_import_banner(cx);
        self.lab.dismiss_import_guide();
        let settings_saves = self
            .settings_store
            .update(cx, |store, cx| store.begin_quit(cx));
        let (door, mut host) = self.settings_host(cx, None);
        door.close(&mut host, None);
        self.close_stash(cx);
        self.rune_ninja.close_all_and_drain(cx).await;
        let cutoff = LogCutoff::now();
        self.close_movable_overlays(cx);
        self.app_state.saved.value.cheatsheet_tab =
            Some(self.qol.last_cheatsheet_tab.token().to_owned());
        self.close_anoints(cx);
        self.windows.hide();
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        if let Some(hook) = hook {
            hook.set_scene(Default::default());
        }
        self.overlays.close_transient(cx, hook);
        self.windows.notices.close(cx);
        let Self {
            _subscriptions,
            windows,
            model,
            slots,
            presets: super::PresetState { model: presets, .. },
            watch_pump,
            copy_pump,
            worker,
            mut menu_state,
            mut paste_state,
            mut calibration,
            attached,
            saves:
                super::SavePipeline {
                    queue,
                    tracker,
                    done_rx,
                    ..
                },
            mut app_state,
            mut safety,
            dirs,
            app_file,
            campaign_runs_file,
            map:
                super::MapTracking {
                    runs_file: map_runs_file,
                    tracker: mut map_tracker,
                    history: map_history,
                    ..
                },
            settings,
            mut inbox,
            ..
        } = self;
        let _keep = _subscriptions;
        let home = &dirs.game_home;
        drop(watch_pump);
        drop(map_history);
        if let Some(pump) = &copy_pump {
            pump.tx.close();
        }
        model.update(cx, |model, _| slots.borrow_mut().close(&mut model.session));
        worker.set_foreground(false);
        menu_state.invalidate(&mut paste_state);
        calibration.cancel(cx);
        cutoff
            .stop(
                cx,
                attached,
                None,
                &model,
                &mut inbox,
                settings.map_tracker.enabled.then_some(&mut map_tracker),
            )
            .await;
        match Rc::try_unwrap(worker) {
            Ok(worker) => safety.add(
                cx.background_executor()
                    .spawn(async move { worker.stop() })
                    .await,
            ),
            Err(worker) => {
                log::error!("붙여넣기 작업자 참조가 남아 종료를 요청했습니다");
                if let Some(handle) = worker.request_stop()
                    && cx
                        .background_executor()
                        .spawn(async move { handle.join() })
                        .await
                        .is_err()
                {
                    log::error!("붙여넣기 작업자 종료 실패");
                }
                safety.add(worker.take_counts());
            }
        }
        if let Some(save) = calibration.save {
            save.await;
        }
        if let Some(super::CopyPump { task, .. }) = copy_pump {
            task.await;
        }
        settings_saves.await;
        let queue = queue.borrow_mut().take();
        safety.save(queue.as_ref());
        let (map_save, betrayal_save) = queue.as_ref().map_or((None, None), |queue| {
            presets.update(cx, |p, _| p.enqueue_shutdown(queue))
        });
        let app_generation = model.update(cx, |model, _| {
            queue.as_ref().and_then(|queue| {
                let generation = app_state.enqueue_shutdown(
                    &mut model.session,
                    map_tracker.notes(),
                    home,
                    &app_file,
                    queue,
                    &mut tracker.borrow_mut(),
                );
                enqueue_campaign_runs(&mut model.session, &campaign_runs_file, queue);
                generation
            })
        });
        if let Some(queue) = &queue {
            // 맵 트래커를 끈 뒤에도 기록을 읽기 전이라 붙잡아 둔 판이 남을 수 있다.
            enqueue_map_runs(&mut map_tracker, &map_runs_file, queue, true);
        }
        cx.background_executor()
            .spawn(async move {
                if let Some(queue) = queue {
                    queue.shutdown();
                }
            })
            .await;
        while let Ok(done) = done_rx.try_recv() {
            let current = match done.target {
                SaveTarget::MapPresets => map_save == Some((done.target, done.generation)),
                SaveTarget::BetrayalPresets => {
                    betrayal_save == Some((done.target, done.generation))
                }
                SaveTarget::AppState => app_generation == Some(done.generation),
                SaveTarget::CampaignRuns
                | SaveTarget::Safety
                | SaveTarget::MapRuns
                | SaveTarget::StashConfig
                | SaveTarget::Stock
                | SaveTarget::Notes => true,
                SaveTarget::Slot { .. } => {
                    let slot = model.read_with(cx, |model, _| {
                        tracker
                            .borrow()
                            .current_slot(&done, |slot| model.session.slot_epoch(slot))
                    });
                    if let Some(slot) = slot {
                        model.update(cx, |model, _| {
                            let _ =
                                model
                                    .session
                                    .finish_slot_save(slot, &done.result, Instant::now());
                        });
                    }
                    slot.is_some()
                }
            };
            if current && let Err(error) = done.result {
                log::error!(target: LOG_TARGET, "{}", shutdown_save_failure_message(&error));
            }
        }
        for &hwnd in windows.hwnds.values() {
            window::forget(hwnd);
        }
        log::info!(target: LOG_TARGET, "graceful quit complete");
        cx.update(|cx| cx.quit());
    }
}

#[cfg(test)]
mod auto_close_tests {
    use super::*;
    use crate::{app::tests::empty_session, ui::notepad::persistence_tests::save_queue};

    #[cfg(windows)]
    fn closed_settings(app: &mut gpui::TestAppContext, dir: &Path) -> Coordinator {
        use gpui::AppContext as _;
        let mut c = super::super::user_window_tests::coordinator(app);
        c.settings_store = app.new(|_| {
            super::super::SettingsStore::new(
                c.settings.clone(),
                dir.to_owned(),
                dir.join("search.toml"),
                |_| unreachable!(),
            )
        });
        c._subscriptions.push(app.update(|cx| {
            super::super::subscribe_background_save_failures(
                cx,
                &c.settings_store,
                c.menu_tx.clone(),
            )
        }));
        c
    }

    #[cfg(windows)]
    #[test]
    fn campaign_failure_uses_target_even_when_path_matches_app_state() {
        let mut app = gpui::TestAppContext::single();
        let mut c = super::super::user_window_tests::coordinator(&mut app);
        let (tx, rx) = async_channel::unbounded();
        c.saves.done_rx = rx;
        tx.try_send(crate::save_queue::SaveDone {
            target: SaveTarget::CampaignRuns,
            path: c.app_file.clone(),
            generation: 1,
            result: Err("full".into()),
        })
        .unwrap();
        let mut cx = app.to_async();
        c.drain_save_and_notices(&mut cx);
        assert!(
            c.windows
                .notices
                .queue_mut()
                .find("campaign-save")
                .is_some()
        );
        assert!(!c.auto_close_blocked(&cx));
    }

    #[cfg(windows)]
    #[test]
    fn rc01_closed_settings_block_auto_close_during_and_after_failed_live_save() {
        let mut app = gpui::TestAppContext::single();
        let dir = tempfile::tempdir().unwrap();
        let mut c = closed_settings(&mut app, dir.path());
        let mut cx = app.to_async();
        assert!(!c.auto_close_blocked(&cx));
        c.settings_store.update(&mut cx, |store, cx| {
            let mut live = store.live().clone();
            live.app.auto_close_minutes = 7;
            store.apply_live(live, cx);
        });
        assert!(c.auto_close_blocked(&cx));
        app.run_until_parked();
        let error = c
            .settings_store
            .read_with(&cx, |s, _| s.save_error().unwrap().to_owned());
        assert!(c.auto_close_blocked(&cx));
        assert_save_notice(&mut app, &mut c, &error);
    }

    #[cfg(windows)]
    #[test]
    fn rc01_closed_settings_report_failed_and_stale_search_saves() {
        for stale in [false, true] {
            let mut app = gpui::TestAppContext::single();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("search.toml");
            let mut c = closed_settings(&mut app, dir.path());
            let mut cx = app.to_async();
            assert!(!c.auto_close_blocked(&cx));
            c.settings_store
                .update(&mut cx, |store, cx| store.test_save_search(cx));
            if stale {
                std::fs::write(path, "external").unwrap();
            } else {
                std::fs::create_dir(path).unwrap();
            }
            app.run_until_parked();
            assert!(!c.settings_store.read_with(&cx, |s, _| s.is_search_saving()));
            assert!(c.auto_close_blocked(&cx));
            assert_save_notice(
                &mut app,
                &mut c,
                if stale {
                    "파일이 바뀌어"
                } else {
                    "정규식 저장 실패"
                },
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn rc01_closed_settings_report_apply_failure() {
        use crate::{app::MenuInput, ui::settings_window::ApplyResult};
        let mut app = gpui::TestAppContext::single();
        let mut c = super::super::user_window_tests::coordinator(&mut app);
        c.menu_tx
            .try_send(MenuInput::Apply(ApplyResult::SaveFailed(
                "저장 실패".into(),
            )))
            .unwrap();
        assert_save_notice(&mut app, &mut c, "저장 실패");
    }

    #[cfg(windows)]
    fn assert_save_notice(app: &mut gpui::TestAppContext, c: &mut Coordinator, expected: &str) {
        app.foreground_executor().block_on(c.drain_inputs(
            &mut app.to_async(),
            None,
            &mut false,
            &mut false,
        ));
        let queue = c.windows.notices.queue_mut();
        let id = queue.find("settings-save-error").unwrap();
        let notice = queue.get(id).unwrap();
        assert_eq!(notice.level, NoticeLevel::Error);
        assert!(notice.text.contains(expected), "{}", notice.text);
    }

    #[test]
    fn auto_close_counts_from_the_successful_note_retry() {
        let session = empty_session();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let (queue, saves) = save_queue();
        let mut model = QolModel::load(path.clone(), queue);
        std::fs::create_dir(&path).unwrap();
        let mut notes = model.notes.clone();
        notes.rename_tab("보스");
        assert!(model.save(notes).unwrap());

        let mut timer = AutoCloseTimer::default();
        let start = gpui::TestAppContext::single().background_executor().now();
        let mut quit = |secs, attached, model: &QolModel| {
            let now = start + Duration::from_secs(secs);
            let blocked = auto_close_blocked(false, &session, model);
            timer.should_quit(now, attached, 1, blocked, false, || false)
        };
        assert!(!quit(0, true, &model));
        assert!(!quit(1, false, &model));
        assert!(!quit(62, false, &model));
        model.finish_save(&saves.recv_blocking().unwrap());
        assert!(model.save_failed());
        assert!(!quit(63, false, &model));
        assert!(!quit(124, false, &model));
        std::fs::remove_dir(&path).unwrap();
        model.retry_failed_save();
        assert!(!quit(125, false, &model));
        model.finish_save(&saves.recv_blocking().unwrap());
        assert!(!quit(126, false, &model));
        assert!(!quit(185, false, &model));
        assert!(quit(186, false, &model));
    }

    #[test]
    fn a_failed_alarm_save_delays_auto_close_until_a_fresh_deadline() {
        use exile_core::notepad::AlarmKind;

        let session = empty_session();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let (queue, saves) = save_queue();
        let mut notes = QolModel::load(path.clone(), queue);
        let start = Instant::now();
        std::fs::create_dir(&path).unwrap();
        let kind = AlarmKind::Countdown {
            total_secs: 1800,
            repeat: false,
        };
        notes
            .update_alarms(start, |clock| clock.start(start, kind, None))
            .unwrap();
        notes.finish_save(&saves.recv_blocking().unwrap());
        assert!(notes.save_failed());

        let mut timer = AutoCloseTimer::default();
        let mut quit = |seconds, attached, notes: &QolModel| {
            timer.should_quit(
                start + Duration::from_secs(seconds),
                attached,
                5,
                auto_close_blocked(false, &session, notes),
                false,
                || false,
            )
        };
        assert!(!quit(0, true, &notes));
        assert!(!quit(1, false, &notes));
        assert!(!quit(301, false, &notes));
        std::fs::remove_dir(&path).unwrap();
        notes.retry_failed_save();
        notes.finish_save(&saves.recv_blocking().unwrap());
        assert!(!quit(302, false, &notes));
        assert!(!quit(601, false, &notes));
        assert!(quit(602, false, &notes));
    }

    #[test]
    fn a_failed_slot_save_delays_auto_close_until_it_is_written() {
        let mut session = empty_session();
        let notes = QolModel::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut timer = AutoCloseTimer::default();
        let mut quit = |seconds, attached, session: &Session| {
            let blocked = auto_close_blocked(false, session, &notes);
            timer.should_quit(at(seconds), attached, 5, blocked, false, || false)
        };
        assert!(!quit(0, true, &session));
        assert!(!quit(1, false, &session));

        let failed = Err("fixture write failure".to_owned());
        session.finish_slot_save(1, &failed, at(1));
        assert!(!quit(301, false, &session));
        // 다시 쓰는 동안에도 결과를 기다린다.
        assert_eq!(session.bank.snapshots(false, at(302)).len(), 1);
        assert!(!quit(302, false, &session));
        session.finish_slot_save(1, &Ok(()), at(303));
        assert!(!quit(303, false, &session));
        assert!(!quit(602, false, &session));
        assert!(quit(603, false, &session));
    }

    #[test]
    fn waits_for_first_attachment_and_expires_at_the_boundary() {
        let mut timer = AutoCloseTimer::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!timer.tick(at(0), false, 1, false));
        assert!(!timer.tick(at(120), false, 1, false));
        assert!(!timer.tick(at(121), true, 1, false));
        assert!(!timer.tick(at(122), false, 1, false));
        assert!(!timer.tick(at(181), false, 1, false));
        assert!(timer.tick(at(182), false, 1, false));
    }

    #[test]
    fn resets_on_reconnect_block_and_disable() {
        for (alive, minutes, blocked) in [(true, 1, false), (false, 1, true), (false, 0, false)] {
            let mut timer = AutoCloseTimer::default();
            let start = Instant::now();
            let at = |seconds| start + Duration::from_secs(seconds);
            assert!(!timer.tick(at(0), true, 1, false));
            assert!(!timer.tick(at(1), false, 1, false));
            assert!(!timer.tick(at(60), alive, minutes, blocked));
            assert!(!timer.tick(at(120), alive, minutes, blocked));
            assert!(!timer.tick(at(121), false, 1, false));
            assert!(!timer.tick(at(180), false, 1, false));
            assert!(timer.tick(at(181), false, 1, false));
        }
    }

    #[test]
    fn normal_attachment_path_probes_at_expiry_and_resets_if_game_is_alive() {
        let mut timer = AutoCloseTimer::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!timer.should_quit(at(0), true, 1, false, false, || panic!("attached")));
        assert!(!timer.should_quit(at(1), false, 1, false, false, || panic!("too early")));
        assert!(!timer.should_quit(at(60), false, 1, false, false, || panic!("too early")));
        assert!(!timer.should_quit(at(61), false, 1, false, false, || true));
        assert!(!timer.should_quit(at(62), false, 1, false, false, || panic!("reset")));
        assert!(!timer.should_quit(at(64), false, 1, false, false, || false));
        assert!(!timer.should_quit(at(123), false, 1, false, false, || false));
        assert!(timer.should_quit(at(124), false, 1, false, false, || false));
    }

    #[test]
    fn normal_path_counts_from_first_absence_after_unattached_game_exits() {
        let mut timer = AutoCloseTimer::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!timer.should_quit(at(0), true, 5, false, false, || panic!("attached")));
        assert!(!timer.should_quit(at(1), false, 5, false, false, || panic!("too early")));
        assert!(!timer.should_quit(at(301), false, 5, false, false, || true));

        for seconds in 302..901 {
            let mut probes = 0;
            assert!(
                !timer.should_quit(at(seconds), false, 5, false, false, || {
                    probes += 1;
                    seconds < 600
                }),
                "at {seconds}s"
            );
            assert_eq!(probes, u32::from((seconds - 301) % 3 == 0), "at {seconds}s");
        }
        assert!(timer.should_quit(at(901), false, 5, false, false, || false));
    }

    #[test]
    fn blocked_attachment_probes_every_three_seconds_and_counts_from_game_exit() {
        let mut timer = AutoCloseTimer::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!timer.should_quit(at(0), true, 5, false, true, || panic!("attached")));
        for seconds in 1..599 {
            let mut probes = 0;
            assert!(!timer.should_quit(at(seconds), false, 5, false, true, || {
                probes += 1;
                seconds < 299
            }));
            assert_eq!(probes, u32::from((seconds - 1) % 3 == 0), "at {seconds}s");
        }
        let mut probes = 0;
        assert!(timer.should_quit(at(599), false, 5, false, true, || {
            probes += 1;
            false
        }));
        assert_eq!(probes, 1);
    }

    #[test]
    fn periodic_probe_is_reused_when_disconnection_expires() {
        let mut timer = AutoCloseTimer::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!timer.should_quit(at(0), true, 1, false, true, || panic!("attached")));
        assert!(!timer.should_quit(at(1), false, 1, false, true, || false));
        let mut probes = 0;
        assert!(timer.should_quit(at(61), false, 1, false, true, || {
            probes += 1;
            false
        }));
        assert_eq!(probes, 1);
    }

    #[test]
    fn unblocking_or_reenabling_preserves_unattached_process_probing() {
        for (pause_minutes, pause_blocked) in [(5, true), (0, false)] {
            let mut timer = AutoCloseTimer::default();
            let start = Instant::now();
            let at = |seconds| start + Duration::from_secs(seconds);
            assert!(!timer.should_quit(at(0), true, 5, false, false, || panic!("attached")));
            assert!(!timer.should_quit(at(1), false, 5, false, false, || panic!("too early")));
            assert!(!timer.should_quit(at(301), false, 5, false, false, || true));

            assert!(!timer.should_quit(
                at(302),
                false,
                pause_minutes,
                pause_blocked,
                false,
                || panic!("paused")
            ));

            for seconds in 303..903 {
                let mut probes = 0;
                assert!(
                    !timer.should_quit(at(seconds), false, 5, false, false, || {
                        probes += 1;
                        seconds < 602
                    }),
                    "at {seconds}s"
                );
                assert_eq!(probes, u32::from((seconds - 303) % 3 == 0), "at {seconds}s");
            }
            assert!(timer.should_quit(at(903), false, 5, false, false, || false));
        }
    }
}

#[cfg(all(test, windows))]
#[path = "../../../tests/race_stress/slots.rs"]
mod race_stress;

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{fs, os::windows::fs::OpenOptionsExt};

    #[test]
    fn shutdown_retries_stash_bookmark_after_file_is_unlocked() {
        use crate::stash_ninja::{config_path, load_config};
        use exile_core::{
            game::Game,
            stash_ninja::{Tab, config::Edit},
            state::store::to_json_bytes,
        };

        let dir = tempfile::tempdir().unwrap();
        let path = config_path(dir.path());
        let mut config = load_config(dir.path(), Game::Poe1).unwrap();
        config.apply(&Edit::Bookmarking(Tab::Currency1), |_| 0);
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);
        queue.write(
            SaveTarget::StashConfig,
            path.clone(),
            to_json_bytes(&config),
        );
        rx.recv_blocking().unwrap().result.unwrap();

        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(
            config.bookmark(Tab::Currency1, 0, "Chaos Orb", true),
            "화폐 탭에 카오스 오브 북마크를 추가하지 못했습니다"
        );
        queue.write(SaveTarget::StashConfig, path, to_json_bytes(&config));
        assert!(
            rx.recv_blocking().unwrap().result.is_err(),
            "잠근 창고 설정 파일에 쓰기가 성공했습니다"
        );
        drop(locked);
        queue.shutdown();

        let reopened = load_config(dir.path(), Game::Poe1).unwrap();
        assert_eq!(
            reopened.tab(Tab::Currency1).bookmarks[0].get("Chaos Orb"),
            Some(&1),
            "종료 전에 잠금이 풀렸는데도 다시 연 창고에서 카오스 오브 북마크가 사라졌습니다"
        );
    }

    #[test]
    fn locked_save_and_delete_report_only_the_failed_operation() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("private-slot.json");
        fs::write(&path, b"original").unwrap();
        let _locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let (tx, rx) = async_channel::unbounded();
        let queue = SaveQueue::start(tx);

        let target = SaveTarget::Slot { id: 1, epoch: 0 };
        queue.write(target, path.clone(), b"updated".to_vec());
        let save_error = rx.recv_blocking().unwrap().result.unwrap_err();
        queue.remove(target, path);
        let delete_error = rx.recv_blocking().unwrap().result.unwrap_err();
        queue.shutdown();
        let shutdown_error = rx.try_recv().unwrap().result.unwrap_err();

        assert_eq!(
            shutdown_save_failure_message(&save_error),
            "종료 중 파일 저장 실패"
        );
        assert_eq!(save_failure_notice(save_error).text, "파일 저장 실패");
        assert_eq!(save_failure_notice(delete_error).text, "파일 삭제 실패");
        assert_eq!(
            shutdown_save_failure_message(&shutdown_error),
            "종료 중 파일 삭제 실패"
        );
    }
}

#[cfg(test)]
mod update_tests {
    use super::{
        UpdateRestart as State, UpdateRestartAction as Action, UpdateRestartBlockers as Blockers,
    };
    use crate::{
        app_update::{ReadyUpdate, UpdateEvent},
        datapack_update::UpdateState,
        ui::notepad::{QolModel, persistence_tests::save_queue},
    };
    use exile_platform::hook::TextKey;

    fn pack(patch: &str) -> ReadyUpdate {
        let mut update = ReadyUpdate::default();
        update.add(&UpdateEvent::Pack(UpdateState::Ready {
            patch: patch.into(),
        }));
        update
    }

    #[test]
    #[cfg(windows)]
    fn user_window_visible_pins_allow_fade_and_restart() {
        use super::super::user_window_tests::{attached, coordinator};
        use crate::app::{PanelVisibilityInput, panel_visibility};
        use std::time::{Duration, Instant};
        let mut app = gpui::TestAppContext::single();
        let mut c = coordinator(&mut app);
        let cx = app.to_async();
        c.app_state.saved.value.guide_open = true;
        for connected in [false, true] {
            c.attached = connected.then(attached);
            for foreground in [false, true] {
                c.model
                    .update(&mut app, |m, _| m.debug.game_foreground = foreground);
                for pinned in [false, true] {
                    c.app_state.saved.value.notepad_visible = pinned;
                    let notepad_pinned = c.qol.model.update(&mut app, |q, _| {
                        q.notes.tabs[0].pinned = pinned;
                        q.notes.has_pinned_tab()
                    });
                    c.shown = panel_visibility(PanelVisibilityInput {
                        attached: connected,
                        foreground,
                        guide_open: true,
                        notepad_pinned,
                        ..Default::default()
                    });
                    assert!(!c.any_user_window(&cx, true));
                }
            }
        }
        assert!(c.shown.guide && c.shown.notepad);
        let start = Instant::now();
        assert!(c.guide_fade(&cx, start).0);
        assert!(!c.guide_fade(&cx, start + Duration::from_secs(1)).0);
        let mut state = State::default();
        let update = pack("new");
        state.on_ready(update.clone(), true);
        assert_eq!(
            state.poll(true, c.update_restart_blocked(&cx)),
            Action::RestartNow(update)
        );
    }

    #[test]
    fn restart_waits_for_the_latest_note_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let (queue, saves) = save_queue();
        let mut model = QolModel::load(path.clone(), queue);
        let mut notes = model.notes.clone();
        notes.rename_tab("처음");
        assert!(model.save(notes.clone()).unwrap());
        let first = saves.recv_blocking().unwrap();
        first.result.as_ref().unwrap();
        std::fs::rename(&path, dir.path().join("previous.json")).unwrap();
        std::fs::create_dir(&path).unwrap();
        notes.rename_tab("수정");
        assert!(model.save(notes).unwrap());

        let mut state = State::default();
        state.on_ready(pack("new"), true);
        let mut poll = |model: &QolModel| state.poll(true, Blockers::default().is_blocked(model));
        assert_eq!(poll(&model), Action::None);
        model.finish_save(&first);
        assert_eq!(poll(&model), Action::None);
        model.finish_save(&saves.recv_blocking().unwrap());
        assert!(model.save_failed());
        assert_eq!(poll(&model), Action::None);
        std::fs::remove_dir(&path).unwrap();
        model.retry_failed_save();
        assert_eq!(poll(&model), Action::None);
        model.finish_save(&saves.recv_blocking().unwrap());
        assert_eq!(poll(&model), Action::RestartNow(pack("new")));
        assert_eq!(
            exile_core::notepad::NotepadStore::load(&path).value.tabs[0].title,
            "수정"
        );
    }

    #[test]
    #[cfg(windows)]
    fn user_window_restart_waits_for_the_last_close_and_runs_once() {
        use crate::ui::{map_tracker::MapTrackerWindow, notepad::AlarmWindow};
        let mut app = gpui::TestAppContext::single();
        let mut c = super::super::user_window_tests::coordinator(&mut app);
        let mut cx = app.to_async();
        let mut state = State::default();
        let update = pack("new");
        assert_eq!(state.on_ready(update.clone(), true), Action::None);
        let mut poll = |c: &super::Coordinator, cx: &gpui::AsyncApp| {
            state.poll(true, c.update_restart_blocked(cx))
        };
        c.overlays.alarm = Some(AlarmWindow::test_open(&mut app));
        c.overlays.map_tracker = Some(MapTrackerWindow::test_open(&mut app));
        assert_eq!(poll(&c, &cx), Action::None);
        c.overlays.alarm.take().unwrap().close(&mut cx);
        assert_eq!(poll(&c, &cx), Action::None);
        c.overlays.map_tracker.take().unwrap().close(&mut cx);
        assert_eq!(poll(&c, &cx), Action::RestartNow(update));
        assert_eq!(poll(&c, &cx), Action::None);
    }

    #[test]
    fn restart_waits_until_quick_note_typing_ends() {
        for key in [Some(TextKey::Enter), Some(TextKey::Escape), None] {
            let mut model = QolModel::default();
            model.toggle_quick_draft();
            let id = model.quick_draft_id().unwrap();
            assert!(model.type_quick_note(id, TextKey::Char('a')));
            let mut state = State::default();
            state.on_ready(pack("new"), true);
            assert_eq!(
                state.poll(true, Blockers::default().is_blocked(&model)),
                Action::None
            );
            if let Some(key) = key {
                assert!(model.type_quick_note(id, key));
            } else {
                assert!(model.stop_quick_draft());
            }
            assert_eq!(
                state.poll(true, Blockers::default().is_blocked(&model)),
                Action::RestartNow(pack("new"))
            );
        }
    }

    #[test]
    fn each_blocker_defers_restart() {
        assert!(!Blockers::default().is_blocked(&QolModel::default()));

        #[track_caller]
        fn check(enable: fn(&mut Blockers)) {
            let mut blockers = Blockers::default();
            enable(&mut blockers);
            assert!(blockers.is_blocked(&QolModel::default()));
        }

        check(|b| b.user_window_open = true);
        check(|b| b.settings_busy = true);
        check(|b| b.stock_failed = true);
        check(|b| b.slots_busy = true);
        check(|b| b.calibration_busy = true);
        check(|b| b.lab_importing = true);
        check(|b| b.paste_busy = true);
        check(|b| b.map_run_active = true);
        check(|b| b.campaign_timer_running = true);
        check(|b| b.active_notices = true);
        check(|b| b.log_paused = true);
    }

    #[test]
    fn ready_survives_preference_changes() {
        for initially_enabled in [false, true] {
            let mut state = State::default();
            let update = pack("new");
            let notice = Action::ShowReadyNotice(update.clone());
            let action = state.on_ready(update.clone(), initially_enabled);
            if initially_enabled {
                assert_eq!(action, Action::None);
                assert_eq!(state.poll(true, true), Action::None);
                assert_eq!(state.poll(false, true), Action::None);
                assert_eq!(state.poll(false, false), notice);
            } else {
                assert_eq!(action, notice);
            }
            assert_eq!(state.poll(false, false), Action::None);
            assert_eq!(state.poll(true, true), Action::None);
            assert_eq!(state.poll(true, false), Action::RestartNow(update));
            assert_eq!(state, State::Idle);
            assert_eq!(state.poll(true, false), Action::None);
        }
    }

    #[test]
    fn failed_never_retries_until_new_ready() {
        let mut state = State::default();
        state.mark_failed();
        for enabled in [true, false] {
            for blocked in [true, false] {
                assert_eq!(state.poll(enabled, blocked), Action::None);
                assert_eq!(state, State::Failed);
            }
        }
        assert_eq!(state.on_ready(pack("old"), true), Action::None);
        assert_eq!(state.on_ready(pack("new"), true), Action::None);
        assert_eq!(state.poll(true, false), Action::RestartNow(pack("new")));
    }
}
