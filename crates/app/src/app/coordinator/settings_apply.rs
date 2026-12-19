use std::{path::PathBuf, sync::Arc};

use exile_core::{
    Diagnostic,
    game::Game,
    game_config::GameKeys,
    guide::{
        Guide,
        sources::{SourceDirs, load_guide},
    },
    map_tracker::LeagueMechanic,
    settings::Settings,
};
use gpui::AsyncApp;

use super::{
    Coordinator, CopyPump, LOG_TARGET, MapHistoryLoad,
    attachment::{game_key_tables, read_game_keys},
    sync_guide_switches,
};
use crate::{
    app::{
        MenuInput,
        pumps::{CopyNoticeInput, GUIDE_RESET_NOTICE, sample_campaign_timer},
    },
    session::{NoticeLevel, UiNotice},
    startup_messages::GUIDE_STARTUP_NOTICE,
    watch::diagnostics_text,
};

impl Coordinator {
    /// 재시작 없이 저장한 설정을 실행 중인 앱에 반영한다.
    /// 재시작이 필요한 값은 [`exile_core::settings::Settings::needs_restart`]가 걸러 이 경로로 오지 않는다.
    pub(super) async fn apply_saved_settings(&mut self, cx: &mut AsyncApp) {
        let next = self
            .settings_wiring
            .settings
            .read_with(cx, |store, _| store.running().clone());
        if next == self.settings {
            return;
        }
        let previous = std::mem::replace(&mut self.settings, next);
        debug_assert!(!previous.needs_restart(&self.settings));
        log::info!(target: LOG_TARGET, "저장한 설정을 재시작 없이 적용합니다");

        // 가이드를 켜지 못하면 실행 중인 값을 되돌리므로 단축키 표보다 먼저 처리한다.
        self.apply_guide_switch(cx, previous.guide.enabled).await;
        // 기능 켜기·끄기도 단축키 표에 들어가므로 표는 항상 다시 만든다.
        self.apply_hotkeys(cx).await;
        self.apply_log_path(cx).await;
        self.apply_map_tracker_switch(cx, previous.map_tracker.enabled);
        self.drop_disabled_map_event_notices();
        self.apply_rune_ninja(cx, &previous);
        self.apply_stash_ninja(cx, &previous.stash_ninja);
        self.worker
            .set_paste_delay_ms(self.settings.timing.paste_delay_ms);
        let settings = &self.settings;
        self.model.update(cx, |model, cx| {
            model.session.apply_settings(settings);
            model.force_redraw = settings.debug.force_redraw;
            cx.notify();
        });
        self.menu_state
            .set_map_info_settings(settings.map_info.clone());
        self.menu_state.set_essence_tooltip(
            settings.cheatsheets.enabled && settings.cheatsheets.essence_tooltip,
        );
        self.map
            .tracker
            .set_track_side_areas(settings.map_tracker.track_side_areas);
        self.map.tracker.set_untracked_mechanics(
            settings
                .map_tracker
                .untracked_mechanics
                .iter()
                .filter_map(|id| LeagueMechanic::from_id(id))
                .collect(),
        );

        if !self.settings.cheatsheets.enabled {
            self.overlays.cheatsheet.cancel_queued();
            self.close_cheatsheet(cx);
        }
        if !self.settings.anoints.enabled {
            self.overlays.anoints.cancel_queued();
            self.close_anoints(cx);
        }
        if !self.settings.qol.alarm_enabled {
            self.overlays.alarm.cancel_queued();
            if let Some(alarm) = self.overlays.alarm.take_open() {
                alarm.close(cx);
            }
        }
        if !self.settings.qol.notepad_enabled {
            self.qol.notepad_visible = false;
        }
        if self.cancel_map_tracker_open_for_pause() {
            self.close_map_tracker(cx);
        }
        let has_pinned_tab = self
            .settings_wiring
            .qol
            .read_with(cx, |model, _| model.notes.has_pinned_tab());
        self.sync_tray_overlay_labels();
        self.sync_qol_tray(has_pinned_tab);
        self.sync_map_tracker_view(cx);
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
        let pending: Vec<_> = std::iter::from_fn(|| self.menu_rx.try_recv().ok()).collect();
        for input in pending {
            if !matches!(input, MenuInput::Log { .. } | MenuInput::StartPatch(_)) {
                let _ = self.menu_tx.try_send(input);
            }
        }
        self.reset_map_events();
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
                cx.notify();
            });
            self.windows.notices.reconcile_copies(Vec::new(), None);
            return;
        }
        self.settings.guide.enabled = false;
        let guide_dir = (!self.settings.paths.guide_dir.is_empty())
            .then(|| PathBuf::from(&self.settings.paths.guide_dir));
        let user_dir = self.dirs.user_guide.clone();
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
                load_guide(&dirs, &pack)
            })
            .await;
        self.try_enable_guide(cx, loaded);
    }

    /// 적용한 설정은 가이드를 켜라는데 아직 켜지 못했는지. 가이드 파일이 바뀌면 다시 시도한다.
    pub(super) fn guide_enable_waiting(&self, cx: &AsyncApp) -> bool {
        !self.settings.guide.enabled
            && self
                .settings_wiring
                .settings
                .read_with(cx, |store, _| store.running().guide.enabled)
    }

    /// 새로 읽은 가이드로 켜 본다. 켰으면 `true`. 못 켜면 까닭을 알리고 꺼진 채로 둔다.
    pub(super) fn try_enable_guide(
        &mut self,
        cx: &mut AsyncApp,
        loaded: Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>,
    ) -> bool {
        let live = self
            .settings_wiring
            .settings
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
                self.settings.guide.enabled = true;
                // 시작할 때 띄운 가이드 오류 알림과 되돌리기 재시도 알림은 이제 맞지 않으므로 걷는다.
                self.windows.notices.remove(GUIDE_STARTUP_NOTICE);
                self.windows.notices.remove(GUIDE_RESET_NOTICE);
                if let Some(CopyPump { tx, .. }) = &self.copy_pump {
                    let _ = tx.try_send(CopyNoticeInput::Recheck);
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

    /// 맵 트래커를 끄면 진행 중인 판만 버린다. 끝난 판과 기록 목록은 남아 다시 켜면 이어서 보인다.
    /// 저장한 기록을 아직 못 읽었으면 켤 때 읽는다. 시작 때 읽기에 실패한 뒤 끝낸 판이 있으면
    /// 그 판이 파일에도 있어 두 번 세므로 읽지 않고 알린다.
    fn apply_map_tracker_switch(&mut self, cx: &mut AsyncApp, was_enabled: bool) {
        if self.settings.map_tracker.enabled == was_enabled {
            return;
        }
        if self.settings.map_tracker.enabled {
            if self.map.history.is_some() || self.map.tracker.history_seeded() {
                return;
            }
            if self.map.tracker.can_seed_history() {
                self.map.history = Some(MapHistoryLoad::spawn(
                    cx.background_executor(),
                    self.map.runs_file.clone(),
                ));
            } else {
                self.windows.notices.push(UiNotice::new(
                    "map-history-unread",
                    "저장한 맵 기록을 읽지 못해 이번 실행의 판만 보입니다. 이전 기록은 앱을 재시작하면 보입니다",
                    NoticeLevel::Info,
                ));
            }
            return;
        }
        self.map.tracker.discard_active();
        self.flush_map_runs();
        self.overlays.map_tracker.cancel_queued();
        self.close_map_tracker(cx);
    }

    /// 룬 닌자를 켜거나 리그를 바꾸면 PoE2에 붙어 있을 때 시세를 다시 불러온다. 끄면 진행 중인 인식을 멈춘다.
    fn apply_rune_ninja(&mut self, cx: &mut AsyncApp, previous: &Settings) {
        let next = &self.settings.rune_ninja;
        if !next.enabled {
            if previous.rune_ninja.enabled {
                self.rune_ninja.cancel(cx);
                self.rune_ninja.clear_ocr_cache();
                // 앞서 보낸 디스크·시세 조회 결과가 새 조회를 시작하지 않게 한다.
                self.rune_ninja.request += 1;
                self.rune_ninja.loading = false;
                self.rune_ninja.cache.in_flight = false;
            }
            return;
        }
        if previous.rune_ninja.ocr_language != next.ocr_language {
            self.rune_ninja.reset_scan(cx);
            self.rune_ninja.clear_ocr_cache();
        }
        if (!previous.rune_ninja.enabled || previous.rune_ninja.league != next.league)
            && self.attached.is_some()
            && self.app_state.game == Game::Poe2
        {
            self.load_rune_cache(cx);
        }
    }

    /// 게임에 붙어 있으면 훅의 단축키 표와 시간을 바꾼다. 붙어 있지 않으면 다음 연결 때 새 값으로 만든다.
    pub(super) async fn apply_hotkeys(&mut self, cx: &mut AsyncApp) {
        self.rebuild_hotkeys(cx, None).await;
    }

    /// 설정 창이 읽은 게임 설정 키가 지금 표와 다르면 표를 다시 만든다.
    /// 게임에서 포털·패시브 트리 키를 바꾸면 다시 연결하지 않아도 채팅 매크로 키가 그 키에 양보한다.
    pub(super) async fn apply_game_keys(&mut self, cx: &mut AsyncApp, game: Game, keys: GameKeys) {
        if game == self.settings.game && self.attached.as_ref().is_some_and(|a| a.game_keys != keys)
        {
            self.rebuild_hotkeys(cx, Some(keys)).await;
        }
    }

    async fn rebuild_hotkeys(&mut self, cx: &mut AsyncApp, keys: Option<GameKeys>) {
        if self.attached.as_ref().is_none_or(|a| a.hook.is_none()) {
            return;
        }
        let game_keys = match keys {
            Some(keys) => keys,
            None => {
                let game = self.settings.game;
                cx.background_executor()
                    .spawn(async move { read_game_keys(game) })
                    .await
            }
        };
        let tables = game_key_tables(&self.settings, game_keys);
        let Some(attached) = self.attached.as_mut() else {
            return;
        };
        attached.game_keys = game_keys;
        let Some(hook) = attached.hook.as_ref() else {
            return;
        };
        match tables {
            Ok(tables) => hook.set_bindings(tables, &self.settings.timing),
            Err(error) => self.windows.notices.push(UiNotice::new(
                "bindings",
                format!("단축키 설정 오류: {error:?}"),
                NoticeLevel::Error,
            )),
        }
    }
}
