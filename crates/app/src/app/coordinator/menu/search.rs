use exile_core::geometry::PhysicalRect;
use exile_platform::hook::{CalibrationKey, tick_ms};
use gpui::AsyncApp;

use super::super::calibration::CalibrationPhase;
use super::Coordinator;
use crate::{
    app::{
        WorkerResult, hook_inbox_drained,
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
    pub(super) fn reload_search(
        &mut self,
        cx: &mut AsyncApp,
        result: Result<exile_core::search_strings::SearchStrings, UiNotice>,
    ) {
        let capture = matches!(
            &self.calibration.phase,
            CalibrationPhase::Capturing(request)
                if self.menu_state.capture.pending_id() == Some(request.id)
        )
        .then(|| std::mem::take(&mut self.menu_state.capture));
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
        self.finish_reload(cx);
    }

    pub(super) fn finish_reload(&mut self, cx: &mut AsyncApp) {
        let previous_epoch = self.foreground_epoch.current();
        self.rune_ninja.cancel(cx);
        self.close_stash(cx);
        self.foreground_epoch.foreground(false);
        self.close_foreground_overlays(cx);
        self.menu_state
            .capture
            .rebase_calibration(previous_epoch, self.foreground_epoch.current());
        self.worker.set_foreground(false);
        self.worker
            .set_foreground(self.model.read_with(cx, |m, _| m.debug.game_foreground));
        reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
    }

    pub(super) fn omni_deadline(
        &mut self,
        cx: &mut AsyncApp,
        omni_long_ms: u32,
    ) -> Option<MenuEffect> {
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

    pub(super) fn step_wheel(&mut self, cx: &mut AsyncApp, up: bool, epoch: u32) {
        if self.slots.borrow().is_open() {
            return;
        }
        match self.model.read_with(cx, |model, _| {
            self.paste_state
                .step_for_epoch(up, epoch, model.session.search_context())
        }) {
            Some(Ok(request)) => {
                self.worker
                    .submit_wheel(request, epoch, self.paste_state.is_purchase_sequence());
            }
            Some(Err(notice)) => self.windows.notices.push(notice),
            None => {}
        }
    }

    pub(super) fn calibration_key(&mut self, cx: &mut AsyncApp, id: u64, key: CalibrationKey) {
        if self.calibration.phase.editor_id() != Some(id) {
            return;
        }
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
                    self.handle_calibration_event(cx, crate::ui::calibrate::CalibrateEvent::Save);
                }
            }
            CalibrationKey::Cancel => {
                self.handle_calibration_event(cx, crate::ui::calibrate::CalibrateEvent::Cancel)
            }
        }
    }

    pub(super) fn calibration_saved(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        name: String,
        result: Result<omni::TemplateUpdate, String>,
        refresh_targets: &mut bool,
    ) {
        self.calibration.save = None;
        let from_settings = self.calibration.settings_handoff.is_some();
        match result {
            Ok(update) => {
                if !from_settings && self.calibration.phase.editor_id() == Some(id) {
                    self.calibration.cancel(cx);
                }
                self.windows.notices.push(calibration_notice(
                    format!("{name} 보정을 저장했습니다"),
                    NoticeLevel::Info,
                ));
                *refresh_targets = true;
                for notice in self.templates.apply(update) {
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
    }

    pub(super) fn handle_search_input(
        &mut self,
        cx: &mut AsyncApp,
        event: SearchMenuEvent,
        generation: u64,
        menu_anchor: &mut Option<PhysicalRect>,
    ) -> Option<MenuEffect> {
        if !self.foreground_epoch.accepts(generation) {
            return None;
        }
        match event {
            SearchMenuEvent::Close { opening_id } => {
                self.menu_state.close_search_opening(opening_id);
                None
            }
            SearchMenuEvent::GuideSelect => {
                self.select_guide(cx, crate::app::slots::GuideSelectInput::Menu(generation));
                None
            }
            SearchMenuEvent::Pick {
                list_id,
                entry_index,
            } => {
                if !self.slots.borrow().is_open()
                    && self.menu_state.close_search()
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
            SearchMenuEvent::Calibrate => {
                if self.slots.borrow().is_open() {
                    return None;
                }
                if self.attached.is_none() {
                    self.menu_state.invalidate(&mut self.paste_state);
                    self.windows.notices.push(calibration_notice(
                        notice::CALIBRATION_NEEDS_GAME,
                        NoticeLevel::Error,
                    ));
                    return None;
                }
                if self.calibration.phase.editor_id().is_some() {
                    return None;
                }
                *menu_anchor = (self.menu_state.open == Some(omni::MenuRequest::All))
                    .then_some(self.windows.menu_rect);
                self.menu_state.invalidate(&mut self.paste_state);
                reset_wheel(self.attached.as_ref().and_then(|a| a.hook.as_deref()));
                self.calibration.phase.cancel_capture();
                Some(omni::open_calibration_targets(
                    &mut self.menu_state,
                    &self.search,
                ))
            }
            SearchMenuEvent::CalibrateTarget { id } => {
                if self.slots.borrow().is_open()
                    || !matches!(
                        self.menu_state.open,
                        Some(omni::MenuRequest::CalibrationTargets(_))
                    )
                    || !self.model.read_with(cx, |m, _| m.debug.game_foreground)
                {
                    return None;
                }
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
        }
    }

    pub(super) fn handle_worker_result(
        &mut self,
        cx: &mut AsyncApp,
        result: WorkerResult,
        guide_client_changed: &mut bool,
    ) -> Option<MenuEffect> {
        match result {
            WorkerResult::Paste(outcome) => self.handle_paste_result(cx, outcome),
            WorkerResult::Capture { id, result } => {
                if matches!(&self.calibration.phase, CalibrationPhase::Capturing(request) if request.id == id)
                {
                    self.handle_calibration_capture(cx, id, result, guide_client_changed);
                    return None;
                }
                if let Some(target) = self.calibration.phase.take_test(id) {
                    self.handle_calibration_test(cx, id, target, result);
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
