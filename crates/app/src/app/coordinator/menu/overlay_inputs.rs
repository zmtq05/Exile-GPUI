use exile_core::{
    cheatsheets::RewardRank,
    input::{ActionPhase, Mode},
};
use exile_platform::{game, hook::HookEvent};
use gpui::{AsyncApp, WindowId};

use super::Coordinator;
use crate::{
    app::{
        menu_widget::OpenMenuWidget,
        windows::{Attached, reset_wheel, submit_search},
    },
    omni::{self, MenuEffect},
    session::{NoticeLevel, UiNotice},
    ui::{
        acquire_popup::Input as AcquireInput,
        cheatsheets::CheatSheetEvent,
        map_info::{MapInfoEvent, RANK_KEYS},
        menu_widget::{WidgetActive, WidgetCommand, WidgetModules},
    },
};

impl Coordinator {
    pub(super) fn open_menu_widget(&mut self, cx: &mut AsyncApp, generation: u64) {
        if self.overlays.menu_widget.is_none()
            && self.overlays.item_menu.is_none()
            && self.overlays.gem_cut.is_none()
            && self.foreground_epoch.accepts(generation)
            && let Some(current) = self.attached.as_ref().filter(|current| {
                current.in_foreground()
                    && current
                        .hook
                        .as_ref()
                        .is_some_and(|hook| hook.mode() == Mode::Default)
            })
        {
            let (campaign_timer, timer_running, guide) = self.model.read_with(cx, |m, _| {
                (
                    m.session.campaign_timer_enabled(),
                    m.session.campaign_timer_running(),
                    self.app_state.guide_visible(&m.session),
                )
            });
            let active = WidgetActive {
                guide,
                campaign_timer: timer_running,
                cheatsheets: self.overlays.cheatsheet.is_open(),
                anoints: self.overlays.anoints.is_open(),
                notepad: self.qol.notepad_visible
                    && self
                        .settings_wiring
                        .qol
                        .read_with(cx, |data, _| data.notes.has_pinned_tab()),
                alarm: self.overlays.alarm.is_open() || self.overlays.alarm.is_queued(),
                map_tracker: self.overlays.map_tracker.is_open(),
            };
            match OpenMenuWidget::open(
                cx,
                current,
                generation,
                WidgetModules {
                    guide: self.settings.guide.enabled,
                    campaign_timer,
                    cheatsheets: self.settings.cheatsheets.enabled,
                    anoints: self.settings.anoints.enabled,
                    notepad: self.settings.qol.notepad_enabled,
                    alarm: self.settings.qol.alarm_enabled,
                    map_tracker: self.settings.map_tracker.enabled,
                },
                active,
                self.menu_tx.clone(),
            ) {
                Ok(popup) => self.overlays.menu_widget = Some(popup),
                Err(error) => self.windows.notices.push(UiNotice::new(
                    "escape-menu",
                    format!("ESC 메뉴를 열지 못했습니다: {error}"),
                    NoticeLevel::Error,
                )),
            }
        }
    }

