use exile_core::detect::CaptureContext;
use exile_platform::Hwnd;
use gpui::{AsyncApp, Entity, Task};

use super::super::windows::CalibrationCapture;
use crate::ui::calibrate::CalibrateView;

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

    pub(super) fn cancel(&mut self, cx: &mut AsyncApp) {
        self.pending = None;
        self.context = None;
        self.view.update(cx, |view, cx| view.clear(cx));
    }
}
