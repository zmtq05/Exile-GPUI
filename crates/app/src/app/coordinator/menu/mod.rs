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
    Diagnostic,
    guide::Guide,
    input::{
        Action, ActionKey, ActionPhase,
        scene::{CloseTarget, SurfaceId},
    },
};
use exile_platform::{
    game,
    hook::{EndedMode, HookEvent, MouseEvent, tick_ms},
    instance::open_url,
    window,
};
use gpui::AsyncApp;

use super::{Coordinator, calibration::SettingsHandoff, lifecycle::UpdateRestartAction};
use crate::{
    app::{
        GuideFadeWatch, MenuInput, OmniInput, OverlayInput, RuneInput, SavedWindow, StashInput,
        WorkerResult, accepts_action,
        item_menu::{OpenItemMenu, take_dismissed_item_menu},
        pumps::{CopyNoticeInput, outdated_guide_retry},
        settings_door::settings_open_failed,
        slots::{GuideSelectInput, guide_select_allowed, guide_select_input},
        windows::{Panel, reset_wheel},
    },
    app_update::{APP_NOTICE, LATEST_RELEASE_URL},
    copy::notice,
    omni::{self, MenuEffect},
    session::{NoticeAction, NoticeLevel, UiNotice},
    ui::{
        guide_panel::GuidePanelEvent,
        notepad::AlarmEvent,
        settings_window::{ApplyResult, SettingsEvent, SettingsSection},
        toast::PublishedNotice,
    },
    watch::{self, WatchResult},
};

fn starts_action(action: Action) -> bool {
    match action.phase {
        ActionPhase::Press | ActionPhase::Pending => true,
        ActionPhase::Short | ActionPhase::Long => action.key != ActionKey::Omni,
        ActionPhase::Release => false,
    }
}

