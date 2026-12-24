use exile_core::{
    cheatsheets::RewardRank,
    input::{ActionPhase, Mode},
    settings::Feature,
};
use exile_platform::hook::{DigitTarget, HookEvent};
use gpui::{AsyncApp, WindowId};

use super::super::overlays::MapInfoOrigin;
use super::Coordinator;
use crate::{
    app::{
        menu_widget::OpenMenuWidget,
        windows::{Attached, reset_wheel, submit_search},
    },
    copy::feature,
    omni::{self, MenuEffect},
    session::{NoticeLevel, UiNotice},
    ui::{
        acquire_popup::Input as AcquireInput,
        cheatsheets::CheatSheetEvent,
        guide_hint::LayoutAction,
        map_info::{MapInfoEvent, RANK_KEYS},
        menu_widget::{WidgetActive, WidgetCommand, WidgetModules},
        notepad::QolModel,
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
                notepad: self.app_state.saved.value.notepad_visible
                    && self
                        .qol
                        .model
                        .read_with(cx, |data, _| data.notes.has_pinned_tab()),
                alarm: self.overlays.alarm.is_open() || self.overlays.alarm.is_queued(),
                map_tracker: self.overlays.map_tracker.is_open(),
            };
            match OpenMenuWidget::open(
                cx,
                current,
                generation,
                WidgetModules {
                    guide: Feature::Guide.is_on(&self.settings),
                    campaign_timer,
                    cheatsheets: Feature::CheatSheets.is_on(&self.settings),
                    anoints: Feature::Anoints
                        .is_on(&self.settings)
                        .then_some(self.settings.game),
                    notepad: Feature::Notepad.is_on(&self.settings),
                    alarm: Feature::Alarm.is_on(&self.settings),
                    map_tracker: Feature::MapTracker.is_on(&self.settings),
                },
                active,
                self.menu_tx.clone(),
            ) {
                Ok(popup) => self.overlays.menu_widget = Some(popup),
                Err(error) => {
                    let name = crate::startup_messages::report_error(feature::QUICK_MENU, error);
                    self.windows.notices.push(UiNotice::new(
                        "escape-menu",
                        format!("{name}를 열지 못했습니다. 다시 시도하세요"),
                        NoticeLevel::Error,
                    ));
                }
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

    pub(super) fn handle_gem_cut_close(&mut self, cx: &mut AsyncApp, window: WindowId) {
        self.overlays.close_gem_cut(
            cx,
            window,
            self.attached.as_ref().and_then(|a| a.hook.as_deref()),
        );
    }

    pub(super) fn handle_gem_links_close(&mut self, cx: &mut AsyncApp, window: WindowId) {
        self.overlays.close_gem_links(
            cx,
            window,
            self.attached.as_ref().and_then(|a| a.hook.as_deref()),
        );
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
            return self.handle_widget_command(cx, command);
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
        // 돌아왔을 때 조작 키가 적던 메모로 들어가지 않게 한다.
        self.edit_quick_note(cx, QolModel::cancel_quick_draft);
        self.close_foreground_overlays(cx);
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        omni::on_hook_event(
            &mut self.menu_state,
            &mut self.paste_state,
            HookEvent::Foreground(false),
            &self.search,
            false,
        );
        self.calibration.phase.cancel_capture();
        self.calibration
            .view
            .update(cx, |view, cx| view.end_drag(cx));
        let (acquire, publish) = self
            .overlays
            .acquire_with_digits(hook, self.stash.open_id());
        if let Some(popup) = acquire {
            if let Some(hook) = hook {
                hook.set_acquire_rect(None);
            }
            popup.hide(&publish);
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
    ) {
        if !self.foreground_epoch.accepts(generation) {
            return;
        }
        let hold = self.settings.map_info.recall_hold;
        let recalled = matches!(self.overlays.map_info, Some((_, MapInfoOrigin::Recall)));
        match phase {
            ActionPhase::Press if recalled && !hold => {
                self.close_map_info(cx);
            }
            ActionPhase::Press => self.show_map_info(cx, MapInfoOrigin::Recall),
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
                .is_some_and(|(popup, _)| popup.id().as_u64() == id)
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
        match event {
            CheatSheetEvent::SelectPreset(id) => {
                self.edit_preset(cx, |model| model.betrayal.select(&id));
            }
            CheatSheetEvent::Close => self.close_cheatsheet(cx),
            CheatSheetEvent::DigitKeys(keys) => {
                popup.digits = keys;
                self.publish_shared_digits();
            }
            CheatSheetEvent::TextKeys(id) => {
                popup.text = id;
                self.publish_shared_digits();
            }
            CheatSheetEvent::Hover(id) => {
                popup.hover_rank(cx, id);
                self.publish_shared_digits();
            }
            CheatSheetEvent::ClearRank { cell, revision } => {
                if let Some(key) = cell.key() {
                    self.edit_preset(cx, |model| {
                        model.reset_betrayal_if_current(revision, Some(key))
                    });
                }
            }
            CheatSheetEvent::ResetRanks { revision } => {
                self.edit_preset(cx, |model| model.reset_betrayal_if_current(revision, None));
            }
        }
    }

    fn edit_preset(
        &mut self,
        cx: &mut AsyncApp,
        edit: impl FnOnce(&mut crate::presets::PresetModel) -> Result<bool, UiNotice>,
    ) {
        if let Err(notice) = self.presets.model.update(cx, |model, cx| {
            if edit(model)? {
                cx.notify();
            }
            Ok(())
        }) {
            self.windows.notices.push(notice);
        }
    }

    pub(super) fn handle_digit(&mut self, cx: &mut AsyncApp, row: u8, target: DigitTarget) {
        let Some(index) = row.checked_sub(1).map(usize::from) else {
            return;
        };
        match target {
            DigitTarget::Purchase(id) => {
                self.handle_acquire_input(cx, id, AcquireInput::Toggle(index))
            }
            DigitTarget::Layout(window) => {
                self.handle_layout_action(cx, window, LayoutAction::Key(row))
            }
            DigitTarget::Rank(id) => self.handle_rank_digit(cx, id, index),
            DigitTarget::CheatSheet(list) => {
                if let Some(popup) = self.overlays.cheatsheet.as_ref() {
                    popup.select_user_digit(cx, list, index);
                }
            }
            DigitTarget::Stash(id) => self.handle_stash_digit(cx, id, index),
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
                self.edit_preset(cx, |model| model.map_mods.select(&id));
                return None;
            }
            MapInfoEvent::DigitKeys(id) => {
                if let Some((popup, _)) = &mut self.overlays.map_info {
                    popup.digits = id;
                }
                self.publish_shared_digits();
                return None;
            }
            MapInfoEvent::Reset { id, revision } => {
                self.edit_preset(cx, |model| {
                    model.reset_map_mod_danger_if_current(id, revision)
                });
                return None;
            }
            MapInfoEvent::Copy => {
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
            MapInfoEvent::Close | MapInfoEvent::OpenItemLinks => self.close_map_info(cx),
        }
        if matches!(event, MapInfoEvent::OpenItemLinks)
            && self.attached.as_ref().is_some_and(Attached::in_foreground)
            && self.model.read_with(cx, |m, _| m.debug.game_foreground)
            && let Some((_, links)) = &self.overlays.last_map_info
            && !links.entries.is_empty()
        {
            return Some(MenuEffect::ItemMenu(links.clone()));
        }
        None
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

    fn handle_rank_digit(&mut self, cx: &mut AsyncApp, id: u64, index: usize) {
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
            self.edit_preset(cx, |model| {
                model.set_active_map_mod_danger(mod_id, Some(danger))
            });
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
}
