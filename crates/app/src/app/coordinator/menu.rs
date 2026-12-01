use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

use exile_core::{
    chat_macros,
    detect::CaptureMethod,
    game::Game,
    geometry::PhysicalRect,
    input::{Action, ActionKey, ActionPhase, Mode},
    item_text,
};
use exile_platform::{
    game,
    hook::{EndedMode, HookEvent, HookHandle, MouseEvent, TreeWheel, tick_ms, wheel_epoch},
    instance::open_url,
    mouse_pos::cursor_physical,
    send, window,
};
use gpui::AsyncApp;

use super::Coordinator;
use crate::{
    app::{
        MenuInput, OmniBarriers, OmniCommand, OmniInput, hook_inbox_drained,
        item_menu::{ItemMenuChoice, OpenItemMenu, take_dismissed_item_menu},
        lab_import::POELAB,
        menu_widget::OpenMenuWidget,
        omni_fallback,
        pumps::{
            CopyNoticeInput, DebugRecording, OmniProfileSink, apply_log_event, apply_search_reload,
            sample_campaign_timer,
        },
        route_omni_press, saved_at,
        settings_door::{NativeSettings, settings_input, settings_open_failed},
        slots::{
            ImportErrorRoute, ImportOrigin, SlotImportError, guide_select_allowed,
            guide_select_input, import_error_route,
        },
        take_menu_input,
        windows::{
            Attached, PANEL_CALIBRATE, PANEL_DEBUG, PANEL_GUIDE_SELECT, PANEL_SEARCH,
            attached_context, calibration_notice, finish_calibration_capture, menu_rect,
            reset_wheel, start_calibration, submit_search,
        },
    },
    capture_worker::{CaptureJob, CaptureResult, current_context},
    omni::{self, MenuEffect},
    overlay::request_place,
    paste::PasteOutcome,
    restart,
    session::{NoticeLevel, UiNotice},
    slots::{ImportToken, ImportedPob},
    tray::TrayCommand,
    ui::{
        acquire_popup::{AcquireWindow, Input as AcquireInput},
        calibrate::{CalibrateEvent, validate_context},
        gem_cut::{GemCutView, GemCutWindow},
        gem_links::{GemLinksView, GemLinksWindow},
        menu_widget::WidgetCommand,
        search_menu::{SearchMenuEvent, menu_width, rows_for, window_height},
        theme,
        toast::PublishedNotice,
        tree_view::{TreeButtonAction, TreeOverlay},
    },
    watch,
};

