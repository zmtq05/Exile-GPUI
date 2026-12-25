use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use exile_core::detect::{CaptureContext, CaptureMethod};
use exile_platform::{game, window};
use gpui::AsyncApp;

use super::super::calibration::{
    CalibrationPhase, SettingsCalibration, SettingsCalibrationStage, SettingsCaptureContext,
    SettingsHandoff,
};
use super::Coordinator;
use crate::{
    app::{
        MenuInput, SlotOverlay, saved_at,
        windows::{
            Attached, CalibrationCapture, PANEL_DEBUG, PANEL_GUIDE_SELECT, attached_context,
            calibration_notice, reset_wheel, start_calibration,
        },
    },
    capture_worker::{CaptureJob, CaptureResult, DetectTarget, current_context},
    copy::notice,
    omni,
    overlay::request_place,
    session::{NoticeLevel, UiNotice},
    startup_messages::NoPath,
    ui::{
        calibrate::{CalibrateEvent, validate_context},
        settings_window::CalibrationTestResult,
    },
};

const NO_GAME: &str = notice::CALIBRATION_NEEDS_GAME;
const NO_KEYBOARD_HOOK: &str = notice::INPUT_HOOK_UNAVAILABLE;

fn keyboard_hook_ready(current: &Attached) -> bool {
    current
        .hook
        .as_ref()
        .is_some_and(|hook| hook.stats().last_install_error.is_none())
}

fn test_outcome(name: &str, result: CaptureResult) -> (CalibrationTestResult, UiNotice) {
    match result {
        CaptureResult::Detected { .. } | CaptureResult::RuneNinja(_) => (
            CalibrationTestResult::Found,
            calibration_notice(format!("{name}: 화면에서 찾았습니다"), NoticeLevel::Success),
        ),
        CaptureResult::NoMatch | CaptureResult::FullClient(_) => (
            CalibrationTestResult::NotFound,
            calibration_notice(
                format!("{name}: 화면에서 찾지 못했습니다"),
                NoticeLevel::Error,
            ),
        ),
        CaptureResult::Error(error) => (
            CalibrationTestResult::Failed,
            UiNotice::failure("calibrate", notice::CAPTURE_FAILED, NoPath(error)),
        ),
    }
}

fn test_capture_matches(captured: &CaptureContext, current: Option<&CaptureContext>) -> bool {
    Some(captured) == current
}

fn calibration_target_valid(
    search: &exile_core::search_strings::SearchStrings,
    game: exile_core::game::Game,
    id: &str,
) -> bool {
    (matches!(
        id,
        exile_core::search_strings::PASSIVE_TREE_ID | exile_core::search_strings::BETRAYAL_ID
    ) && game == exile_core::game::Game::Poe1)
        || (game == exile_core::game::Game::Poe2
            && matches!(
                id,
                exile_core::rune_ninja::RUNESHAPING_ID
                    | exile_core::rune_ninja::RUNESHAPING_CONTROLLER_ID
            ))
        || search.detect_lists().any(|list| list.id == id)
}

impl SettingsHandoff {
    fn check_slots(self, slots: &SlotOverlay) -> Result<(), crate::session::UiNotice> {
        if self == Self::Calibrate && slots.is_open() {
            return Err(calibration_notice(
                "슬롯 선택 창을 닫은 뒤 보정하세요",
                NoticeLevel::Error,
            ));
        }
        Ok(())
    }
}

