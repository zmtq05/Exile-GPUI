use std::{
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use exile_platform::{game, keys::last_input_age, window};
use gpui::AsyncApp;

use super::{
    Coordinator, LOG_TARGET,
    map_tracker::{enqueue_map_runs, finish_departing_tracker},
    overlays::{OverlaySlot, TransientOverlays},
};
use crate::{
    app::{
        pumps::{drain_departing_campaign, sample_campaign_timer},
        settings_door::NativeSettings,
        windows::reset_wheel,
    },
    datapack_update::{UPDATE_NOTICE, UpdateState},
    presets::PresetSaveFollowUp,
    restart,
    save_queue::{CSV_EDIT_SKIPPED, SaveQueue},
    session::{NoticeLevel, Session, SlotSaveFollowUp, UiNotice},
    ui::{
        guide_select,
        settings_window::{SettingsSection, SettingsStore},
        theme,
        toast::PublishedNotice,
    },
};

pub(super) fn enqueue_campaign_runs(session: &mut Session, path: &Path, queue: &SaveQueue) {
    for csv in session.take_campaign_runs() {
        queue.append_csv(path.to_owned(), csv);
    }
}

pub(super) fn is_datapack_notice(key: &str) -> bool {
    matches!(key, crate::app::startup::FORMAT_NOTICE | UPDATE_NOTICE)
}

fn save_failure_notice(message: String) -> UiNotice {
    UiNotice::new("save-error", message, NoticeLevel::Error)
}

fn shutdown_save_failure_message(message: &str) -> String {
    format!("종료 중 {message}")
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
pub(super) enum DatapackAutoRestart {
    #[default]
    Idle,
    Ready {
        patch: String,
        notice_shown: bool,
    },
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DatapackRestartAction {
    None,
    ShowReadyNotice { patch: String },
    RestartNow { patch: String },
}

#[derive(Clone, Copy, Default)]
struct DatapackRestartBlockers {
    settings_open: bool,
    settings_busy: bool,
    slots_busy: bool,
    calibration_busy: bool,
    lab_importing: bool,
    menu_open: bool,
    paste_busy: bool,
    transient_popup_open: bool,
    map_run_active: bool,
    campaign_timer_running: bool,
    active_notices: bool,
    log_paused: bool,
}

impl DatapackRestartBlockers {
    fn is_blocked(self) -> bool {
        let Self {
            settings_open,
            settings_busy,
            slots_busy,
            calibration_busy,
            lab_importing,
            menu_open,
            paste_busy,
            transient_popup_open,
            map_run_active,
            campaign_timer_running,
            active_notices,
            log_paused,
        } = self;
        settings_open
            || settings_busy
            || slots_busy
            || calibration_busy
            || lab_importing
            || menu_open
            || paste_busy
            || transient_popup_open
            || map_run_active
            || campaign_timer_running
            || active_notices
            || log_paused
    }
}

impl DatapackAutoRestart {
    pub(super) fn on_ready(&mut self, patch: String, auto_restart: bool) -> DatapackRestartAction {
        if auto_restart {
            *self = Self::Ready {
                patch,
                notice_shown: false,
            };
            DatapackRestartAction::None
        } else {
            *self = Self::Ready {
                patch: patch.clone(),
                notice_shown: true,
            };
            DatapackRestartAction::ShowReadyNotice { patch }
        }
    }

    fn poll(&mut self, auto_restart: bool, blocked: bool) -> DatapackRestartAction {
        if blocked {
            return DatapackRestartAction::None;
        }
        match self {
            Self::Idle | Self::Failed => DatapackRestartAction::None,
            Self::Ready {
                patch,
                notice_shown,
            } => {
                if auto_restart {
                    let patch = std::mem::take(patch);
                    *self = Self::Idle;
                    DatapackRestartAction::RestartNow { patch }
                } else if !*notice_shown {
                    *notice_shown = true;
                    DatapackRestartAction::ShowReadyNotice {
                        patch: patch.clone(),
                    }
                } else {
                    DatapackRestartAction::None
                }
            }
        }
    }

    fn mark_failed(&mut self) {
        *self = Self::Failed;
    }
}

impl Coordinator {
    pub(super) fn show_datapack_ready(&mut self, patch: String) {
        if let Some(notice) = (UpdateState::Ready { patch }).notice() {
            self.windows.notices.push(notice);
        }
    }

    fn datapack_restart_blockers(&self, cx: &AsyncApp) -> DatapackRestartBlockers {
        let can_show_notice = self.alarm_foreground(cx);
        let slots = self.slots.borrow();
        DatapackRestartBlockers {
            settings_open: self.settings_door.open.is_some(),
            settings_busy: self
                .settings_wiring
                .settings
                .read_with(cx, |s, _| s.has_pending_apply() || s.is_search_saving()),
            slots_busy: slots.is_open() || slots.has_pending_import(),
            calibration_busy: self.calibration.is_active() || self.calibration.save.is_some(),
            lab_importing: self.lab.is_importing(),
            menu_open: self.menu_state.open.is_some(),
            paste_busy: self.worker.has_pending() || !self.outcomes.is_empty(),
            transient_popup_open: self.overlays.acquire.is_some()
                || self.overlays.item_menu.is_some()
                || self.overlays.menu_widget.is_some()
                || self.overlays.gem_cut.is_some(),
            map_run_active: self.settings.map_tracker.enabled && self.map.tracker.has_active(),
            campaign_timer_running: self
                .model
                .read_with(cx, |model, _| model.session.campaign_timer_running()),
            active_notices: !self.qol.pending_alarm_notices.is_empty()
                || self.windows.notices.has_passive_notice_except(
                    can_show_notice,
                    is_datapack_notice,
                    super::qol::is_alarm_notice_key,
                ),
            log_paused: self.paused,
        }
    }

    fn poll_datapack_auto_restart(&mut self, cx: &mut AsyncApp) -> bool {
        match self.datapack_auto_restart {
            DatapackAutoRestart::Idle | DatapackAutoRestart::Failed => return false,
            DatapackAutoRestart::Ready { .. } => {}
        }
        let auto_restart = self
            .settings_wiring
            .settings
            .read_with(cx, |s, _| s.live().app.datapack_auto_restart);
        let blocked = self.datapack_restart_blockers(cx).is_blocked();
        match self.datapack_auto_restart.poll(auto_restart, blocked) {
            DatapackRestartAction::None => false,
            DatapackRestartAction::ShowReadyNotice { patch } => {
                self.show_datapack_ready(patch);
                false
            }
            DatapackRestartAction::RestartNow { patch } => {
                match restart::spawn_without_settings() {
                    Ok(()) => {
                        log::info!(target: LOG_TARGET, "새 데이터 팩(패치 {patch}) 적용을 위해 자동으로 재시작합니다");
                        true
                    }
                    Err(error) => {
                        log::warn!(target: LOG_TARGET, "새 데이터 팩 자동 재시작 실패 ({:?})", error.kind());
                        self.datapack_auto_restart.mark_failed();
                        self.settings_wiring
                            .settings
                            .update(cx, |s, cx| s.set_datapack_restart_failed(cx));
                        self.windows.notices.push(UiNotice::new(
                            UPDATE_NOTICE,
                            "새 데이터 팩을 적용하려다 재시작하지 못했습니다. 직접 재시작하세요",
                            NoticeLevel::Error,
                        ));
                        false
                    }
                }
            }
        }
    }

    pub(super) async fn run(
        mut self,
        cx: &mut AsyncApp,
        startup_notices: Vec<PublishedNotice>,
        restart_section: Option<SettingsSection>,
    ) {
        let mut pending_crash_marker = false;
        for notice in startup_notices {
            pending_crash_marker |= notice.key() == crate::app::CRASH_NOTICE_KEY;
            self.windows.notices.publish(notice);
        }
        log::info!(target: LOG_TARGET, "startup ready; waiting for game");
        if let Some(section) = restart_section {
            let game = game::find_game(&self.settings.paths.game_exe_names).map(|game| game.hwnd);
            self.open_settings(cx, section, game);
        }
        self.tray.sync(self.app_state.debug_open, self.paused);
        let mut select_size_key = None;
        let mut tray_overlay_key = None;
        let mut auto_close = AutoCloseTimer::default();
        loop {
            let prev_select_size = self.windows.select_size;
            let prev_font_size = self.windows.font_size;
            let font_size = cx.update(|cx| cx.global::<theme::Theme>().font_size);
            self.windows.font_size = font_size;
            let rows = self.model.read_with(cx, |m, _| m.session.occupied_slots());
            let key = (font_size, rows);
            if select_size_key != Some(key) {
                self.windows.select_size = guide_select::physical_size(font_size, rows);
                select_size_key = Some(key);
            }
            let prev_guide_size = self.windows.guide_size;
            let prev_debug_height = self.windows.debug_height;
            self.poll_fallback_foreground(cx);
            if self.poll_tray(cx) {
                break;
            }
            self.drain_save_and_notices(cx);
            let now = Instant::now();
            if let Some(ready) = self.dev_reload.as_mut().and_then(|reload| reload.poll(now)) {
                self.tray.set_dev_update_ready(ready);
                if ready {
                    self.windows.notices.push(UiNotice::new(
                        "dev-reload",
                        "새 빌드 준비됨 — 트레이 또는 메뉴의 '재시작'으로 교체",
                        NoticeLevel::Info,
                    ));
                }
            }
            let (mut refresh_targets, mut guide_client_changed) =
                self.poll_attachment(cx, now).await;
            guide_client_changed |= prev_font_size != font_size;
            let debug_open = self.app_state.debug_open;
            let restarting = self
                .drain_menu_inputs(cx, &mut refresh_targets, &mut guide_client_changed)
                .await;
            if debug_open != self.app_state.debug_open {
                self.tray.sync(self.app_state.debug_open, self.paused);
            }
            if restarting {
                break;
            }
            if self.poll_datapack_auto_restart(cx) {
                break;
            }
            let minutes = self
                .settings_wiring
                .settings
                .read_with(cx, |settings, _| settings.live().app.auto_close_minutes);
            let blocked = self.settings_door.open.is_some() || {
                let slots = self.slots.borrow();
                slots.is_open() || slots.has_pending_import()
            };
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
            self.poll_settings_calibration(cx);
            self.sync_pending_map_tracker_open(cx);
            self.poll_campaign_timer(cx);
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
            guide_client_changed |= self.poll_guide_mover(cx);
            let (next_fade_check, item_menu_waiting) = self.sync_panels(
                cx,
                prev_select_size,
                prev_guide_size,
                prev_debug_height,
                guide_client_changed,
            );
            if pending_crash_marker
                && self
                    .windows
                    .notices
                    .is_shown_or_gone(crate::app::CRASH_NOTICE_KEY)
            {
                crate::logging::clear_crash_marker(&self.dirs.logs);
                pending_crash_marker = false;
            }
            self.poll_debug_stats(cx, now);
            let delay = self.next_wait_delay(next_fade_check, item_menu_waiting);
            let has_pinned_tab = self
                .settings_wiring
                .qol
                .read_with(cx, |model, _| model.notes.has_pinned_tab());
            let qol_key = (
                has_pinned_tab,
                self.qol.notepad_visible,
                self.overlays.alarm.is_open(),
                self.overlays.alarm.is_queued(),
            );
            let overlay_key = (
                self.paused,
                self.attached.is_some(),
                self.overlays.cheatsheet.is_open(),
                self.overlays.cheatsheet.is_queued(),
                self.overlays.anoints.is_open(),
                self.overlays.anoints.is_queued(),
                self.overlays.map_tracker.is_open(),
                self.overlays.map_tracker.is_queued(),
                qol_key,
            );
            if tray_overlay_key != Some(overlay_key) {
                self.sync_tray_overlay_labels();
                self.sync_qol_tray(has_pinned_tab);
                tray_overlay_key = Some(overlay_key);
            }
            self.sync_tray_status(cx);
            self.wait_next(cx, delay).await;
        }
        self.graceful_quit(cx).await;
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
        self.model.update(cx, |model, cx| {
            let campaign_changed =
                model.debug.game_foreground && sample_campaign_timer(model, true);
            if campaign_changed || model.session.slot_retry_due(now) {
                cx.notify();
            }
        });
        if !self.paused
            && let Some(current) = &self.attached
        {
            let foreground = self
                .model
                .read_with(cx, |model, _| model.debug.game_foreground);
            self.sample_map_tracker_at(
                cx,
                current.attachment_id,
                now,
                foreground,
                last_input_age(),
            );
        }
    }

    pub(super) fn close_transient_overlays(&mut self, cx: &mut AsyncApp) {
        self.rune_ninja.cancel(cx);
        self.close_cheatsheet(cx);
        self.close_anoints(cx);
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        self.overlays.close_transient(cx, hook);
        self.calibration.cancel(cx);
    }

    fn clear_map_history_load(&mut self) {
        if let Some(load) = self.map.history.take() {
            drop(load.rx);
            drop(load.task);
        }
    }

    fn drain_save_and_notices(&mut self, cx: &mut AsyncApp) {
        if let Some(load) = &self.map.history {
            match load.rx.try_recv() {
                Ok((runs, stats)) => {
                    self.clear_map_history_load();
                    let recent = self.map.tracker.seed_history(runs);
                    let stats = self.map.tracker.seed_history_stats(stats);
                    self.flush_map_runs();
                    if (recent || stats)
                        && let Some(popup) = self.overlays.map_tracker.as_ref()
                    {
                        popup.sync_snapshot(cx, self.map.tracker.snapshot());
                    }
                }
                Err(async_channel::TryRecvError::Closed) => {
                    self.clear_map_history_load();
                    // 읽기에 실패해도 다시 읽지 않는다. 그 뒤 저장한 판이 파일과 집계에 두 번 들어간다.
                    self.map
                        .tracker
                        .seed_history_stats(exile_core::map_tracker::MapHistoryStats::default());
                    self.flush_map_runs();
                }
                Err(async_channel::TryRecvError::Empty) => {}
            }
        }
        while let Ok(done) = self.saves.done_rx.try_recv() {
            if self
                .presets
                .model
                .read_with(cx, |p, _| p.handles_path(&done.path))
            {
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
            if done.path == self.campaign_runs_file {
                if let Err(error) = done.result {
                    self.windows.notices.push(UiNotice::new(
                        "campaign-save",
                        format!(
                            "캠페인 기록을 저장하지 못했습니다(다음 기록 때 다시 시도): {error}"
                        ),
                        NoticeLevel::Error,
                    ));
                }
                continue;
            }
            if done.path == self.map.runs_file {
                if done
                    .result
                    .as_ref()
                    .is_err_and(|error| error == CSV_EDIT_SKIPPED)
                {
                    self.windows.notices.push(UiNotice::new(
                        "map-tracker-run-note",
                        "일부 메모를 파일에 저장하지 못했습니다. map-runs.csv에서 고칠 기록 행을 하나로 찾지 못했습니다. 그 메모는 앱을 다시 켜면 파일 내용으로 돌아갑니다",
                        NoticeLevel::Error,
                    ));
                } else if let Err(error) = done.result {
                    self.windows.notices.push(UiNotice::new(
                        "map-tracker-save",
                        format!("맵 기록을 저장하지 못했습니다(다음 기록 때 다시 시도): {error}"),
                        NoticeLevel::Error,
                    ));
                }
                continue;
            }
            let current = if done.path == self.app_file {
                self.saves.placement_save == Some(done.generation)
            } else {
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
            };
            if current && let Err(error) = done.result {
                if done.path != self.app_file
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

    async fn graceful_quit(mut self, cx: &mut AsyncApp) {
        self.rune_ninja.close_all_and_drain(cx).await;
        let closed_at = Instant::now();
        let input_age = last_input_age();
        let Self {
            _subscriptions,
            tray,
            mut windows,
            overlays:
                TransientOverlays {
                    acquire,
                    gem_links,
                    gem_links_seen: _,
                    gem_cut,
                    item_menu,
                    map_info,
                    last_map_info: _,
                    map_info_recalled: _,
                    cheatsheet,
                    anoints,
                    alarm,
                    map_tracker: map_tracker_window,
                    menu_widget,
                    mut guide_hint,
                    mut tree,
                },
            mut settings_door,
            settings_wiring,
            watch_pump,
            copy_pump,
            worker,
            mut menu_state,
            mut paste_state,
            mut calibration,
            capture_rx,
            attached,
            mut paused,
            saves:
                super::SavePipeline {
                    queue,
                    tracker,
                    done_rx,
                    ..
                },
            mut app_state,
            qol:
                super::QolState {
                    last_cheatsheet_tab,
                    ..
                },
            dirs,
            app_file,
            campaign_runs_file,
            map:
                super::MapTracking {
                    runs_file: map_runs_file,
                    tracker: mut map_tracker,
                    history: map_history,
                },
            settings,
            ready_menu,
            menu_rx,
            ..
        } = self;
        settings_wiring
            .settings
            .read_with(cx, |s, _| s.begin_quit());
        let _keep = (_subscriptions, tray);
        let model = &settings_wiring.model;
        let slots = &settings_wiring.slots;
        let home = &dirs.game_home;
        if let Some(popup) = item_menu {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        if let Some(popup) = menu_widget {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        if let OverlaySlot::Open(popup) = alarm {
            popup.close(cx);
        }
        if let OverlaySlot::Open(popup) = anoints {
            popup.close(cx);
        }
        let tab = if let OverlaySlot::Open(popup) = cheatsheet {
            let tab = popup.active_tab(cx).unwrap_or(last_cheatsheet_tab);
            popup.close(cx);
            tab
        } else {
            last_cheatsheet_tab
        };
        app_state.saved.value.cheatsheet_tab = Some(tab.token().to_owned());
        if let OverlaySlot::Open(popup) = map_tracker_window {
            popup.close(cx);
        }
        guide_hint.close(cx);
        windows.hide();
        if let Some(popup) = acquire {
            popup.close(cx);
        }
        if let Some(popup) = gem_links {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        if let Some(popup) = gem_cut {
            popup.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        tree.close(cx, attached.as_ref().and_then(|a| a.hook.as_deref()));
        windows.notices.close(cx);
        let mut host = NativeSettings {
            cx,
            wiring: &settings_wiring,
            game: None,
        };
        settings_door.close(&mut host, None);
        drop(watch_pump);
        drop(map_history);
        if let Some(pump) = &copy_pump {
            pump.tx.close();
        }
        model.update(cx, |model, _| slots.borrow_mut().close(&mut model.session));
        worker.set_foreground(false);
        menu_state.invalidate(&mut paste_state);
        reset_wheel(attached.as_ref().and_then(|a| a.hook.as_deref()));
        calibration.cancel(cx);
        drop(capture_rx);
        let quit_attachment_id = attached.as_ref().map(|a| a.attachment_id);
        let mut pending = model.update(cx, |model, _| {
            drain_departing_campaign(
                &mut model.session,
                quit_attachment_id,
                ready_menu,
                &menu_rx,
                closed_at,
                input_age,
            )
        });
        super::Attached::stop_after_closing_map_info(
            attached,
            map_info.map(|(popup, _)| popup),
            cx,
        )
        .await;
        model.update(cx, |model, _| {
            pending.extend(drain_departing_campaign(
                &mut model.session,
                None,
                None,
                &menu_rx,
                closed_at,
                input_age,
            ));
            if settings.map_tracker.enabled {
                finish_departing_tracker(
                    &mut map_tracker,
                    &model.session.pack().names,
                    quit_attachment_id,
                    &mut paused,
                    &mut pending,
                    closed_at,
                    input_age,
                );
            }
        });
        let worker = Rc::try_unwrap(worker)
            .ok()
            .expect("훅 펌프 종료 후 붙여넣기 작업자");
        cx.background_executor()
            .spawn(async move {
                worker.stop();
            })
            .await;
        if let Some(save) = calibration.save {
            save.await;
        }
        if let Some(super::CopyPump { task, .. }) = copy_pump {
            task.await;
        }
        SettingsStore::drain_saves(&settings_wiring.settings, cx).await;
        let queue = queue.borrow_mut().take();
        let presets = &settings_wiring.presets;
        let (map_save, betrayal_save) = queue.as_ref().map_or((None, None), |queue| {
            presets.update(cx, |p, _| p.enqueue_shutdown(queue))
        });
        let app_generation = model.update(cx, |model, _| {
            queue.as_ref().and_then(|queue| {
                let generation = app_state.enqueue_shutdown(
                    &mut model.session,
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
            let current = if presets.read_with(cx, |p, _| p.handles_path(&done.path)) {
                [map_save.as_ref(), betrayal_save.as_ref()]
                    .into_iter()
                    .flatten()
                    .any(|(path, generation)| *path == done.path && *generation == done.generation)
            } else if done.path == app_file {
                app_generation == Some(done.generation)
            } else if done.path == campaign_runs_file || done.path == map_runs_file {
                true
            } else {
                let slot = model.read_with(cx, |model, _| {
                    tracker
                        .borrow()
                        .current_slot(&done, |slot| model.session.slot_epoch(slot))
                });
                if let Some(slot) = slot {
                    model.update(cx, |model, _| {
                        let _ = model
                            .session
                            .finish_slot_save(slot, &done.result, Instant::now());
                    });
                }
                slot.is_some()
            };
            if current && let Err(error) = done.result {
                log::error!(target: LOG_TARGET, "{}", shutdown_save_failure_message(&error));
            }
        }
        for hwnd in windows.hwnds {
            window::forget(hwnd);
        }
        log::info!(target: LOG_TARGET, "graceful quit complete");
        cx.update(|cx| cx.quit());
    }
}

#[cfg(test)]
mod auto_close_tests {
    use super::*;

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
mod tests {
    use super::*;
    use std::{fs, os::windows::fs::OpenOptionsExt};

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

        queue.request(path.clone(), b"updated".to_vec());
        let save_error = rx.recv_blocking().unwrap().result.unwrap_err();
        queue.remove(path);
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
mod datapack_tests {
    use super::{DatapackAutoRestart as State, DatapackRestartAction as Action};

    #[test]
    fn datapack_each_blocker_defers_restart() {
        use super::DatapackRestartBlockers as Blockers;
        assert!(!Blockers::default().is_blocked());
        assert!(
            Blockers {
                settings_open: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                settings_busy: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                slots_busy: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                calibration_busy: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                lab_importing: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                menu_open: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                paste_busy: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                transient_popup_open: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                map_run_active: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                campaign_timer_running: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                active_notices: true,
                ..Default::default()
            }
            .is_blocked()
        );
        assert!(
            Blockers {
                log_paused: true,
                ..Default::default()
            }
            .is_blocked()
        );
    }

    #[test]
    fn datapack_ready_survives_preference_changes() {
        for initially_enabled in [false, true] {
            let mut state = State::default();
            let patch = String::from("new");
            let notice = Action::ShowReadyNotice {
                patch: patch.clone(),
            };
            let action = state.on_ready(patch.clone(), initially_enabled);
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
            assert_eq!(state.poll(true, false), Action::RestartNow { patch });
            assert_eq!(state, State::Idle);
            assert_eq!(state.poll(true, false), Action::None);
        }
    }

    #[test]
    fn datapack_failed_never_retries_until_new_ready() {
        let mut state = State::default();
        state.mark_failed();
        for enabled in [true, false] {
            for blocked in [true, false] {
                assert_eq!(state.poll(enabled, blocked), Action::None);
                assert_eq!(state, State::Failed);
            }
        }
        assert_eq!(state.on_ready("old".into(), true), Action::None);
        assert_eq!(state.on_ready("new".into(), true), Action::None);
        assert_eq!(
            state.poll(true, false),
            Action::RestartNow {
                patch: "new".into()
            }
        );
    }
}
