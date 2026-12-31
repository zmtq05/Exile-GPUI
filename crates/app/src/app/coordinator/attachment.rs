use std::{
    io,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    game::Game as GameKind,
    game_config::{self, GameKeys},
    geometry::PhysicalRect,
    guide::{Particle, particle::choose},
    input::{Bindings, build_tables_with_game_key_fallback},
    paths,
    settings::{Hotkey, Settings},
    state::store::save_atomic_bytes,
};
use exile_platform::{
    elevation,
    game::{self, Game},
    hook::{GameTarget, HookHandle, HookThread},
    keys::last_input_age,
    log_reader::{LogReader, LogStatus},
    process,
};
use gpui::AsyncApp;

use super::{Coordinator, LOG_TARGET, LogCutoff};
use crate::{
    app::{
        GuideFadeWatch, Inbox, MenuInput,
        pumps::{
            HookFeedback, hook_pump, hook_record_pump, log_pump, queue_fallback_foreground,
            record_hook_install, sample_campaign_timer,
        },
        windows::{Attached, Panel, PanelVisibility, calibration_notice},
    },
    capture_worker::{CaptureWorker, WgcSource},
    copy::{feature, notice},
    dirs::AppDirs,
    overlay::request_place,
    restart,
    session::{NoticeLevel, UiNotice},
    ui::{map_info::MapInfoWindow, toast::NoticeDelivery},
};

const HOOK_RESTART_LIMIT: usize = 3;
const HOOK_RESTART_WINDOW: Duration = Duration::from_secs(5 * 60);

fn remember_game(path: &std::path::Path, detected: GameKind) {
    let token = detected.token().as_bytes();
    if std::fs::read(path).as_deref().ok() != Some(token) && save_atomic_bytes(path, token).is_err()
    {
        log::warn!(target: LOG_TARGET, "마지막으로 감지한 게임을 저장하지 못했습니다");
    }
}

fn game_switch_failed(_: io::Error) -> UiNotice {
    UiNotice::new("restart", notice::GAME_SWITCH_FAILED, NoticeLevel::Error)
}

/// 게임마다 한 번만 띄운다. 본 뒤에 이 키를 그 게임의 `app.json`에 남긴다.
pub(super) const FIRST_CONNECT_NOTICE: &str = "first-connect";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OnceNotice {
    FirstConnect,
    QuickView,
    SmartKey,
}

impl OnceNotice {
    fn key(self) -> &'static str {
        match self {
            Self::FirstConnect => FIRST_CONNECT_NOTICE,
            Self::QuickView => "quick-view-key",
            Self::SmartKey => "smart-key",
        }
    }

    fn used_key(self) -> Option<&'static str> {
        match self {
            Self::FirstConnect => None,
            Self::QuickView => Some("quick-view-key-used"),
            Self::SmartKey => Some("smart-key-used"),
        }
    }

    pub(super) fn hotkey(self, settings: &Settings) -> Option<&Hotkey> {
        match self {
            Self::FirstConnect => settings.hotkeys.menu_widget.as_ref(),
            Self::QuickView => settings.hotkeys.guide_hint.as_ref(),
            Self::SmartKey => Some(&settings.hotkeys.omni),
        }
    }

    fn build(self, game: GameKind, settings: &Settings) -> Option<UiNotice> {
        let hotkey = self.hotkey(settings);
        let (name, target, instruction) = match self {
            Self::FirstConnect => return Some(first_connect_notice(game, hotkey)),
            Self::QuickView => (
                feature::HOLD_VIEW,
                feature::ZONE_LAYOUT,
                "누르고 있는 동안 열립니다",
            ),
            Self::SmartKey => (
                feature::OMNI_KEY,
                feature::ITEM_INFO,
                "아이템 위에서 누르세요",
            ),
        };
        let key = hotkey?.label();
        Some(
            UiNotice::new(
                self.key(),
                format!("{name}로 {target}를 볼 수 있습니다"),
                NoticeLevel::Info,
            )
            .with_detail(format!("{key} 키를 {instruction}"))
            .with_detail_key(&key)
            .at_top_center(),
        )
    }
}

fn first_connect_notice(game: GameKind, menu_key: Option<&Hotkey>) -> UiNotice {
    let menu_key = menu_key.map(Hotkey::label);
    let (key, detail) = match menu_key.as_deref() {
        None => ("ESC", notice::QUICK_MENU_BY_ESC.to_owned()),
        Some(key) => {
            let particle = choose(key, Particle::Eul);
            (key, format!("{key}{particle} 누르면 퀵메뉴가 열립니다"))
        }
    };
    UiNotice::new(
        FIRST_CONNECT_NOTICE,
        format!("{}에 연결했습니다", game.label()),
        NoticeLevel::Success,
    )
    .with_detail(detail)
    .with_detail_key(key)
    .at_top_center()
}

const FULLSCREEN_CHECK_INTERVAL: Duration = Duration::from_secs(2);
const ELEVATION_NOTICE: &str = "elevation";

/// 독점 전체 화면이 된 순간에만 알린다. 계속 독점 전체 화면이면 다시 알리지 않는다.
const EXCLUSIVE_FULLSCREEN_NOTICE: &str = "exclusive-fullscreen";

fn exclusive_fullscreen_notice(shown: &mut bool, exclusive: bool) -> Option<UiNotice> {
    let was = std::mem::replace(shown, exclusive);
    (exclusive && !was).then(|| {
        UiNotice::new(
            EXCLUSIVE_FULLSCREEN_NOTICE,
            crate::tray::TrayStatus::ExclusiveFullscreen.text(),
            NoticeLevel::Error,
        )
    })
}

fn restart_failure_after_attachment(
    failed: bool,
    detected: Option<GameKind>,
    active: GameKind,
) -> bool {
    failed && detected != Some(active)
}

fn reset_guide_placement(placement: &mut Option<PhysicalRect>, fade: &mut GuideFadeWatch) {
    // 옛 좌표를 지워야 전경에서 다시 배치할 때까지 자동 숨김이 보류된다.
    *placement = None;
    *fade = GuideFadeWatch::default();
}

/// 게임 설정 파일에서 포털·패시브 트리 키를 읽는다. 읽지 못하면 앱 설정만 쓴다.
fn read_game_keys(game: GameKind) -> GameKeys {
    let Some(documents) = exile_platform::instance::documents_dir() else {
        return GameKeys::default();
    };
    let path = game_config::config_path(&documents, game);
    match std::fs::read_to_string(&path) {
        Ok(text) => game_config::parse_game_keys(&text),
        Err(error) => {
            log::info!(target: LOG_TARGET, "게임 설정 파일을 읽지 못해 앱 설정의 키를 씁니다: {error}");
            GameKeys::default()
        }
    }
}