impl Coordinator {
    fn calibration_game(&self) -> Result<&Attached, &'static str> {
        let current = self
            .attached
            .as_ref()
            .filter(|current| game::is_alive(&current.game))
            .ok_or(NO_GAME)?;
        if !keyboard_hook_ready(current) {
            return Err(NO_KEYBOARD_HOOK);
        }
        Ok(current)
    }

    pub(super) fn begin_calibration(
        &mut self,
        target: omni::CalibrationTarget,
    ) -> Result<(), crate::session::UiNotice> {
        SettingsHandoff::Calibrate.check_slots(&self.slots.borrow())?;
        self.calibration_game()
            .map_err(|reason| calibration_notice(reason, NoticeLevel::Error))?;
        self.menu_state.invalidate(&mut self.paste_state);
        reset_wheel(
            self.attached
                .as_ref()
                .and_then(|current| current.hook.as_deref()),
        );
        let request = start_calibration(
            self.attached.as_ref(),
            &mut self.menu_state,
            self.foreground_epoch.current(),
            target,
        )?;
        self.calibration.phase = CalibrationPhase::Capturing(request);
        Ok(())
    }

    fn begin_calibration_test(
        &mut self,
        target: omni::CalibrationTarget,
    ) -> Result<(), crate::session::UiNotice> {
        let current = self
            .calibration_game()
            .map_err(|reason| calibration_notice(reason, NoticeLevel::Error))?;
        let context = attached_context(current).map_err(|error| {
            UiNotice::failure("calibrate", notice::CAPTURE_FAILED, NoPath(error))
        })?;
        let template = self
            .templates
            .cache
            .get_for(&target.id, &context)
            .ok_or_else(|| {
                calibration_notice(
                    format!("{}: 지금 해상도에 맞는 보정이 없습니다", target.name),
                    NoticeLevel::Error,
                )
            })?;
        let detect = DetectTarget {
            list_id: target.id.clone(),
            rect: template.entry.rect.clone().into(),
            template: Arc::clone(&template.image),
        };
        self.menu_state.invalidate(&mut self.paste_state);
        let current = self.attached.as_ref().expect("검사한 게임 연결");
        reset_wheel(current.hook.as_deref());
        let client_size = context.client_size;
        let id = self.menu_state.reserve_capture_id();
        self.calibration.phase = CalibrationPhase::Testing(CalibrationCapture {
            id,
            generation: self.foreground_epoch.current(),
            target,
            context: Some(context),
        });
        current.capture.submit(
            id,
            CaptureJob::Detect {
                targets: vec![detect],
                client_size,
                tolerance: self.settings.capture.tolerance.min(255) as u8,
                save_failed: None,
            },
        );
        Ok(())
    }

    fn handle_calibration_test(
        &mut self,
        cx: &mut AsyncApp,
        request: CalibrationCapture,
        result: CaptureResult,
    ) {
        let target = request.target;
        let foreground = self
            .attached
            .as_ref()
            .filter(|current| game::foreground_pid() == Some(current.game.pid));
        let (Some(current), Some(captured)) = (foreground, request.context) else {
            if let Some(handoff) = self.calibration.settings_handoff.take()
                && let Some(settings) = handoff.window(&self.settings_door)
            {
                window::show_settings_window_inactive(settings.hwnd());
            }
            return;
        };
        if !test_capture_matches(&captured, attached_context(current).ok().as_ref()) {
            self.abort_calibration(cx, "화면이 변경되어 보정 검사를 취소했습니다");
            return;
        }
        let (outcome, notice) = test_outcome(&target.name, result);
        self.windows.notices.push(notice);
        if let Some(settings) = self
            .calibration
            .settings_handoff
            .as_ref()
            .and_then(|handoff| handoff.window(&self.settings_door))
        {
            let _ = settings.handle().update(cx, |view, _, cx| {
                view.set_calibration_test(target.id, outcome, cx);
            });
        }
        self.restore_calibration_settings();
    }

    pub(super) fn clear_settings_calibration_test(&mut self, cx: &mut AsyncApp) {
        if let Some((_, settings)) = self.settings_door.open.as_ref() {
            let _ = settings.handle().update(cx, |view, _, cx| {
                view.clear_calibration_test(cx);
            });
        }
    }

    fn abort_calibration(&mut self, cx: &mut AsyncApp, reason: &str) {
        self.calibration.cancel(cx);
        self.restore_calibration_settings();
        self.windows
            .notices
            .push(calibration_notice(reason, NoticeLevel::Error));
    }

    fn expire_settings_calibration(&mut self, cx: &mut AsyncApp) -> bool {
        let Some(reason) = self
            .calibration
            .settings_handoff
            .as_ref()
            .and_then(|handoff| handoff.stage.expired(Instant::now()))
        else {
            return false;
        };
        self.abort_calibration(cx, reason);
        true
    }

    pub(super) fn revalidate_search_calibration(&mut self, cx: &mut AsyncApp) {
        let valid = |id: &str| calibration_target_valid(&self.search, self.app_state.game, id);
        let waiting = self.calibration.settings_handoff.as_ref().is_some_and(|handoff| {
            matches!(&handoff.stage, SettingsCalibrationStage::Foreground { target, .. } if !valid(&target.id))
        });
        let capturing = match &self.calibration.phase {
            CalibrationPhase::Capturing(request) | CalibrationPhase::Testing(request) => {
                !valid(&request.target.id)
            }
            CalibrationPhase::Idle | CalibrationPhase::Editing { .. } => false,
        };
        let open = self.calibration.phase.editor_id().is_some()
            && self.calibration.view.read_with(cx, |view, _| {
                view.state
                    .as_ref()
                    .and_then(|state| state.target.as_deref())
                    .is_none_or(|id| !valid(id))
            });
        if waiting || capturing || open {
            self.abort_calibration(cx, "보정할 목록이 삭제되었거나 꺼졌습니다");
        }
    }

    pub(super) fn request_settings_calibration(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        list_id: &str,
        handoff: SettingsHandoff,
    ) {
        if self.calibration.is_active()
            || self.calibration.save.is_some()
            || self.calibration.settings_handoff.is_some()
        {
            return;
        }
        if !self
            .settings_door
            .open
            .as_ref()
            .is_some_and(|(open, _)| *open == id)
        {
            return;
        }
        let Some(target) = omni::calibration_targets(&self.search, self.app_state.game)
            .into_iter()
            .find(|target| target.id == list_id)
        else {
            self.windows.notices.push(calibration_notice(
                "목록을 저장한 뒤 보정하세요",
                NoticeLevel::Error,
            ));
            return;
        };
        if let Err(notice) = handoff.check_slots(&self.slots.borrow()) {
            self.windows.notices.push(notice);
            return;
        }
        let current = match self.calibration_game() {
            Ok(current) => current,
            Err(reason) => {
                self.windows
                    .notices
                    .push(calibration_notice(reason, NoticeLevel::Error));
                return;
            }
        };
        if !window::activate_game_after_settings(current.game.hwnd, current.game.pid) {
            self.windows.notices.push(calibration_notice(
                "게임 창을 전경으로 가져올 수 없습니다",
                NoticeLevel::Error,
            ));
            return;
        }
        self.close_transient_overlays(cx);
        if let Some((_, settings)) = self.settings_door.open.as_ref() {
            window::hide_settings_window(settings.hwnd());
        }
        self.calibration.settings_handoff = Some(SettingsCalibration {
            window_id: id,
            stage: SettingsCalibrationStage::Foreground {
                target,
                handoff,
                deadline: Instant::now() + Duration::from_secs(2),
            },
        });
    }

    pub(in super::super) fn poll_settings_calibration(&mut self, cx: &mut AsyncApp) {
        if self.calibration.settings_handoff.is_some() && !self.expire_settings_calibration(cx) {
            if let Err(reason) = self.calibration_game() {
                self.abort_calibration(cx, reason);
            } else if self.attached.as_ref().is_some_and(Attached::in_foreground)
                && self
                    .model
                    .read_with(cx, |model, _| model.debug.game_foreground)
                && !self.expire_settings_calibration(cx)
                && let Some(handoff) = self.calibration.settings_handoff.as_mut()
                && matches!(handoff.stage, SettingsCalibrationStage::Foreground { .. })
            {
                let stage = std::mem::replace(
                    &mut handoff.stage,
                    SettingsCalibrationStage::Capture {
                        deadline: Instant::now() + Duration::from_secs(5),
                    },
                );
                if let SettingsCalibrationStage::Foreground {
                    target, handoff, ..
                } = stage
                    && let Err(notice) = match handoff {
                        SettingsHandoff::Calibrate => self.begin_calibration(target),
                        SettingsHandoff::Test => self.begin_calibration_test(target),
                    }
                {
                    self.windows.notices.push(notice);
                    self.restore_calibration_settings();
                }
            }
            if self
                .calibration
                .settings_handoff
                .as_ref()
                .is_some_and(|handoff| {
                    !matches!(handoff.stage, SettingsCalibrationStage::Foreground { .. })
                })
                && !self.calibration.is_active()
                && self.calibration.save.is_none()
            {
                self.restore_calibration_settings();
            }
        }
        if let Some(hook) = self
            .attached
            .as_ref()
            .and_then(|current| current.hook.as_deref())
        {
            hook.watch_calibration(self.calibration.phase.editor_id());
        }
        self.refresh_settings_calibration(cx);
    }

    pub(super) fn restore_calibration_settings(&mut self) {
        if let Some(handoff) = self.calibration.settings_handoff.take()
            && let Some(settings) = handoff.window(&self.settings_door)
            && let Err(error) = window::show_settings_window(settings.hwnd())
        {
            self.windows.notices.push(UiNotice::failure(
                "calibrate",
                notice::SETTINGS_OPEN_FAILED,
                anyhow::Error::from(error),
            ));
        }
    }

    fn refresh_settings_calibration(&mut self, cx: &mut AsyncApp) {
        let Some((_, settings)) = self.settings_door.open.as_ref() else {
            return;
        };
        let _ = settings.handle().update(cx, |view, _, cx| {
            use crate::ui::settings_window::SettingsSection;
            if !matches!(
                view.section_handle().get(),
                SettingsSection::SearchStrings
                    | SettingsSection::Hotkeys
                    | SettingsSection::Advanced
                    | SettingsSection::RuneNinja
            ) {
                return;
            }
            if let Some(current) = &self.attached {
                let monitor = window::monitor_layout(current.game.hwnd).ok();
                if self
                    .calibration
                    .settings_context
                    .as_ref()
                    .is_none_or(|cached| {
                        cached.attachment_id != current.attachment_id
                            || cached.client_size != (current.rect.width, current.rect.height)
                            || cached.scale != current.scale
                            || cached.monitor != monitor
                    })
                {
                    self.calibration.settings_context = Some(SettingsCaptureContext {
                        attachment_id: current.attachment_id,
                        client_size: (current.rect.width, current.rect.height),
                        scale: current.scale,
                        monitor,
                        context: attached_context(current).ok(),
                    });
                }
            } else {
                self.calibration.settings_context = None;
            }
            let context = self
                .calibration
                .settings_context
                .as_ref()
                .and_then(|cached| cached.context.as_ref());
            view.update_search_calibration(
                &self.search,
                &self.templates.cache,
                self.attached.is_some(),
                self.attached.as_ref().is_some_and(keyboard_hook_ready),
                context,
                cx,
            );
        });
    }

    pub(super) fn handle_calibration_event(&mut self, cx: &mut AsyncApp, event: CalibrateEvent) {
        if matches!(event, CalibrateEvent::Cancel) {
            self.calibration.cancel(cx);
            self.restore_calibration_settings();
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
        let valid_target = self.calibration.view.read_with(cx, |view, _| {
            view.state
                .as_ref()
                .and_then(|state| state.target.as_deref())
                .is_some_and(|id| calibration_target_valid(&self.search, self.app_state.game, id))
        });
        if !valid_target {
            self.abort_calibration(cx, "보정할 목록이 삭제되었거나 꺼졌습니다");
            return;
        }
        let context = attached_context(current);
        let CalibrationPhase::Editing {
            id,
            context: captured,
        } = &self.calibration.phase
        else {
            return;
        };
        let id = *id;
        let prepared: Result<_, String> = self.calibration.view.read_with(cx, |view, _| {
            let state = view.state.as_ref().ok_or("보정 화면이 닫혔습니다")?;
            let context = validate_context(
                Some(captured.clone()),
                context.as_ref().ok(),
                (state.image.width, state.image.height),
            )?;
            if !state.can_save() {
                return Err("목록과 가로, 세로 8픽셀 이상의 영역을 고르세요".into());
            }
            let target = state.target.as_ref().expect("저장 가능한 대상");
            let name = view.target_name().to_owned();
            Ok((
                exile_core::detect::CalibrationEntry {
                    id: target.clone(),
                    rect: state.rect.expect("저장 가능한 영역").into(),
                    context,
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
                if self.calibration.settings_handoff.is_some() {
                    self.calibration.cancel(cx);
                    self.restore_calibration_settings();
                }
                return;
            }
        };
        let store = Arc::clone(&self.templates.store);
        let save_tx = self.menu_tx.clone();
        self.calibration.save = Some(cx.background_executor().spawn(async move {
            let result = store.save(entry, &image);
            let _ = save_tx.try_send(MenuInput::CalibrationSaved { id, name, result });
        }));
    }

    pub(super) fn handle_calibration_reply(
        &mut self,
        cx: &mut AsyncApp,
        reply: CalibrationPhase,
        result: CaptureResult,
        guide_client_changed: &mut bool,
    ) {
        if self.expire_settings_calibration(cx) {
            return;
        }
        let request = match reply {
            CalibrationPhase::Capturing(request) => request,
            CalibrationPhase::Testing(request) => {
                return self.handle_calibration_test(cx, request, result);
            }
            CalibrationPhase::Idle | CalibrationPhase::Editing { .. } => return,
        };
        let Some(current) = self.attached.as_mut() else {
            return;
        };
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
                match validate_context(
                    request.context,
                    context.as_ref().ok(),
                    (image.width, image.height),
                ) {
                    Ok(captured) => {
                        current.rect = rect.expect("검사한 클라이언트 사각형");
                        current.scale = captured.scale;
                        *guide_client_changed = true;
                        cx.update(|cx| {
                            for (index, _) in [
                                (PANEL_DEBUG, self.shown.debug),
                                (PANEL_GUIDE_SELECT, self.shown.guide_select),
                            ]
                            .into_iter()
                            .filter(|&(_, shown)| shown)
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
                            .update(cx, |view, cx| view.set_image(image, &request.target, cx));
                        self.model.update(cx, |model, cx| {
                            if model.debug.record_context(context.ok()) {
                                cx.notify();
                            }
                        });
                        self.calibration.settings_context = Some(SettingsCaptureContext {
                            attachment_id: current.attachment_id,
                            client_size: (current.rect.width, current.rect.height),
                            scale: current.scale,
                            monitor: window::monitor_layout(current.game.hwnd).ok(),
                            context: Some(captured.clone()),
                        });
                        self.calibration.phase = CalibrationPhase::Editing {
                            id: request.id,
                            context: captured,
                        };
                        if let Some(handoff) = &mut self.calibration.settings_handoff {
                            handoff.stage = SettingsCalibrationStage::Open;
                        }
                        if self.shown.calibrate {
                            cx.update(|cx| request_place(cx, self.calibration.hwnd, current.rect));
                        }
                    }
                    Err(error) => self
                        .windows
                        .notices
                        .push(calibration_notice(error, NoticeLevel::Error)),
                }
            }
            CaptureResult::Error(error) => self.windows.notices.push(UiNotice::failure(
                "calibrate",
                notice::CAPTURE_FAILED,
                NoPath(error),
            )),
            CaptureResult::Detected { .. }
            | CaptureResult::NoMatch
            | CaptureResult::RuneNinja(_)
            | CaptureResult::FullClient(_) => {}
        }
    }

    pub(in super::super) fn refresh_calibration_targets(&mut self, cx: &mut AsyncApp) {
        if matches!(
            self.menu_state.open,
            Some(omni::MenuRequest::CalibrationTargets(_))
        ) && let Some(current) = &self.attached
        {
            let context = attached_context(current).ok();
            self.menu.update(cx, |view, cx| {
                if view.refresh_calibration(&self.templates.cache, context.as_ref()) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_found_calibration_target_is_a_success() {
        let list_id = "vendor".into();
        for (result, outcome, level) in [
            (
                CaptureResult::Detected { list_id },
                CalibrationTestResult::Found,
                NoticeLevel::Success,
            ),
            (
                CaptureResult::NoMatch,
                CalibrationTestResult::NotFound,
                NoticeLevel::Error,
            ),
        ] {
            let (found, notice) = test_outcome("상인", result);
            assert_eq!((found, notice.level), (outcome, level));
        }
    }

    #[test]
    fn slot_selection_blocks_the_calibration_editor_but_not_detection() {
        use crate::app::slots::{GuideSelectInput, guide_select_input};

        let mut session = crate::app::tests::empty_session();
        let mut slots = SlotOverlay::default();
        let edit = SettingsHandoff::Calibrate;
        assert!(edit.check_slots(&slots).is_ok());

        assert!(guide_select_input(
            GuideSelectInput::Start,
            &mut slots,
            &mut session,
            &mut Default::default(),
            &mut Default::default(),
        ));
        let notice = edit
            .check_slots(&slots)
            .expect_err("슬롯 선택 중에 보정 편집기 진입이 허용되었습니다");
        assert_eq!(notice.level, NoticeLevel::Error);
        assert_eq!(notice.text, "슬롯 선택 창을 닫은 뒤 보정하세요");
        assert!(SettingsHandoff::Test.check_slots(&slots).is_ok());

        slots.close(&mut session);
        assert!(edit.check_slots(&slots).is_ok());
    }

    #[test]
    fn detection_test_rejects_a_changed_screen_even_with_the_same_foreground_epoch() {
        let original = CaptureContext {
            method: CaptureMethod::GraphicsCapture,
            client_size: (800, 600),
            hdr: false,
            scale: 1.0,
        };
        let accepts = |current: Option<&CaptureContext>| test_capture_matches(&original, current);
        assert!(accepts(Some(&original)));
        let mut changed = original.clone();
        changed.client_size.0 += 1;
        assert!(!accepts(Some(&changed)));
        let mut changed = original.clone();
        changed.scale = 1.5;
        assert!(!accepts(Some(&changed)));
        let mut changed = original.clone();
        changed.hdr = true;
        assert!(!accepts(Some(&changed)));
        assert!(!accepts(None));
    }
}
