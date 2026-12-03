use std::{
    io,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    geometry::PhysicalRect, input::build_tables, paths, state::store::save_atomic_bytes,
};
use exile_platform::{
    elevation,
    game::{self, Game},
    hook::{GameTarget, HookEvent, HookHandle, HookThread},
    keys::last_input_age,
    log_reader::{LogReader, LogStatus},
    process,
};
use gpui::AsyncApp;

use super::{Coordinator, LOG_TARGET, map_tracker::finish_departing_tracker};
use crate::{
    app::{
        MenuInput,
        pumps::{
            HookFeedback, connect_hook, drain_departing_campaign, hook_pump, hook_record_pump,
            log_pump, queue_fallback_foreground, sample_campaign_timer,
        },
        windows::{Attached, PANEL_DEBUG, PANEL_GUIDE_SELECT, PanelVisibility, calibration_notice},
    },
    capture_worker::{CaptureWorker, WgcSource},
    dirs::AppDirs,
    overlay::request_place,
    restart,
    session::{NoticeLevel, UiNotice},
    ui::map_info::MapInfoWindow,
};

const HOOK_RESTART_LIMIT: usize = 3;
const HOOK_RESTART_WINDOW: Duration = Duration::from_secs(5 * 60);
const HOOK_DEAD: &str = "단축키 입력이 멈췄습니다. 앱을 다시 시작하세요";

fn game_switch_restart_notice(result: io::Result<()>) -> Result<(), UiNotice> {
    result.map_err(|_| {
        UiNotice::new(
            "restart",
            "게임 전환을 위해 다시 시작하지 못했습니다",
            NoticeLevel::Error,
        )
    })
}

fn hook_restart_allowed(restarts: &[Instant], now: Instant) -> bool {
    restarts
        .iter()
        .filter(|&&at| now.duration_since(at) < HOOK_RESTART_WINDOW)
        .take(HOOK_RESTART_LIMIT)
        .count()
        < HOOK_RESTART_LIMIT
}

impl Attached {
    pub(in crate::app) async fn stop_after_closing_map_info(
        current: Option<Self>,
        map_info: Option<MapInfoWindow>,
        cx: &mut AsyncApp,
    ) {
        // The map panel owns a strong hook reference while its mouse watcher is active.
        if let Some(popup) = map_info {
            popup.close(cx);
        }
        if let Some(current) = current {
            current.stop(cx).await;
        }
    }
}

impl Coordinator {
    pub(super) fn poll_fallback_foreground(&mut self, cx: &mut AsyncApp) {
        let Some(current) = self.attached.as_ref().filter(|c| c.hook.is_none()) else {
            return;
        };
        let observed_at = Instant::now();
        let foreground = game::foreground_pid() == Some(current.game.pid);
        let input_age = last_input_age();
        let changed = self.model.update(cx, |model, cx| {
            let changed = queue_fallback_foreground(
                &self.menu_tx,
                &mut model.debug.game_foreground,
                current.attachment_id,
                foreground,
                observed_at,
                input_age,
            );
            if changed {
                cx.notify();
            }
            changed
        });
        if changed {
            self.foreground_epoch.foreground(foreground);
            self.worker.set_foreground(foreground);
            let _ = self.menu_tx.try_send(MenuInput::Hook {
                event: HookEvent::Foreground(foreground),
                generation: self.foreground_epoch.current(),
            });
        }
    }

