use exile_core::detect::CaptureContext;
use exile_platform::Hwnd;
use gpui::{AsyncApp, Entity, Task};

use super::super::windows::CalibrationCapture;
use crate::ui::calibrate::CalibrateView;

/// 멈춘 화면 보정의 상태. 진행 중이면 가이드 선택 입력을 막는다.
pub(super) struct Calibration {
    pub(super) view: Entity<CalibrateView>,
    pub(super) hwnd: Hwnd,
    pub(super) pending: Option<CalibrationCapture>,
    pub(super) context: Option<Result<CaptureContext, String>>,
    pub(super) id: u64,
    pub(super) save: Option<Task<()>>,
}

impl Calibration {
    pub(super) fn is_active(&self) -> bool {
        self.pending.is_some() || self.context.is_some()
    }

    /// 진행 중인 보정을 버리고 보기의 캡처 이미지를 비운다.
    pub(super) fn cancel(&mut self, cx: &mut AsyncApp) {
        self.pending = None;
        self.context = None;
        self.view.update(cx, |view, cx| view.clear(cx));
    }
}
