use std::{sync::Arc, time::SystemTime};

use exile_core::detect::CaptureMethod;
use exile_platform::game;
use gpui::AsyncApp;

use super::Coordinator;
use crate::{
    app::{
        MenuInput, saved_at,
        windows::{
            PANEL_DEBUG, PANEL_GUIDE_SELECT, attached_context, calibration_notice,
            finish_calibration_capture,
        },
    },
    capture_worker::{CaptureResult, current_context},
    omni,
    overlay::request_place,
    session::NoticeLevel,
    ui::calibrate::{CalibrateEvent, validate_context},
};

impl Coordinator {
    pub(super) fn handle_calibration_event(&mut self, cx: &mut AsyncApp, event: CalibrateEvent) {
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

    pub(super) fn handle_calibration_capture(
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
                            .update(cx, |view, cx| view.set_image(image, &target, cx));
                        self.model.update(cx, |model, cx| {
                            if model.debug.record_context(context.ok()) {
                                cx.notify();
                            }
                        });
                        self.calibration.context = Some(captured);
                        self.calibration.id = id;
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
            CaptureResult::Error(error) => self.windows.notices.push(calibration_notice(
                format!("화면 캡처 실패: {error}"),
                NoticeLevel::Error,
            )),
            _ => {}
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