    pub(super) async fn poll_attachment(
        &mut self,
        cx: &mut AsyncApp,
        now: Instant,
    ) -> (bool, bool) {
        let refresh_targets = now >= self.next_check;
        let mut guide_client_changed = false;
        if let Some(at) = self
            .attached
            .as_ref()
            .and_then(|a| a.hook_feedback.as_ref()?.exited_at.take())
        {
            log::error!(target: LOG_TARGET, "훅 스레드가 종료 요청 없이 끝났습니다");
            self.hook_reconnect_blocked = !hook_restart_allowed(&self.hook_restarts, at);
            if !self.hook_reconnect_blocked {
                if self.hook_restarts.len() == HOOK_RESTART_LIMIT {
                    self.hook_restarts.remove(0);
                }
                self.hook_restarts.push(at);
            }
            self.detach_game(cx).await;
            if self.hook_reconnect_blocked {
                self.windows.notices.push(UiNotice::new(
                    "hook-dead",
                    HOOK_DEAD,
                    NoticeLevel::Error,
                ));
                self.tray.set_tooltip(&format!("Exile-GPUI — {HOOK_DEAD}"));
            }
        }
        if self.attached.is_some() && now >= self.next_check {
            self.next_check = now + Duration::from_millis(250);
            let alive = game::is_alive(&self.attached.as_ref().expect("attached").game);
            if let Some(feedback) = self
                .attached
                .as_ref()
                .and_then(|a| a.hook_feedback.as_ref())
            {
                feedback.check_overflow();
            }
            if !alive {
                self.detach_game(cx).await;
            } else {
                let current = self.attached.as_mut().expect("attached");
                // The watchdog can fail to reinstall while the debug panel is closed.
                if let Some(hook) = &current.hook {
                    let stats = hook.stats();
                    self.model.update(cx, |model, cx| {
                        if model.debug.refresh_hook_install(stats) {
                            cx.notify();
                        }
                    });
                }
                if let Ok(rect) = game::client_rect(current.game.hwnd) {
                    let scale = game::dpi_scale(current.game.hwnd);
                    if rect != current.rect || scale != current.scale {
                        self.menu_state.open = None;
                        if self.calibration.context.is_some() {
                            let captured_size = self.calibration.view.read_with(cx, |view, _| {
                                view.state
                                    .as_ref()
                                    .map(|state| (state.image.width, state.image.height))
                            });
                            if captured_size != Some((rect.width, rect.height)) {
                                self.calibration.context = None;
                                self.calibration.view.update(cx, |view, cx| view.clear(cx));
                                self.windows.notices.push(calibration_notice(
                                    "클라이언트 크기가 바뀌어 보정을 취소했습니다",
                                    NoticeLevel::Error,
                                ));
                            } else if self.shown.calibrate {
                                cx.update(|cx| request_place(cx, self.calibration.hwnd, rect));
                            }
                        }
                        cx.update(|cx| {
                            for (index, _) in [
                                (PANEL_DEBUG, self.shown.debug),
                                (PANEL_GUIDE_SELECT, self.shown.guide_select),
                            ]
                            .into_iter()
                            .filter(|&(_, shown)| shown)
                            {
                                self.windows
                                    .place(cx, &self.app_state.saved.value, rect, &[index]);
                            }
                        });
                        guide_client_changed = true;
                        current.rect = rect;
                        current.scale = scale;
                        log::info!(target: LOG_TARGET, "game placement rect={rect:?} scale={scale}");
                    }
                }
            }
        }
        if self.attached.is_none()
            && !self.hook_reconnect_blocked
            && now >= self.next_search
            && let Some(game) = {
                self.next_search = now + Duration::from_secs(3);
                game::find_game(&self.settings.paths.game_exe_names)
            }
            && let Ok(rect) = game::client_rect(game.hwnd)
        {
            self.attach_game(cx, now, game, rect).await;
        }
        (refresh_targets, guide_client_changed)
    }

    async fn detach_game(&mut self, cx: &mut AsyncApp) {
        let current = self.attached.take().expect("attached");
        let detached_id = current.attachment_id;
        let closed_at = Instant::now();
        let input_age = last_input_age();
        let mut pending = self.model.update(cx, |model, _| {
            drain_departing_campaign(
                &mut model.session,
                Some(detached_id),
                self.ready_menu.take(),
                &self.menu_rx,
                closed_at,
                input_age,
            )
        });
        Attached::stop_after_closing_map_info(
            Some(current),
            self.overlays.map_info.take().map(|(popup, _)| popup),
            cx,
        )
        .await;
        let pack = self
            .model
            .read_with(cx, |model, _| Arc::clone(model.session.pack()));
        self.model.update(cx, |model, _| {
            pending.extend(drain_departing_campaign(
                &mut model.session,
                None,
                None,
                &self.menu_rx,
                closed_at,
                input_age,
            ));
        });
        let was_paused = self.paused;
        finish_departing_tracker(
            &mut self.map_tracker,
            &pack.names,
            Some(detached_id),
            &mut self.paused,
            &mut pending,
            closed_at,
            input_age,
        );
        if was_paused != self.paused {
            self.sync_log_pause(cx);
        }
        for input in pending {
            // The campaign drain already applied these inputs to the session.
            if !matches!(input, MenuInput::Log { .. } | MenuInput::StartPatch(_)) {
                let _ = self.menu_tx.try_send(input);
            }
        }
        self.flush_map_runs();
        self.close_map_tracker(cx);
        self.pending_map_tracker_open = false;
        self.pending_cheatsheet_open = false;
        self.tray.set_connected(false);
        self.windows.hide();
        self.app_state.tray_calibration = false;
        self.windows.notices.hide();
        self.shown = PanelVisibility::default();
        self.windows.guide_placement = None;
        self.app_state.guide_fade = Default::default();
        self.worker.set_foreground(false);
        self.worker.set_target(None);
        if let Some(notice) = self.menu_state.disconnect(
            &mut self.paste_state,
            self.foreground_epoch.current(),
            self.calibration.pending.is_some(),
        ) {
            self.windows.notices.push(notice);
        }
        self.capture_rx = None;
        self.calibration.cancel(cx);
        if let Some(popup) = self.overlays.acquire.take() {
            popup.close(cx);
        }
        self.close_cheatsheet(cx);
        self.overlays.close_transient(cx, None);
        self.lab.disconnect();
        self.foreground_epoch.foreground(false);
        self.model.update(cx, |model, cx| {
            self.slots.borrow_mut().close(&mut model.session);
            model.debug.game_foreground = false;
            model.debug.clear_hook();
            model.session.reset_log_status();
            model.debug.last_log_line = None;
            cx.notify();
        });
        log::info!(target: LOG_TARGET, "game detached; waiting");
        self.next_search = Instant::now();
    }

