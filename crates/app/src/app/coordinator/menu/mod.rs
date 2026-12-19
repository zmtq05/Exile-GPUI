mod calibration;
mod commands;
mod effects;
mod logs;
mod omni_input;
mod overlay_inputs;
mod search;
mod tree;

use std::time::Duration;

use exile_core::{
    chat_macros,
    input::{ActionKey, ActionPhase},
    settings::Settings,
};
use exile_platform::{
    game,
    hook::{EndedMode, HookEvent, MouseEvent, tick_ms},
};
use gpui::AsyncApp;

use super::{Coordinator, lifecycle::DatapackRestartAction};
use crate::{
    app::{
        MenuInput,
        item_menu::{OpenItemMenu, take_dismissed_item_menu},
        pumps::{CopyNoticeInput, DebugRecording, outdated_guide_retry, sample_queued_foreground},
        settings_door::{NativeSettings, SettingsGame, settings_input, settings_open_failed},
        slots::{guide_select_allowed, guide_select_input},
        take_menu_input,
        windows::reset_wheel,
    },
    session::NoticeAction,
    ui::{toast::PublishedNotice, tree_view::TreeOverlay},
    watch,
};

fn module_action_enabled(settings: &Settings, key: ActionKey) -> bool {
    match key {
        ActionKey::ToggleGuide
        | ActionKey::ToggleGuideSelect
        | ActionKey::GuideHint
        | ActionKey::ZoneLayout => settings.guide.enabled,
        ActionKey::ToggleMapTracker | ActionKey::PortalReminder => settings.map_tracker.enabled,
        ActionKey::MapInfoRecall => settings.map_info.enabled,
        ActionKey::ToggleNotepad => settings.qol.notepad_enabled,
        ActionKey::ToggleAlarm => settings.qol.alarm_enabled,
        ActionKey::ToggleAnoints => settings.anoints.enabled,
        ActionKey::ToggleCheatSheet => settings.cheatsheets.enabled,
        ActionKey::FastTravel | ActionKey::CustomMacros => settings.chat_macros.enabled,
        _ => true,
    }
}