pub(super) fn game_key_tables(
    settings: &Settings,
    keys: GameKeys,
) -> Result<[Bindings; 3], UiNotice> {
    build_tables_with_game_key_fallback(settings, keys, exile_platform::keys::resolve, |error| {
        log::warn!(
            target: LOG_TARGET,
            "게임 설정의 키가 앱 단축키와 겹쳐 그 키를 빼고 다시 만듭니다: {error:?}"
        );
    })
    .map(|(_, tables)| tables)
    .map_err(|error| {
        log::warn!(target: LOG_TARGET, "단축키 설정 오류: {error:?}");
        let reason = exile_core::settings::SettingsSaveError::Binding(error, settings.game);
        UiNotice::new(
            "bindings",
            format!("{reason}. 설정 > 모든 단축키에서 확인하세요"),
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

#[cfg(all(test, windows))]
#[test]
fn detach_hides_panels_and_closes_overlays_before_worker_join() {
    use crate::ui::notepad::AlarmWindow;
    use futures::FutureExt as _;
    let mut app = gpui::TestAppContext::single();
    let mut c = super::user_window_tests::coordinator(&mut app);
    c.attached = Some(super::user_window_tests::attached());
    c.shown.guide = true;
    c.overlays.alarm = Some(AlarmWindow::test_open(&mut app));
    assert!(c.detach_game(&mut app.to_async()).now_or_never().is_none());
    assert_eq!(c.shown, PanelVisibility::default());
    assert!(c.overlays.alarm.is_none());
    app.run_until_parked();
}

impl Attached {
    pub(in crate::app) async fn stop_after_closing_map_info(
        current: Option<Self>,
        map_info: Option<MapInfoWindow>,
        cx: &mut AsyncApp,
    ) {
        if let Some(popup) = map_info {
            popup.close(cx);
        }
        if let Some(current) = current {
            current.stop(cx).await;
        }
    }
}

impl LogCutoff {
    pub(super) fn now() -> Self {
        Self {
            closed_at: Instant::now(),
            input_age: last_input_age(),
        }
    }

    pub(super) async fn stop(
        &self,
        cx: &mut AsyncApp,
        attached: Option<Attached>,
        popup: Option<MapInfoWindow>,
        model: &gpui::Entity<crate::ui::SessionModel>,
        inbox: &mut Inbox,
        mut tracker: Option<&mut exile_core::map_tracker::MapTracker>,
    ) {
        let id = attached.as_ref().map(|a| a.attachment_id);
        model.update(cx, |model, _| {
            self.replay(&mut model.session, tracker.as_deref_mut(), id, inbox)
        });
        Attached::stop_after_closing_map_info(attached, popup, cx).await;
        model.update(cx, |model, _| {
            self.replay(&mut model.session, tracker.as_deref_mut(), id, inbox)
        });
        if let Some(tracker) = tracker {
            tracker.finish_active(self.closed_at, false, self.input_age);
        }
    }
}

impl super::AttachmentHealth {
    fn set_game_elevated(&mut self, elevated: bool, notices: &mut crate::ui::toast::NoticeWindows) {
        self.game_elevated = elevated;
        if elevated {
            notices.push(UiNotice::new(
                ELEVATION_NOTICE,
                "게임이 관리자 권한으로 실행 중이라 단축키, 붙여넣기가 막힙니다. Exile-GPUI도 관리자 권한으로 실행하세요",
                NoticeLevel::Error,
            ));
        } else {
            notices.remove(ELEVATION_NOTICE);
        }
    }

    fn reset_detached(&mut self, notices: &mut crate::ui::toast::NoticeWindows) {
        self.set_game_elevated(false, notices);
        self.game_exclusive_fullscreen = false;
        notices.remove(EXCLUSIVE_FULLSCREEN_NOTICE);
        self.clear_once_notice(notices);
        self.once_notice_failed = false;
    }

    fn clear_once_notice(&mut self, notices: &mut crate::ui::toast::NoticeWindows) {
        if let Some(active) = self.once_notice.take() {
            notices.remove(active.key());
        }
    }

    fn record_hook_exit(&mut self, at: Instant) {
        self.hook_reconnect_blocked = !hook_restart_allowed(&self.hook_restarts, at);
        if !self.hook_reconnect_blocked {
            if self.hook_restarts.len() == HOOK_RESTART_LIMIT {
                self.hook_restarts.remove(0);
            }
            self.hook_restarts.push(at);
        }
    }

    pub(super) fn blocks_reliable_attachment(&self) -> bool {
        self.hook_reconnect_blocked || self.game_restart_failed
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
                &self.foreground_epoch,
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
            if !foreground {
                self.rune_ninja.cancel(cx);
                self.suspend_stash(cx);
            }
            self.worker.set_foreground(foreground);
        }
    }

    pub(super) async fn poll_attachment(
        &mut self,
        cx: &mut AsyncApp,
        now: Instant,
    ) -> (bool, bool) {
        self.safety
            .save_when_idle(now, &self.worker, self.saves.queue.borrow().as_ref());
        let refresh_targets = now >= self.schedule.next_check;
        let mut guide_client_changed = false;
        if let Some(at) = self
            .attached
            .as_ref()
            .and_then(|a| a.hook_feedback.as_ref()?.exited_at.take())
        {
            log::error!(target: LOG_TARGET, "훅 스레드가 종료 요청 없이 끝났습니다");
            self.health.record_hook_exit(at);
            self.detach_game(cx).await;
            if self.health.hook_reconnect_blocked {
                self.windows.notices.push(UiNotice::new(
                    "hook-dead",
                    crate::tray::TrayStatus::HookDead.text(),
                    NoticeLevel::Error,
                ));
            }
        }
        if now >= self.schedule.next_check
            && let Some(current) = self.attached.as_ref()
        {
            self.schedule.next_check = now + Duration::from_millis(250);
            let alive =
                game::exe_name_matches(&current.game.exe_path, &self.settings.paths.game_exe_names)
                    && game::is_alive(&current.game);
            if let Some(feedback) = current.hook_feedback.as_ref() {
                feedback.check_overflow();
            }
            if !alive {
                self.detach_game(cx).await;
            } else if let Some(current) = self.attached.as_mut() {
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
                        self.rune_ninja.cancel(cx);
                        self.menu_state.close_search();
                        if let super::calibration::CalibrationPhase::Editing { context, .. } =
                            &self.calibration.phase
                        {
                            if context.client_size != (rect.width, rect.height) {
                                self.calibration.cancel(cx);
                                self.windows.notices.push(calibration_notice(
                                    "클라이언트 크기가 바뀌어 보정을 취소했습니다",
                                    NoticeLevel::Error,
                                ));
                            } else if self.shown.calibrate {
                                cx.update(|cx| request_place(cx, self.calibration.hwnd, rect));
                            }
                        }
                        cx.update(|cx| {
                            for (panel, _) in [
                                (Panel::Debug, self.shown.debug),
                                (Panel::GuideSelect, self.shown.guide_select),
                            ]
                            .into_iter()
                            .filter(|&(_, shown)| shown)
                            {
                                self.windows
                                    .place(cx, &self.app_state.saved.value, rect, &[panel]);
                            }
                        });
                        guide_client_changed = true;
                        reset_guide_placement(
                            &mut self.windows.guide_placement,
                            &mut self.app_state.guide_fade,
                        );
                        current.rect = rect;
                        current.scale = scale;
                        log::info!(target: LOG_TARGET, "game placement rect={rect:?} scale={scale}");
                        self.close_stash(cx);
                    }
                }
            }
        }
        self.poll_exclusive_fullscreen(now);
        if self.attached.is_none()
            && !self.health.hook_reconnect_blocked
            && now >= self.schedule.next_search
            && let Some(game) = {
                self.schedule.next_search = now + Duration::from_secs(3);
                game::find_game(&self.settings.paths.game_exe_names)
            }
            && let Ok(rect) = game::client_rect(game.hwnd)
        {
            self.attach_game(cx, now, game, rect).await;
        }
        (refresh_targets, guide_client_changed)
    }

    /// 게임이 전경일 때만 셸 알림 상태를 읽는다. 다른 앱이 전경이면 그 앱의 상태라서 지난 값을 둔다.
    fn poll_exclusive_fullscreen(&mut self, now: Instant) {
        let Some(current) = self.attached.as_ref() else {
            return;
        };
        if now < self.schedule.next_fullscreen_check {
            return;
        }
        self.schedule.next_fullscreen_check = now + FULLSCREEN_CHECK_INTERVAL;
        if game::foreground_pid() != Some(current.game.pid) {
            return;
        }
        let exclusive = game::foreground_exclusive_fullscreen();
        if exclusive != self.health.game_exclusive_fullscreen {
            log::info!(target: LOG_TARGET, "game exclusive fullscreen={exclusive}");
        }
        if let Some(notice) =
            exclusive_fullscreen_notice(&mut self.health.game_exclusive_fullscreen, exclusive)
        {
            self.windows.notices.push(notice);
        }
        if !exclusive {
            self.windows.notices.remove(EXCLUSIVE_FULLSCREEN_NOTICE);
        }
    }

    pub(super) async fn detach_game(&mut self, cx: &mut AsyncApp) {
        self.worker.set_foreground(false);
        self.worker.set_target(None);
        self.rune_ninja.close_all(cx);
        self.close_stash(cx);
        self.edit_quick_note(cx, crate::ui::notepad::QolModel::stop_quick_draft);
        self.close_movable_overlays(cx);
        let current = self.attached.take().expect("attached");
        self.reset_map_events();
        self.health.reset_detached(&mut self.windows.notices);
        let cutoff = LogCutoff::now();
        let was_paused = self.log_paused(cx);
        self.windows.hide();
        self.windows.notices.hide();
        self.shown = PanelVisibility::default();
        reset_guide_placement(
            &mut self.windows.guide_placement,
            &mut self.app_state.guide_fade,
        );
        self.safety.save_at = Some(Instant::now());
        if let Some(notice) = self.menu_state.disconnect(
            &mut self.paste_state,
            self.foreground_epoch.current(),
            self.calibration
                .phase
                .reports_disconnect(self.foreground_epoch.current()),
        ) {
            self.windows.notices.push(notice);
        }
        self.calibration.cancel(cx);
        self.close_anoints(cx);
        self.overlays.close_transient(cx, None);
        self.lab.disconnect();
        self.foreground_epoch.foreground(false);
        cutoff
            .stop(
                cx,
                Some(current),
                None,
                &self.model,
                &mut self.inbox,
                self.settings
                    .map_tracker
                    .enabled
                    .then_some(&mut self.map.tracker),
            )
            .await;
        if was_paused != self.log_paused(cx) {
            self.sync_log_pause(cx).await;
        }
        self.flush_map_tracker(cx);
        cx.update(|cx| self.map.publish(cx, self.settings.map_tracker.enabled));
        self.model.update(cx, |model, cx| {
            self.slots.borrow_mut().close(&mut model.session);
            model.debug.game_foreground = false;
            model.debug.clear_hook();
            model.session.reset_log_status();
            model.debug.last_log_line = None;
            cx.notify();
        });
        log::info!(target: LOG_TARGET, "game detached; waiting");
        self.schedule.next_search = Instant::now();
    }

    pub(super) fn allow_game_switch(&self, cx: &mut AsyncApp) -> bool {
        use crate::ui::settings_window::{ExitKind, SettingsWindow, Unsettled};
        let exit = ExitKind::GameSwitch;
        !(exit.blocks(Unsettled::Slots)
            && self.model.read_with(cx, |m, _| m.session.slots_unsettled()))
            && SettingsWindow::allow_restart(
                exit,
                &self.settings_store,
                self.settings_door.open.as_ref().map(|(_, s)| s.handle()),
                cx,
            )
            && !self.qol.model.read_with(cx, |m, _| m.blocks_exit(exit))
    }

    pub(super) fn restart_for_game_switch(&mut self, cx: &mut AsyncApp) -> bool {
        if !self.allow_game_switch(cx) {
            return false;
        }
        if let Err(error) = restart::spawn_without_settings() {
            self.health.game_restart_failed = true;
            let notice = game_switch_failed(error);
            log::error!(target: LOG_TARGET, "{}", notice.text);
            self.windows.notices.push(notice);
            return false;
        }
        true
    }

    async fn attach_game(
        &mut self,
        cx: &mut AsyncApp,
        now: Instant,
        game: Game,
        rect: PhysicalRect,
    ) {
        let detected_game = game.install_game_guess();
        if let Some(detected) = detected_game {
            let switching = detected != self.app_state.game;
            if switching && self.health.game_restart_failed {
                return;
            }
            let path = AppDirs::last_game_path(&self.dirs.home);
            cx.background_executor()
                .spawn(async move { remember_game(&path, detected) })
                .await;
            if switching {
                let _ = self.menu_tx.try_send(MenuInput::GameSwitch);
                return;
            }
        }
        let scale = game::dpi_scale(game.hwnd);
        let game_elevated = !elevation::self_elevated()
            && match elevation::is_elevated(game.pid) {
                Ok(elevated) => elevated,
                Err(error) if error.code().0 as u32 == 0x80070005 => true,
                Err(_) => {
                    log::warn!(target: LOG_TARGET, "게임 권한 확인 실패");
                    false
                }
            };
        self.health
            .set_game_elevated(game_elevated, &mut self.windows.notices);
        self.next_attachment_id += 1;
        let attachment_id = self.next_attachment_id;
        let game_kind = self.settings.game;
        let game_keys = cx
            .background_executor()
            .spawn(async move { read_game_keys(game_kind) })
            .await;
        let hwnd = game.hwnd;
        let (capture, captures) = CaptureWorker::start_with(move || WgcSource::new(hwnd));
        let mut current = Attached {
            attachment_id,
            game,
            rect,
            scale,
            hook: None,
            hook_rx: None,
            hook_feedback: None,
            log: None,
            log_path: PathBuf::new(),
            log_pump: None,
            pumps: Vec::new(),
            capture,
            captures,
            game_keys,
        };
        match game_key_tables(&self.settings, game_keys) {
            Ok(tables) => {
                let target = GameTarget {
                    pid: current.game.pid,
                    hwnd: current.game.hwnd,
                };
                let timing = self.settings.timing.clone();
                let created = cx
                    .background_executor()
                    .spawn(async move { HookThread::start(target, tables, &timing) })
                    .await;
                if !game::is_alive(&current.game) {
                    // 연결 도중 게임이 꺼지면 detach_game을 거치지 않는다.
                    self.health.reset_detached(&mut self.windows.notices);
                    current.hook = created.ok().map(|(hook, _)| Rc::new(hook));
                    current.stop(cx).await;
                    return;
                }
                self.model.update(cx, |model, _| {
                    if let Ok((hook, _)) = &created {
                        hook.set_omni_profile(crate::omni::hook_profile(&model.session));
                    }
                    record_hook_install(&mut model.debug, created.as_ref().err());
                });
                match created {
                    Ok((hook, inbox)) => {
                        hook.set_debug(self.app_state.debug_open);
                        self.safety.watch(hook.shared_stats());
                        let hook = Rc::new(hook);
                        let feedback = Rc::new(HookFeedback::new(
                            Rc::downgrade(&hook),
                            attachment_id,
                            self.notices.tx.clone(),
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
                    Err(_) => self.windows.notices.push(UiNotice::new(
                        "hook",
                        crate::tray::TrayStatus::HookFailed.text(),
                        NoticeLevel::Error,
                    )),
                }
            }
            Err(notice) => self.windows.notices.push(notice),
        }
        let active_game = self.app_state.game;
        let game_foreground = current.hook.as_deref().map_or_else(
            || game::foreground_pid() == Some(current.game.pid),
            HookHandle::initial_foreground,
        );
        self.model.update(cx, |model, cx| {
            sample_campaign_timer(model, game_foreground);
            model.debug.game_foreground = game_foreground;
            cx.notify();
        });
        let log_path = self.game_log_path(&current.game);
        self.reset_map_events();
        self.start_log_reader(cx, &mut current, log_path);
        let store = Arc::clone(&self.templates.store);
        let update = cx
            .background_executor()
            .spawn(async move { store.reload_templates() })
            .await;
        for notice in self.templates.apply(update) {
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
        self.health.clear_once_notice(&mut self.windows.notices);
        self.health.once_notice_failed = false;
        self.attached = Some(current);
        if let Some(input) = paused_attach_menu_input(
            self.settings.guide.enabled,
            self.model
                .read_with(cx, |model, _| model.session.guide_paused()),
        ) {
            let _ = self.menu_tx.try_send(input);
        }
        self.start_rune_prices(cx);
        if self.settings.stash_ninja.enabled {
            self.load_stash(cx);
        }
        self.health.game_restart_failed = restart_failure_after_attachment(
            self.health.game_restart_failed,
            detected_game,
            active_game,
        );
        self.schedule.next_check = now + Duration::from_millis(250);
    }

    fn publish_once_notice(&mut self, notice: OnceNotice) {
        if let Some(message) = notice.build(self.app_state.game, &self.settings) {
            self.windows.notices.push(message);
            self.health.once_notice = Some(notice);
        } else {
            self.health.clear_once_notice(&mut self.windows.notices);
        }
    }

    fn once_notice_enabled(&self, cx: &AsyncApp, notice: OnceNotice) -> bool {
        if notice
            .used_key()
            .is_some_and(|key| self.app_state.notice_seen(key))
        {
            return false;
        }
        match notice {
            OnceNotice::FirstConnect | OnceNotice::SmartKey => true,
            OnceNotice::QuickView => self.zone_layout_hint_enabled(cx),
        }
    }

    fn once_notice_area_ready(&self, cx: &AsyncApp, notice: OnceNotice) -> bool {
        match notice {
            OnceNotice::FirstConnect => true,
            OnceNotice::QuickView => self.zone_layout_hint_area_ready(cx),
            OnceNotice::SmartKey => self.model.read_with(cx, |m, _| m.session.town_confirmed()),
        }
    }

    fn can_show_once_notice(&self) -> bool {
        !self.health.game_elevated && self.attached.as_ref().is_some_and(|a| a.hook.is_some())
    }

    pub(super) fn sync_once_notice(&mut self, cx: &AsyncApp) {
        // 키를 받지 못하는 연결에서는 안내한 단축키도 듣지 않는다.
        if !self.can_show_once_notice() {
            self.health.clear_once_notice(&mut self.windows.notices);
            return;
        }
        self.sync_connected_notice(cx);
    }

    pub(super) fn sync_connected_notice(&mut self, cx: &AsyncApp) {
        if let Some(active) = self.health.once_notice {
            let keep = self.once_notice_enabled(cx, active)
                && (self.windows.notices.delivery(active.key()) == NoticeDelivery::Shown
                    || self.once_notice_area_ready(cx, active));
            if keep {
                return;
            }
            self.health.clear_once_notice(&mut self.windows.notices);
        }
        if !self.health.once_notice_failed
            && let Some(next) = [
                OnceNotice::FirstConnect,
                OnceNotice::QuickView,
                OnceNotice::SmartKey,
            ]
            .into_iter()
            .find(|&notice| {
                !self.app_state.notice_seen(notice.key())
                    && self.once_notice_enabled(cx, notice)
                    && self.once_notice_area_ready(cx, notice)
            })
        {
            self.publish_once_notice(next);
        }
    }

    pub(super) fn record_once_notice(&mut self, cx: &AsyncApp) {
        let Some(active) = self.health.once_notice else {
            return;
        };
        match self.windows.notices.delivery(active.key()) {
            NoticeDelivery::Waiting => {}
            NoticeDelivery::Shown => self.save_notice_key(cx, active.key()),
            NoticeDelivery::Gone => {
                self.health.once_notice = None;
                self.health.once_notice_failed = !self.app_state.notice_seen(active.key());
            }
        }
    }

    fn save_notice_key(&mut self, cx: &AsyncApp, key: &str) {
        if self.app_state.notice_seen(key) {
            return;
        }
        let active_slot = self.model.read_with(cx, |m, _| m.session.active_slot());
        if let Some(generation) = self.app_state.save_notice_seen(
            key,
            active_slot,
            &self.app_file,
            self.saves.queue.borrow().as_ref(),
        ) {
            self.saves.placement_save = Some(generation);
        }
    }

    pub(super) fn note_key_used(&mut self, cx: &AsyncApp, notice: OnceNotice) {
        if !self.app_state.notice_seen(notice.key())
            && let Some(key) = notice.used_key()
        {
            self.save_notice_key(cx, key);
        }
        if self.health.once_notice == Some(notice) {
            self.health.clear_once_notice(&mut self.windows.notices);
        }
    }

    pub(super) fn refresh_once_notice(&mut self) {
        let Some(active) = self.health.once_notice else {
            return;
        };
        match self.windows.notices.delivery(active.key()) {
            NoticeDelivery::Waiting => self.publish_once_notice(active),
            NoticeDelivery::Shown => self.health.clear_once_notice(&mut self.windows.notices),
            NoticeDelivery::Gone => {}
        }
    }

    /// 설정의 로그 경로, 게임 폴더, 붙은 게임의 실행 파일 순으로 게임 로그 경로를 정한다.
    pub(super) fn game_log_path(&self, game: &Game) -> PathBuf {
        let active_game = self.app_state.game;
        paths::log_file(
            &self.settings.paths,
            &game.exe_path,
            active_game,
            |key, _, found| {
                log::warn!(
                    target: LOG_TARGET,
                    "[paths] {key}를 무시합니다 (현재: {}, 설정: {})",
                    active_game.label(),
                    found.label(),
                );
            },
        )
    }

    /// `log_path`를 읽는 스레드와 펌프를 `current`에 붙인다.
    pub(super) fn start_log_reader(
        &self,
        cx: &mut AsyncApp,
        current: &mut Attached,
        log_path: PathBuf,
    ) {
        self.model.update(cx, |model, cx| {
            if current.log_path.as_os_str().is_empty() {
                model.session.attach_log();
            } else {
                model.session.reset_log_status();
            }
            model.debug.last_log_line = None;
            cx.notify();
        });
        let game_started = process::start_time(current.game.pid);
        let (tx, rx) = async_channel::bounded(1024);
        let reader =
            LogReader::spawn_for_game(log_path.clone(), game_started, current.game.pid, tx);
        match reader {
            Ok(reader) => {
                reader.set_paused(self.log_paused(cx));
                current.log = Some(reader);
                current.log_pump = Some(cx.update(|cx| {
                    log_pump(
                        cx,
                        self.model.clone(),
                        current.attachment_id,
                        current.game.pid,
                        rx,
                        self.notices.tx.clone(),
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
        current.log_path = log_path;
    }
}

fn paused_attach_menu_input(guide_enabled: bool, guide_paused: bool) -> Option<MenuInput> {
    (guide_enabled && guide_paused).then_some(MenuInput::CoastEntered)
}

#[cfg(all(test, windows))]
#[gpui::test]
async fn applying_executable_removal_does_not_wait_for_poll(app: &mut gpui::TestAppContext) {
    use super::user_window_tests::{attached, coordinator};
    let mut c = coordinator(app);
    let mut current = attached();
    current.game.exe_path = "C:/Game/Removed.exe".into();
    Arc::make_mut(&mut c.settings)
        .paths
        .game_exe_names
        .push("Removed.exe".into());
    c.attached = Some(current);
    use crate::paste::{PasteRequest, PasteWorker, tests::ChannelChatBackend};
    use std::sync::mpsc;

    // 채팅 전송 뒤의 검색을 대기열에 둔 채 연결 해제가 처음 양보하는 시점까지 진행한다.
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let (worker, results) = PasteWorker::start(
        ChannelChatBackend {
            gates: [(entered_tx, release_rx)].into(),
        },
        0,
    );
    c.worker = Rc::new(worker);
    c.worker.set_target(Some(1));
    c.worker.submit_chat("/hideout".into());
    entered.recv().unwrap();
    c.worker.submit(PasteRequest {
        id: 1,
        text: "test".into(),
    });
    let mut cx = app.to_async();
    {
        let mut applying = std::pin::pin!(c.apply_saved_settings(&mut cx));
        let first =
            std::future::poll_fn(|task| std::task::Poll::Ready(applying.as_mut().poll(task))).await;
        release.send(()).unwrap();
        // 해제를 더 진행하기 전에 이미 취소돼 있어야 한다.
        assert_eq!(
            results.recv_blocking().unwrap(),
            crate::paste::PasteOutcome::Cancelled { id: 1 }
        );
        if first.is_pending() {
            applying.await;
        }
    }
    assert!(c.attached.is_none());
}

#[cfg(all(test, windows))]
#[gpui::test]
async fn removing_a_live_executable_detaches_its_hook(app: &mut gpui::TestAppContext) {
    use super::user_window_tests::{attached, coordinator};

    let window = crate::overlay::TestHwnd::hidden();
    let mut c = coordinator(app);
    let mut cx = app.to_async();
    let mut current = attached();
    current.game.hwnd = window.hwnd();
    current.game.pid = std::process::id();
    current.game.exe_path = "C:/Game/Client.exe".into();
    assert!(game::is_alive(&current.game));
    let (tx, rx) = async_channel::unbounded();
    current.hook_rx = Some(rx);
    c.attached = Some(current);
    c.schedule.next_search = c.schedule.next_check + Duration::from_secs(10);
    Arc::make_mut(&mut c.settings).paths.game_exe_names =
        vec!["Other.exe".into(), "CLIENT.EXE".into()];
    c.poll_attachment(&mut cx, c.schedule.next_check).await;
    assert!(c.attached.is_some() && !tx.is_closed());
    Arc::make_mut(&mut c.settings).paths.game_exe_names.pop();
    c.poll_attachment(&mut cx, c.schedule.next_check).await;
    assert!(c.attached.is_none() && tx.is_closed());
}

#[cfg(test)]
#[test]
fn guide_reappears_after_a_game_window_move_in_the_background() {
    let mut placement = Some(PhysicalRect {
        x: 400,
        y: 600,
        width: 440,
        height: 200,
    });
    let mut watch = GuideFadeWatch::default();
    let timeout = Duration::from_secs(1);
    let start = Instant::now();
    let moved = start + timeout;
    watch.fade.update(start, Some(timeout), false, false);
    assert!(!watch.fade.update(moved, Some(timeout), false, false).0);

    reset_guide_placement(&mut placement, &mut watch);
    // 백그라운드에서는 가이드의 실측 위치가 없을 때만 자동 숨김을 보류한다.
    watch
        .fade
        .update(moved, Some(timeout), placement.is_none(), false);
    let returned = moved + Duration::from_secs(2);
    assert_eq!(
        watch.fade.update(returned, Some(timeout), false, false),
        (true, Some(returned + timeout))
    );
}

#[cfg(test)]
#[test]
fn paused_attach_requests_picker_only_for_enabled_paused_guide() {
    assert!(matches!(
        paused_attach_menu_input(true, true),
        Some(MenuInput::CoastEntered)
    ));
    assert!(paused_attach_menu_input(true, false).is_none());
    assert!(paused_attach_menu_input(false, true).is_none());
    assert!(paused_attach_menu_input(false, false).is_none());
}

#[cfg(test)]
#[test]
fn retrying_a_deferred_switch_does_not_replace_the_same_game_file() {
    let home = tempfile::tempdir().unwrap();
    let path = AppDirs::last_game_path(home.path());
    let original = home.path().join("first-detection");
    remember_game(&path, GameKind::Poe2);
    std::fs::hard_link(&path, &original).unwrap();
    remember_game(&path, GameKind::Poe2);
    // 원자 교체가 없었다면 두 이름은 여전히 같은 파일을 가리킨다.
    std::fs::write(&original, b"probe").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"probe");
    remember_game(&path, GameKind::Poe1);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        GameKind::Poe1.token()
    );
    assert_eq!(std::fs::read(&original).unwrap(), b"probe");
}

#[cfg(test)]
#[test]
fn game_switch_keeps_the_received_input_and_earlier_messages_before_restart() {
    use crate::ui::settings_window::{ApplyResult, SettingsEvent};
    let (tx, rx) = async_channel::unbounded();
    let mut inbox = Inbox::new(rx);
    inbox
        .ready
        .push_back(MenuInput::Settings(7, SettingsEvent::Close));
    tx.try_send(MenuInput::Apply(ApplyResult::Applied)).unwrap();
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

#[cfg(test)]
#[test]
fn game_switch_restart_notice_omits_the_os_error() {
    let sentinel = "private-restart-error";
    let notice = game_switch_failed(io::Error::other(sentinel));
    assert_eq!(
        notice,
        UiNotice::new(
            "restart",
            "게임을 전환하려 했지만 앱을 재시작하지 못했습니다",
            NoticeLevel::Error,
        )
    );
    assert!(!notice.text.contains(sentinel));
}

#[cfg(test)]
#[test]
fn first_connect_notice_names_the_game_and_the_quick_menu_key() {
    let default = first_connect_notice(GameKind::Poe2, None);
    assert_eq!(default.text, "PoE2에 연결했습니다");
    assert_eq!(default.detail_key_len, "ESC".len());
    assert_eq!(
        default.detail.as_deref(),
        Some("ESC를 길게 누르면 퀵메뉴가 열립니다")
    );
    assert_eq!(default.level, NoticeLevel::Success);
    assert!(default.top_center);

    for (key, detail) in [
        ("F2", "F2를 누르면 퀵메뉴가 열립니다"),
        ("Ctrl+F1", "Ctrl+F1을 누르면 퀵메뉴가 열립니다"),
    ] {
        let key = Hotkey::parse(key).unwrap();
        let notice = first_connect_notice(GameKind::Poe1, Some(&key));
        assert_eq!(notice.text, "PoE1에 연결했습니다");
        assert_eq!(notice.detail_key_len, key.label().len());
        assert_eq!(notice.detail.as_deref(), Some(detail));
    }
}

#[cfg(test)]
#[test]
fn detach_drops_unseen_elevation_warning_but_keeps_other_notices() {
    let mut health = super::AttachmentHealth::default();
    let mut notices = crate::ui::toast::NoticeWindows::default();
    health.set_game_elevated(true, &mut notices);
    notices
        .queue_mut()
        .push(UiNotice::new("other", "다른 알림", NoticeLevel::Info), None);
    assert_eq!(notices.delivery(ELEVATION_NOTICE), NoticeDelivery::Waiting);

    health.reset_detached(&mut notices);
    assert!(!health.game_elevated);
    assert_eq!(notices.delivery(ELEVATION_NOTICE), NoticeDelivery::Gone);

    // 이전 게임의 붙여넣기 결과가 연결 해제 뒤 도착할 수도 있다.
    notices
        .queue_mut()
        .push(crate::paste::PasteOutcome::elevation_notice(), None);
    assert_eq!(notices.delivery(ELEVATION_NOTICE), NoticeDelivery::Waiting);
    health.set_game_elevated(false, &mut notices);
    assert_eq!(notices.delivery(ELEVATION_NOTICE), NoticeDelivery::Gone);
    assert_eq!(notices.delivery("other"), NoticeDelivery::Waiting);
}

#[cfg(all(test, windows))]
mod once_tests {
    use super::super::{hold_view::LayoutZones, user_window_tests::coordinator};
    use super::*;
    use crate::{app::tests::reconnect_session, save_queue::SaveQueue};
    use OnceNotice::*;
    use exile_core::{
        input::ActionPhase,
        log::LogEvent,
        state::{SlotState, load_or_default},
    };
    use gpui::TestAppContext;

    #[test]
    fn key_hints_show_the_current_binding_without_actions() {
        let mut custom = Settings::default();
        custom.hotkeys.guide_hint = Some(Hotkey::parse("Ctrl+Tab").unwrap());
        custom.hotkeys.omni = Hotkey::parse("Alt+F2").unwrap();
        for (settings, quick, smart) in [
            (Settings::default(), "Tab", "CapsLock"),
            (custom, "Ctrl+Tab", "Alt+F2"),
        ] {
            for (kind, key, title, detail) in [
                (
                    QuickView,
                    quick,
                    "퀵뷰로 지역 배치도를 볼 수 있습니다",
                    "키를 누르고 있는 동안 열립니다",
                ),
                (
                    SmartKey,
                    smart,
                    "스마트키로 아이템 정보를 볼 수 있습니다",
                    "키를 아이템 위에서 누르세요",
                ),
            ] {
                let notice = kind.build(GameKind::Poe1, &settings).unwrap();
                assert_eq!(notice.text, title);
                assert_eq!(notice.detail.unwrap(), format!("{key} {detail}"));
                assert_eq!(notice.detail_key_len, key.len());
                assert_eq!(notice.level, NoticeLevel::Info);
                assert!(notice.top_center && notice.actions.is_empty());
            }
        }
    }

    fn enter(c: &mut Coordinator, cx: &mut AsyncApp, area: &str) {
        c.model.update(cx, |m, _| {
            m.session.apply_log(
                &LogEvent::AreaGenerated {
                    area: area.into(),
                    level: 2,
                    seed: None,
                },
                0,
            )
        });
    }

    fn show(c: &mut Coordinator, cx: &AsyncApp, kind: OnceNotice) {
        let queue = c.windows.notices.queue_mut();
        let id = queue.find(kind.key()).unwrap();
        queue.first_shown(id, Instant::now());
        c.record_once_notice(cx);
        assert!(c.app_state.notice_seen(kind.key()));
    }

    fn load_layout(c: &mut Coordinator, app: &TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("1_1_2 1.jpg"), []).unwrap();
        c.layout_zones = LayoutZones::load(&app.to_async(), dir.path().into());
        app.run_until_parked();
    }

    fn skip_first_connect(c: &mut Coordinator) {
        c.app_state
            .saved
            .value
            .dismissed_notices
            .push(FIRST_CONNECT_NOTICE.into());
    }

    #[gpui::test]
    fn hints_require_a_live_location_and_loaded_layout(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        skip_first_connect(&mut c);
        load_layout(&mut c, app);
        for area in ["1_1_town", "1_1_2"] {
            let mut slot = SlotState::default();
            slot.progress.last_area = Some(area.into());
            c.model
                .update(&mut cx, |m, _| m.session = reconnect_session(slot));
            c.sync_connected_notice(&cx);
            assert!(c.windows.notices.queue_mut().keys().is_empty());
        }
        enter(&mut c, &mut cx, "1_1_2");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("1_1_2 1.jpg"), []).unwrap();
        c.layout_zones = LayoutZones::load(&cx, dir.path().into());
        c.sync_connected_notice(&cx);
        assert_eq!(
            c.windows.notices.delivery(QuickView.key()),
            NoticeDelivery::Gone
        );
        app.run_until_parked();
        c.sync_connected_notice(&cx);
        assert_eq!(
            c.windows.notices.delivery(QuickView.key()),
            NoticeDelivery::Waiting
        );
        enter(&mut c, &mut cx, "1_1_9a");
        c.sync_connected_notice(&cx);
        c.record_once_notice(&cx);
        assert!(c.windows.notices.queue_mut().keys().is_empty());
        assert!(!c.app_state.notice_seen(QuickView.key()));
    }

    #[gpui::test]
    fn quick_view_withdraws_when_unavailable(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        skip_first_connect(&mut c);
        load_layout(&mut c, app);
        enter(&mut c, &mut cx, "1_1_2");
        let original = c.settings.clone();
        for disable in [
            (|s: &mut Settings| s.guide.enabled = false) as fn(&mut Settings),
            |s| s.hold_view.zone_layout = false,
            |s| s.hotkeys.guide_hint = None,
        ] {
            c.sync_connected_notice(&cx);
            assert_eq!(
                c.windows.notices.delivery(QuickView.key()),
                NoticeDelivery::Waiting
            );
            disable(Arc::make_mut(&mut c.settings));
            c.sync_connected_notice(&cx);
            c.record_once_notice(&cx);
            assert_eq!(
                c.windows.notices.delivery(QuickView.key()),
                NoticeDelivery::Gone
            );
            assert!(!c.app_state.notice_seen(QuickView.key()));
            c.settings = original.clone();
        }
        for enabled in [false, true] {
            c.settings_store.update(&mut cx, |store, cx| {
                let mut live = store.live().clone();
                live.guide.zone_layouts = enabled;
                store.apply_live(live, cx);
            });
            c.sync_connected_notice(&cx);
            assert_eq!(
                c.windows
                    .notices
                    .queue_mut()
                    .find(QuickView.key())
                    .is_some(),
                enabled
            );
        }
        c.model.update(&mut cx, |m, _| m.session.pause_guide());
        c.sync_connected_notice(&cx);
        assert!(c.windows.notices.queue_mut().keys().is_empty());
    }

    #[gpui::test]
    fn first_connect_blocks_both_hints_until_expiry(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        load_layout(&mut c, app);
        enter(&mut c, &mut cx, "1_1_town");
        c.sync_connected_notice(&cx);
        assert_eq!(c.windows.notices.queue_mut().keys(), [FIRST_CONNECT_NOTICE]);
        c.record_once_notice(&cx);
        assert!(!c.app_state.notice_seen(FIRST_CONNECT_NOTICE));
        show(&mut c, &cx, FirstConnect);
        for area in ["1_1_2", "1_1_town"] {
            enter(&mut c, &mut cx, area);
            c.sync_connected_notice(&cx);
            assert_eq!(c.windows.notices.queue_mut().keys(), [FIRST_CONNECT_NOTICE]);
        }
        c.windows
            .notices
            .queue_mut()
            .expire(Instant::now() + Duration::from_secs(10));
        c.record_once_notice(&cx);
        c.sync_connected_notice(&cx);
        assert_eq!(c.windows.notices.queue_mut().keys(), ["smart-key"]);
        enter(&mut c, &mut cx, "1_1_9a");
        c.sync_connected_notice(&cx);
        assert!(c.windows.notices.queue_mut().keys().is_empty());
        assert!(!c.app_state.notice_seen(SmartKey.key()));
    }

    #[gpui::test]
    fn area_change_keeps_a_shown_hint_but_disabling_withdraws_it(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        skip_first_connect(&mut c);
        load_layout(&mut c, app);
        enter(&mut c, &mut cx, "1_1_2");
        c.sync_connected_notice(&cx);
        show(&mut c, &cx, QuickView);
        enter(&mut c, &mut cx, "1_1_9a");
        c.sync_connected_notice(&cx);
        assert_eq!(c.windows.notices.queue_mut().keys(), [QuickView.key()]);
        c.model.update(&mut cx, |m, _| m.session.pause_guide());
        c.sync_connected_notice(&cx);
        assert!(c.windows.notices.queue_mut().keys().is_empty());
    }

    #[gpui::test]
    fn log_gaps_withdraw_hints_until_a_fresh_area(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        skip_first_connect(&mut c);
        load_layout(&mut c, app);
        for area in ["1_1_2", "1_1_town"] {
            enter(&mut c, &mut cx, area);
            c.sync_connected_notice(&cx);
            assert_eq!(c.windows.notices.queue_mut().keys().len(), 1);
            for _ in 0..2 {
                c.model.update(&mut cx, |m, _| {
                    m.session.toggle_log_pause(Instant::now(), None)
                });
                c.sync_connected_notice(&cx);
                assert!(c.windows.notices.queue_mut().keys().is_empty());
            }
        }
    }

    #[gpui::test]
    fn failed_open_waits_for_reconnect_and_initial_town(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        skip_first_connect(&mut c);
        c.model.update(&mut cx, |m, _| {
            m.session = reconnect_session(SlotState::default());
            m.session.attach_log();
            m.session.restore_guide_area(&"1_1_town".into());
        });
        c.sync_connected_notice(&cx);
        assert_eq!(c.windows.notices.queue_mut().keys(), ["smart-key"]);
        c.windows.notices.remove(SmartKey.key());
        c.record_once_notice(&cx);
        c.sync_connected_notice(&cx);
        assert!(c.windows.notices.queue_mut().keys().is_empty());
        assert!(!c.app_state.notice_seen(SmartKey.key()));
        c.health.reset_detached(&mut c.windows.notices);
        c.sync_connected_notice(&cx);
        assert_eq!(c.windows.notices.queue_mut().keys(), ["smart-key"]);
        assert!(!c.can_show_once_notice());
        c.attached = Some(super::super::user_window_tests::attached());
        assert!(!c.can_show_once_notice());
        c.health.game_elevated = true;
        assert!(!c.can_show_once_notice());
        c.sync_once_notice(&cx);
        assert!(c.windows.notices.queue_mut().keys().is_empty());
    }

    #[gpui::test]
    fn reconnecting_in_town_restores_smart_key_hint_until_log_breaks(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        skip_first_connect(&mut c);
        enter(&mut c, &mut cx, "1_1_town");
        c.model.update(&mut cx, |m, _| {
            m.session.attach_log();
            m.session.restore_guide_area(&"1_1_town".into());
        });
        c.sync_connected_notice(&cx);
        assert_eq!(c.windows.notices.queue_mut().keys(), [SmartKey.key()]);
        c.model.update(&mut cx, |m, _| {
            m.session.apply_log_status(LogStatus::Stale {
                path: "Client.txt".into(),
            });
        });
        c.sync_connected_notice(&cx);
        assert!(c.windows.notices.queue_mut().keys().is_empty());
    }

    #[gpui::test]
    async fn changed_key_replaces_waiting_hint_and_retires_shown_hint(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        skip_first_connect(&mut c);
        enter(&mut c, &mut cx, "1_1_town");
        c.sync_connected_notice(&cx);
        let change_key = |c: &mut Coordinator, cx: &mut AsyncApp, key: &str| {
            let mut settings = c.settings.as_ref().clone();
            settings.hotkeys.omni = Hotkey::parse(key).unwrap();
            c.settings_store.update(cx, |store, _| {
                *store = crate::ui::settings_window::SettingsStore::new(
                    settings,
                    c.dirs.settings_file.clone(),
                    c.dirs.search_strings_file.clone(),
                    |_| unreachable!(),
                );
            });
        };
        change_key(&mut c, &mut cx, "Ctrl+F1");
        c.apply_saved_settings(&mut cx).await;
        let queue = c.windows.notices.queue_mut();
        let hint = queue.get(queue.find(SmartKey.key()).unwrap()).unwrap();
        assert!(hint.detail.as_ref().unwrap().starts_with("Ctrl+F1 "));
        show(&mut c, &cx, SmartKey);
        change_key(&mut c, &mut cx, "F2");
        c.apply_saved_settings(&mut cx).await;
        c.sync_connected_notice(&cx);
        assert!(c.windows.notices.queue_mut().keys().is_empty());
    }

    #[gpui::test]
    async fn only_a_long_hold_suppresses_quick_view_across_restarts(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        skip_first_connect(&mut c);
        let dir = tempfile::tempdir().unwrap();
        c.app_file = dir.path().join("app.json");
        let (tx, _rx) = async_channel::unbounded();
        c.saves.queue.replace(Some(SaveQueue::start(tx)));
        load_layout(&mut c, app);
        enter(&mut c, &mut cx, "1_1_2");
        c.hold_view_key(&mut cx, ActionPhase::Short, 1).await;
        c.sync_connected_notice(&cx);
        assert_eq!(c.windows.notices.queue_mut().keys(), ["quick-view-key"]);
        c.hold_view_key(&mut cx, ActionPhase::Long, 1).await;
        assert!(c.windows.notices.queue_mut().keys().is_empty());
        c.saves.queue.take().unwrap().shutdown();
        c.app_state.saved = load_or_default(&c.app_file);
        skip_first_connect(&mut c);
        assert!(c.app_state.notice_seen("quick-view-key-used"));
        assert!(!c.app_state.notice_seen("quick-view-key"));
        c.sync_connected_notice(&cx);
        assert!(c.windows.notices.queue_mut().keys().is_empty());
    }
}

#[cfg(test)]
#[test]
fn first_connect_notice_is_remembered_across_restarts() {
    use crate::{app::RuntimeAppState, save_queue::SaveQueue};
    use exile_core::state::{AppState, load_or_default};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.json");
    let start = || RuntimeAppState {
        game: GameKind::Poe1,
        saved: load_or_default::<AppState>(&path),
        guide_fade: GuideFadeWatch::default(),
        debug_open: false,
    };
    let mut state = start();
    assert!(!state.notice_seen(FIRST_CONNECT_NOTICE));
    let (done, _done_rx) = async_channel::unbounded();
    let queue = SaveQueue::start(done);
    let mut save = || state.save_notice_seen(FIRST_CONNECT_NOTICE, 1, &path, Some(&queue));
    assert!(save().is_some());
    assert!(save().is_none());
    queue.shutdown();
    assert!(start().notice_seen(FIRST_CONNECT_NOTICE));
}

#[cfg(test)]
#[test]
fn attaching_to_the_original_game_clears_a_failed_game_switch() {
    use crate::tray::{TrayFacts, TrayStatus};

    let active = GameKind::Poe1;
    let failed = true;
    assert_eq!(
        TrayFacts {
            restart_failed: failed,
            ..Default::default()
        }
        .status(&LogStatus::Healthy),
        TrayStatus::RestartFailed
    );
    assert!(restart_failure_after_attachment(failed, None, active));
    assert!(restart_failure_after_attachment(
        failed,
        Some(GameKind::Poe2),
        active
    ));
    let recovered = restart_failure_after_attachment(failed, Some(active), active);
    for (elevated, hook_ok, log_ok, expected) in [
        (false, true, true, TrayStatus::Connected),
        (true, true, true, TrayStatus::Elevated),
        (false, false, true, TrayStatus::HookFailed),
        (false, true, false, TrayStatus::LogUnreadable),
    ] {
        assert_eq!(
            TrayFacts {
                attached: true,
                restart_failed: recovered,
                elevated,
                hook_ok,
                ..Default::default()
            }
            .status(&if log_ok {
                LogStatus::Healthy
            } else {
                LogStatus::Unreadable {
                    path: Default::default(),
                    kind: std::io::ErrorKind::PermissionDenied,
                    reason: String::new(),
                }
            }),
            expected
        );
    }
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

#[cfg(test)]
#[test]
fn exclusive_fullscreen_notice_fires_once_per_switch() {
    let mut shown = false;
    assert_eq!(exclusive_fullscreen_notice(&mut shown, false), None);
    let notice = exclusive_fullscreen_notice(&mut shown, true).expect("exclusive");
    assert_eq!(notice.level, NoticeLevel::Error);
    assert_eq!(exclusive_fullscreen_notice(&mut shown, true), None);
    assert_eq!(exclusive_fullscreen_notice(&mut shown, false), None);
    assert!(!shown);
    assert!(exclusive_fullscreen_notice(&mut shown, true).is_some());
}

#[cfg(test)]
#[test]
fn hotkey_failure_names_the_conflict_without_debug_output() {
    let mut settings = Settings::default();
    settings.hotkeys.universal = Some(settings.hotkeys.omni);
    let failure = game_key_tables(&settings, GameKeys::default())
        .err()
        .unwrap();
    let text = failure.text;
    assert!(
        text.contains(exile_core::names::UNIVERSAL_REGEX) && !text.contains("Conflict"),
        "{text}"
    );
}

#[cfg(test)]
#[test]
fn a_poe2_shortcut_on_a_tree_key_does_not_stop_the_poe1_hook() {
    let mut settings = Settings::default();
    settings.hotkeys.omni = exile_core::settings::Hotkey::parse("4").unwrap();
    assert!(game_key_tables(&settings, GameKeys::default()).is_ok());
}

#[cfg(test)]
#[test]
fn a_clashing_game_key_is_dropped_alone() {
    use exile_core::input::{ActionKey, Mode};
    use exile_core::settings::Hotkey;

    let index = |text| {
        exile_platform::keys::resolve(&Hotkey::parse(text).unwrap())
            .unwrap()
            .index()
    };
    let action = |tables: &[Bindings; 3], mode: Mode, text| {
        tables[mode as usize]
            .get(index(text), 0)
            .map(|binding| binding.action)
    };
    let key = |text| Some(Hotkey::parse(text).unwrap());
    let mut settings = Settings::default();

    // PoE1 트리 도식의 고정 Q와 겹치는 트리 키만 빠지고 포털 B는 남는다.
    let tables = game_key_tables(
        &settings,
        GameKeys {
            portal: key("B"),
            passive_tree: key("Q"),
        },
    )
    .unwrap();
    assert_eq!(
        action(&tables, Mode::Default, "B"),
        Some(ActionKey::PortalReminder)
    );
    assert_eq!(action(&tables, Mode::Tree, "P"), Some(ActionKey::TreeClose));
    assert_eq!(action(&tables, Mode::Tree, "Q"), Some(ActionKey::TreePrev));

    // Omni의 CapsLock과 겹치는 포털 키만 빠지고 게임 트리 키 O는 남는다.
    let tables = game_key_tables(
        &settings,
        GameKeys {
            portal: key("CapsLock"),
            passive_tree: key("O"),
        },
    )
    .unwrap();
    assert_eq!(
        action(&tables, Mode::Default, "CapsLock"),
        Some(ActionKey::Omni)
    );
    assert_eq!(action(&tables, Mode::Tree, "O"), Some(ActionKey::TreeClose));
    assert_eq!(action(&tables, Mode::Tree, "P"), None);

    // 둘 다 겹치면 앱 설정만 쓴다.
    settings.hotkeys.toggle_notepad = key("B");
    let tables = game_key_tables(
        &settings,
        GameKeys {
            portal: key("B"),
            passive_tree: key("Q"),
        },
    )
    .unwrap();
    assert_eq!(
        action(&tables, Mode::Default, "B"),
        Some(ActionKey::ToggleNotepad)
    );
    assert_eq!(action(&tables, Mode::Tree, "P"), Some(ActionKey::TreeClose));
}
