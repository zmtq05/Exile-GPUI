use std::{path::PathBuf, sync::Arc};

use exile_core::{
    game::Game,
    guide::sources::{SourceDirs, load_guide},
    map_tracker::LeagueMechanic,
    settings::Settings,
};
use gpui::AsyncApp;

use super::{
    Coordinator, CopyPump, LOG_TARGET, MapHistoryLoad,
    attachment::{game_key_tables, read_game_keys},
    map_tracker::enqueue_map_runs,
    new_map_tracker, sync_guide_switches,
};
use crate::{
    app::pumps::{CopyNoticeInput, sample_campaign_timer},
    session::{NoticeLevel, UiNotice},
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
        self.apply_rune_ninja(cx, &previous);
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

    /// 로그 경로·게임 폴더·실행 파일 이름을 바꿔 읽을 로그가 달라졌으면 읽기를 다시 시작한다.
    async fn apply_log_path(&mut self, cx: &mut AsyncApp) {
        let Some(mut current) = self.attached.take() else {
            return;
        };
        let path = self.game_log_path(&current.game);
        if path == current.log_path {
            self.attached = Some(current);
            return;
        }
        log::info!(target: LOG_TARGET, "설정한 게임 로그로 읽기를 다시 시작합니다");
        let old = current.log.take();
        if let Some(old) = &old {
            old.request_stop();
        }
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

    /// 가이드를 끄면 바로 멈춘다. 켜면 가이드 파일을 새로 읽어 모든 슬롯에 보일 단계가 있을 때만 켠다.
    /// 켜지 못하면 실행 중인 값을 꺼진 채로 두어 다음 적용 때 다시 시도한다.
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
                if let Some(CopyPump { tx, .. }) = &self.copy_pump {
                    let _ = tx.try_send(CopyNoticeInput::Recheck);
                }
            }
            Err(reason) => {
                self.settings.guide.enabled = false;
                self.windows.notices.push(UiNotice::new(
                    "guide-enable",
                    format!("가이드를 켜지 못했습니다\n{reason}"),
                    NoticeLevel::Error,
                ));
            }
        }
    }

    /// 맵 트래커를 끄면 진행 중인 판과 세션 기록을 버리고, 켜면 저장한 기록을 다시 읽는다.
    fn apply_map_tracker_switch(&mut self, cx: &mut AsyncApp, was_enabled: bool) {
        if self.settings.map_tracker.enabled == was_enabled {
            return;
        }
        self.clear_map_history_load();
        if self.settings.map_tracker.enabled {
            self.map.history = Some(MapHistoryLoad::spawn(
                cx.background_executor(),
                self.map.runs_file.clone(),
            ));
            return;
        }
        // 끝난 판은 버리지 않는다. 기록을 다시 읽을 때 함께 읽히므로 두 번 세지 않는다.
        if let Some(queue) = self.saves.queue.borrow().as_ref() {
            enqueue_map_runs(&mut self.map.tracker, &self.map.runs_file, queue, true);
        }
        self.map.tracker = new_map_tracker(self.app_state.game, &self.settings);
        self.overlays.map_tracker.cancel_queued();
        self.close_map_tracker(cx);
    }

    /// 룬 닌자를 켜거나 리그를 바꾸면 PoE2에 붙어 있을 때 시세를 다시 불러온다. 끄면 진행 중인 인식을 멈춘다.
    fn apply_rune_ninja(&mut self, cx: &mut AsyncApp, previous: &Settings) {
        let next = &self.settings.rune_ninja;
        if !next.enabled {
            if previous.rune_ninja.enabled {
                self.rune_ninja.cancel(cx);
            }
            return;
        }
        if (!previous.rune_ninja.enabled || previous.rune_ninja.league != next.league)
            && self.attached.is_some()
            && self.app_state.game == Game::Poe2
        {
            self.load_rune_cache(cx);
        }
    }

    /// 게임에 붙어 있으면 훅의 단축키 표와 시간을 바꾼다. 붙어 있지 않으면 다음 연결 때 새 값으로 만든다.
    async fn apply_hotkeys(&mut self, cx: &mut AsyncApp) {
        if self.attached.as_ref().is_none_or(|a| a.hook.is_none()) {
            return;
        }
        let game = self.settings.game;
        let game_keys = cx
            .background_executor()
            .spawn(async move { read_game_keys(game) })
            .await;
        let tables = game_key_tables(&self.settings, game_keys);
        let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_ref()) else {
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