impl Coordinator {
    /// 디버그 강제 다시 그리기: 세션을 바꾼 입력마다 전경 실행기를 양보해 그 사이 렌더링이 돌게 한다.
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
            // A slot import can change the session while this queue is drained.
            // Observe the generation before each event and before reading Done.
            let generation = self.model.read_with(cx, |model, _| {
                self.paste_state.sync_popup(&model.session);
                model.session.view_generation()
            });
            if self
                .menu_state
                .sync_view_generation(&mut self.paste_state, generation)
            {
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
                self.close_transient_overlays(cx);
                continue;
            }
            let mut menu_anchor: Option<PhysicalRect> = None;
            let effect = match event {
                MenuInput::Log(event) => {
                    self.lab.on_log(&event);
                    let hook = self
                        .attached
                        .as_ref()
                        .and_then(|a| a.hook.as_deref())
                        .map(|hook| hook as &dyn OmniProfileSink);
                    let entered_coast = self.model.update(cx, |model, cx| {
                        if matches!(event, exile_core::log::LogEvent::AreaGenerated { .. }) {
                            sample_campaign_timer(model, model.debug.game_foreground);
                        }
                        let entered = apply_log_event(&mut model.session, &event, tick_ms(), hook);
                        cx.notify();
                        entered
                    });
                    if entered_coast {
                        // 방금 꺼낸 입력이 대기 칸을 비웠다. 다음 입력으로 선택 창 열기를 처리한다.
                        debug_assert!(self.ready_menu.is_none());
                        self.ready_menu = Some(MenuInput::CoastEntered);
                    }
                    self.yield_for_forced_redraw(cx).await;
                    continue;
                }
                MenuInput::StartPatch(patch) => {
                    self.model.update(cx, |model, cx| {
                        model.session.apply_start_patch(patch.as_deref());
                        cx.notify();
                    });
                    log::info!("start patch={}", patch.as_deref().unwrap_or("unknown"));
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
                    event: HookEvent::Foreground(false),
                    ..
                } => {
                    self.overlays.guide_hint.close(cx);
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
                    self.windows.notices.push(UiNotice::new(
                        "item-level",
                        error,
                        NoticeLevel::Error,
                    ));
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
                MenuInput::Paste(
                    outcome @ (PasteOutcome::Copied { id, .. }
                    | PasteOutcome::CopyFailed { id, .. }),
                ) => {
                    let epoch = self.foreground_epoch.current();
                    if !self.attached.as_ref().is_some_and(Attached::in_foreground) {
                        continue;
                    }
                    let (text, error) = match outcome {
                        PasteOutcome::Copied { text, .. } => (text, None),
                        PasteOutcome::CopyFailed { error, .. } => (None, Some(error)),
                        _ => unreachable!("복사 결과"),
                    };
                    if !self.model.read_with(cx, |m, _| m.debug.game_foreground)
                        || !self.menu_state.omni_copy(id, epoch, text)
                    {
                        continue;
                    }
                    if let Some(error) = error {
                        self.menu_state.clear_omni();
                        self.windows.notices.push(UiNotice::new(
                            "paste",
                            error,
                            NoticeLevel::Error,
                        ));
                        continue;
                    }
                    self.resolve_omni(cx, epoch)
                }
                MenuInput::Paste(outcome) => {
                    self.handle_paste_outcome(cx, outcome);
                    continue;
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
                    submit_search(
                        self.paste_state.step_for_epoch(up, epoch),
                        &self.worker,
                        &mut self.windows.notices,
                    );
                    continue;
                }
                MenuInput::Ui {
                    event: SearchMenuEvent::Calibrate,
                    generation,
                } if self.foreground_epoch.accepts(generation)
                    && !self.slots.borrow().is_open() =>
                {
                    // 전체 목록의 `화면 보정`과 트레이가 같은 경로다. 화면은 대상을 고른 뒤에만 잡는다.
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
                    // 메뉴에서 눌렀다면 같은 자리에, 트레이라면 기본 자리에 연다.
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

    fn handle_widget_command(
        &mut self,
        cx: &mut AsyncApp,
        command: WidgetCommand,
        generation: u64,
    ) -> bool {
        let key = match command {
            WidgetCommand::Settings => ActionKey::ToggleSettings,
            WidgetCommand::Guide => ActionKey::ToggleGuide,
            WidgetCommand::GuideSelect => ActionKey::ToggleGuideSelect,
            WidgetCommand::Calibrate => {
                return self.handle_tray_command(cx, TrayCommand::Calibrate);
            }
            WidgetCommand::Quit => return self.handle_tray_command(cx, TrayCommand::Quit),
            WidgetCommand::ToggleTimer | WidgetCommand::ResetTimer => {
                let result = self.model.update(cx, |model, cx| {
                    let result = if matches!(command, WidgetCommand::ToggleTimer) {
                        sample_campaign_timer(model, model.debug.game_foreground);
                        let result = model
                            .session
                            .toggle_campaign_timer(|| saved_at(SystemTime::now()));
                        sample_campaign_timer(model, model.debug.game_foreground);
                        result
                    } else {
                        model.session.reset_campaign_timer()
                    };
                    if matches!(result, Ok(true)) {
                        cx.notify();
                    }
                    result
                });
                if let Err(notice) = result {
                    self.windows.notices.push(notice);
                }
                return false;
            }
            WidgetCommand::Restart => {
                match restart::spawn_without_settings() {
                    Ok(()) => self.ready_menu = Some(MenuInput::RestartStarted),
                    Err(error) => self.windows.notices.push(UiNotice::new(
                        "restart",
                        format!("다시 시작하지 못했습니다: {error}"),
                        NoticeLevel::Error,
                    )),
                }
                return false;
            }
        };
        // 단축키와 같은 검증 및 명령 경로로 보낸다.
        self.ready_menu = Some(MenuInput::Hook {
            event: HookEvent::Action {
                action: Action {
                    key,
                    phase: ActionPhase::Press,
                },
                at: tick_ms(),
            },
            generation,
        });
        false
    }

    fn handle_slot_import(
        &mut self,
        cx: &mut AsyncApp,
        token: ImportToken,
        result: std::result::Result<ImportedPob, SlotImportError>,
        origin: ImportOrigin,
    ) {
        let stamp = saved_at(SystemTime::now());
        let result = self.model.update(cx, |model, cx| {
            let result =
                self.slots
                    .borrow_mut()
                    .finish_import(&mut model.session, token, result, &stamp);
            cx.notify();
            result
        });
        if let Err(notice) = result {
            let open = self.settings_door.open.as_ref();
            match import_error_route(origin, open.map(|(id, _)| *id)) {
                ImportErrorRoute::Notice => self.windows.notices.push(notice),
                ImportErrorRoute::SettingsLine => {
                    if let Some((_, w)) = open {
                        w.character
                            .update(cx, |v, cx| v.set_error(Some(notice.text), cx));
                    }
                }
                ImportErrorRoute::Discard => {}
            }
        }
    }

    fn handle_omni_input(&mut self, cx: &mut AsyncApp, input: OmniInput) -> Option<MenuEffect> {
        let current = self.attached.as_ref().expect("연결");
        let hook = current.hook.as_deref();
        let calibrating = self.calibration.is_active();
        let selector_open = self.slots.borrow().is_open();
        if matches!(input.phase, ActionPhase::Press | ActionPhase::Pending) {
            let cursor = cursor_physical();
            self.overlays.tree.close(cx, hook);
            let fallback = self
                .model
                .read_with(cx, |model, _| omni_fallback(&model.session));
            route_omni_press(
                &mut self.menu_state,
                input,
                cursor,
                OmniBarriers {
                    calibrating,
                    selector_open,
                    links_open: self.overlays.gem_links.is_some()
                        || self.overlays.gem_cut.is_some(),
                    fallback,
                },
                (&self.search, &self.templates),
                || attached_context(current),
                |command| match command {
                    OmniCommand::CloseLinks => {
                        if let Some(popup) = self.overlays.gem_links.take() {
                            popup.close(cx);
                        }
                        if let Some(popup) = self.overlays.gem_cut.take() {
                            popup.close(cx, hook);
                        }
                    }
                    OmniCommand::CloseSelector => self.model.update(cx, |model, _| {
                        self.slots.borrow_mut().close(&mut model.session)
                    }),
                    OmniCommand::ResetPaste => {
                        self.paste_state.clear();
                        reset_wheel(hook);
                    }
                    OmniCommand::Copy(id) => {
                        self.worker.copy(id, self.settings.timing.copy_wait_ms)
                    }
                    OmniCommand::Detect {
                        id,
                        targets,
                        client_size,
                    } => {
                        self.detection_ticket = hook.map(HookHandle::mode_ticket);
                        current.capture.as_ref().expect("캡처 작업자").submit(
                            id,
                            CaptureJob::Detect {
                                targets,
                                client_size,
                                tolerance: self.settings.capture.tolerance.min(255) as u8,
                                save_failed: self
                                    .settings
                                    .debug
                                    .save_failed_captures
                                    .then(|| self.dirs.logs.join("failed-captures")),
                            },
                        );
                    }
                },
            );
            Some(MenuEffect::None)
        } else if !calibrating
            && !selector_open
            && self.menu_state.omni_hold(
                input.generation,
                input.phase,
                input.at,
                self.settings.timing.omni_long_press_ms,
            )
        {
            Some(self.resolve_omni(cx, input.generation))
        } else {
            None
        }
    }

    fn resolve_omni(&mut self, cx: &mut AsyncApp, generation: u64) -> MenuEffect {
        let current = self.attached.as_ref().expect("연결");
        self.model.read_with(cx, |model, _| {
            let pack = model.session.pack().as_ref();
            self.menu_state.omni_effect(
                generation,
                |clip| item_text::parse(clip, pack).map(|item| (item, pack)),
                &self.search,
                || attached_context(current),
                &self.templates,
            )
        })
    }

    fn handle_paste_outcome(&mut self, cx: &mut AsyncApp, outcome: PasteOutcome) {
        let was_wheel = self.paste_state.wheel.is_some();
        let foreground = self
            .attached
            .as_ref()
            .is_some_and(|a| game::foreground_pid() == Some(a.game.pid))
            && self.model.read_with(cx, |m, _| m.debug.game_foreground);
        let purchase = self.model.read_with(cx, |model, _| {
            self.paste_state
                .ready_purchase(&outcome, &model.session, foreground)
                .cloned()
        });
        let mut can_open = true;
        if let Some(purchase) = purchase {
            if let Some(old) = self.overlays.acquire.take() {
                old.close(cx);
            }
            let current = self.attached.as_ref().expect("foreground attachment");
            match AcquireWindow::open(
                cx,
                &self.model,
                purchase,
                current.rect,
                current.scale,
                current.hook.as_ref(),
                &self.acquire_input,
            ) {
                Ok(window) => self.overlays.acquire = Some(window),
                Err(error) => {
                    can_open = false;
                    self.windows.notices.push(UiNotice::new(
                        "purchase-popup",
                        error.to_string(),
                        NoticeLevel::Error,
                    ));
                }
            }
        }
        let notice = if can_open {
            self.model.read_with(cx, |model, _| {
                self.paste_state
                    .complete(outcome, &model.session, foreground)
            })
        } else {
            self.paste_state.outcome(outcome)
        };
        if let Some(notice) = notice {
            if !was_wheel && let Some(wheel) = self.paste_state.wheel.as_mut() {
                if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) {
                    self.overlays.tree.close(cx, Some(hook));
                    wheel.epoch = Some(wheel_epoch(hook.set_mode(Mode::Wheel)));
                } else {
                    self.paste_state.clear();
                    return;
                }
            }
            self.windows.notices.push(notice);
        }
    }

    fn handle_chat_macro(&mut self, cx: &mut AsyncApp, action: Action, generation: u64) {
        let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) else {
            return;
        };
        let settings = &self.settings.chat_macros;
        let hook = current.hook.as_deref();
        if action.phase == ActionPhase::Short {
            let command = match action.key {
                ActionKey::FastTravel => Some(chat_macros::fast_travel_short()),
                ActionKey::CustomMacros => chat_macros::custom_short(settings),
                _ => None,
            };
            if let Some(command) = command {
                if let Some(popup) = self.overlays.item_menu.take() {
                    popup.close(cx, hook);
                }
                self.worker.submit_chat(command.to_owned());
            }
            return;
        }
        let commands = match (action.key, action.phase) {
            (ActionKey::FastTravel, ActionPhase::Long) => {
                chat_macros::fast_travel_menu(settings, self.settings.game)
            }
            (ActionKey::CustomMacros, ActionPhase::Long) => {
                chat_macros::custom_menu(settings).to_vec()
            }
            _ => return,
        };
        if commands.is_empty() {
            return;
        }
        if let Some(popup) = self.overlays.item_menu.take() {
            popup.close(cx, hook);
        }
        if let Some(popup) = self.overlays.menu_widget.take() {
            popup.close(cx, hook);
        }
        if let Some(popup) = self.overlays.gem_cut.take() {
            popup.close(cx, hook);
        }
        self.menu_state.open = None;
        match OpenItemMenu::open_commands(cx, commands, current, generation, self.menu_tx.clone()) {
            Ok(popup) => self.overlays.item_menu = Some(popup),
            Err(error) => log::warn!("채팅 매크로 메뉴 열기 실패: {error}"),
        }
    }

    fn handle_item_picked(&mut self, cx: &mut AsyncApp, index: usize) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        let mut popup = self.overlays.item_menu.take().expect("열린 아이템 메뉴");
        let choice = popup.choices.swap_remove(index);
        popup.close(cx, hook);
        let poelab = matches!(&choice, ItemMenuChoice::Link(link) if link.urls.iter().any(|url| url == POELAB));
        let link = match choice {
            ItemMenuChoice::Link(link) => link,
            ItemMenuChoice::Chat(command) => {
                self.worker.submit_chat(command);
                return;
            }
        };
        match link.open(open_url) {
            Ok(level) => {
                if let Some(level) = level {
                    self.worker.write(level);
                }
                if poelab {
                    self.start_lab_import(cx);
                }
            }
            Err(error) => {
                log::warn!("아이템 링크 열기 실패: {error}");
                self.windows.notices.push(UiNotice::new(
                    "item-url",
                    "주소를 열지 못했습니다",
                    NoticeLevel::Error,
                ));
            }
        }
    }

