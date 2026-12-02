mod calibration;
mod commands;
mod effects;
mod logs;
mod omni_input;

use std::time::Duration;

use exile_core::{
    geometry::PhysicalRect,
    input::{ActionKey, Mode},
};
use exile_platform::{
    game,
    hook::{EndedMode, HookEvent, MouseEvent, TreeWheel, tick_ms},
};
use gpui::AsyncApp;

use super::Coordinator;
use crate::{
    app::{
        MenuInput, hook_inbox_drained,
        item_menu::{OpenItemMenu, take_dismissed_item_menu},
        menu_widget::OpenMenuWidget,
        pumps::{CopyNoticeInput, DebugRecording, apply_search_reload},
        settings_door::{NativeSettings, settings_input, settings_open_failed},
        slots::{guide_select_allowed, guide_select_input},
        take_menu_input, take_pending_cheatsheet_open,
        windows::{Attached, calibration_notice, reset_wheel, start_calibration, submit_search},
    },
    omni::{self, MenuEffect},
    paste::{PasteOutcome, write_failed_notice},
    session::{NoticeLevel, UiNotice},
    ui::{
        cheatsheets::CheatSheetEvent,
        map_info::MapInfoEvent,
        search_menu::SearchMenuEvent,
        toast::PublishedNotice,
        tree_view::{TreeButtonAction, TreeOverlay},
    },
    watch,
};

impl Coordinator {
    async fn yield_for_forced_redraw(&self, cx: &mut AsyncApp) {
        if self.model.read_with(cx, |model, _| model.force_redraw) {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
        }
    }