    pub(super) fn handle_dismiss_escape_menu(&mut self, cx: &mut AsyncApp, id: u64) {
        if self
            .overlays
            .menu_widget
            .as_ref()
            .and_then(OpenMenuWidget::visible_window)
            .is_some_and(|window| window.as_u64() == id)
            && let Some(popup) = self.overlays.menu_widget.take()
        {
            popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
    }

    pub(super) fn handle_gem_cut_escape(&mut self, cx: &mut AsyncApp, id: u64, generation: u64) {
        if let Some(popup) = self
            .overlays
            .gem_cut
            .take_if(|popup| popup.generation == generation && popup.id().as_u64() == id)
        {
            popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
    }

    pub(super) fn handle_gem_cut_alt(&mut self, id: u64, held: bool, generation: u64) {
        if let Some(popup) = self
            .overlays
            .gem_cut
            .as_mut()
            .filter(|popup| popup.generation == generation && popup.id().as_u64() == id)
        {
            popup.alt_held = held;
        }
    }

    pub(super) fn handle_menu_widget_pick(
        &mut self,
        cx: &mut AsyncApp,
        window: WindowId,
        command: Option<WidgetCommand>,
    ) -> bool {
        let Some(popup) = self
            .overlays
            .menu_widget
            .take_if(|popup| popup.visible_window() == Some(window))
        else {
            return false;
        };
        let generation = popup.generation;
        popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
        if self.foreground_epoch.accepts(generation)
            && self.attached.as_ref().is_some_and(Attached::in_foreground)
            && let Some(command) = command
        {
            return self.handle_widget_command(cx, command, generation);
        }
        false
    }

    pub(super) fn handle_foreground_gained(&mut self, cx: &mut AsyncApp, generation: u64) {
        let foreground = self.foreground_epoch.accepts(generation)
            && self.attached.as_ref().is_some_and(Attached::in_foreground);
        if self.settings.cheatsheets.enabled && self.overlays.cheatsheet.take_queued(|| foreground)
        {
            self.open_cheatsheet(cx);
        }
        if self.settings.anoints.enabled && self.overlays.anoints.take_queued(|| foreground) {
            self.open_anoints(cx);
        }
        if foreground {
            self.sync_pending_map_tracker_open(cx);
            self.resume_stash(cx);
        }
    }

    pub(super) fn handle_foreground_lost(&mut self, cx: &mut AsyncApp) {
        self.rune_ninja.cancel(cx);
        self.suspend_stash(cx);
        self.close_foreground_overlays(cx);
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        omni::on_hook_event(
            &mut self.menu_state,
            &mut self.paste_state,
            HookEvent::Foreground(false),
            &self.search,
            false,
        );
        self.calibration.pending = None;
        self.calibration
            .view
            .update(cx, |view, cx| view.end_drag(cx));
        if let Some(popup) = &mut self.overlays.acquire {
            if let Some(hook) = hook {
                hook.set_acquire_rect(None);
            }
            popup.hide();
        }
        reset_wheel(hook);
    }

    /// 전경 세대에 묶인 오버레이를 닫는다. 트래커·기름부음·치트시트는 지금 세대에서 열렸고
    /// 게임이 전경이면 남긴다. 나머지는 늘 닫는다.
    pub(super) fn close_foreground_overlays(&mut self, cx: &mut AsyncApp) {
        self.map_tracker_foreground_lost(cx);
        if self.overlays.anoints.as_ref().is_some_and(|popup| {
            popup.generation != self.foreground_epoch.current()
                || !self.attached.as_ref().is_some_and(Attached::in_foreground)
        }) {
            self.close_anoints(cx);
        }
        self.overlays.guide_hint.close(cx);
        self.close_map_info(cx);
        if self.overlays.cheatsheet.as_ref().is_some_and(|popup| {
            popup.generation != self.foreground_epoch.current()
                || !self.attached.as_ref().is_some_and(Attached::in_foreground)
        }) {
            self.close_cheatsheet(cx);
        }
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        if let Some(popup) = self.overlays.menu_widget.take() {
            popup.close(cx, hook);
        }
        self.overlays.tree.close(cx, hook);
        if let Some(popup) = self.overlays.gem_links.take() {
            popup.close(cx, hook);
        }
        if let Some(popup) = self.overlays.gem_cut.take() {
            popup.close(cx, hook);
        }
    }

    pub(super) fn recall_map_info(
        &mut self,
        cx: &mut AsyncApp,
        phase: ActionPhase,
        generation: u64,
        refresh_targets: &mut bool,
    ) {
        if !self.foreground_epoch.accepts(generation) {
            return;
        }
        let hold = self.settings.map_info.recall_hold;
        let recalled = self.overlays.map_info_recalled && self.overlays.map_info.is_some();
        match phase {
            ActionPhase::Press if recalled && !hold => {
                self.close_map_info(cx);
            }
            ActionPhase::Press => {
                let Some((report, links)) = self.overlays.last_map_info.clone() else {
                    self.windows.notices.push(UiNotice::new(
                        "map-info-recall",
                        "다시 볼 지도가 없습니다. 지도에 Omni 키를 눌러 먼저 확인하세요.",
                        NoticeLevel::Info,
                    ));
                    return;
                };
                self.apply_menu_effect(
                    cx,
                    MenuEffect::MapInfo { report, links },
                    None,
                    refresh_targets,
                );
                self.overlays.map_info_recalled = self.overlays.map_info.is_some();
            }
            ActionPhase::Release if recalled && hold => {
                self.close_map_info(cx);
            }
            ActionPhase::Release
            | ActionPhase::Pending
            | ActionPhase::Short
            | ActionPhase::Long => {}
        }
    }

    pub(super) fn handle_map_info_dismissal(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        generation: u64,
    ) {
        if self.foreground_epoch.accepts(generation)
            && self
                .overlays
                .map_info
                .as_ref()
                .is_some_and(|(popup, _)| popup.dismiss_id() == id)
        {
            self.close_map_info(cx);
        }
    }

    pub(super) fn handle_cheatsheet_event(
        &mut self,
        cx: &mut AsyncApp,
        window_id: WindowId,
        generation: u64,
        event: CheatSheetEvent,
    ) {
        if !(self.foreground_epoch.accepts(generation)
            && self
                .overlays
                .cheatsheet
                .as_ref()
                .is_some_and(|popup| popup.id() == window_id))
        {
            return;
        }
        match event {
            CheatSheetEvent::SelectPreset(id) => {
                self.edit_preset(cx, |model| model.select_betrayal_preset(&id))
            }
            CheatSheetEvent::Close => self.close_cheatsheet(cx),
            CheatSheetEvent::DigitKeys(count) => {
                self.handle_cheatsheet_digits(window_id, generation, count);
            }
            CheatSheetEvent::Hover(id) => {
                if let Some(popup) = self.overlays.cheatsheet.as_mut() {
                    popup.hover_rank(cx, id);
                }
                self.publish_shared_digits();
            }
            CheatSheetEvent::Rank(cell, rank) => {
                if let Some(key) = cell.key() {
                    self.edit_preset(cx, |model| model.set_active_betrayal_rank(key, rank));
                }
            }
            CheatSheetEvent::ResetRanks => {
                self.edit_preset(cx, |model| {
                    let active = model.betrayal_book().active_id().to_owned();
                    model.reset_betrayal_preset(&active)
                });
            }
        }
    }

    fn edit_preset(
        &mut self,
        cx: &mut AsyncApp,
        edit: impl FnOnce(&mut crate::presets::PresetModel) -> Result<bool, UiNotice>,
    ) {
        let result = self.presets.model.update(cx, |model, cx| {
            let result = edit(model);
            if matches!(result, Ok(true)) {
                cx.notify();
            }
            result
        });
        if let Err(notice) = result {
            self.windows.notices.push(notice);
        }
    }

    pub(super) fn handle_cheatsheet_digits(
        &mut self,
        window_id: WindowId,
        generation: u64,
        count: u8,
    ) {
        if !self.foreground_epoch.accepts(generation) {
            return;
        }
        let Some(popup) = self
            .overlays
            .cheatsheet
            .as_mut()
            .filter(|popup| popup.id() == window_id)
        else {
            return;
        };
        let count = if popup.placed().is_some() { count } else { 0 };
        popup.digits = count;
        self.publish_shared_digits();
    }

    pub(super) fn handle_cheatsheet_digit(
        &mut self,
        cx: &mut AsyncApp,
        index: usize,
        generation: u64,
    ) {
        if self.foreground_epoch.accepts(generation)
            && let Some(popup) = self
                .overlays
                .cheatsheet
                .as_ref()
                .filter(|popup| popup.digits != 0)
        {
            popup.select_user_digit(cx, index);
        }
    }

    pub(super) fn handle_map_info_input(
        &mut self,
        cx: &mut AsyncApp,
        window_id: WindowId,
        generation: u64,
        event: MapInfoEvent,
    ) -> Option<MenuEffect> {
        if !(self.foreground_epoch.accepts(generation)
            && self
                .overlays
                .map_info
                .as_ref()
                .is_some_and(|(popup, _)| popup.id() == window_id))
        {
            return None;
        }
        match event {
            MapInfoEvent::SelectPreset(id) => {
                self.edit_preset(cx, |model| model.select_map_mod_preset(&id));
                return None;
            }
            MapInfoEvent::Hover(id) => {
                if let Some((popup, _)) = &mut self.overlays.map_info {
                    popup.hover_rank(cx, id);
                }
                self.publish_shared_digits();
                return None;
            }
            MapInfoEvent::Rank(id, danger) => {
                self.rank_map_mod(cx, id, danger);
                return None;
            }
            MapInfoEvent::Close | MapInfoEvent::OpenItemLinks | MapInfoEvent::Copy => {}
        }
        if event == MapInfoEvent::Copy {
            if let Some(summary) = self
                .overlays
                .map_info
                .as_ref()
                .and_then(|(popup, _)| popup.summary(cx))
            {
                self.worker.write(summary, "지도 요약을");
            }
            return None;
        }
        let links = self.close_map_info(cx);
        if matches!(event, MapInfoEvent::OpenItemLinks)
            && self.attached.as_ref().is_some_and(Attached::in_foreground)
            && self.model.read_with(cx, |m, _| m.debug.game_foreground)
            && let Some(links) = links.filter(|links| !links.entries.is_empty())
        {
            Some(MenuEffect::ItemMenu(links))
        } else {
            None
        }
    }

    pub(super) fn handle_item_menu_pick(
        &mut self,
        cx: &mut AsyncApp,
        window: WindowId,
        index: usize,
        generation: u64,
    ) {
        if self.foreground_epoch.accepts(generation)
            && self.overlays.item_menu.as_ref().is_some_and(|popup| {
                popup.window.handle().window_id() == window
                    && popup.placed.is_some()
                    && index < popup.choices.len()
            })
            && self.model.read_with(cx, |m, _| m.debug.game_foreground)
            && self.attached.as_ref().is_some_and(Attached::in_foreground)
        {
            self.handle_item_picked(cx, index);
        }
    }

    pub(super) fn handle_gem_cut_search(
        &mut self,
        cx: &mut AsyncApp,
        window: WindowId,
        pattern: String,
    ) {
        if self.overlays.gem_cut.as_ref().is_some_and(|popup| {
            popup.id() == window
                && popup.visible()
                && self.foreground_epoch.accepts(popup.generation)
        }) && self.attached.as_ref().is_some_and(Attached::in_foreground)
            && self.model.read_with(cx, |m, _| m.debug.game_foreground)
        {
            submit_search(
                self.paste_state
                    .pick_generated("젬 세공 검색".into(), vec![pattern]),
                &self.worker,
                &mut self.windows.notices,
            );
        }
    }

    fn rank_map_mod(
        &mut self,
        cx: &mut AsyncApp,
        id: &'static str,
        danger: Option<exile_core::map_info::ModDanger>,
    ) {
        let result = self.presets.model.update(cx, |model, cx| {
            let result = model.set_active_map_mod_danger(id, danger);
            if matches!(result, Ok(true)) {
                cx.notify();
            }
            result
        });
        if let Err(notice) = result {
            self.windows.notices.push(notice);
            return;
        }
        let shown = danger.or_else(|| exile_core::map_info::default_danger(id));
        if let (Some(shown), Some((popup, _))) = (shown, &self.overlays.map_info) {
            popup.set_danger(cx, id, shown);
        }
    }

    pub(super) fn handle_rank_digit(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        index: usize,
        generation: u64,
    ) {
        if !self.foreground_epoch.accepts(generation) {
            return;
        }
        if let Some((popup, _)) = self.overlays.map_info.as_ref()
            && let Some(&danger) = RANK_KEYS.get(index)
            && let Some(mod_id) = self.presets.model.read_with(cx, |model, app| {
                popup.resolve_rank_digit(
                    app,
                    id,
                    model.map_mod_book().active_id(),
                    model.map_mod_revision(),
                )
            })
        {
            self.rank_map_mod(cx, mod_id, Some(danger));
        } else if let Some(popup) = self.overlays.cheatsheet.as_ref()
            && let Some(&rank) = RewardRank::ALL.get(index)
            && let Some(cell) = self.presets.model.read_with(cx, |model, app| {
                popup.resolve_rank_digit(
                    app,
                    id,
                    model.betrayal_book().active_id(),
                    model.betrayal_revision(),
                )
            })
            && let Some(key) = cell.key()
        {
            self.edit_preset(cx, |model| model.set_active_betrayal_rank(key, Some(rank)));
        }
    }

    pub(super) fn handle_acquire_event(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        event: AcquireInput,
        generation: u64,
    ) {
        if self.foreground_epoch.accepts(generation)
            && self
                .attached
                .as_ref()
                .is_some_and(|a| game::foreground_pid() == Some(a.game.pid))
            && self
                .paste_state
                .popup
                .as_ref()
                .is_some_and(|p| p.generation == id)
            && self.model.read_with(cx, |m, _| m.debug.game_foreground)
        {
            self.handle_acquire_input(cx, id, event);
        }
    }
}