    async fn attach_game(
        &mut self,
        cx: &mut AsyncApp,
        now: Instant,
        game: Game,
        rect: PhysicalRect,
    ) {
        if let Some(detected) = game.install_game_guess() {
            let switching = detected != self.app_state.game;
            if switching && self.game_restart_failed {
                return;
            }
            let path = AppDirs::last_game_path(&self.dirs.home);
            if save_atomic_bytes(&path, detected.token().as_bytes()).is_err() {
                log::warn!(target: LOG_TARGET, "마지막으로 감지한 게임을 저장하지 못했습니다");
            }
            if switching {
                log::info!(
                    target: LOG_TARGET,
                    "연결한 게임이 {}에서 {}로 바뀌어 다시 시작합니다",
                    self.app_state.game.label(),
                    detected.label()
                );
                match game_switch_restart_notice(restart::spawn_without_settings()) {
                    Ok(()) => self.ready_menu = Some(MenuInput::RestartStarted),
                    Err(notice) => {
                        self.game_restart_failed = true;
                        log::error!(target: LOG_TARGET, "{}", notice.text);
                        self.windows.notices.push(notice);
                    }
                }
                return;
            }
        }
        let scale = game::dpi_scale(game.hwnd);
        if !elevation::self_elevated() {
            match elevation::is_elevated(game.pid) {
                Ok(true) => self.windows.notices.push(UiNotice::new(
                    "elevation",
                    "훅과 키 보내기가 막힙니다",
                    NoticeLevel::Error,
                )),
                Err(error) if error.code().0 as u32 == 0x80070005 => self.windows.notices.push(
                    UiNotice::new("elevation", "훅과 키 보내기가 막힙니다", NoticeLevel::Error),
                ),
                Err(_) => log::warn!(target: LOG_TARGET, "게임 권한 확인 실패"),
                Ok(false) => {}
            }
        }
        self.next_attachment_id += 1;
        let attachment_id = self.next_attachment_id;
        let mut current = Attached {
            attachment_id,
            game,
            rect,
            scale,
            hook: None,
            hook_rx: None,
            hook_feedback: None,
            log: None,
            pumps: Vec::new(),
            capture: None,
        };
        match build_tables(&self.settings, exile_platform::keys::resolve) {
            Ok(tables) => {
                let created = HookThread::start(
                    GameTarget {
                        pid: current.game.pid,
                        hwnd: current.game.hwnd,
                    },
                    tables,
                    &self.settings.timing,
                );
                let connected = self.model.update(cx, |model, _| {
                    connect_hook(created, &model.session, &mut model.debug)
                });
                match connected {
                    Ok((hook, inbox)) => {
                        hook.set_debug(self.app_state.debug_open);
                        let hook = Rc::new(hook);
                        let feedback = Rc::new(HookFeedback::new(
                            Rc::downgrade(&hook),
                            attachment_id,
                            self.notice_tx.clone(),
                        ));
                        current.hook = Some(hook);
                        current.hook_rx = Some(inbox.events.clone());
                        current.hook_feedback = Some(Rc::clone(&feedback));
                        current.pumps.push(cx.update(|cx| {
                            hook_pump(
                                cx,
                                self.model.clone(),
                                inbox.events,
                                self.menu_tx.clone(),
                                self.worker.clone(),
                                self.foreground_epoch.clone(),
                                feedback,
                            )
                        }));
                        current.pumps.push(
                            cx.update(|cx| hook_record_pump(cx, self.model.clone(), inbox.records)),
                        );
                    }
                    Err(error) => self.windows.notices.push(UiNotice::new(
                        "hook",
                        format!("훅 시작 실패: {error}"),
                        NoticeLevel::Error,
                    )),
                }
            }
            Err(error) => self.windows.notices.push(UiNotice::new(
                "bindings",
                format!("단축키 설정 오류: {error:?}"),
                NoticeLevel::Error,
            )),
        }
        let active_game = self.app_state.game;
        let log_path = paths::log_file(
            &self.settings.paths,
            &current.game.exe_path,
            active_game,
            |key, _, found| {
                log::warn!(
                    target: LOG_TARGET,
                    "[paths] {key}를 무시합니다 (현재: {}, 설정: {})",
                    active_game.label(),
                    found.label(),
                );
            },
        );
        let game_foreground = current.hook.as_deref().map_or_else(
            || game::foreground_pid() == Some(current.game.pid),
            HookHandle::initial_foreground,
        );
        self.model.update(cx, |model, cx| {
            sample_campaign_timer(model, game_foreground);
            model.debug.game_foreground = game_foreground;
            model.session.reset_log_status();
            model.debug.last_log_line = None;
            cx.notify();
        });
        let game_started = process::start_time(current.game.pid);
        let (tx, rx) = async_channel::bounded(1024);
        match LogReader::spawn(log_path.clone(), game_started, tx) {
            Ok(reader) => {
                reader.set_paused(self.paused);
                current.log = Some(reader);
                current.pumps.push(cx.update(|cx| {
                    log_pump(
                        cx,
                        self.model.clone(),
                        attachment_id,
                        current.game.pid,
                        rx,
                        self.notice_tx.clone(),
                        self.menu_tx.clone(),
                    )
                }));
            }
            Err(error) => self.model.update(cx, |model, cx| {
                model.session.apply_log_status(LogStatus::Unreadable {
                    path: log_path.clone(),
                    kind: error.kind(),
                    reason: "로그 스레드 시작 실패".into(),
                });
                cx.notify();
            }),
        }
        let hwnd = current.game.hwnd;
        let (capture, results) = CaptureWorker::start_with(move || WgcSource::new(hwnd));
        current.capture = Some(capture);
        self.capture_rx = Some(results);
        let store = Arc::clone(&self.template_store);
        let update = cx
            .background_executor()
            .spawn(async move { store.reload_templates() })
            .await;
        for notice in self.template_revision.apply(update, &mut self.templates) {
            self.windows.notices.push(notice);
        }
        self.worker.set_target(Some(current.game.pid));
        self.worker.set_foreground(
            self.model
                .read_with(cx, |model, _| model.debug.game_foreground),
        );
        log::info!(
            target: LOG_TARGET,
            "game attached game={} log_reader={}",
            active_game.label(),
            if current.log.is_some() { "started" } else { "unavailable" }
        );
        self.attached = Some(current);
        self.tray.set_connected(true);
        self.next_check = now + Duration::from_millis(250);
    }
}

#[cfg(test)]
#[test]
fn game_switch_restart_notice_omits_the_os_error() {
    let sentinel = "private-restart-error";
    let notice = game_switch_restart_notice(Err(io::Error::other(sentinel))).unwrap_err();
    assert_eq!(
        notice,
        UiNotice::new(
            "restart",
            "게임 전환을 위해 다시 시작하지 못했습니다",
            NoticeLevel::Error,
        )
    );
    assert!(!notice.text.contains(sentinel));
}

#[cfg(test)]
mod hook_restart_tests {
    use super::*;

    #[test]
    fn hook_allows_three_restarts_in_a_rolling_five_minute_window() {
        let first = Instant::now();
        let recent = [
            first,
            first + Duration::from_secs(10),
            first + Duration::from_secs(20),
        ];
        let within = first + Duration::from_secs(299);
        for n in 0..3 {
            assert!(hook_restart_allowed(&recent[..n], within));
        }
        assert!(!hook_restart_allowed(&recent, within));
        assert!(hook_restart_allowed(
            &recent,
            first + Duration::from_secs(300)
        ));
    }
}