    pub(super) async fn drain_menu_inputs(
        &mut self,
        cx: &mut AsyncApp,
        refresh_targets: &mut bool,
        guide_client_changed: &mut bool,
    ) -> bool {
        let omni_long_ms = self.settings.timing.omni_long_press_ms;
        loop {
            let (generation, reset_purchase_wheel) = self.model.read_with(cx, |model, _| {
                (
                    model.session.view_generation(),
                    self.paste_state.sync_popup(&model.session),
                )
            });
            if reset_purchase_wheel {
                reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
            }
            if self
                .menu_state
                .sync_view_generation(&mut self.paste_state, generation)
            {
                self.close_cheatsheet(cx);
                self.close_transient_overlays(cx);
            }
            let Some(event) = self.app_state.next_menu_input(
                || {
                    take_menu_input(
                        &mut self.ready_menu,
                        &self.menu_rx,
                        self.attached.as_ref().and_then(|a| a.hook_rx.as_ref()),
                        || {
                            self.menu_state.omni_delay(
                                self.foreground_epoch.current(),
                                tick_ms(),
                                omni_long_ms,
                            ) == Some(0)
                        },
                    )
                },
                self.attached.is_some(),
                &self.foreground_epoch,
                || {
                    self.model
                        .read_with(cx, |model, _| model.debug.game_foreground)
                        && self
                            .attached
                            .as_ref()
                            .is_some_and(|a| game::foreground_pid() == Some(a.game.pid))
                },
                self.attached
                    .as_ref()
                    .and_then(|a| a.hook.as_deref())
                    .map(|hook| hook as &dyn DebugRecording),
            ) else {
                break;
            };
            if let MenuInput::Hook {
                event: HookEvent::Action { action, .. },
                generation,
            } = &event
            {
                if action.key == ActionKey::GuideHint {
                    self.overlays.guide_hint.key(cx, action.phase, *generation);
                    continue;
                }
                if matches!(action.key, ActionKey::FastTravel | ActionKey::CustomMacros) {
                    self.handle_chat_macro(cx, *action, *generation);
                    continue;
                }
                let action = *action;
                let changed = self.model.update(cx, |model, cx| {
                    let before = model.force_redraw.then(|| model.session.max_and_display());
                    model.session.apply_action(action, tick_ms());
                    let (max, display) = model.session.max_and_display();
                    log::info!(
                        "action {:?} {:?}: max={max} display={display}",
                        action.key,
                        action.phase
                    );
                    cx.notify();
                    before.is_some_and(|(old_max, old_display)| {
                        old_max != max || old_display != display
                    })
                });
                if changed {
                    self.yield_for_forced_redraw(cx).await;
                }
            }
            if matches!(event, MenuInput::RestartStarted) {
                return true;
            }
            if let Some(popup) = take_dismissed_item_menu(
                &mut self.overlays.item_menu,
                &event,
                OpenItemMenu::visible_id,
            ) {
                popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
            }
            let mut host = NativeSettings {
                cx,
                wiring: &self.settings_wiring,
                game: self.attached.as_ref().map(|current| current.game.hwnd),
            };
            if let Some(result) = settings_input(&mut self.settings_door, &mut host, &event) {
                if let Err(error) = result {
                    self.windows.notices.push(settings_open_failed(error));
                }
                continue;
            }
            if guide_select_allowed(
                &event,
                self.attached.is_some(),
                self.calibration.is_active(),
                self.model.read_with(cx, |m, _| m.debug.game_foreground),
                &self.foreground_epoch,
            ) && self.model.update(cx, |m, _| {
                guide_select_input(
                    &event,
                    &mut self.slots.borrow_mut(),
                    &mut m.session,
                    &mut self.menu_state,
                    &mut self.paste_state,
                )
            }) {
                self.worker.set_foreground(false);
                self.worker
                    .set_foreground(self.model.read_with(cx, |m, _| m.debug.game_foreground));
                self.close_cheatsheet(cx);
                self.close_transient_overlays(cx);
                continue;
            }
            let mut menu_anchor: Option<PhysicalRect> = None;
            let effect = match event {
                MenuInput::Log {
                    event,
                    attachment_id,
                    observed_at,
                    foreground,
                    input_age,
                } => {
                    self.handle_map_tracker_log(
                        cx,
                        &event,
                        attachment_id,
                        observed_at,
                        foreground,
                        input_age,
                    );
                    self.handle_session_log(cx, &event).await;
                    continue;
                }
                MenuInput::TrackerForeground {
                    attachment_id,
                    on,
                    observed_at,
                    input_age,
                } => {
                    self.sample_map_tracker_at(cx, attachment_id, observed_at, on, input_age);
                    continue;
                }
                MenuInput::StartPatch(patch) => {
                    self.handle_start_patch(cx, patch.as_deref());
                    continue;
                }
                MenuInput::GuideReload(result) => {
                    let (notice, applied) = self.model.update(cx, |model, cx| {
                        let before = model.session.view_generation();
                        let notice = watch::apply_guide_reload(&mut model.session, result);
                        cx.notify();
                        (notice, model.session.view_generation() != before)
                    });
                    if !applied {
                        debug_assert!(self.ready_menu.is_none());
                        self.ready_menu = Some(MenuInput::GuideReloadFailed);
                    }
                    if let Some(tx) = &self.copy_tx {
                        let _ = tx.try_send(CopyNoticeInput::Recheck);
                    }
                    let _ = self.notice_tx.try_send(PublishedNotice::capture(notice));
                    self.yield_for_forced_redraw(cx).await;
                    continue;
                }
                MenuInput::GuideHeight(height) => {
                    self.windows.guide_height = height;
                    continue;
                }
                MenuInput::GuideHintLoaded { request, result } => {
                    self.overlays.guide_hint.loaded(request, result);
                    continue;
                }
                MenuInput::LabLoaded { token, assets } => {
                    self.lab_loaded(token, assets);
                    continue;
                }
                MenuInput::LabImport { token, update } => {
                    self.lab_import_update(token, update);
                    continue;
                }
                MenuInput::LabAction { window, action } => {
                    self.handle_lab_action(cx, window, action);
                    continue;
                }
                MenuInput::DebugHeight(height) => {
                    self.windows.debug_height = height;
                    continue;
                }
                MenuInput::SlotImport {
                    token,
                    result,
                    origin,
                } => {
                    self.handle_slot_import(cx, token, result, origin);
                    continue;
                }
                MenuInput::NoticeChoice { click, generation } => {
                    if let Some(tx) = &self.copy_tx
                        && self.foreground_epoch.accepts(generation)
                        && self
                            .attached
                            .as_ref()
                            .is_some_and(|current| game::foreground_pid() == Some(current.game.pid))
                        && let Some(action) = self.windows.notices.choose(click)
                    {
                        let _ = tx.try_send(CopyNoticeInput::Action(action));
                    }
                    continue;
                }
                MenuInput::CopyNotices {
                    notices,
                    outcome,
                    completed,
                } => {
                    self.windows.notices.reconcile_copies(notices, completed);
                    if let Some(notice) = outcome {
                        self.windows.notices.publish(notice);
                    }
                    continue;
                }
                reload @ (MenuInput::SearchReloaded(_) | MenuInput::GuideReloadFailed) => {
                    if let MenuInput::SearchReloaded(result) = reload {
                        let notice = apply_search_reload(
                            &mut self.menu_state,
                            &mut self.paste_state,
                            &mut self.search,
                            result,
                        );
                        self.windows.notices.push(notice);
                    } else {
                        self.menu_state.invalidate(&mut self.paste_state);
                    }
                    self.calibration.pending = None;
                    self.foreground_epoch.foreground(false);
                    self.worker.set_foreground(false);
                    self.worker
                        .set_foreground(self.model.read_with(cx, |m, _| m.debug.game_foreground));
                    reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                    continue;
                }
                MenuInput::TemplatesReloaded(update) => {
                    *refresh_targets = true;
                    for notice in self.template_revision.apply(update, &mut self.templates) {
                        self.windows.notices.push(notice);
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::EscapeLongPress,
                    generation,
                } => {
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
                        let campaign_timer = self
                            .model
                            .read_with(cx, |m, _| m.session.campaign_timer_enabled());
                        match OpenMenuWidget::open(
                            cx,
                            current,
                            generation,
                            campaign_timer,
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
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::DismissEscapeMenu { id },
                    ..
                } => {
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
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::GemCutEscape { id },
                    generation,
                } => {
                    if let Some(popup) = self.overlays.gem_cut.take_if(|popup| {
                        popup.generation == generation && popup.id().as_u64() == id
                    }) {
                        popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::GemCutAlt { id, held },
                    generation,
                } => {
                    if let Some(popup) =
                        self.overlays.gem_cut.as_mut().filter(|popup| {
                            popup.generation == generation && popup.id().as_u64() == id
                        })
                    {
                        popup.alt_held = held;
                    }
                    continue;
                }
                MenuInput::MenuWidgetPicked { window, command } => {
                    let Some(popup) = self
                        .overlays
                        .menu_widget
                        .take_if(|popup| popup.visible_window() == Some(window))
                    else {
                        continue;
                    };
                    let generation = popup.generation;
                    popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                    if self.foreground_epoch.accepts(generation)
                        && self.attached.as_ref().is_some_and(Attached::in_foreground)
                        && let Some(command) = command
                        && self.handle_widget_command(cx, command, generation)
                    {
                        return true;
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Foreground(true),
                    generation,
                } => {
                    let foreground = self.foreground_epoch.accepts(generation)
                        && self.attached.as_ref().is_some_and(Attached::in_foreground);
                    if take_pending_cheatsheet_open(&mut self.pending_cheatsheet_open, foreground) {
                        self.open_cheatsheet(cx);
                    }
                    if foreground {
                        self.sync_pending_map_tracker_open(cx);
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Foreground(false),
                    ..
                } => {
                    self.map_tracker_foreground_lost(cx);
                    self.overlays.guide_hint.close(cx);
                    self.overlays.close_map_info(cx);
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
                        popup.close(cx);
                    }
                    if let Some(popup) = self.overlays.gem_cut.take() {
                        popup.close(cx, hook);
                    }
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
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::DismissItemMenu { id },
                    generation,
                } => {
                    if self.foreground_epoch.accepts(generation)
                        && self
                            .overlays
                            .map_info
                            .as_ref()
                            .is_some_and(|(popup, _)| popup.dismiss_id() == id)
                    {
                        self.overlays.close_map_info(cx);
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: event @ HookEvent::ModeEnded(EndedMode::Wheel { .. }),
                    ..
                } => {
                    omni::on_hook_event(
                        &mut self.menu_state,
                        &mut self.paste_state,
                        event,
                        &self.search,
                        false,
                    );
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::ModeEnded(EndedMode::Tree),
                    ..
                } => {
                    let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
                    if hook.is_none_or(|hook| hook.mode() != Mode::Tree) {
                        self.overlays.tree.close(cx, hook);
                    }
                    continue;
                }
                MenuInput::TreeLoaded(data) => {
                    let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
                    let font_size = self
                        .settings_wiring
                        .settings
                        .read_with(cx, |s, _| s.ui().font_size);
                    if let Some(target) = self.attached.as_ref().and_then(|a| {
                        a.tree_target(
                            &self.app_state.saved.value,
                            font_size,
                            self.foreground_epoch.current(),
                        )
                    }) {
                        match self.overlays.tree.loaded(cx, &self.model, data, &target) {
                            Ok(Some(rect)) => {
                                let active_slot =
                                    self.model.read_with(cx, |m, _| m.session.active_slot());
                                self.placement_save = self.app_state.save_tree_rect(
                                    rect,
                                    active_slot,
                                    &self.app_file,
                                    self.queue.borrow().as_ref(),
                                );
                            }
                            Ok(None) => {}
                            Err(notice) => self.windows.notices.push(notice),
                        }
                    } else {
                        self.overlays.tree.close(cx, hook);
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Action { action, .. },
                    generation,
                } if TreeOverlay::handles(action.key) => {
                    if self.overlays.tree.active() {
                        let font_size = self
                            .settings_wiring
                            .settings
                            .read_with(cx, |s, _| s.ui().font_size);
                        if let Some(target) = self.attached.as_ref().and_then(|a| {
                            a.tree_target(&self.app_state.saved.value, font_size, generation)
                        }) {
                            match self.overlays.tree.action(cx, &self.model, action, &target) {
                                Ok(Some(rect)) => {
                                    let active_slot =
                                        self.model.read_with(cx, |m, _| m.session.active_slot());
                                    self.placement_save = self.app_state.save_tree_rect(
                                        rect,
                                        active_slot,
                                        &self.app_file,
                                        self.queue.borrow().as_ref(),
                                    );
                                }
                                Ok(None) => {}
                                Err(notice) => self.windows.notices.push(notice),
                            }
                        }
                    }
                    continue;
                }
                MenuInput::Hook {
                    event:
                        HookEvent::Mouse(MouseEvent::Button {
                            button,
                            down,
                            point,
                        }),
                    generation,
                } => {
                    if self.foreground_epoch.accepts(generation) {
                        let font_size = self
                            .settings_wiring
                            .settings
                            .read_with(cx, |s, _| s.ui().font_size);
                        if let Some(target) = self.attached.as_ref().and_then(|a| {
                            a.tree_target(&self.app_state.saved.value, font_size, generation)
                        }) && let Some(change) =
                            self.overlays.tree.button(cx, button, down, point, &target)
                        {
                            let active_slot =
                                self.model.read_with(cx, |m, _| m.session.active_slot());
                            self.placement_save = match change {
                                TreeButtonAction::Moved(rect) => self.app_state.save_tree_rect(
                                    rect,
                                    active_slot,
                                    &self.app_file,
                                    self.queue.borrow().as_ref(),
                                ),
                                TreeButtonAction::Reset { rect, scale } => {
                                    self.app_state.save_tree_rect_and_scale(
                                        rect,
                                        scale,
                                        active_slot,
                                        &self.app_file,
                                        self.queue.borrow().as_ref(),
                                    )
                                }
                            };
                        }
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Mouse(MouseEvent::TreeWheel { kind, up }),
                    generation,
                } => {
                    if self.foreground_epoch.accepts(generation) {
                        match kind {
                            TreeWheel::Resize => {
                                let font_size = self
                                    .settings_wiring
                                    .settings
                                    .read_with(cx, |s, _| s.ui().font_size);
                                if let Some(target) = self.attached.as_ref().and_then(|a| {
                                    a.tree_target(
                                        &self.app_state.saved.value,
                                        font_size,
                                        generation,
                                    )
                                }) && let Some((scale, rect)) =
                                    self.overlays.tree.zoom(cx, &target, up)
                                {
                                    let active_slot =
                                        self.model.read_with(cx, |m, _| m.session.active_slot());
                                    self.placement_save = self.app_state.save_tree_rect_and_scale(
                                        rect,
                                        scale,
                                        active_slot,
                                        &self.app_file,
                                        self.queue.borrow().as_ref(),
                                    );
                                }
                            }
                            TreeWheel::Opacity => {
                                if self.attached.as_ref().is_some_and(|a| a.in_foreground()) {
                                    let opacity = self.app_state.saved.value.tree_opacity;
                                    if let Some(next) =
                                        self.overlays.tree.set_opacity(cx, opacity, up)
                                    {
                                        let active_slot = self
                                            .model
                                            .read_with(cx, |m, _| m.session.active_slot());
                                        self.placement_save = self.app_state.save_tree_opacity(
                                            next,
                                            active_slot,
                                            &self.app_file,
                                            self.queue.borrow().as_ref(),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                MenuInput::Omni(input) => {
                    let Some(effect) = self.handle_omni_input(cx, input) else {
                        continue;
                    };
                    effect
                }
                MenuInput::OmniDeadline => {
                    let epoch = self.foreground_epoch.current();
                    let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) else {
                        self.menu_state.clear_omni();
                        continue;
                    };
                    if !hook_inbox_drained(current.hook_rx.as_ref()) {
                        continue;
                    }
                    if !self.model.read_with(cx, |m, _| m.debug.game_foreground) {
                        self.menu_state.clear_omni();
                        continue;
                    }
                    if !self.menu_state.omni_timer(epoch, tick_ms(), omni_long_ms) {
                        continue;
                    }
                    self.resolve_omni(cx, epoch)
                }
                MenuInput::Paste(PasteOutcome::WriteFailed { error }) => {
                    self.windows.notices.push(write_failed_notice(error));
                    continue;
                }
                MenuInput::Paste(PasteOutcome::PostSendWarning { notice }) => {
                    self.windows.notices.push(notice);
                    continue;
                }
                MenuInput::Paste(PasteOutcome::ChatFailed { error, elevation }) => {
                    self.windows.notices.push(UiNotice::new(
                        "chat-macro",
                        format!("채팅 매크로 실패: {error}"),
                        NoticeLevel::Error,
                    ));
                    if let Some(notice) = elevation {
                        self.windows.notices.push(notice);
                    }
                    continue;
                }
                MenuInput::Paste(PasteOutcome::InputBlocked { id, notice }) => {
                    if let Some(id) = id {
                        self.handle_paste_outcome(cx, PasteOutcome::Cancelled { id });
                    }
                    self.windows.notices.push(notice);
                    continue;
                }
                MenuInput::Paste(outcome) if outcome.is_copy() => {
                    let epoch = self.foreground_epoch.current();
                    if !self.attached.as_ref().is_some_and(Attached::in_foreground)
                        || !self.model.read_with(cx, |m, _| m.debug.game_foreground)
                        || !self.menu_state.omni_copy_outcome(outcome, epoch)
                    {
                        continue;
                    }
                    self.resolve_omni(cx, epoch)
                }
                MenuInput::Paste(outcome) => {
                    self.handle_paste_outcome(cx, outcome);
                    continue;
                }
                MenuInput::ToggleCheatSheet => {
                    self.toggle_cheatsheet(cx);
                    continue;
                }
                MenuInput::CheatSheet {
                    window_id,
                    generation,
                    event: CheatSheetEvent::Close,
                } if self.foreground_epoch.accepts(generation)
                    && self
                        .overlays
                        .cheatsheet
                        .as_ref()
                        .is_some_and(|popup| popup.id() == window_id) =>
                {
                    self.close_cheatsheet(cx);
                    continue;
                }
                MenuInput::MapTracker {
                    window_id,
                    generation,
                    event,
                } => {
                    self.handle_map_tracker_event(cx, window_id, generation, event);
                    continue;
                }
                MenuInput::MapInfo {
                    window_id,
                    generation,
                    event,
                } if self.foreground_epoch.accepts(generation)
                    && self
                        .overlays
                        .map_info
                        .as_ref()
                        .is_some_and(|(popup, _)| popup.id() == window_id) =>
                {
                    let links = self.overlays.close_map_info(cx);
                    if matches!(event, MapInfoEvent::OpenItemLinks)
                        && self.attached.as_ref().is_some_and(Attached::in_foreground)
                        && self.model.read_with(cx, |m, _| m.debug.game_foreground)
                        && let Some(links) = links.filter(|links| !links.entries.is_empty())
                    {
                        MenuEffect::ItemMenu(links)
                    } else {
                        continue;
                    }
                }
                MenuInput::Hook {
                    event: event @ HookEvent::Action { .. },
                    ..
                } => {
                    let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
                    let effect = omni::on_hook_event(
                        &mut self.menu_state,
                        &mut self.paste_state,
                        event,
                        &self.search,
                        self.calibration.is_active() || self.slots.borrow().is_open(),
                    );
                    if !matches!(effect, MenuEffect::None) {
                        self.paste_state.clear();
                        reset_wheel(hook);
                    }
                    effect
                }
                MenuInput::ItemPicked {
                    window,
                    index,
                    generation,
                } if self.foreground_epoch.accepts(generation)
                    && self.overlays.item_menu.as_ref().is_some_and(|popup| {
                        popup.window.handle().window_id() == window
                            && popup.placed.is_some()
                            && index < popup.choices.len()
                    })
                    && self.model.read_with(cx, |m, _| m.debug.game_foreground)
                    && self.attached.as_ref().is_some_and(Attached::in_foreground) =>
                {
                    self.handle_item_picked(cx, index);
                    continue;
                }
                MenuInput::GemCutSearch { window, pattern }
                    if self.overlays.gem_cut.as_ref().is_some_and(|popup| {
                        popup.id() == window
                            && popup.visible()
                            && self.foreground_epoch.accepts(popup.generation)
                    }) && self.attached.as_ref().is_some_and(Attached::in_foreground)
                        && self.model.read_with(cx, |m, _| m.debug.game_foreground) =>
                {
                    submit_search(
                        self.paste_state
                            .pick_generated("젬 세공 검색".into(), vec![pattern]),
                        &self.worker,
                        &mut self.windows.notices,
                    );
                    continue;
                }
                MenuInput::Ui {
                    event:
                        SearchMenuEvent::Pick {
                            list_id,
                            entry_index,
                        },
                    generation,
                } if self.foreground_epoch.accepts(generation)
                    && !self.slots.borrow().is_open() =>
                {
                    if self.menu_state.open.take().is_some()
                        && self.attached.is_some()
                        && self.model.read_with(cx, |m, _| m.debug.game_foreground)
                    {
                        submit_search(
                            self.paste_state.pick(&self.search, &list_id, entry_index),
                            &self.worker,
                            &mut self.windows.notices,
                        );
                    }
                    continue;
                }
                MenuInput::Acquire {
                    id,
                    event,
                    generation,
                } if self.foreground_epoch.accepts(generation)
                    && self
                        .attached
                        .as_ref()
                        .is_some_and(|a| game::foreground_pid() == Some(a.game.pid))
                    && self
                        .paste_state
                        .popup
                        .as_ref()
                        .is_some_and(|p| p.generation == id)
                    && self.model.read_with(cx, |m, _| m.debug.game_foreground) =>
                {
                    self.handle_acquire_input(cx, id, event);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Mouse(MouseEvent::Wheel { up, epoch }),
                    generation,
                } if self.foreground_epoch.accepts(generation)
                    && !self.slots.borrow().is_open() =>
                {
                    match self.paste_state.step_for_epoch(up, epoch) {
                        Some(Ok(request)) if self.paste_state.is_purchase_sequence() => {
                            self.worker.submit_purchase(request);
                        }
                        request => submit_search(request, &self.worker, &mut self.windows.notices),
                    }
                    continue;
                }
                MenuInput::Ui {
                    event: SearchMenuEvent::Calibrate,
                    generation,
                } if self.foreground_epoch.accepts(generation)
                    && !self.slots.borrow().is_open() =>
                {
                    if self.attached.is_none() {
                        self.menu_state.invalidate(&mut self.paste_state);
                        self.windows.notices.push(calibration_notice(
                            "게임에 연결된 뒤 보정할 수 있습니다",
                            NoticeLevel::Error,
                        ));
                        continue;
                    }
                    if self.calibration.context.is_some() {
                        continue;
                    }
                    menu_anchor = (self.menu_state.open == Some(omni::MenuRequest::All))
                        .then_some(self.windows.menu_rect);
                    self.menu_state.invalidate(&mut self.paste_state);
                    reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                    self.calibration.pending = None;
                    omni::open_calibration_targets(&mut self.menu_state)
                }
                MenuInput::Ui {
                    event: SearchMenuEvent::CalibrateTarget { id },
                    generation,
                } if self.foreground_epoch.accepts(generation)
                    && !self.slots.borrow().is_open()
                    && matches!(
                        self.menu_state.open,
                        Some(omni::MenuRequest::CalibrationTargets(_))
                    )
                    && self.model.read_with(cx, |m, _| m.debug.game_foreground) =>
                {
                    self.menu_state.invalidate(&mut self.paste_state);
                    reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                    let target = omni::calibration_targets(&self.search, self.app_state.game)
                        .into_iter()
                        .find(|target| target.id == id);
                    if let Some(target) = target
                        && self.calibration.context.is_none()
                    {
                        match start_calibration(
                            self.attached.as_ref(),
                            &mut self.menu_state,
                            self.foreground_epoch.current(),
                            target,
                        ) {
                            Ok(request) => self.calibration.pending = Some(request),
                            Err(notice) => self.windows.notices.push(notice),
                        }
                    }
                    continue;
                }
                MenuInput::Calibration { event, generation }
                    if self.foreground_epoch.accepts(generation)
                        && self.calibration.context.is_some() =>
                {
                    self.handle_calibration_event(cx, event);
                    continue;
                }
                MenuInput::CalibrationSaved { id, name, result } => {
                    self.calibration.save = None;
                    match result {
                        Ok(update) => {
                            if self.calibration.id == id {
                                self.calibration.context = None;
                                self.calibration.view.update(cx, |view, cx| view.clear(cx));
                            }
                            self.windows.notices.push(calibration_notice(
                                format!("{name} 보정을 저장했습니다"),
                                NoticeLevel::Info,
                            ));
                            *refresh_targets = true;
                            for notice in self.template_revision.apply(update, &mut self.templates)
                            {
                                self.windows.notices.push(notice);
                            }
                        }
                        Err(error) => self.windows.notices.push(calibration_notice(
                            format!("보정 저장 실패: {error}"),
                            NoticeLevel::Error,
                        )),
                    }
                    continue;
                }
                MenuInput::Capture { id, result } => {
                    if self
                        .calibration
                        .pending
                        .as_ref()
                        .is_some_and(|pending| pending.id == id)
                    {
                        self.handle_calibration_capture(cx, id, result, guide_client_changed);
                        continue;
                    }
                    if !self.attached.as_ref().is_some_and(Attached::in_foreground) {
                        continue;
                    }
                    let epoch = self.foreground_epoch.current();
                    if !self.model.read_with(cx, |m, _| m.debug.game_foreground)
                        || !self.menu_state.complete_capture(id, epoch, result)
                    {
                        continue;
                    }
                    self.resolve_omni(cx, epoch)
                }
                _ => continue,
            };
            self.apply_menu_effect(cx, effect, menu_anchor, refresh_targets);
        }
        false
    }
}
