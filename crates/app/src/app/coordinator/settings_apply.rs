use std::{path::PathBuf, sync::Arc};

use exile_core::{
    Diagnostic,
    game::Game,
    game_config::GameKeys,
    guide::{
        Guide,
        sources::{SourceDirs, load_guide, read_copies},
    },
    settings::Settings,
};
use gpui::AsyncApp;

use super::{
    Coordinator, CopyPump, LOG_TARGET, LogCutoff, attachment::game_key_tables, sync_guide_switches,
};
use crate::{
    app::{
        MenuInput,
        pumps::{CopyNoticeInput, GUIDE_RESET_NOTICE, sample_campaign_timer},
    },
    session::{NoticeLevel, Session, UiNotice},
    startup_messages::GUIDE_STARTUP_NOTICE,
    watch::diagnostics_text,
};

/// 슬롯을 고르지 않아 멈춘 채 켜진 가이드는 선택 창을 연다. 연결 전이면 연결할 때 연다.
fn enabled_guide_menu_input(attached: bool, session: &mut Session) -> Option<MenuInput> {
    (attached && session.take_slot_select_request()).then_some(MenuInput::CoastEntered)
}

fn hotkey_conflict_resolved(
    previous: &Settings,
    current: &Settings,
    keys: GameKeys,
) -> Result<bool, UiNotice> {
    game_key_tables(current, keys)?;
    Ok(game_key_tables(previous, keys).is_err())
}

impl Coordinator {
    /// 재시작 없이 저장한 설정을 실행 중인 앱에 반영한다.
    /// 재시작이 필요한 값은 [`exile_core::settings::Settings::needs_restart`]가 걸러 이 경로로 오지 않는다.
    pub(super) async fn apply_saved_settings(&mut self, cx: &mut AsyncApp) {
        let next = self
            .settings_store
            .read_with(cx, |store, _| store.running().clone());
        if next == self.settings {
            return;
        }
        let previous = std::mem::replace(&mut self.settings, next);
        debug_assert!(!previous.needs_restart(&self.settings));
        log::info!(target: LOG_TARGET, "저장한 설정을 재시작 없이 적용합니다");

        if previous.paths.game_exe_names != self.settings.paths.game_exe_names
            && self.attached.as_ref().is_some_and(|current| {
                !exile_platform::game::exe_name_matches(
                    &current.game.exe_path,
                    &self.settings.paths.game_exe_names,
                )
            })
        {
            self.detach_game(cx).await;
        }

        // 가이드를 켜지 못하면 실행 중인 값을 되돌리므로 단축키 표보다 먼저 처리한다.
        self.apply_guide_switch(cx, previous.guide.enabled).await;
        // 기능 켜기·끄기도 단축키 표에 들어가므로 표는 항상 다시 만든다.
        if let Some(attached) = &self.attached
            && attached.hook.is_none()
            && !self.health.game_elevated
            && !self.health.hook_reconnect_blocked
        {
            match hotkey_conflict_resolved(&previous, &self.settings, attached.game_keys) {
                Ok(true) => {
                    self.windows.notices.remove("hook");
                    self.windows.notices.remove("bindings");
                    self.detach_game(cx).await;
                }
                Ok(false) => {}
                Err(notice) => self.windows.notices.push(notice),
            }
        } else {
            self.apply_hotkeys(cx);
        }
        if previous.hotkeys.menu_widget != self.settings.hotkeys.menu_widget {
            self.refresh_first_connect_notice();
        }
        if previous.paths != self.settings.paths {
            self.apply_log_path(cx).await;
        }
        self.apply_map_tracker_settings(cx, &previous.map_tracker);
        if previous.map_events != self.settings.map_events {
            self.drop_disabled_map_event_notices();
        }
        // 두 시세 창이 닫혀 있어도 수동 리그를 거치면 자동 조회 대기를 끝낸다.
        let game = self.app_state.game;
        let league = self.settings.prices.league(game);
        if previous.prices.league(game) != league {
            self.prices.cancel_other_leagues(league);
        }
        self.apply_rune_ninja(cx, &previous);
        self.apply_stash_ninja(cx, &previous).await;
        self.worker
            .set_paste_delay_ms(self.settings.timing.paste_delay_ms);
        // 다른 설정만 바꿨으면 단축키나 트레이로 바꾼 표시 상태를 그대로 둔다.
        let panel = self.settings.debug.panel;
        if panel != previous.debug.panel && panel != self.app_state.debug_open {
            let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
            self.app_state.toggle_debug(hook);
        }
        let settings = &self.settings;
        self.model.update(cx, |model, cx| {
            model.session.apply_settings(settings);
            model.force_redraw = settings.debug.force_redraw;
            cx.notify();
        });

        if !self.settings.map_info.enabled {
            self.overlays.close_map_info(cx);
        }
        if !self.settings.cheatsheets.enabled {
            self.overlays.cheatsheet.cancel_queued();
            self.close_cheatsheet(cx);
        }
        if !self.settings.anoints.enabled {
            self.overlays.anoints.cancel_queued();
            self.close_anoints(cx);
        }
        if previous.qol != self.settings.qol {
            self.apply_qol_settings(cx);
        }
    }

