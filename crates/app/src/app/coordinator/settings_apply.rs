use exile_core::map_tracker::LeagueMechanic;
use gpui::AsyncApp;

use super::{
    Coordinator, LOG_TARGET,
    attachment::{game_key_tables, read_game_keys},
};
use crate::session::{NoticeLevel, UiNotice};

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

        // 기능 켜기·끄기도 단축키 표에 들어가므로 표는 항상 다시 만든다.
        self.apply_hotkeys(cx).await;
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