impl Coordinator {
    fn finish_guide_select_input(&mut self, cx: &mut AsyncApp) {
        self.worker.set_foreground(false);
        self.worker
            .set_foreground(self.model.read_with(cx, |m, _| m.debug.game_foreground));
        self.close_transient_overlays(cx);
    }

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
            // A hook digit can already be ahead of the observer's wake-up in the queue.
            if self.presets.changed.replace(false) {
                self.sync_presets(cx);
            }
            if self.menu_state.open.is_none() {
                self.menu_state.close_search();
            }
            let (generation, reset_purchase_wheel, guide_paused) =
                self.model.read_with(cx, |model, _| {
                    (
                        model.session.view_generation(),
                        self.paste_state.sync_popup(&model.session),
                        model.session.guide_paused(),
                    )
                });
            if reset_purchase_wheel {
                reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
            }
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
                guide_paused,
            ) else {
                break;
            };
            if let MenuInput::RuneCtrlRetry(id) = event {
                if self
                    .rune_ninja
                    .retry_release(cx, id, exile_platform::send::release_lcontrol)
                {
                    self.windows.notices.push(crate::session::UiNotice::new(
                        "rune-ctrl",
                        "왼쪽 Ctrl 키를 떼지 못했습니다. 왼쪽 Ctrl을 한 번 눌러 주세요",
                        crate::session::NoticeLevel::Error,
                    ));
                }
                continue;
            }
            if matches!(event, MenuInput::PresetsChanged) {
                continue;
            }
            if let MenuInput::Hook {
                event: HookEvent::OverlayEscape { id },
                ..
            } = event
            {
                self.handle_stash_escape(cx, id);
                continue;
            }
            if let MenuInput::Hook {
                event: HookEvent::StashKey { id, key, cursor },
                ..
            } = event
            {
                self.handle_stash_key(cx, id, key, cursor);
                continue;
            }
            if let MenuInput::Hook {
                event: HookEvent::Action { action, .. },
                generation,
            } = &event
            {
                if !module_action_enabled(&self.settings, action.key) {
                    continue;
                }
                if action.key == ActionKey::MapInfoRecall {
                    self.recall_map_info(cx, action.phase, *generation, refresh_targets);
                    continue;
                }
                if matches!(action.key, ActionKey::GuideHint | ActionKey::ZoneLayout) {
                    if guide_paused {
                        continue;
                    }
                    self.overlays
                        .guide_hint
                        .key(cx, action.key, action.phase, *generation);
                    continue;
                }
                if matches!(action.key, ActionKey::FastTravel | ActionKey::CustomMacros) {
                    if action.phase == ActionPhase::Long
                        && self.menu_state.open.is_some()
                        && match action.key {
                            ActionKey::FastTravel => !chat_macros::fast_travel_menu(
                                &self.settings.chat_macros,
                                self.settings.game,
                            )
                            .is_empty(),
                            ActionKey::CustomMacros => {
                                !chat_macros::custom_menu(&self.settings.chat_macros).is_empty()
                            }
                            _ => false,
                        }
                    {
                        self.menu_state.close_search();
                    }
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
            if matches!(event, MenuInput::SettingsApplied) {
                self.apply_saved_settings(cx).await;
                continue;
            }
            if let MenuInput::GameKeysRead { game, keys } = event {
                self.apply_game_keys(cx, game, keys).await;
                continue;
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
                game: SettingsGame::Attached(
                    self.attached
                        .as_ref()
                        .map(|current| (current.game.hwnd, current.game.pid)),
                ),
            };
            if let Some(result) = settings_input(&mut self.settings_door, &mut host, &event) {
                if let Err(error) = result {
                    self.windows.notices.push(settings_open_failed(error));
                }
                self.sync_map_tracker_view(cx);
                self.sync_stash_settings(cx);
                continue;
            }
            if self.settings.guide.enabled
                && guide_select_allowed(
                    &event,
                    self.attached.is_some(),
                    self.calibration.is_active(),
                    self.model.read_with(cx, |m, _| m.debug.game_foreground),
                    &self.foreground_epoch,
                )
                && self.model.update(cx, |m, _| {
                    guide_select_input(
                        &event,
                        &mut self.slots.borrow_mut(),
                        &mut m.session,
                        &mut self.menu_state,
                        &mut self.paste_state,
                    )
                })
            {
                self.finish_guide_select_input(cx);
                continue;
            }
            let mut menu_anchor = None;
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
                    self.handle_map_event_log(cx, &event, attachment_id);
                    let current = self
                        .attached
                        .as_ref()
                        .is_some_and(|a| a.attachment_id == attachment_id);
                    self.handle_session_log(
                        cx,
                        &event,
                        current.then_some((observed_at, foreground, input_age)),
                    )
                    .await;
                    continue;
                }
                input @ MenuInput::TrackerForeground {
                    attachment_id,
                    on,
                    observed_at,
                    input_age,
                } => {
                    let current_id = self.attached.as_ref().map(|a| a.attachment_id);
                    self.model.update(cx, |model, cx| {
                        if sample_queued_foreground(&mut model.session, current_id, &input) {
                            cx.notify();
                        }
                    });
                    self.sample_map_tracker_at(cx, attachment_id, observed_at, on, input_age);
                    continue;
                }
                MenuInput::ToggleTrackerLogPause {
                    observed_at,
                    foreground,
                    input_age,
                } => {
                    self.toggle_tracker_log_pause(cx, observed_at, foreground, input_age);
                    continue;
                }
                MenuInput::DatapackReady { patch } => {
                    let auto_restart = self
                        .settings_wiring
                        .settings
                        .read_with(cx, |s, _| s.live().app.datapack_auto_restart);
                    match self.datapack_auto_restart.on_ready(patch, auto_restart) {
                        DatapackRestartAction::None => {}
                        DatapackRestartAction::ShowReadyNotice { patch } => {
                            self.show_datapack_ready(patch)
                        }
                        DatapackRestartAction::RestartNow { .. } => {
                            unreachable!("only polling can restart")
                        }
                    }
                    continue;
                }
                MenuInput::StartPatch(patch) => {
                    self.handle_start_patch(cx, patch.as_deref());
                    continue;
                }
                MenuInput::GuideReload(result) => {
                    if !self.settings.guide.enabled {
                        if self.guide_enable_waiting(cx) && self.try_enable_guide(cx, result) {
                            self.windows.notices.push(crate::session::UiNotice::new(
                                "guide-enable",
                                "고친 가이드 파일로 가이드를 켰습니다",
                                crate::session::NoticeLevel::Info,
                            ));
                            self.apply_hotkeys(cx).await;
                            self.sync_tray_overlay_labels();
                        }
                        continue;
                    }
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
                    if let Some(pump) = &self.copy_pump {
                        let _ = pump.tx.try_send(CopyNoticeInput::Recheck);
                    }
                    let _ = self.notices.tx.try_send(PublishedNotice::capture(notice));
                    self.yield_for_forced_redraw(cx).await;
                    continue;
                }
                MenuInput::GuideSize(size) => {
                    self.windows.guide_size = size;
                    continue;
                }
                MenuInput::GuideDragStart(point) => {
                    let placed = self.shown.guide.then_some(self.windows.guide_placement);
                    self.guide_mover.start(point, placed.flatten());
                    continue;
                }
                MenuInput::GuideTimer { reset } => {
                    if self.shown.guide
                        && self
                            .attached
                            .as_ref()
                            .is_some_and(crate::app::windows::Attached::in_foreground)
                    {
                        self.change_campaign_timer(cx, reset);
                    }
                    continue;
                }
                MenuInput::GuideResetPosition => {
                    self.guide_mover.cancel();
                    if self.windows.guide_preview.take().is_some() {
                        *guide_client_changed = true;
                    }
                    let active_slot = self.model.read_with(cx, |m, _| m.session.active_slot());
                    if self
                        .app_state
                        .saved
                        .value
                        .window_rects
                        .contains_key("guide")
                    {
                        self.saves.placement_save = self.app_state.save_guide_rect(
                            None,
                            active_slot,
                            &self.app_file,
                            self.saves.queue.borrow().as_ref(),
                        );
                        *guide_client_changed = true;
                    }
                    continue;
                }
                MenuInput::NotesSize(size) => {
                    self.windows.notes_size = size;
                    continue;
                }
                MenuInput::GuideHintLoaded {
                    layout,
                    request,
                    result,
                } => {
                    self.overlays.guide_hint.loaded(cx, layout, request, result);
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
                MenuInput::LayoutAction(action) => {
                    self.handle_layout_action(cx, action);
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
                    if self.foreground_epoch.accepts(generation)
                        && self
                            .attached
                            .as_ref()
                            .is_some_and(|current| game::foreground_pid() == Some(current.game.pid))
                        && let Some(action) = self.windows.notices.choose(click)
                    {
                        match action {
                            NoticeAction::GuideCopy(copy) => {
                                if let Some(pump) = &self.copy_pump {
                                    let _ = pump.tx.try_send(CopyNoticeInput::Action(copy));
                                }
                            }
                            NoticeAction::RestartDatapack if self.handle_manual_restart(cx) => {
                                return true;
                            }
                            NoticeAction::OpenSlotSelect => {
                                let opened = self.model.read_with(cx, |model, _| {
                                    self.slots.borrow_mut().open_for_missing_pob(
                                        &model.session,
                                        self.calibration.is_active(),
                                        &mut self.menu_state,
                                        &mut self.paste_state,
                                    )
                                });
                                if opened {
                                    self.finish_guide_select_input(cx);
                                }
                            }
                            NoticeAction::ResetBrokenGuide => {
                                if let Some(pump) = &self.copy_pump {
                                    let pack = self.model.read_with(cx, |model, _| {
                                        std::sync::Arc::clone(model.session.pack())
                                    });
                                    let _ = pump.tx.try_send(CopyNoticeInput::ResetBroken(pack));
                                }
                            }
                            NoticeAction::RestartDatapack
                            | NoticeAction::DismissDatapack
                            | NoticeAction::DismissMissingPob
                            | NoticeAction::DismissGuideError => {}
                        }
                    }
                    continue;
                }
                MenuInput::CopyNotices {
                    notices,
                    outcome,
                    completed,
                } => {
                    // 가이드를 끄면 사본 알림도 거둔다. 켜면 다시 검사한다.
                    let notices = if self.settings.guide.enabled {
                        notices
                    } else {
                        Vec::new()
                    };
                    self.windows.notices.reconcile_copies(notices, completed);
                    if let Some(notice) = outcome
                        && !outdated_guide_retry(notice.notice(), self.settings.guide.enabled)
                    {
                        self.windows.notices.publish(notice);
                    }
                    continue;
                }
                MenuInput::TemplatesReloaded(update) => {
                    *refresh_targets = true;
                    for notice in self.templates.apply(update) {
                        self.windows.notices.push(notice);
                    }
                    self.clear_settings_calibration_test(cx);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::EscapeLongPress,
                    generation,
                } => {
                    self.open_menu_widget(cx, generation);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::DismissEscapeMenu { id },
                    ..
                } => {
                    self.handle_dismiss_escape_menu(cx, id);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::GemCutEscape { id },
                    generation,
                } => {
                    self.handle_gem_cut_escape(cx, id, generation);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::GemCutAlt { id, held },
                    generation,
                } => {
                    self.handle_gem_cut_alt(id, held, generation);
                    continue;
                }
                MenuInput::MenuWidgetPicked { window, command } => {
                    if self.handle_menu_widget_pick(cx, window, command) {
                        return true;
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Foreground(true),
                    generation,
                } => {
                    self.handle_foreground_gained(cx, generation);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Foreground(false),
                    ..
                } => {
                    self.handle_foreground_lost(cx);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::DismissItemMenu { id },
                    generation,
                } => {
                    if !self.foreground_epoch.accepts(generation)
                        || !self.menu_state.dismiss_search(id)
                    {
                        self.handle_map_info_dismissal(cx, id, generation);
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::ModeEnded(EndedMode::Tree),
                    ..
                } => {
                    self.handle_tree_mode_ended(cx);
                    continue;
                }
                MenuInput::TreeLoaded(data) => {
                    self.handle_tree_loaded(cx, data);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Action { action, .. },
                    generation,
                } if TreeOverlay::handles(action.key) => {
                    self.handle_tree_action(cx, action, generation);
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
                    self.handle_tree_button(cx, button, down, point, generation);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Mouse(MouseEvent::TreeWheel { kind, up }),
                    generation,
                } => {
                    self.handle_tree_wheel(cx, kind, up, generation);
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Mouse(MouseEvent::LinksWheel { up }),
                    generation,
                } => {
                    if self.foreground_epoch.accepts(generation)
                        && let Some(popup) = self.overlays.gem_links.as_mut()
                    {
                        popup.step_set(cx, if up { -1 } else { 1 });
                    }
                    continue;
                }
                MenuInput::Hook {
                    event: HookEvent::Mouse(MouseEvent::NotepadWheel { index, up }),
                    generation,
                } => {
                    // 패널 높이는 다음 `sync_panels`가 바뀐 줄 수에 맞춘다.
                    if self.foreground_epoch.accepts(generation) {
                        self.settings_wiring.qol.update(cx, |model, cx| {
                            if model.turn_page(index, up) {
                                cx.notify();
                            }
                        });
                    }
                    continue;
                }
                MenuInput::ToggleMenuWidget { generation } => {
                    if let Some(popup) = self.overlays.menu_widget.take() {
                        popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                    } else {
                        self.open_menu_widget(cx, generation);
                    }
                    continue;
                }
                MenuInput::ToggleNotepad => {
                    self.toggle_notepad(cx);
                    continue;
                }
                MenuInput::ToggleAlarm => {
                    self.toggle_alarm(cx);
                    continue;
                }
                MenuInput::CloseAlarm(window_id) => {
                    self.close_alarm(cx, window_id);
                    continue;
                }
                MenuInput::ToggleAnoints => {
                    self.toggle_anoints(cx);
                    continue;
                }
                MenuInput::CloseAnoints {
                    window_id,
                    generation,
                } => {
                    if self.foreground_epoch.accepts(generation)
                        && self
                            .overlays
                            .anoints
                            .as_ref()
                            .is_some_and(|popup| popup.id() == window_id)
                    {
                        self.close_anoints(cx);
                    }
                    continue;
                }
                MenuInput::ToggleCheatSheet => {
                    self.toggle_cheatsheet(cx);
                    continue;
                }
                MenuInput::CheatSheet {
                    window_id,
                    generation,
                    event,
                } => {
                    self.handle_cheatsheet_event(cx, window_id, generation, event);
                    continue;
                }
                MenuInput::CheatSheetDigit { index, generation } => {
                    self.handle_cheatsheet_digit(cx, index, generation);
                    continue;
                }
                MenuInput::ToggleMapTracker => {
                    self.toggle_map_tracker(cx);
                    continue;
                }
                MenuInput::MapEventDue(generation) => {
                    self.handle_map_event_due(generation);
                    continue;
                }
                MenuInput::PortalReminder => {
                    self.remind_portal();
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
                MenuInput::MapNote(action) => {
                    self.handle_map_note(cx, &action);
                    continue;
                }
                MenuInput::MapInfo {
                    window_id,
                    generation,
                    event,
                } => {
                    let Some(effect) = self.handle_map_info_input(cx, window_id, generation, event)
                    else {
                        continue;
                    };
                    effect
                }
                MenuInput::ItemPicked {
                    window,
                    index,
                    generation,
                } => {
                    self.handle_item_menu_pick(cx, window, index, generation);
                    continue;
                }
                MenuInput::GemCutSearch { window, pattern } => {
                    self.handle_gem_cut_search(cx, window, pattern);
                    continue;
                }
                MenuInput::Acquire {
                    id,
                    event,
                    generation,
                } => {
                    self.handle_acquire_event(cx, id, event, generation);
                    continue;
                }
                MenuInput::RankDigit {
                    id,
                    index,
                    generation,
                } => {
                    self.handle_rank_digit(cx, id, index, generation);
                    continue;
                }
                MenuInput::StashNinjaDisk(id, cache, config) => {
                    self.handle_stash_disk(cx, id, cache, config);
                    continue;
                }
                MenuInput::StashNinjaRegexCopied(result) => {
                    self.handle_stash_regex_copied(result);
                    continue;
                }
                MenuInput::StashNinjaEdit(edit) => {
                    self.handle_stash_edit(cx, &edit);
                    continue;
                }
                MenuInput::StashNinjaPrices {
                    group,
                    setting,
                    league,
                    confirmed,
                    result,
                } => {
                    self.handle_stash_prices(cx, group, setting, league, confirmed, result);
                    continue;
                }
                MenuInput::StashNinjaCursor { id, point, down } => {
                    self.handle_stash_cursor(cx, id, point, down);
                    continue;
                }
                MenuInput::StashNinjaDigit { index } => {
                    self.handle_stash_digit(cx, index);
                    continue;
                }
                event => {
                    let Some(effect) = self.handle_search_input(
                        cx,
                        event,
                        omni_long_ms,
                        &mut menu_anchor,
                        refresh_targets,
                        guide_client_changed,
                    ) else {
                        continue;
                    };
                    effect
                }
            };
            self.apply_menu_effect(cx, effect, menu_anchor, refresh_targets);
        }
        false
    }
}