    /// 로그 경로·게임 폴더·실행 파일 이름을 바꿔 읽을 로그가 달라졌으면 새로 읽는다.
    async fn apply_log_path(&mut self, cx: &mut AsyncApp) {
        let Some(mut current) = self.attached.take() else {
            return;
        };
        let path = self.game_log_path(&current.game);
        if path == current.log_path {
            self.attached = Some(current);
            return;
        }
        log::info!(target: LOG_TARGET, "설정한 게임 로그를 새로 읽습니다");
        let old = current.log.take();
        if let Some(old) = &old {
            old.request_stop();
        }
        // 펌프를 버려 이전 파일에서 받아 둔 메시지를 처리하지 않고, 이미 넘긴 메시지도 걷어 낸다.
        // 같은 게임 연결이라 연결 ID로는 이전 파일의 메시지를 가를 수 없다.
        drop(current.log_pump.take());
        self.inbox.discard_log();
        self.lab.reset_location();
        self.reset_map_events();
        let enabled = self.settings.map_tracker.enabled;
        cx.update(|cx| self.map.suspend_for_new_log(cx, enabled, &LogCutoff::now()));
        self.start_log_reader(cx, &mut current, path);
        self.attached = Some(current);
        if let Some(old) = old {
            let joined = cx
                .background_executor()
                .spawn(async move { old.join() })
                .await;
            if joined.is_err() {
                log::error!(target: LOG_TARGET, "로그 스레드 패닉");
            }
        }
    }

    /// 가이드를 끄면 바로 멈춘다. 켜기는 가이드 파일을 새로 읽어 모든 슬롯에 보일 단계가 있을 때만 확정한다.
    async fn apply_guide_switch(&mut self, cx: &mut AsyncApp, was_enabled: bool) {
        if self.settings.guide.enabled == was_enabled {
            return;
        }
        if !self.settings.guide.enabled {
            self.model.update(cx, |model, cx| {
                sample_campaign_timer(model, model.debug.game_foreground);
                model.session.disable_guide();
                // 가이드가 꺼지면 단축키로 닫을 수 없고, 열려 있으면 Omni 검색을 막는다.
                self.slots.borrow_mut().close(&mut model.session);
                cx.notify();
            });
            self.windows.notices.reconcile_copies(Vec::new(), None);
            return;
        }
        let guide_dir = (!self.settings.paths.guide_dir.is_empty())
            .then(|| PathBuf::from(&self.settings.paths.guide_dir));
        let user_dir = self.dirs.user_guide.clone();
        let copies_file = self.dirs.guide_copies_file.clone();
        let pack = self
            .model
            .read_with(cx, |model, _| Arc::clone(model.session.pack()));
        let loaded = cx
            .background_executor()
            .spawn(async move {
                let dirs = SourceDirs {
                    guide_dir: guide_dir.as_deref(),
                    user_dir: &user_dir,
                    pack_dir: &pack.dir,
                };
                let _lock = read_copies(&copies_file).map_err(crate::watch::guide_lock_error)?;
                load_guide(&dirs, &pack)
            })
            .await;
        if !self.try_enable_guide(cx, loaded) {
            Arc::make_mut(&mut self.settings).guide.enabled = false;
        }
    }

    /// 적용한 설정은 가이드를 켜라는데 아직 켜지 못했는지. 가이드 파일이 바뀌면 다시 시도한다.
    pub(super) fn guide_enable_waiting(&self, cx: &AsyncApp) -> bool {
        !self.settings.guide.enabled
            && self
                .settings_store
                .read_with(cx, |store, _| store.running().guide.enabled)
    }

