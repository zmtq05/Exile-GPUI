use exile_core::input::scene::DigitTarget;
use exile_core::{
    cheatsheets::RewardRank,
    input::{ActionPhase, Mode},
    settings::Feature,
};
use exile_platform::hook::HookEvent;
use gpui::{AsyncApp, WindowId};

use super::super::overlays::{MapInfoOrigin, OverlayEvent};
use super::Coordinator;
use crate::{
    app::{
        menu_widget::OpenMenuWidget,
        windows::{Attached, reset_wheel, submit_search},
    },
    copy::{feature, notice},
    omni::{self, MenuEffect},
    session::{NoticeLevel, UiNotice},
    ui::{
        acquire_popup::Input as AcquireInput,
        cheatsheets::CheatSheetEvent,
        map_info::{MapInfoEvent, RANK_KEYS},
        menu_widget::{WidgetActive, WidgetCommand, WidgetModules},
        notepad::QolModel,
    },
};

impl Coordinator {
    pub(super) async fn open_menu_widget(&mut self, cx: &mut AsyncApp, generation: u64) {
        if self.overlays.menu_widget.is_some()
            || self.overlays.item_menu.is_some()
            || self.overlays.gem_cut.is_some()
            || !self.foreground_epoch.accepts(generation)
        {
            return;
        }
        let Some(current) = self.attached.as_ref().filter(|current| {
            current.in_foreground()
                && current
                    .hook
                    .as_ref()
                    .is_some_and(|hook| hook.mode() == Mode::Default)
        }) else {
            return;
        };
        let guide = self
            .model
            .read_with(cx, |m, _| self.app_state.guide_visible(&m.session));
        let active = WidgetActive {
            guide,
            cheatsheets: self.overlays.cheatsheet.is_some(),
            anoints: self.overlays.anoints.is_some(),
            notepad: self.app_state.saved.value.notepad_visible
                && self
                    .qol
                    .model
                    .read_with(cx, |data, _| data.notes.has_pinned_tab()),
            alarm: self.overlays.alarm.is_some(),
            map_tracker: self.overlays.map_tracker.is_some(),
        };
        match OpenMenuWidget::open(
            cx,
            current,
            generation,
            WidgetModules {
                guide: Feature::Guide.is_on(&self.settings),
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
        )
        .await
        {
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

    pub(super) fn handle_dismiss_escape_menu(&mut self, cx: &mut AsyncApp, id: u64) {
        if let Some(popup) = self.overlays.menu_widget.take_if(|popup| {
            popup
                .visible_window()
                .is_some_and(|window| window.as_u64() == id)
        }) {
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

    pub(super) async fn handle_menu_widget_pick(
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
            return self.handle_widget_command(cx, command).await;
        }
        false
    }

    pub(super) async fn handle_foreground_gained(&mut self, cx: &mut AsyncApp, generation: u64) {
        if self.foreground_epoch.accepts(generation) {
            self.lab.clear_saved_guide();
            self.overlays.close_lab_import_banner(cx);
        }
        if self.foreground_epoch.accepts(generation)
            && self.attached.as_ref().is_some_and(Attached::in_foreground)
        {
            self.resume_stash(cx).await;
        }
    }

    pub(super) fn handle_foreground_lost(&mut self, cx: &mut AsyncApp) {
        self.rune_ninja.cancel(cx);
        self.suspend_stash(cx);
        // 돌아왔을 때 조작 키가 적던 메모로 들어가지 않게 한다.
        self.edit_quick_note(cx, QolModel::stop_quick_draft);
        self.close_foreground_overlays(cx);
        self.overlays.end_omni(cx);
        self.hide_acquire(cx);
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
        reset_wheel(hook);
    }

    /// 전경 세대에 묶인 오버레이를 닫는다. 트래커·기름부음·치트시트는 지금 세대에서 열렸고
    /// 게임이 전경이면 남긴다. 나머지는 늘 닫는다.
    pub(super) fn close_foreground_overlays(&mut self, cx: &mut AsyncApp) {
        let current = self
            .attached
            .as_ref()
            .filter(|game| game.in_foreground())
            .map(|_| self.foreground_epoch.current());
        self.close_stale_overlays(cx, current);
        self.overlays.guide_hint.close(cx);
        self.overlays.close_map_info(cx);
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        if let Some(popup) = self.overlays.menu_widget.take() {
            popup.close(cx, hook);
        }
        self.overlays.tree.close(cx, hook);
        if let Some(popup) = self.overlays.gem_links.take() {
            popup.close(cx);
        }
        if let Some(popup) = self.overlays.gem_cut.take() {
            popup.close(cx, hook);
        }
    }

    fn close_stale_overlays(&mut self, cx: &mut AsyncApp, current: Option<u64>) {
        if self
            .overlays
            .map_tracker
            .as_ref()
            .is_some_and(|popup| Some(popup.generation()) != current)
        {
            self.close_map_tracker(cx);
        }
        if self
            .overlays
            .anoints
            .as_ref()
            .is_some_and(|popup| Some(popup.generation) != current)
        {
            self.close_anoints(cx);
        }
        if self
            .overlays
            .cheatsheet
            .as_ref()
            .is_some_and(|popup| Some(popup.generation) != current)
        {
            self.close_cheatsheet(cx);
        }
    }

    pub(super) async fn recall_map_info(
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
                self.overlays.close_map_info(cx);
            }
            ActionPhase::Press => self.show_map_info(cx, MapInfoOrigin::Recall).await,
            ActionPhase::Release if recalled && hold => {
                self.overlays.close_map_info(cx);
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
            self.overlays.close_map_info(cx);
        }
    }

    pub(super) fn handle_cheatsheet_event(
        &mut self,
        cx: &mut AsyncApp,
        window_id: WindowId,
        generation: u64,
        event: CheatSheetEvent,
    ) {
        let Some(popup) = self.overlays.cheatsheet.as_mut() else {
            return;
        };
        if !OverlayEvent::CheatSheet(&event).allowed(
            self.foreground_epoch.accepts(generation),
            popup.id() == window_id,
            || self.attached.as_ref().is_some_and(Attached::in_foreground),
        ) {
            return;
        }
        match event {
            CheatSheetEvent::DragStart(press) => popup.start_drag(press),
            CheatSheetEvent::SelectPreset(id) => {
                self.edit_preset(cx, |model| model.betrayal.select(&id));
            }
            CheatSheetEvent::Close => self.close_cheatsheet(cx),
            CheatSheetEvent::DigitKeys(keys) => {
                popup.digits = keys;
            }
            CheatSheetEvent::TextKeys(id) => {
                popup.text = id;
            }
            CheatSheetEvent::Hover(id) => {
                popup.hover_rank(cx, id);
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

    pub(super) async fn handle_digit(&mut self, cx: &mut AsyncApp, row: u8, target: DigitTarget) {
        let Some(index) = row.checked_sub(1).map(usize::from) else {
            return;
        };
        match target {
            DigitTarget::Purchase(id) => {
                self.handle_acquire_input(cx, id, AcquireInput::Toggle(index))
            }
            DigitTarget::Layout(window, _) => self.handle_layout_key(cx, window, row),
            DigitTarget::Rank(id) => self.handle_rank_digit(cx, id, index),
            DigitTarget::CheatSheet(list) => {
                if let Some(popup) = self.overlays.cheatsheet.as_ref() {
                    popup.select_user_digit(cx, list, index);
                }
            }
            DigitTarget::Stash(id) => self.handle_stash_digit(cx, id, index).await,
        }
    }

    pub(super) fn handle_map_info_input(
        &mut self,
        cx: &mut AsyncApp,
        window_id: WindowId,
        generation: u64,
        event: MapInfoEvent,
    ) -> Option<MenuEffect> {
        if !OverlayEvent::Info(&event).allowed(
            self.foreground_epoch.accepts(generation),
            self.overlays
                .map_info
                .as_ref()
                .is_some_and(|(popup, _)| popup.id() == window_id),
            || self.attached.as_ref().is_some_and(Attached::in_foreground),
        ) {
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
                return None;
            }
            MapInfoEvent::Reset { id, revision } => {
                self.edit_preset(cx, |model| {
                    model.reset_map_mod_danger_if_current(id, revision)
                });
                return None;
            }
            MapInfoEvent::Copy(seq) => {
                if let Some(summary) = self
                    .overlays
                    .map_info
                    .as_ref()
                    .and_then(|(popup, _)| popup.summary(cx))
                {
                    self.worker
                        .write(summary, notice::map_summary_label(self.app_state.game), seq);
                }
                return None;
            }
            MapInfoEvent::Close | MapInfoEvent::OpenItemLinks => self.overlays.close_map_info(cx),
        }
        if matches!(event, MapInfoEvent::OpenItemLinks)
            && self.foreground_game(cx).is_some()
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
            && self.foreground_game(cx).is_some()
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
        }) && self.foreground_game(cx).is_some()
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

#[cfg(all(test, windows))]
#[gpui::test]
fn late_focus_loss_only_keeps_overlays_reopened_in_the_current_generation(
    app: &mut gpui::TestAppContext,
) {
    use crate::ui::{
        anoints::AnointsWindow, cheatsheets::CheatSheetWindow, map_tracker::MapTrackerWindow,
    };
    use exile_platform::Hwnd;

    let mut c = super::super::user_window_tests::coordinator(app);
    let mut cx = app.to_async();
    c.overlays.map_tracker = Some(MapTrackerWindow::test_open(app));
    c.overlays.anoints = Some(AnointsWindow::test_open(app, Hwnd(0)));
    c.overlays.cheatsheet = Some(CheatSheetWindow::test_open(app, Hwnd(0)));
    c.close_stale_overlays(&mut cx, Some(0));
    assert!(c.overlays.map_tracker.is_some());
    c.overlays.anoints.as_mut().unwrap().generation = 1;
    c.overlays.cheatsheet.as_mut().unwrap().generation = 1;
    c.close_stale_overlays(&mut cx, Some(1));
    assert!(c.overlays.map_tracker.is_none());
    assert!(c.overlays.anoints.is_some());
    assert!(c.overlays.cheatsheet.is_some());
    c.close_foreground_overlays(&mut cx);
    assert!(c.overlays.anoints.is_none());
    assert!(c.overlays.cheatsheet.is_none());
}

#[cfg(all(test, windows))]
#[gpui::test]
async fn queued_betrayal_reset_after_focus_loss_keeps_ranks_and_allows_close(
    app: &mut gpui::TestAppContext,
) {
    use super::super::user_window_tests::drain;
    use crate::{
        app::{MenuInput, OverlayInput},
        ui::cheatsheets::CheatSheetWindow,
    };
    use exile_platform::Hwnd;

    let mut c = super::coordinator_with_dead_window(app);
    let revision = c.presets.model.update(app, |model, _| {
        model
            .set_active_betrayal_rank("cell".into(), Some(RewardRank::First))
            .unwrap();
        model.betrayal_revision()
    });
    let popup = CheatSheetWindow::test_open(app, Hwnd(0));
    let window = popup.id();
    c.overlays.cheatsheet = Some(popup);
    for event in [
        CheatSheetEvent::ResetRanks { revision },
        CheatSheetEvent::Close,
    ] {
        c.menu_tx
            .try_send(MenuInput::Overlay(OverlayInput::CheatSheet(
                window,
                c.foreground_epoch.current(),
                event,
            )))
            .unwrap();
    }
    drain(&mut c, &mut app.to_async()).await;
    assert!(c.overlays.cheatsheet.is_none());
    assert_eq!(
        c.presets.model.read_with(
            app,
            |model, _| model.active_betrayal_ranks().unwrap()["cell"]
        ),
        RewardRank::First
    );
}