    fn handle_acquire_input(&mut self, cx: &mut AsyncApp, id: u64, event: AcquireInput) {
        let Some(window) = self
            .overlays
            .acquire
            .as_mut()
            .filter(|window| window.generation == id && window.visible())
        else {
            return;
        };
        match event {
            AcquireInput::Close => self.paste_state.popup = None,
            AcquireInput::Drag(point) => window.start_drag(point),
            AcquireInput::Release(point) => window.release(point),
            AcquireInput::Toggle(index) => {
                let result = self.model.update(cx, |model, cx| {
                    let result = self.paste_state.toggle(&mut model.session, id, index);
                    if matches!(result, Ok(true)) {
                        cx.notify();
                    }
                    result
                });
                match result {
                    Ok(true) => window.toggle(index, cx),
                    Err(error) => self.windows.notices.push(error),
                    Ok(false) => {}
                }
            }
        }
    }

    fn handle_calibration_event(&mut self, cx: &mut AsyncApp, event: CalibrateEvent) {
        if matches!(event, CalibrateEvent::Cancel) {
            self.menu_state.capture.clear();
            self.calibration.cancel(cx);
            return;
        }
        if self.calibration.save.is_some() {
            return;
        }
        let Some(current) = self.attached.as_ref().filter(|current| {
            game::is_alive(&current.game) && game::foreground_pid() == Some(current.game.pid)
        }) else {
            return;
        };
        let context = attached_context(current);
        let captured = self.calibration.context.as_ref().expect("열린 보정 화면");
        let prepared: Result<_, String> = self.calibration.view.read_with(cx, |view, _| {
            let state = view.state.as_ref().ok_or("보정 화면이 닫혔습니다")?;
            validate_context(captured, &context, (state.image.width, state.image.height))?;
            if !state.can_save() {
                return Err("목록과 가로·세로 8픽셀 이상의 영역을 골라 주세요".into());
            }
            let target = state.target.as_ref().expect("저장 가능한 대상");
            let name = view.target_name().to_owned();
            Ok((
                exile_core::detect::CalibrationEntry {
                    id: target.clone(),
                    rect: state.rect.expect("저장 가능한 영역").into(),
                    context: captured.as_ref().expect("검사한 캡처 맥락").clone(),
                    saved_at: saved_at(SystemTime::now()),
                },
                state.template().ok_or("영역을 자를 수 없습니다")?,
                name,
            ))
        });
        let (entry, image, name) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                self.windows
                    .notices
                    .push(calibration_notice(error, NoticeLevel::Error));
                return;
            }
        };
        let store = Arc::clone(&self.template_store);
        let save_tx = self.menu_tx.clone();
        let id = self.calibration.id;
        self.calibration.save = Some(cx.background_executor().spawn(async move {
            let result = store.save(entry, &image);
            let _ = save_tx.try_send(MenuInput::CalibrationSaved { id, name, result });
        }));
    }

    fn handle_calibration_capture(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        result: CaptureResult,
        guide_client_changed: &mut bool,
    ) {
        let Some((captured, target)) = finish_calibration_capture(
            &mut self.menu_state,
            &mut self.calibration.pending,
            id,
            self.foreground_epoch.current(),
        ) else {
            return;
        };
        let Some(current) = self.attached.as_mut() else {
            return;
        };
        // 연결·전경·대상 세대를 모두 확인한 결과만 고정 화면을 연다.
        let foreground = game::foreground_pid() == Some(current.game.pid);
        match result {
            CaptureResult::FullClient(image) if foreground && game::is_alive(&current.game) => {
                let rect = game::client_rect(current.game.hwnd);
                let context = rect
                    .as_ref()
                    .map_err(|error| error.to_string())
                    .and_then(|rect| {
                        current_context(
                            CaptureMethod::GraphicsCapture,
                            current.game.hwnd,
                            (rect.width, rect.height),
                            game::dpi_scale(current.game.hwnd),
                        )
                    });
                match validate_context(&captured, &context, (image.width, image.height)) {
                    Ok(()) => {
                        current.rect = rect.expect("검사한 클라이언트 사각형");
                        current.scale = captured.as_ref().expect("검사한 캡처 맥락").scale;
                        *guide_client_changed = true;
                        cx.update(|cx| {
                            for index in [PANEL_DEBUG, PANEL_GUIDE_SELECT]
                                .into_iter()
                                .filter(|&index| self.shown[index])
                            {
                                self.windows.place(
                                    cx,
                                    &self.app_state.saved.value,
                                    current.rect,
                                    &[index],
                                );
                            }
                        });
                        self.calibration
                            .view
                            .update(cx, |view, cx| view.set_image(image, &target, cx));
                        self.model.update(cx, |model, cx| {
                            if model.debug.record_context(context.ok()) {
                                cx.notify();
                            }
                        });
                        self.calibration.context = Some(captured);
                        self.calibration.id = id;
                        if self.shown[PANEL_CALIBRATE] {
                            cx.update(|cx| request_place(cx, self.calibration.hwnd, current.rect));
                        }
                    }
                    Err(error) => self
                        .windows
                        .notices
                        .push(calibration_notice(error, NoticeLevel::Error)),
                }
            }
            CaptureResult::Error(error) => self.windows.notices.push(calibration_notice(
                format!("화면 캡처 실패: {error}"),
                NoticeLevel::Error,
            )),
            _ => {}
        }
    }

    fn apply_menu_effect(
        &mut self,
        cx: &mut AsyncApp,
        effect: MenuEffect,
        mut menu_anchor: Option<PhysicalRect>,
        refresh_targets: &mut bool,
    ) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        if matches!(effect, MenuEffect::Tree)
            && (self.model.read_with(cx, |model, _| model.session.game()) == Game::Poe2
                || self.detection_ticket != hook.map(HookHandle::mode_ticket))
        {
            return;
        }
        if effect.closes_tree() {
            self.overlays.tree.close(cx, hook);
        }
        if matches!(
            effect,
            MenuEffect::Open(_) | MenuEffect::GuideSelect | MenuEffect::PasteNow { .. }
        ) && let Some(popup) = self.overlays.gem_cut.take()
        {
            popup.close(cx, hook);
        }
        if matches!(
            effect,
            MenuEffect::Open(_)
                | MenuEffect::Tree
                | MenuEffect::GuideSelect
                | MenuEffect::ItemMenu(_)
                | MenuEffect::GemCut { .. }
                | MenuEffect::Purchase
                | MenuEffect::PasteNow { .. }
        ) && let Some(popup) = self.overlays.item_menu.take()
        {
            popup.close(cx, hook);
        }
        match effect {
            MenuEffect::Open(request) => {
                let current = self.attached.as_ref().expect("연결");
                let context = if matches!(request, omni::MenuRequest::CalibrationTargets(_)) {
                    *refresh_targets = false;
                    attached_context(current).ok()
                } else {
                    None
                };
                let rows = rows_for(&request, &self.search, &|id| {
                    self.templates.needs_calibration(id, context.as_ref())
                });
                if context.is_some() {
                    self.menu_state.last_context = context;
                }
                let font_size = cx.update(|cx| cx.global::<theme::Theme>().font_size);
                let width = menu_width(font_size, current.rect.width);
                let height = window_height(&rows, font_size);
                self.windows.menu_rect = menu_rect(current.rect, menu_anchor.take(), width, height);
                if self.shown[PANEL_SEARCH] {
                    cx.update(|cx| request_place(cx, self.menu_hwnd, self.windows.menu_rect));
                }
                self.menu.update(cx, |view, cx| view.set_rows(rows, cx));
            }
            MenuEffect::Purchase => {
                let request = self
                    .model
                    .read_with(cx, |model, _| self.paste_state.purchase(&model.session));
                submit_search(Some(request), &self.worker, &mut self.windows.notices);
            }
            MenuEffect::PasteNow {
                list_id,
                entry_index,
            } => {
                submit_search(
                    self.paste_state.pick(&self.search, &list_id, entry_index),
                    &self.worker,
                    &mut self.windows.notices,
                );
            }
            MenuEffect::GemLinks { target, cursor } => {
                let view = self.model.read_with(cx, |model, _| {
                    let session = &model.session;
                    let pack = session.pack();
                    let groups = omni::gem_link_groups(
                        session.active_pob(),
                        &session.active_state().skill_set_selection,
                        &target,
                        pack,
                    )?;
                    Ok::<_, UiNotice>(GemLinksView::new(pack, &target, groups))
                });
                match view {
                    Ok(view) => {
                        let current = self.attached.as_ref().expect("연결");
                        match GemLinksWindow::open(cx, view, current.rect, current.scale, cursor) {
                            Ok(popup) => self.overlays.gem_links = Some(popup),
                            Err(error) => log::warn!("젬 링크 창 열기 실패: {error}"),
                        }
                    }
                    Err(notice) => self.windows.notices.push(notice),
                }
            }
            MenuEffect::GemCut { kind, cursor } => {
                let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) else {
                    return;
                };
                let Some(hook) = hook else { return };
                let notice = |text| UiNotice::new("gem-cut", text, NoticeLevel::Info);
                if !cursor.is_some_and(|point| send::right_click_at(current.game.pid, point)) {
                    self.windows
                        .notices
                        .push(notice("미가공 젬에 커서를 두고 다시 눌러 주세요"));
                    return;
                }
                let tx = self.menu_tx.clone();
                let view = self.model.read_with(cx, |model, _| {
                    let session = &model.session;
                    let pob = session
                        .active_pob()
                        .ok_or_else(|| notice("PoB가 없습니다"))?;
                    GemCutView::new(
                        pob,
                        &session.active_state().skill_set_selection,
                        kind,
                        session.pack(),
                        move |window, pattern| {
                            let _ = tx.try_send(MenuInput::GemCutSearch { window, pattern });
                        },
                    )
                    .map_err(|error| {
                        UiNotice::new("gem-cut-regex", error.to_string(), NoticeLevel::Error)
                    })
                });
                match view {
                    Ok(view) => match GemCutWindow::open(
                        cx,
                        view,
                        current.rect,
                        current.scale,
                        hook,
                        self.foreground_epoch.current(),
                    ) {
                        Ok(popup) => self.overlays.gem_cut = Some(popup),
                        Err(error) => log::warn!("젬 세공 패널 열기 실패: {error}"),
                    },
                    Err(notice) => self.windows.notices.push(notice),
                }
            }
            MenuEffect::ItemMenu(menu) => {
                let current = self.attached.as_ref().expect("연결");
                match OpenItemMenu::open_links(
                    cx,
                    menu,
                    current,
                    self.foreground_epoch.current(),
                    self.menu_tx.clone(),
                ) {
                    Ok(popup) => self.overlays.item_menu = Some(popup),
                    Err(error) => log::warn!("아이템 링크 메뉴 열기 실패: {error}"),
                }
            }
            MenuEffect::GuideSelect => self
                .slots
                .borrow_mut()
                .open(&mut self.menu_state, &mut self.paste_state),
            MenuEffect::Tree => {
                self.menu_state.open = None;
                self.paste_state.clear();
                self.paste_state.popup = None;
                reset_wheel(hook);
                if std::mem::replace(&mut self.shown[PANEL_SEARCH], false) {
                    window::hide(self.menu_hwnd);
                }
                if let Some(popup) = self.overlays.gem_links.take() {
                    popup.close(cx);
                }
                if let Some(hook) = hook {
                    hook.set_acquire_rect(None);
                }
                if let Some(popup) = self.overlays.acquire.take() {
                    popup.close(cx);
                }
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
                }) && let Some(ticket) = self.detection_ticket.take()
                    && let Err(notice) = self.overlays.tree.open(cx, &self.model, &target, ticket)
                {
                    self.windows.notices.push(notice);
                }
            }
            MenuEffect::Notice(notice) => self.windows.notices.push(notice),
            MenuEffect::Close | MenuEffect::None => {}
        }
        for notice in self.menu_state.take_notices() {
            self.windows.notices.push(notice);
        }
        // 감지 결과가 반영된 이 순간의 시각을 붙여 디버그 패널의 값으로 옮긴다.
        let outcome = self.menu_state.take_detect_outcome();
        let context = self.menu_state.last_context.take();
        if context.is_some() || outcome.is_some() {
            let at_ms_of_day = outcome
                .as_ref()
                .map_or(0, |_| exile_platform::keys::local_ms_of_day());
            self.model.update(cx, |model, cx| {
                if model.debug.record_detect(context, outcome, at_ms_of_day) {
                    cx.notify();
                }
            });
        }
    }

    pub(super) fn refresh_calibration_targets(&mut self, cx: &mut AsyncApp) {
        if matches!(
            self.menu_state.open,
            Some(omni::MenuRequest::CalibrationTargets(_))
        ) && let Some(current) = &self.attached
        {
            let context = attached_context(current).ok();
            self.menu.update(cx, |view, cx| {
                if view.refresh_calibration(&self.templates, context.as_ref()) {
                    cx.notify();
                }
            });
            self.model.update(cx, |model, cx| {
                if model.debug.record_context(context) {
                    cx.notify();
                }
            });
        }
    }
}