    /// 새로 읽은 가이드로 켜 본다. 켰으면 `true`. 못 켜면 까닭을 알리고 꺼진 채로 둔다.
    pub(super) fn try_enable_guide(
        &mut self,
        cx: &mut AsyncApp,
        loaded: Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>,
    ) -> bool {
        let live = self
            .settings_store
            .read_with(cx, |store, _| store.live().guide.clone());
        let enabled = self.model.update(cx, |model, cx| {
            let enabled = match loaded {
                Ok((guide, warnings)) => {
                    for warning in &warnings {
                        log::warn!("{}", diagnostics_text(std::slice::from_ref(warning)));
                    }
                    model
                        .session
                        .enable_guide(guide)
                        .map_err(|notice| notice.text)
                }
                Err(diagnostics) => Err(diagnostics_text(&diagnostics)),
            };
            if enabled.is_ok() {
                sync_guide_switches(model, &live);
            }
            cx.notify();
            enabled
        });
        match enabled {
            Ok(()) => {
                if !self.settings.guide.enabled {
                    Arc::make_mut(&mut self.settings).guide.enabled = true;
                }
                // 시작할 때 띄운 가이드 오류 알림과 되돌리기 재시도 알림은 이제 맞지 않으므로 걷는다.
                self.windows.notices.remove(GUIDE_STARTUP_NOTICE);
                self.windows.notices.remove(GUIDE_RESET_NOTICE);
                if let Some(CopyPump { tx, .. }) = &self.copy_pump {
                    let _ = tx.try_send(CopyNoticeInput::Recheck);
                }
                let attached = self.attached.is_some();
                if let Some(input) = self.model.update(cx, |model, _| {
                    enabled_guide_menu_input(attached, &mut model.session)
                }) {
                    let _ = self.menu_tx.try_send(input);
                }
                true
            }
            Err(reason) => {
                self.windows.notices.push(UiNotice::new(
                    "guide-enable",
                    format!("가이드를 켜지 못했습니다. 가이드 파일을 고치면 다시 켭니다\n{reason}"),
                    NoticeLevel::Error,
                ));
                false
            }
        }
    }

    /// 게임 키는 연결하거나 설정 창을 활성화했을 때 읽는다. 앱 설정 저장은 마지막으로 읽은 키를 쓴다.
    pub(super) fn apply_game_keys(&mut self, cx: &mut AsyncApp, game: Game, keys: GameKeys) {
        if game == self.settings.game
            && let Some(attached) = &mut self.attached
            && attached.game_keys != keys
        {
            attached.game_keys = keys;
            self.apply_hotkeys(cx);
        }
    }

    pub(super) fn apply_hotkeys(&mut self, cx: &mut AsyncApp) {
        let Some(attached) = &self.attached else {
            return;
        };
        let Some(hook) = &attached.hook else {
            return;
        };
        match game_key_tables(&self.settings, attached.game_keys) {
            Ok(tables) => {
                hook.set_bindings(tables, &self.settings.timing);
                if let Some(popup) = &self.overlays.acquire {
                    popup.set_hold_keys(&self.settings, cx);
                }
            }
            Err(notice) => self.windows.notices.push(notice),
        }
    }
}

#[cfg(test)]
#[gpui::test]
async fn lab_location_follows_log_path(app: &mut gpui::TestAppContext) {
    let mut c = super::user_window_tests::coordinator(app);
    let dir = tempfile::tempdir().unwrap();
    let mut current = super::user_window_tests::attached();
    current.log_path = c.game_log_path(&current.game);
    c.attached = Some(current);
    c.lab.on_log(&exile_core::log::LogEvent::AreaGenerated {
        area: "Labyrinth".into(),
        level: 33,
        seed: Some(7),
    });
    c.apply_log_path(&mut app.to_async()).await;
    assert_eq!(c.lab.area_seed("Labyrinth"), Some(7));

    let path = dir.path().join("Client.txt");
    Arc::make_mut(&mut c.settings).paths.log_file = path.display().to_string();
    c.apply_log_path(&mut app.to_async()).await;
    let current = c.attached.as_mut().unwrap();
    if let Some(reader) = current.log.take() {
        reader.request_stop();
        reader.join().unwrap();
    }
    assert_eq!(current.log_path, path);
    assert_eq!(c.lab.area_seed("Labyrinth"), None);
}

#[cfg(test)]
#[gpui::test]
async fn resolved_hotkeys_detach_for_hook_retry(app: &mut gpui::TestAppContext) {
    let mut c = super::user_window_tests::coordinator(app);
    let current = super::user_window_tests::attached();
    let hotkeys = &mut Arc::make_mut(&mut c.settings).hotkeys;
    hotkeys.universal = Some(hotkeys.omni);
    let conflict = game_key_tables(&c.settings, current.game_keys)
        .err()
        .unwrap();
    c.windows.notices.push(conflict);
    assert!(current.hook.is_none());
    c.attached = Some(current);

    c.apply_saved_settings(&mut app.to_async()).await;
    assert!(
        c.attached.is_none(),
        "resolved conflict left the hookless game attached"
    );
    assert!(c.windows.notices.queue_mut().find("bindings").is_none());
}

