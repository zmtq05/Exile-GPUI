use exile_core::geometry::PhysicalRect;
use exile_platform::hook::{EndedMode, HookEvent, MouseEvent, tick_ms};
use gpui::AsyncApp;

use super::Coordinator;
use crate::{
    app::{
        MenuInput, hook_inbox_drained,
        pumps::apply_search_reload,
        windows::{Attached, calibration_notice, reset_wheel, start_calibration, submit_search},
    },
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
                        self.paste_state.pick(&self.search, &list_id, entry_index),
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
                match self.paste_state.step_for_epoch(up, epoch) {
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
                        "게임에 연결된 뒤 보정할 수 있습니다",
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
                    }
                    Err(error) => self.windows.notices.push(calibration_notice(
                        format!("보정 저장 실패: {error}"),
                        NoticeLevel::Error,
                    )),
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
                    "클립보드에 복사하지 못했습니다",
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