impl Coordinator {
    fn dismiss_item_menu(&mut self, cx: &mut AsyncApp, event: HookEvent) {
        if let Some(popup) = take_dismissed_item_menu(
            &mut self.overlays.item_menu,
            event,
            OpenItemMenu::visible_id,
        ) {
            popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
    }

    /// 훅이 막은 ESC는 곧바로 게임이 뒤로 갔어도 그 창을 닫는다. 그러지 않으면 접었다 펴는 시세 창이
    /// 돌아왔을 때 다시 뜬다. 그 사이 닫았거나 다시 연 창은 ID가 달라 남는다.
    fn close_surface(&mut self, cx: &mut AsyncApp, id: SurfaceId) {
        if !self.scene(cx).contains(id) {
            return;
        }
        use CloseTarget::*;
        let Some(target) = id.kind.close_target() else {
            return;
        };
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        match target {
            Anoints => self.close_anoints(cx),
            Stash => self.close_stash(cx),
            CheatSheet => self.close_cheatsheet(cx),
            GemLinks => {
                if let Some(popup) = self.overlays.gem_links.take() {
                    popup.close(cx);
                }
            }
            GuideSelect => self.model.update(cx, |model, cx| {
                self.slots.borrow_mut().close(&mut model.session);
                cx.notify();
            }),
            GemCut => {
                if let Some(popup) = self.overlays.gem_cut.take() {
                    popup.close(cx, hook);
                }
            }
            ItemMenu => {
                if let Some(popup) = self.overlays.item_menu.take() {
                    popup.close(cx, hook);
                }
            }
            MenuWidget => {
                if let Some(popup) = self.overlays.menu_widget.take() {
                    popup.close(cx, hook);
                }
            }
            MapInfo => self.overlays.close_map_info(cx),
            Search => {
                self.menu_state.close_search_opening(id.opening);
            }
        }
    }

    fn finish_guide_select_input(&mut self, cx: &mut AsyncApp) {
        self.worker.cancel_view_requests();
        self.close_transient_overlays(cx);
    }

    async fn yield_for_forced_redraw(&self, cx: &mut AsyncApp) {
        if self.model.read_with(cx, |model, _| model.force_redraw)
            && !self.settings_store.read_with(cx, |s, _| s.shutting_down())
        {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
        }
    }

    fn sync_input_view(&mut self, cx: &mut AsyncApp) {
        // 숫자키가 관찰자 알림보다 먼저 대기열에 들어올 수 있다.
        if self.presets.changed.replace(false) {
            self.sync_presets(cx);
        }
        if self.menu_state.open.is_none() {
            self.menu_state.close_search();
        }
        let (active_slot, slot_state_changed, generation, reset_purchase_wheel) =
            self.model.read_with(cx, |model, _| {
                (
                    model.session.active_slot(),
                    self.app_state.sync_slot_state(&model.session),
                    model.session.view_generation(),
                    self.paste_state.sync_popup(&model.session),
                )
            });
        // 종료할 때만 저장하면 비정상 종료 뒤 이전 슬롯이 열려 다음 레벨업이 그 슬롯에 기록된다.
        if slot_state_changed {
            self.saves.placement_save = self.app_state.save_placement(
                active_slot,
                &self.app_file,
                self.saves.queue.borrow().as_ref(),
            );
        }
        if reset_purchase_wheel {
            reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
        }
        if self
            .menu_state
            .sync_view_generation(&mut self.paste_state, generation)
        {
            self.close_transient_overlays(cx);
        }
    }

    pub(super) async fn drain_inputs(
        &mut self,
        cx: &mut AsyncApp,
        mut completed: Option<WorkerResult>,
        refresh_targets: &mut bool,
        guide_client_changed: &mut bool,
    ) -> bool {
        let omni_long_ms = self.settings.timing.omni_long_press_ms;
        loop {
            self.sync_input_view(cx);
            // 앞 입력이 연 창을, 다음 입력이 기다리는 동안에도 ESC로 닫을 수 있게 한다.
            self.publish_scene(cx);
            if let Some(result) = completed.take() {
                if let Some(effect) = self
                    .handle_worker_result(cx, result, guide_client_changed)
                    .await
                {
                    self.apply_menu_effect(cx, effect, None, refresh_targets)
                        .await;
                }
                continue;
            }
            let epoch = self.foreground_epoch.current();
            let Some(event) = self.inbox.next(
                self.attached.as_ref().and_then(|a| a.hook_rx.as_ref()),
                || self.menu_state.omni_delay(epoch, tick_ms(), omni_long_ms) == Some(0),
            ) else {
                break;
            };
            let mut anchor = None;
            let mut effect = None;
            match event {
                MenuInput::Hook {
                    event: hook,
                    generation,
                } => effect = self.handle_hook(cx, hook, generation).await,
                MenuInput::Tracking(input) => self.handle_tracking_input(cx, input).await,
                MenuInput::Ui { event, generation } => {
                    effect = self.handle_search_input(cx, event, generation, &mut anchor)
                }
                MenuInput::OmniDeadline => effect = self.omni_deadline(cx, omni_long_ms),
                MenuInput::Guide(event) => self.guide_event(cx, event, guide_client_changed),
                MenuInput::CoastEntered => self.select_guide(cx, GuideSelectInput::Start),
                MenuInput::Settings(id, event) => match event {
                    SettingsEvent::Close => self.settings_command(cx, Some(id)).await,
                    SettingsEvent::GameKeysRead { game, keys } => {
                        self.apply_game_keys(cx, game, keys)
                    }
                    SettingsEvent::LoadPriceLeagues => self.load_price_leagues(cx, id),
                    SettingsEvent::StashNinja(edit) => self.handle_stash_edit(cx, &edit).await,
                    SettingsEvent::MapNote(action) => self.handle_map_note(cx, &action),
                    SettingsEvent::Calibrate { list_id, test } => {
                        let handoff = if test {
                            SettingsHandoff::Test
                        } else {
                            SettingsHandoff::Calibrate
                        };
                        self.request_settings_calibration(cx, id, &list_id, handoff);
                    }
                },
                MenuInput::Apply(ApplyResult::Applied | ApplyResult::RestartFailed) => {
                    self.apply_saved_settings(cx).await
                }
                MenuInput::Apply(ApplyResult::RestartStarted(_)) => return true,
                MenuInput::Apply(ApplyResult::SaveFailed(error)) => {
                    if self.settings_door.open.is_none() {
                        self.windows.notices.push(UiNotice::new(
                            "settings-save-error",
                            error,
                            NoticeLevel::Error,
                        ));
                    }
                }
                MenuInput::PresetsChanged => {}
                MenuInput::GameSwitch => {
                    if self.restart_for_game_switch(cx) {
                        return true;
                    }
                }
                MenuInput::Reload(WatchResult::Guide(result)) => {
                    self.reload_guide(cx, result).await
                }
                MenuInput::SearchSaved { strings, saved_at } => {
                    self.health.last_search_save = Some(saved_at);
                    self.reload_search(cx, Ok(strings));
                }
                MenuInput::Reload(WatchResult::SearchStrings { result, read_at }) => {
                    if self
                        .health
                        .last_search_save
                        .is_some_and(|saved| read_at < saved)
                    {
                        continue;
                    }
                    self.reload_search(cx, result);
                }
                MenuInput::TemplatesReloaded(update) => {
                    *refresh_targets = true;
                    for notice in self.templates.apply(update) {
                        self.windows.notices.push(notice);
                    }
                    self.clear_settings_calibration_test(cx);
                }
                MenuInput::CalibrationSaved { id, name, result } => {
                    self.calibration_saved(cx, id, name, result, refresh_targets)
                }
                MenuInput::ClipboardNote { request, read } => {
                    self.attach_clipboard_note(cx, request, read)
                }
                MenuInput::MapEventDue(generation) => self.handle_map_event_due(cx, generation),
                MenuInput::GuideHintLoaded {
                    layout,
                    request,
                    result,
                } => self.overlays.guide_hint.loaded(cx, layout, request, result),
                MenuInput::LabLoaded { token, assets } => self.lab_loaded(token, assets),
                MenuInput::LabImport { token, update } => self.lab_import_update(token, update),
                MenuInput::TreeLoaded(data) => self.handle_tree_loaded(cx, data).await,
                MenuInput::SlotImport { token, result } => {
                    self.handle_slot_import(cx, token, result)
                }
                MenuInput::Overlay(input) => match input {
                    OverlayInput::NotesSize(size) => self.windows.notes_size = size,
                    OverlayInput::DebugHeight(height) => self.windows.debug_height = height,
                    OverlayInput::NotepadHandle(event) => self.notepad_handle(cx, event),
                    OverlayInput::Alarm(window, AlarmEvent::Close) => self.close_alarm(cx, window),
                    OverlayInput::Alarm(window, AlarmEvent::Handle(event)) => {
                        self.alarm_handle(cx, window, event);
                    }
                    OverlayInput::Anoints(window_id, generation, event) => {
                        if self.foreground_epoch.accepts(generation)
                            && let Some(popup) = self.overlays.anoints.as_mut()
                            && popup.id() == window_id
                        {
                            match event {
                                crate::ui::anoints::AnointsEvent::Close => self.close_anoints(cx),
                                crate::ui::anoints::AnointsEvent::TextKeys(id) => {
                                    popup.text = id;
                                }
                            }
                        }
                    }
                    OverlayInput::DismissLabImportBanner(id) => {
                        if self
                            .overlays
                            .lab_import_banner
                            .as_ref()
                            .is_some_and(|banner| banner.id() == id)
                        {
                            self.lab.dismiss_import_guide();
                            self.overlays.close_lab_import_banner(cx);
                        }
                    }
                    OverlayInput::Lab(window, action) => self.handle_lab_action(cx, window, action),
                    OverlayInput::Layout(window, generation, row) => {
                        if self.current_input(cx, generation) {
                            self.handle_layout_key(cx, window, row);
                        }
                    }
                    OverlayInput::Acquire(id, generation, event) => {
                        if self.current_input(cx, generation) {
                            self.handle_acquire_input(cx, id, event);
                        }
                    }
                    OverlayInput::Widget(window, command) => {
                        if self.handle_menu_widget_pick(cx, window, command).await {
                            return true;
                        }
                    }
                    OverlayInput::MapInfo(window, generation, event) => {
                        effect = self.handle_map_info_input(cx, window, generation, event)
                    }
                    OverlayInput::MapTracker(window, generation, event) => {
                        self.handle_map_tracker_event(cx, window, generation, event)
                            .await
                    }
                    OverlayInput::CheatSheet(window, generation, event) => {
                        self.handle_cheatsheet_event(cx, window, generation, event)
                    }
                    OverlayInput::ItemPicked(window, generation, index) => {
                        self.handle_item_menu_pick(cx, window, index, generation)
                    }
                    OverlayInput::GemCut(window, pattern) => {
                        self.handle_gem_cut_search(cx, window, pattern)
                    }
                    OverlayInput::GemCutClose(window) => self.handle_gem_cut_close(cx, window),
                    OverlayInput::EssenceResized => {}
                    OverlayInput::GemLinksClose(window) => {
                        self.overlays.close_gem_links(cx, window)
                    }
                    OverlayInput::Calibration(generation, event) => {
                        if self.foreground_epoch.accepts(generation)
                            && self.calibration.phase.editor_id().is_some()
                        {
                            self.handle_calibration_event(cx, event);
                        }
                    }
                },
                MenuInput::Rune(id, input) => self.rune_input(cx, id, input).await,
                MenuInput::Prices(input) => self.handle_price_input(cx, input).await,
                MenuInput::Stash(input) => match input {
                    StashInput::Disk(id, config) => self.handle_stash_disk(cx, id, *config).await,
                    StashInput::RegexCopied(result) => self.handle_stash_regex_copied(result),
                    StashInput::Cursor { id, point, down } => {
                        self.handle_stash_cursor(cx, id, point, down).await
                    }
                },
                MenuInput::UpdateReady(update) => {
                    let auto_restart = self
                        .settings_store
                        .read_with(cx, |s, _| s.live().app.datapack_auto_restart);
                    match self.update_restart.on_ready(update, auto_restart) {
                        UpdateRestartAction::None => {}
                        UpdateRestartAction::ShowReadyNotice(update) => {
                            self.windows.notices.push(update.notice());
                        }
                        UpdateRestartAction::RestartNow(_) => {
                            unreachable!("only polling can restart")
                        }
                    }
                }
                MenuInput::NoticeChoice { click, generation } => {
                    if self.notice_choice(cx, click, generation).await {
                        return true;
                    }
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
                }
            }
            if let Some(effect) = effect {
                self.apply_menu_effect(cx, effect, anchor, refresh_targets)
                    .await;
            }
        }
        false
    }

    fn current_input(&self, cx: &AsyncApp, generation: u64) -> bool {
        self.foreground_epoch.accepts(generation) && self.foreground_game(cx).is_some()
    }

    fn action_foreground(&self, cx: &AsyncApp, action: Action) -> bool {
        if starts_action(action) {
            return self.foreground_game(cx).is_some();
        }
        self.model.read_with(cx, |m, _| m.debug.game_foreground)
            && self
                .attached
                .as_ref()
                .is_some_and(|a| game::foreground_pid() == Some(a.game.pid))
    }

    async fn handle_hook(
        &mut self,
        cx: &mut AsyncApp,
        event: HookEvent,
        generation: u64,
    ) -> Option<MenuEffect> {
        match event {
            HookEvent::Action {
                action,
                at,
                alt,
                mode_ticket,
            } => {
                if !accepts_action(
                    action,
                    self.attached.as_ref().map(|_| self.settings.as_ref()),
                    &self.foreground_epoch,
                    generation,
                    || self.action_foreground(cx, action),
                ) {
                    return None;
                }
                use ActionKey::*;
                if matches!(action.key, Omni | RuneNinjaDebug | Universal)
                    && matches!(action.phase, ActionPhase::Press | ActionPhase::Pending)
                    && self
                        .attached
                        .as_ref()
                        .and_then(|a| a.hook.as_ref())
                        .is_none_or(|hook| hook.mode_ticket() != mode_ticket)
                {
                    return None;
                }
                match action.key {
                    ToggleGuide => self.toggle_window(cx, SavedWindow::Guide),
                    ToggleGuideSelect => self.select_guide(cx, GuideSelectInput::Toggle),
                    ToggleSettings => self.settings_command(cx, None).await,
                    ToggleDebug => {
                        self.app_state
                            .toggle_debug(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                    }
                    MenuWidget => {
                        if let Some(popup) = self.overlays.menu_widget.take() {
                            popup.close(cx, self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                        } else {
                            let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
                            if let Some(popup) = self.overlays.item_menu.take() {
                                popup.close(cx, hook);
                            }
                            if let Some(popup) = self.overlays.gem_cut.take() {
                                popup.close(cx, hook);
                            }
                            self.open_menu_widget(cx, generation).await;
                        }
                    }
                    ToggleNotepad => self.toggle_window(cx, SavedWindow::Notepad),
                    QuickNote => {
                        self.edit_quick_note(cx, crate::ui::notepad::QolModel::toggle_quick_draft)
                    }
                    ToggleAlarm => self.toggle_alarm(cx).await,
                    ToggleAnoints => self.toggle_anoints(cx).await,
                    ToggleCheatSheet => self.toggle_cheatsheet(cx).await,
                    ToggleMapTracker => self.toggle_map_tracker(cx).await,
                    PortalReminder => self.remind_portal(),
                    GuidePrev | GuideNext => self.navigate_guide(cx, action).await,
                    GuideHint | ZoneLayout => {
                        if action.key == GuideHint {
                            self.hold_view_key(cx, action.phase, generation).await;
                        }
                        if !self.model.read_with(cx, |m, _| m.session.guide_paused()) {
                            self.overlays
                                .guide_hint
                                .key(cx, action.key, action.phase, generation);
                        }
                    }
                    ChatMacro(_) => self.handle_chat_macro(cx, action, generation).await,
                    MapInfoRecall => self.recall_map_info(cx, action.phase, generation).await,
                    TreePrev | TreeNext | TreeAscendancy(_) | TreeOverview | TreeHide
                    | TreeClose => self.handle_tree_action(cx, action, generation).await,
                    Omni | RuneNinjaDebug => {
                        self.dismiss_item_menu(cx, event);
                        return self.handle_omni_input(
                            cx,
                            OmniInput::from_action(action, at, alt, generation),
                            mode_ticket,
                        );
                    }
                    Universal => {
                        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
                        let effect = omni::on_hook_event(
                            &mut self.menu_state,
                            &mut self.paste_state,
                            event,
                            &self.search,
                            self.calibration.is_active() || self.slots.borrow().is_open(),
                        );
                        if matches!(effect, MenuEffect::PasteNow { .. }) {
                            self.omni_target.mode_ticket = Some(mode_ticket);
                        }
                        if !matches!(effect, MenuEffect::None) {
                            self.paste_state.clear();
                            reset_wheel(hook);
                        }
                        return Some(effect);
                    }
                    WheelExit => {}
                }
            }
            HookEvent::Foreground(_) => unreachable!("전경 변경은 시간 표본으로 전달한다"),
            HookEvent::Digit { row, target } => {
                if self.current_input(cx, generation) {
                    self.handle_digit(cx, row, target).await;
                }
            }
            HookEvent::StashKey { id, key, cursor } => {
                if self.current_input(cx, generation) {
                    self.handle_stash_key(cx, id, key, cursor).await;
                }
            }
            HookEvent::Text { target, key } => {
                use exile_core::input::scene::TextTarget;
                if self.current_input(cx, generation) {
                    match target {
                        TextTarget::QuickNote(id) => {
                            self.edit_quick_note(cx, |model| model.type_quick_note(id, key))
                        }
                        TextTarget::CheatSheet(id) => {
                            if let Some(popup) = self.overlays.cheatsheet.as_ref() {
                                popup.type_key(cx, id, key);
                            }
                        }
                        TextTarget::Anoints(id) => {
                            if let Some(popup) = self.overlays.anoints.as_ref() {
                                popup.type_key(cx, id, key);
                            }
                        }
                    }
                }
            }
            HookEvent::Close(id) => self.close_surface(cx, id),
            HookEvent::EscapeLongPress => {
                // ESC를 누른 뒤에 열린 창이 있으면 그 창을 닫으려던 것이다.
                if self.scene(cx).escape(false).is_none() {
                    self.open_menu_widget(cx, generation).await
                }
            }
            HookEvent::ClickOutsideWidget { id } => self.handle_dismiss_escape_menu(cx, id),
            HookEvent::GemCutAlt { id, held } => self.handle_gem_cut_alt(id, held, generation),
            HookEvent::DismissItemMenu { id } => {
                self.dismiss_item_menu(cx, event);
                if !self.foreground_epoch.accepts(generation) || !self.menu_state.dismiss_search(id)
                {
                    self.handle_map_info_dismissal(cx, id, generation);
                }
            }
            HookEvent::ModeEnded(EndedMode::Tree) => self.handle_tree_mode_ended(cx),
            HookEvent::ModeEnded(EndedMode::Wheel { epoch }) => {
                self.worker.cancel_wheel(epoch);
                omni::on_hook_event(
                    &mut self.menu_state,
                    &mut self.paste_state,
                    event,
                    &self.search,
                    false,
                );
            }
            HookEvent::Calibration { id, key } => {
                if self.foreground_epoch.accepts(generation) {
                    self.calibration_key(cx, id, key);
                }
            }
            HookEvent::Mouse(mouse) => match mouse {
                MouseEvent::StashPress { id, point } => {
                    if self.current_input(cx, generation) {
                        self.handle_stash_press(cx, id, point).await;
                    }
                }
                MouseEvent::Button {
                    button,
                    down,
                    point,
                } => self.handle_tree_button(cx, button, down, point, generation),
                MouseEvent::CancelDrag => {
                    if self.foreground_epoch.accepts(generation) {
                        self.overlays.tree.cancel_drag();
                    }
                }
                MouseEvent::TreeWheel { kind, up } => {
                    self.handle_tree_wheel(cx, kind, up, generation)
                }
                MouseEvent::Wheel { up, epoch } => {
                    if self.current_input(cx, generation) {
                        self.step_wheel(cx, up, epoch);
                    }
                }
                MouseEvent::LinksWheel { id, up } => {
                    if self.foreground_epoch.accepts(generation)
                        && let Some(popup) = self.overlays.gem_links.as_mut()
                        && popup.surface().is_some_and(|s| s.id == id)
                    {
                        popup.step_set(cx, if up { -1 } else { 1 });
                    }
                }
                MouseEvent::NotepadWheel { id, index, up } => {
                    // 패널 높이는 다음 `sync_panels`가 바뀐 줄 수에 맞춘다.
                    if self.foreground_epoch.accepts(generation)
                        && let Some(panel) = window::surface(self.windows.hwnds[Panel::Notepad])
                    {
                        self.qol.model.update(cx, |model, cx| {
                            if model.note_wheel_id(panel.id) == id && model.turn_page(index, up) {
                                cx.notify();
                            }
                        });
                    }
                }
            },
        }
        None
    }

    async fn navigate_guide(&mut self, cx: &mut AsyncApp, action: Action) {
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
            before.is_some_and(|(old_max, old_display)| old_max != max || old_display != display)
        });
        if changed {
            self.yield_for_forced_redraw(cx).await;
        }
    }

    pub(super) fn toggle_window(&mut self, cx: &mut AsyncApp, window: SavedWindow) {
        match window {
            SavedWindow::Guide => {
                if !self.settings.guide.enabled {
                    return;
                }
                if self.model.read_with(cx, |m, _| m.session.guide_paused()) {
                    self.select_guide(cx, GuideSelectInput::Start);
                    return;
                }
                if self
                    .model
                    .update(cx, |model, _| model.session.toggle_guide_peek())
                {
                    self.app_state.guide_fade = GuideFadeWatch::default();
                    return;
                }
            }
            SavedWindow::Notepad => {
                if !self.settings.qol.notepad_enabled {
                    return;
                }
                if let Some(notice) = self
                    .qol
                    .model
                    .read_with(cx, |model, _| super::qol::missing_pin_notice(&model.notes))
                {
                    self.windows.notices.push(notice);
                    return;
                }
            }
        }
        self.saves.placement_save = self.app_state.toggle_window(
            window,
            self.model.read_with(cx, |m, _| m.session.active_slot()),
            &self.app_file,
            self.saves.queue.borrow().as_ref(),
        );
    }

    async fn settings_command(&mut self, cx: &mut AsyncApp, close: Option<u64>) {
        let (door, mut host) = self.settings_host(cx, None);
        if let Some(id) = close {
            door.finish_close(&mut host, Some(id), true);
        } else if let Err(error) = door.toggle(&mut host).await {
            self.windows.notices.push(settings_open_failed(error));
        }
        self.sync_opened_settings(cx);
    }

    fn select_guide(&mut self, cx: &mut AsyncApp, event: GuideSelectInput) {
        if self.settings.guide.enabled
            && guide_select_allowed(
                event,
                self.attached.is_some(),
                self.calibration.is_active(),
                self.foreground_game(cx).is_some(),
                &self.foreground_epoch,
            )
            && self.model.update(cx, |m, _| {
                guide_select_input(
                    event,
                    &mut self.slots.borrow_mut(),
                    &mut m.session,
                    &mut self.menu_state,
                    &mut self.paste_state,
                )
            })
        {
            self.finish_guide_select_input(cx);
        }
    }

    fn guide_event(
        &mut self,
        cx: &mut AsyncApp,
        event: GuidePanelEvent,
        guide_client_changed: &mut bool,
    ) {
        match event {
            GuidePanelEvent::ContentSize(size) => {
                self.windows.guide_size = size;
            }
            GuidePanelEvent::Handle(event) => {
                *guide_client_changed |= self.guide_handle(cx, event);
            }
            GuidePanelEvent::ToggleTimer { .. } | GuidePanelEvent::ResetTimer { .. } => {
                if self.shown.guide
                    && self
                        .attached
                        .as_ref()
                        .is_some_and(crate::app::windows::Attached::in_foreground)
                {
                    self.change_campaign_timer(cx, event);
                }
            }
        }
    }

    async fn reload_guide(
        &mut self,
        cx: &mut AsyncApp,
        result: Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>,
    ) {
        if !self.settings.guide.enabled {
            if self.guide_enable_waiting(cx) && self.try_enable_guide(cx, result) {
                self.windows.notices.push(UiNotice::new(
                    "guide-enable",
                    "고친 가이드 파일로 가이드를 켰습니다",
                    NoticeLevel::Success,
                ));
                self.apply_hotkeys(cx);
            }
            return;
        }
        let (notice, applied) = self.model.update(cx, |model, cx| {
            let before = model.session.view_generation();
            let notice = watch::apply_guide_reload(&mut model.session, result);
            cx.notify();
            (notice, model.session.view_generation() != before)
        });
        if let Some(pump) = &self.copy_pump {
            let _ = pump.tx.try_send(CopyNoticeInput::Recheck);
        }
        let _ = self.notices.tx.try_send(PublishedNotice::capture(notice));
        self.yield_for_forced_redraw(cx).await;
        if !applied {
            self.sync_input_view(cx);
            self.menu_state.invalidate(&mut self.paste_state);
            self.calibration.phase.cancel_capture();
            self.finish_reload(cx);
        }
    }

    async fn notice_choice(
        &mut self,
        cx: &mut AsyncApp,
        click: crate::ui::toast::ChoiceClick,
        generation: u64,
    ) -> bool {
        if !self.current_input(cx, generation) {
            return false;
        }
        let Some(action) = self.windows.notices.choose(click) else {
            return false;
        };
        match action {
            NoticeAction::GuideCopy(copy) => {
                if let Some(pump) = &self.copy_pump {
                    let _ = pump.tx.try_send(CopyNoticeInput::Action(copy));
                }
            }
            NoticeAction::RestartToUpdate if self.handle_manual_restart(cx).await => {
                return true;
            }
            NoticeAction::OpenReleases => {
                let notices = self.notices.tx.clone();
                cx.background_executor()
                    .spawn(async move {
                        if let Err(error) = open_url(LATEST_RELEASE_URL) {
                            log::warn!("릴리스 페이지를 열지 못했습니다 ({error})");
                            let _ = notices.try_send(PublishedNotice::capture(UiNotice::new(
                                APP_NOTICE,
                                notice::OPEN_URL_FAILED,
                                NoticeLevel::Error,
                            )));
                        }
                    })
                    .detach();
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
            NoticeAction::OpenAdvancedSettings => {
                self.open_settings(cx, SettingsSection::Advanced, None)
                    .await;
            }
            NoticeAction::OpenRegexSettings => {
                self.open_settings(cx, SettingsSection::SearchStrings, None)
                    .await;
            }
            NoticeAction::ResetBrokenGuide => {
                if let Some(pump) = &self.copy_pump {
                    let pack = self
                        .model
                        .read_with(cx, |model, _| std::sync::Arc::clone(model.session.pack()));
                    let _ = pump.tx.try_send(CopyNoticeInput::ResetBroken(pack));
                }
            }
            NoticeAction::RestartToUpdate
            | NoticeAction::DismissUpdate
            | NoticeAction::DismissMissingPob
            | NoticeAction::DismissGuideError => {}
        }
        false
    }

    async fn rune_input(&mut self, cx: &mut AsyncApp, id: u64, input: RuneInput) {
        match input {
            RuneInput::RetryCtrl => {
                if self
                    .rune_ninja
                    .retry_release(cx, id, exile_platform::send::release_lcontrol)
                {
                    self.windows
                        .notices
                        .push(UiNotice::rune_ctrl_release_failed());
                }
            }
            RuneInput::Scanned(result) => {
                let tx = self.menu_tx.clone();
                match self
                    .rune_ninja
                    .on_scanned(cx, self.rune_target(), id, result, move || {
                        let _ = tx.try_send(MenuInput::Rune(id, RuneInput::DebugClose));
                    })
                    .await
                {
                    Ok(true) => self.refresh_rune_prices(cx, true),
                    Ok(false) => {}
                    Err(error) => self.windows.notices.push(UiNotice::failure(
                        "rune-ninja",
                        "탐험 시세 결과를 표시하지 못했습니다. 보상 화면에서 다시 시도하세요",
                        error,
                    )),
                }
            }
            RuneInput::DebugClose => {
                self.rune_ninja.close_debug(cx, id);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn only_omni_reports_a_press_before_its_short_or_long_decision() {
    use ActionKey::*;
    use ActionPhase::*;
    let chat = ChatMacro(
        exile_core::settings::Settings::default()
            .chat_macros
            .id(0)
            .unwrap(),
    );
    for key in [GuidePrev, GuideNext, chat] {
        for phase in [Short, Long] {
            assert!(starts_action(Action { key, phase }));
        }
    }
    for key in [GuideHint, ZoneLayout] {
        assert!(starts_action(Action { key, phase: Long }));
    }
    for phase in [Press, Pending] {
        assert!(starts_action(Action { key: Omni, phase }));
    }
    for phase in [Short, Long, Release] {
        assert!(!starts_action(Action { key: Omni, phase }));
    }
    for key in [
        GuideHint,
        ZoneLayout,
        RuneNinjaDebug,
        MapInfoRecall,
        TreeHide,
    ] {
        assert!(!starts_action(Action {
            key,
            phase: Release
        }));
    }
}

#[cfg(all(test, windows))]
fn coordinator_with_dead_window(app: &mut gpui::TestAppContext) -> Coordinator {
    use super::user_window_tests::{attached, coordinator};
    let mut c = coordinator(app);
    let mut current = attached();
    c.model.update(app, |m, _| m.debug.game_foreground = true);
    current.game.pid = game::foreground_pid().unwrap_or_default();
    c.attached = Some(current);
    c
}

#[cfg(all(test, windows))]
#[gpui::test]
fn new_input_and_holds_require_a_live_window(app: &mut gpui::TestAppContext) {
    let c = coordinator_with_dead_window(app);
    let cx = app.to_async();
    let held = c.attached.as_ref().unwrap().hold_foreground(&c.model);
    assert!(!c.current_input(&cx, c.foreground_epoch.current()));
    assert!(!app.update(|app| held(app)));
    for (key, phase) in [
        (ActionKey::Omni, ActionPhase::Press),
        (ActionKey::Omni, ActionPhase::Pending),
        (ActionKey::GuidePrev, ActionPhase::Long),
        (ActionKey::GuideNext, ActionPhase::Short),
        (ActionKey::GuideHint, ActionPhase::Long),
        (ActionKey::ZoneLayout, ActionPhase::Long),
    ] {
        assert!(!c.action_foreground(&cx, Action { key, phase }));
    }
}

#[cfg(all(test, windows))]
#[gpui::test]
async fn a_dead_window_rejects_wheel_paste_but_still_ends_the_wheel(
    app: &mut gpui::TestAppContext,
) {
    use crate::paste::PasteOutcome;
    let mut c = coordinator_with_dead_window(app);
    let mut cx = app.to_async();
    let pick = c
        .paste_state
        .pick_generated("검색".into(), vec!["a".into(), "b".into()])
        .unwrap()
        .unwrap();
    c.paste_state.set_mode_ticket(&pick, 11);
    let done = PasteOutcome::Done {
        id: pick.id,
        restored: true,
    };
    let ticket = c.paste_state.wheel_ticket(&done);
    assert!(c.paste_state.outcome(done).is_some());
    assert!(c.paste_state.start_wheel(ticket, |_| Some(7)));
    let generation = c.foreground_epoch.current();
    let step = HookEvent::Mouse(MouseEvent::Wheel {
        up: false,
        epoch: 7,
    });
    assert!(c.handle_hook(&mut cx, step, generation).await.is_none());
    assert!(c.paste_state.pending_id().is_none());
    assert!(c.paste_state.wheel.is_some());
    let end = HookEvent::ModeEnded(EndedMode::Wheel { epoch: 7 });
    assert!(c.handle_hook(&mut cx, end, generation).await.is_none());
    assert!(c.paste_state.wheel.is_none());
}

#[cfg(all(test, windows))]
#[test]
fn shutdown_skips_forced_redraw_delay() {
    use futures::FutureExt as _;
    let mut app = gpui::TestAppContext::single();
    let c = super::user_window_tests::coordinator(&mut app);
    let mut cx = app.to_async();
    c.model.update(&mut cx, |m, _| m.force_redraw = true);
    assert!(c.yield_for_forced_redraw(&mut cx).now_or_never().is_none());
    let saves = c.settings_store.update(&mut cx, |s, cx| s.begin_quit(cx));
    assert_eq!(c.yield_for_forced_redraw(&mut cx).now_or_never(), Some(()));
    app.foreground_executor().block_on(saves);
}

#[cfg(all(test, windows))]
mod saved_settings_tests {
    use super::*;
    use crate::app::coordinator::{
        SettingsStore, subscribe_settings_saves, user_window_tests::coordinator,
    };
    use gpui::{AppContext as _, TestAppContext};
    use std::time::Instant;

    fn setup(app: &mut TestAppContext, dir: &std::path::Path) -> Coordinator {
        let mut c = coordinator(app);
        c.settings_store = app.new(|_| {
            SettingsStore::new(
                c.settings.clone(),
                dir.join("settings.toml"),
                dir.join("search_strings.toml"),
                |_| Err(std::io::Error::other("spawn failed")),
            )
        });
        c._subscriptions.extend(
            app.update(|cx| subscribe_settings_saves(cx, &c.settings_store, c.menu_tx.clone())),
        );
        c
    }

    #[gpui::test]
    async fn failed_restart_applies_saved_timing_but_keeps_the_running_pack(
        app: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let mut c = setup(app, dir.path());
        c.settings_store.update(app, |store, cx| {
            store.test_restart_with_timing(c.model.read(cx).session.pack().clone(), cx);
        });
        app.run_until_parked();
        let saved = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
        assert!(saved.contains("restart-pack"));
        assert!(saved.contains("copy_wait_ms = 110"));
        assert!(
            !c.drain_inputs(&mut app.to_async(), None, &mut false, &mut false)
                .await
        );
        assert_eq!(c.settings.timing.copy_wait_ms, 110);
        assert!(c.settings.paths.datapack_dir.is_empty());
    }

    #[gpui::test]
    async fn saved_search_survives_a_stale_watcher_read(app: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let mut c = setup(app, dir.path());
        let path = dir.path().join("search_strings.toml");
        std::fs::write(&path, "original").unwrap();
        let original = c.search.clone();
        let stale = WatchResult::SearchStrings {
            read_at: Instant::now(),
            result: Ok(original.clone()),
        };
        c.settings_store
            .update(app, |store, cx| store.test_save_search(cx));
        app.run_until_parked();
        let saved = exile_core::search_strings::SearchStrings::parse(
            &path,
            &std::fs::read_to_string(&path).unwrap(),
        )
        .unwrap();
        assert!(
            !c.drain_inputs(&mut app.to_async(), None, &mut false, &mut false)
                .await
        );
        assert_eq!(c.search, saved);
        let epoch = c.foreground_epoch.current();
        c.windows.notices.queue_mut().remove("search-reload");
        let mut cx = app.to_async();
        c.menu_tx.try_send(MenuInput::Reload(stale)).unwrap();
        c.drain_inputs(&mut cx, None, &mut false, &mut false).await;
        assert_eq!(c.search, saved);
        assert_eq!(c.foreground_epoch.current(), epoch);
        assert!(
            c.windows
                .notices
                .queue_mut()
                .find("search-reload")
                .is_none()
        );

        c.menu_tx
            .try_send(MenuInput::Reload(WatchResult::SearchStrings {
                read_at: c.health.last_search_save.unwrap(),
                result: Ok(original.clone()),
            }))
            .unwrap();
        c.drain_inputs(&mut cx, None, &mut false, &mut false).await;
        assert_eq!(c.search, original);
        assert_ne!(c.foreground_epoch.current(), epoch);
        assert!(
            c.windows
                .notices
                .queue_mut()
                .find("search-reload")
                .is_some()
        );
    }

    #[gpui::test]
    async fn search_reload_recovers_when_original_content_is_restored(app: &mut TestAppContext) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        let original = c.search.clone();
        let saved_at = Instant::now();
        c.menu_tx
            .try_send(MenuInput::SearchSaved {
                strings: original.clone(),
                saved_at,
            })
            .unwrap();
        let error = UiNotice::new("search-reload", "invalid", NoticeLevel::Error);
        for (result, expected) in [
            (Err(error), "invalid"),
            (Ok(original.clone()), "정규식 갱신"),
        ] {
            c.menu_tx
                .try_send(MenuInput::Reload(WatchResult::SearchStrings {
                    read_at: saved_at + Duration::from_millis(1),
                    result,
                }))
                .unwrap();
            c.drain_inputs(&mut cx, None, &mut false, &mut false).await;
            let queue = c.windows.notices.queue_mut();
            assert_eq!(
                queue
                    .get(queue.find("search-reload").unwrap())
                    .unwrap()
                    .text,
                expected
            );
            assert_eq!(c.search, original);
        }
        let epoch = c.foreground_epoch.current();
        c.menu_tx
            .try_send(MenuInput::Reload(WatchResult::SearchStrings {
                read_at: Instant::now(),
                result: Ok(original),
            }))
            .unwrap();
        c.drain_inputs(&mut cx, None, &mut false, &mut false).await;
        assert_eq!(c.foreground_epoch.current(), epoch);
    }

    #[gpui::test]
    async fn repeated_search_reload_keeps_new_input_but_external_edits_still_apply(
        app: &mut TestAppContext,
    ) {
        let mut c = coordinator(app);
        let mut cx = app.to_async();
        let reload = |strings| {
            MenuInput::Reload(WatchResult::SearchStrings {
                read_at: Instant::now(),
                result: Ok(strings),
            })
        };
        let epoch = c.foreground_epoch.current();
        c.menu_tx.try_send(reload(c.search.clone())).unwrap();
        c.drain_inputs(&mut cx, None, &mut false, &mut false).await;
        assert_eq!(c.foreground_epoch.current(), epoch);

        let external = exile_core::search_strings::SearchStrings::parse(
            &c.dirs.search_strings_file,
            "[[list]]\nid = 'external'\nname = 'external'\n",
        )
        .unwrap();
        c.menu_tx.try_send(reload(external.clone())).unwrap();
        c.drain_inputs(&mut cx, None, &mut false, &mut false).await;
        assert_eq!(c.search, external);
        assert_ne!(c.foreground_epoch.current(), epoch);
    }
}