#[cfg(test)]
#[gpui::test]
async fn paste_delay_change_keeps_hookless_game_attached(app: &mut gpui::TestAppContext) {
    let mut c = super::user_window_tests::coordinator(app);
    let current = super::user_window_tests::attached();
    let keys = current.game_keys;
    assert!(current.hook.is_none());
    c.attached = Some(current);
    let saved_delay = c.settings.timing.paste_delay_ms;
    Arc::make_mut(&mut c.settings).timing.paste_delay_ms += 10;
    assert!(game_key_tables(&c.settings, keys).is_ok());

    c.apply_saved_settings(&mut app.to_async()).await;
    assert_eq!(c.settings.timing.paste_delay_ms, saved_delay);
    assert!(game_key_tables(&c.settings, keys).is_ok());
    assert!(c.attached.is_some());
}

#[cfg(test)]
#[gpui::test]
async fn conflicting_saved_hotkeys_prevent_hook_retry(app: &mut gpui::TestAppContext) {
    use gpui::AppContext as _;

    let mut c = super::user_window_tests::coordinator(app);
    c.attached = Some(super::user_window_tests::attached());
    let mut next = c.settings.clone();
    let hotkeys = &mut Arc::make_mut(&mut next).hotkeys;
    hotkeys.universal = Some(hotkeys.omni);
    c.settings_store = app.new(|_| {
        super::SettingsStore::new(
            next,
            c.dirs.settings_file.clone(),
            c.dirs.search_strings_file.clone(),
            |_| unreachable!(),
        )
    });

    c.apply_saved_settings(&mut app.to_async()).await;
    assert!(c.attached.is_some());
    assert!(c.windows.notices.queue_mut().find("bindings").is_some());
}

#[cfg(test)]
#[gpui::test]
async fn hook_retry_respects_elevation_and_reconnect_block(app: &mut gpui::TestAppContext) {
    let mut c = super::user_window_tests::coordinator(app);
    c.attached = Some(super::user_window_tests::attached());
    for (elevated, blocked) in [(true, false), (false, true)] {
        c.health.game_elevated = elevated;
        c.health.hook_reconnect_blocked = blocked;
        let hotkeys = &mut Arc::make_mut(&mut c.settings).hotkeys;
        hotkeys.universal = Some(hotkeys.omni);
        c.apply_saved_settings(&mut app.to_async()).await;
        assert!(
            c.attached.is_some(),
            "elevated={elevated} blocked={blocked}"
        );
    }
}

#[cfg(test)]
#[gpui::test]
async fn guide_enable_requires_the_import_lock(app: &mut gpui::TestAppContext) {
    let mut c = super::user_window_tests::coordinator(app);
    let dir = tempfile::tempdir().unwrap();
    c.dirs = crate::dirs::AppDirs::new(dir.path().into(), Game::Poe1);
    let lock = c.dirs.guide_copies_file.with_added_extension("lock");
    std::fs::create_dir_all(&lock).unwrap();
    std::fs::create_dir_all(&c.dirs.user_guide).unwrap();
    std::fs::write(
        c.dirs.user_guide.join("act-1.toml"),
        include_str!("../../../../core/tests/fixtures/guide/valid/act-1.toml"),
    )
    .unwrap();
    c.model.update(app, |m, _| m.session.disable_guide());
    let mut cx = app.to_async();
    c.apply_guide_switch(&mut cx, false).await;
    assert!(!c.model.read_with(app, |m, _| m.session.guide_enabled()));
    std::fs::remove_dir(lock).unwrap();
    Arc::make_mut(&mut c.settings).guide.enabled = true;
    c.apply_guide_switch(&mut cx, false).await;
    assert!(c.model.read_with(app, |m, _| m.session.guide_enabled()));
}

#[cfg(test)]
#[test]
fn enabling_a_guide_that_waits_for_a_slot_opens_the_picker_once() {
    let mut session = crate::app::tests::empty_session();
    let (_, guide) = crate::app::tests::app_fixtures();
    session.disable_guide();
    session.enable_guide(guide.clone()).unwrap();
    assert!(enabled_guide_menu_input(true, &mut session).is_none());

    session.pause_guide();
    session.disable_guide();
    session.enable_guide(guide).unwrap();
    assert!(enabled_guide_menu_input(false, &mut session).is_none());
    assert!(matches!(
        enabled_guide_menu_input(true, &mut session),
        Some(MenuInput::CoastEntered)
    ));
    assert!(enabled_guide_menu_input(true, &mut session).is_none());
}
