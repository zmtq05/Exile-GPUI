use std::time::Instant;

use exile_core::{detect::CaptureContext, geometry::PhysicalRect};
use exile_platform::Hwnd;
use gpui::{AsyncApp, Entity, Task};

use super::super::windows::CalibrationCapture;
use crate::{omni::CalibrationTarget, ui::calibrate::CalibrateView};

pub(super) struct Calibration {
    pub(super) view: Entity<CalibrateView>,
    pub(super) hwnd: Hwnd,
    pub(super) settings_handoff: Option<SettingsCalibration>,
    pub(super) settings_context: Option<SettingsCaptureContext>,
    pub(super) pending: Option<CalibrationCapture>,
    /// 설정의 [테스트]가 보낸 감지 캡처.
    pub(super) test: Option<CalibrationTest>,
    pub(super) context: Option<Result<CaptureContext, String>>,
    pub(super) id: u64,
    pub(super) save: Option<Task<()>>,
}

impl Calibration {
    pub(super) fn is_active(&self) -> bool {
        self.pending.is_some() || self.test.is_some() || self.context.is_some()
    }

    pub(super) fn cancel(&mut self, cx: &mut AsyncApp) {
        self.pending = None;
        self.test = None;
        self.context = None;
        self.view.update(cx, |view, cx| view.clear(cx));
    }
}

pub(super) struct CalibrationTest {
    pub id: u64,
    pub list_id: String,
    pub name: String,
}

/// 설정에서 게임으로 전경을 넘긴 뒤 할 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SettingsHandoff {
    Calibrate,
    Test,
}

pub(super) struct SettingsCalibration {
    pub window_id: u64,
    pub stage: SettingsCalibrationStage,
}

pub(super) enum SettingsCalibrationStage {
    Foreground {
        target: CalibrationTarget,
        handoff: SettingsHandoff,
        deadline: Instant,
    },
    Capture {
        deadline: Instant,
    },
    Open,
}

impl SettingsCalibrationStage {
    pub(super) fn expired(&self, now: Instant) -> Option<&'static str> {
        match self {
            Self::Foreground { deadline, .. } if now >= *deadline => {
                Some("게임 전경 전환을 확인할 수 없습니다")
            }
            Self::Capture { deadline } if now >= *deadline => Some("화면 캡처 응답이 없습니다"),
            _ => None,
        }
    }
}

pub(super) struct SettingsCaptureContext {
    pub attachment_id: u64,
    pub client_size: (u32, u32),
    pub scale: f32,
    pub monitor: Option<(usize, PhysicalRect)>,
    pub context: Option<CaptureContext>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn foreground_arriving_after_deadline_expires_before_starting_capture() {
        let deadline = Instant::now();
        let stage = SettingsCalibrationStage::Foreground {
            target: CalibrationTarget {
                id: "vendor".into(),
                name: "상인".into(),
            },
            handoff: SettingsHandoff::Calibrate,
            deadline,
        };
        assert!(stage.expired(deadline - Duration::from_millis(1)).is_none());
        assert_eq!(
            stage.expired(deadline + Duration::from_millis(1)),
            Some("게임 전경 전환을 확인할 수 없습니다")
        );
    }

    #[test]
    fn capture_arriving_after_deadline_expires_before_opening_editor() {
        let deadline = Instant::now();
        let stage = SettingsCalibrationStage::Capture { deadline };
        assert!(stage.expired(deadline - Duration::from_millis(1)).is_none());
        assert_eq!(
            stage.expired(deadline + Duration::from_millis(1)),
            Some("화면 캡처 응답이 없습니다")
        );
        assert!(
            SettingsCalibrationStage::Open
                .expired(deadline + Duration::from_millis(1))
                .is_none()
        );
    }
}
