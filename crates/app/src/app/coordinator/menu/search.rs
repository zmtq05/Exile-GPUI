use exile_core::geometry::PhysicalRect;
use exile_platform::hook::{CalibrationKey, EndedMode, HookEvent, MouseEvent, tick_ms};
use gpui::AsyncApp;

use super::super::calibration::SettingsHandoff;
use super::Coordinator;
use crate::{
    app::{
        MenuInput, hook_inbox_drained,
        pumps::apply_search_reload,
        windows::{Attached, calibration_notice, reset_wheel, submit_search},
    },
    copy::notice,
    omni::{self, MenuEffect},
    paste::PasteOutcome,
    session::{NoticeLevel, UiNotice},
    ui::search_menu::SearchMenuEvent,
};

impl Coordinator {
    pub(super) fn handle_search_input(
        &mut self,
        cx: &mut AsyncApp,
        event: MenuInput,
        omni_long_ms: u32,
        menu_anchor: &mut Option<PhysicalRect>,
        refresh_targets: &mut bool,
        guide_client_changed: &mut bool,
    ) -> Option<MenuEffect> {
        match event {
            MenuInput::SettingsCalibrate { id, list_id, test } => {
                let handoff = if test {
                    SettingsHandoff::Test
                } else {
                    SettingsHandoff::Calibrate
                };
                self.request_settings_calibration(cx, id, &list_id, handoff);
                None
            }
            reload @ (MenuInput::SearchReloaded(_) | MenuInput::GuideReloadFailed) => {
                let previous_epoch = self.foreground_epoch.current();
                if let MenuInput::SearchReloaded(result) = reload {
                    let capture = self
                        .calibration
                        .pending
                        .as_ref()
                        .filter(|request| self.menu_state.capture.pending_id() == Some(request.id))
                        .map(|_| std::mem::take(&mut self.menu_state.capture));
                    let notice = apply_search_reload(
                        &mut self.menu_state,
                        &mut self.paste_state,
                        &mut self.search,
                        result,
                    );
                    if let Some(capture) = capture {
                        self.menu_state.capture = capture;
                    }
                    self.windows.notices.push(notice);
                    self.revalidate_search_calibration(cx);
                } else {
                    self.menu_state.invalidate(&mut self.paste_state);
                    self.calibration.pending = None;
                }
                self.rune_ninja.cancel(cx);
                self.foreground_epoch.foreground(false);
                self.menu_state
                    .capture
                    .rebase_calibration(previous_epoch, self.foreground_epoch.current());
                self.worker.set_foreground(false);
                self.worker
                    .set_foreground(self.model.read_with(cx, |m, _| m.debug.game_foreground));
                reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                None
            }
            MenuInput::Hook {
                event: event @ HookEvent::ModeEnded(EndedMode::Wheel { epoch }),
                ..
            } => {
                self.worker.cancel_wheel(epoch);
                omni::on_hook_event(
                    &mut self.menu_state,
                    &mut self.paste_state,
                    event,
                    &self.search,
                    false,
                );
                None
            }
            MenuInput::Omni(input) => self.handle_omni_input(cx, input),
            MenuInput::OmniDeadline => {
                let epoch = self.foreground_epoch.current();
                let Some(current) = self.attached.as_ref().filter(|a| a.in_foreground()) else {
                    self.menu_state.clear_omni();
                    return None;
                };
                if !hook_inbox_drained(current.hook_rx.as_ref()) {
                    return None;
                }
                if !self.model.read_with(cx, |m, _| m.debug.game_foreground) {
                    self.menu_state.clear_omni();
                    return None;
                }
                if !self.menu_state.omni_timer(epoch, tick_ms(), omni_long_ms) {
                    return None;
                }
                Some(self.resolve_omni(cx, epoch))
            }
            MenuInput::Paste(outcome) => self.handle_paste_result(cx, outcome),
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
                Some(effect)
            }
            MenuInput::Ui {
                event: SearchMenuEvent::Close { opening_id },
                generation,
            } if self.foreground_epoch.accepts(generation) => {
                self.menu_state.close_search_opening(opening_id);
                None
            }
            MenuInput::Ui {
                event:
                    SearchMenuEvent::Pick {
                        list_id,
                        entry_index,
                    },
                generation,
            } if self.foreground_epoch.accepts(generation) && !self.slots.borrow().is_open() => {
                if self.menu_state.close_search()
                    && self.attached.is_some()
                    && self.model.read_with(cx, |m, _| m.debug.game_foreground)
                {
                    submit_search(
                        self.model.read_with(cx, |model, _| {
                            self.paste_state.pick(
                                model.session.search_context(),
                                &self.search,
                                &list_id,
                                entry_index,
                            )
                        }),
                        &self.worker,
                        &mut self.windows.notices,
                    );
                }
                None
            }
            MenuInput::Hook {
                event: HookEvent::Mouse(MouseEvent::Wheel { up, epoch }),
                generation,
            } if self.foreground_epoch.accepts(generation) && !self.slots.borrow().is_open() => {
                match self.model.read_with(cx, |model, _| {
                    self.paste_state
                        .step_for_epoch(up, epoch, model.session.search_context())
                }) {
                    Some(Ok(request)) => {
                        self.worker.submit_wheel(
                            request,
                            epoch,
                            self.paste_state.is_purchase_sequence(),
                        );
                    }
                    Some(Err(notice)) => self.windows.notices.push(notice),
                    None => {}
                }
                None
            }
            MenuInput::Ui {
                event: SearchMenuEvent::Calibrate,
                generation,
            } if self.foreground_epoch.accepts(generation) && !self.slots.borrow().is_open() => {
                if self.attached.is_none() {
                    self.menu_state.invalidate(&mut self.paste_state);
                    self.windows.notices.push(calibration_notice(
                        notice::CALIBRATION_NEEDS_GAME,
                        NoticeLevel::Error,
                    ));
                    return None;
                }
                if self.calibration.context.is_some() {
                    return None;
                }
                *menu_anchor = (self.menu_state.open == Some(omni::MenuRequest::All))
                    .then_some(self.windows.menu_rect);
                self.menu_state.invalidate(&mut self.paste_state);
                reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                self.calibration.pending = None;
                Some(omni::open_calibration_targets(
                    &mut self.menu_state,
                    &self.search,
                ))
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
                let target = omni::calibration_targets(&self.search, self.app_state.game)
                    .into_iter()
                    .find(|target| target.id == id);
                if let Some(target) = target
                    && !self.calibration.is_active()
                    && self.calibration.settings_handoff.is_none()
                    && self.calibration.save.is_none()
                    && let Err(notice) = self.begin_calibration(target)
                {
                    self.windows.notices.push(notice);
                }
                None
            }
            MenuInput::Hook {
                event: HookEvent::Calibration { id, key },
                generation,
            } if self.foreground_epoch.accepts(generation)
                && self.calibration.context.is_some()
                && self.calibration.id == id =>
            {
                match key {
                    CalibrationKey::Adjust { x, y, resize } if self.calibration.save.is_none() => {
                        self.calibration
                            .view
                            .update(cx, |view, cx| view.adjust(x, y, resize, cx));
                    }
                    CalibrationKey::Adjust { .. } => {}
                    CalibrationKey::Save => {
                        if self.calibration.view.read_with(cx, |view, _| {
                            view.state
                                .as_ref()
                                .is_some_and(crate::ui::calibrate::CalibrateState::can_save)
                        }) {
                            self.handle_calibration_event(
                                cx,
                                crate::ui::calibrate::CalibrateEvent::Save,
                            );
                        }
                    }
                    CalibrationKey::Cancel => self
                        .handle_calibration_event(cx, crate::ui::calibrate::CalibrateEvent::Cancel),
                }
                None
            }
            MenuInput::Calibration { event, generation }
                if self.foreground_epoch.accepts(generation)
                    && self.calibration.context.is_some() =>
            {
                self.handle_calibration_event(cx, event);
                None
            }
            MenuInput::CalibrationSaved { id, name, result } => {
                self.calibration.save = None;
                let from_settings = self.calibration.settings_handoff.is_some();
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
                        for notice in self.template_revision.apply(update, &mut self.templates) {
                            self.windows.notices.push(notice);
                        }
                        self.clear_settings_calibration_test(cx);
                    }
                    Err(error) => self.windows.notices.push(calibration_notice(
                        format!("보정 저장 실패: {error}"),
                        NoticeLevel::Error,
                    )),
                }
                if from_settings {
                    self.calibration.cancel(cx);
                    self.restore_calibration_settings();
                }
                None
            }
            MenuInput::Capture { id, result } if self.rune_ninja.capture_pending(id) => {
                let tx = self.menu_tx.clone();
                self.rune_ninja.on_region_captured(
                    cx,
                    self.rune_target(),
                    result,
                    move |id, result| {
                        let _ = tx.try_send(MenuInput::RuneNinjaScanned(id, result));
                    },
                );
                None
            }
            MenuInput::RuneNinjaScanned(id, result) => {
                let tx = self.menu_tx.clone();
                match self
                    .rune_ninja
                    .on_scanned(cx, self.rune_target(), id, result, move || {
                        let _ = tx.try_send(MenuInput::RuneNinjaDebugClose(id));
                    }) {
                    Ok(true) => self.refresh_rune_prices(cx, true),
                    Ok(false) => {}
                    Err(e) => self.windows.notices.push(UiNotice::new(
                        "rune-ninja",
                        format!("룬 닌자: {e}"),
                        NoticeLevel::Error,
                    )),
                }
                None
            }
            MenuInput::RuneNinjaDebugClose(id) => {
                self.rune_ninja.close_debug(cx, id);
                None
            }
            MenuInput::RuneNinjaDisk(id, cache) => {
                if self.rune_ninja.request == id {
                    self.rune_ninja.loading = false;
                    self.rune_ninja.cache = cache;
                    self.refresh_rune_prices(cx, false);
                    self.update_rune_index(cx);
                }
                None
            }
            MenuInput::RuneNinjaLeaguesLoaded(id, leagues) => {
                if self.rune_ninja.request == id {
                    let changed = self
                        .rune_ninja
                        .cache
                        .set_leagues(leagues, &self.settings.rune_ninja.league);
                    self.rune_ninja.save_cache(cx, &self.dirs.state);
                    if changed {
                        self.update_rune_index(cx);
                    }
                }
                None
            }
            MenuInput::RuneNinjaPricesLoaded(id, result) => {
                if self.rune_ninja.request == id {
                    let cache = &mut self.rune_ninja.cache;
                    cache.in_flight = false;
                    match result {
                        Ok(snapshot)
                            if snapshot.league
                                == cache.league(&self.settings.rune_ninja.league) =>
                        {
                            self.rune_ninja
                                .accept_prices(id, snapshot, cx, &self.dirs.state);
                            self.update_rune_index(cx);
                        }
                        Ok(_) => self.refresh_rune_prices(cx, false),
                        Err(e) => {
                            log::warn!("{e}");
                            cache.failed(std::time::Instant::now());
                        }
                    }
                    self.windows.notices.remove("rune-prices");
                }
                None
            }
            MenuInput::Capture { id, result } => {
                if self
                    .calibration
                    .pending
                    .as_ref()
                    .is_some_and(|pending| pending.id == id)
                {
                    self.handle_calibration_capture(cx, id, result, guide_client_changed);
                    return None;
                }
                if self
                    .calibration
                    .test
                    .as_ref()
                    .is_some_and(|test| test.id == id)
                {
                    self.handle_calibration_test(cx, id, result);
                    return None;
                }
                if !self.attached.as_ref().is_some_and(Attached::in_foreground) {
                    return None;
                }
                let epoch = self.foreground_epoch.current();
                if !self.model.read_with(cx, |m, _| m.debug.game_foreground)
                    || !self.menu_state.complete_capture(id, epoch, result)
                {
                    return None;
                }
                Some(self.resolve_omni(cx, epoch))
            }
            _ => None,
        }
    }

    fn handle_paste_result(
        &mut self,
        cx: &mut AsyncApp,
        outcome: PasteOutcome,
    ) -> Option<MenuEffect> {
        match outcome {
            PasteOutcome::WriteFailed { .. } => {
                self.windows.notices.push(UiNotice::new(
                    "copy",
                    notice::COPY_FAILED,
                    NoticeLevel::Error,
                ));
                None
            }
            PasteOutcome::Written { label } => {
                self.windows.notices.push(UiNotice::new(
                    "copy",
                    format!("{label} 복사했습니다"),
                    NoticeLevel::Info,
                ));
                None
            }
            PasteOutcome::WriteSkipped { label } => {
                self.windows.notices.push(UiNotice::new(
                    "copy",
                    format!("클립보드가 바뀌어 {label} 복사하지 않았습니다"),
                    NoticeLevel::Info,
                ));
                None
            }
            PasteOutcome::PostSendWarning { notice } => {
                self.windows.notices.push(notice);
                None
            }
            PasteOutcome::ChatFailed { error, elevation } => {
                self.windows.notices.push(UiNotice::new(
                    "chat-macro",
                    format!("채팅 매크로 실패: {error}"),
                    NoticeLevel::Error,
                ));
                if let Some(notice) = elevation {
                    self.windows.notices.push(notice);
                }
                None
            }
            PasteOutcome::InputBlocked { id, notice } => {
                if let Some(id) = id {
                    self.handle_paste_outcome(cx, PasteOutcome::Cancelled { id });
                }
                self.windows.notices.push(notice);
                None
            }
            outcome if outcome.is_copy() => {
                let epoch = self.foreground_epoch.current();
                if !self.attached.as_ref().is_some_and(Attached::in_foreground)
                    || !self.model.read_with(cx, |m, _| m.debug.game_foreground)
                    || !self.menu_state.omni_copy_outcome(outcome, epoch)
                {
                    return None;
                }
                Some(self.resolve_omni(cx, epoch))
            }
            outcome => {
                self.handle_paste_outcome(cx, outcome);
                None
            }
        }
    }
}
