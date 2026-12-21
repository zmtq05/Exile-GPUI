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
    pub(super) phase: CalibrationPhase,
    pub(super) save: Option<Task<()>>,
}

impl Calibration {
    pub(super) fn is_active(&self) -> bool {
        !matches!(self.phase, CalibrationPhase::Idle)
    }

    pub(super) fn cancel(&mut self, cx: &mut AsyncApp) {
        self.phase = CalibrationPhase::Idle;
        self.view.update(cx, |view, cx| view.clear(cx));
    }
}

#[derive(Default)]
pub(super) enum CalibrationPhase {
    #[default]
    Idle,
    Capturing(CalibrationCapture),
    Testing {
        id: u64,
        target: CalibrationTarget,
    },
    Editing {
        id: u64,
        context: CaptureContext,
    },
}

impl CalibrationPhase {
    pub(super) fn editor_id(&self) -> Option<u64> {
        match self {
            Self::Editing { id, .. } => Some(*id),
            Self::Idle | Self::Capturing(_) | Self::Testing { .. } => None,
        }
    }

    pub(super) fn cancel_capture(&mut self) {
        if matches!(self, Self::Capturing(_)) {
            *self = Self::Idle;
        }
    }

    pub(super) fn take_test(&mut self, id: u64) -> Option<CalibrationTarget> {
        match std::mem::take(self) {
            Self::Testing {
                id: expected,
                target,
            } if expected == id => Some(target),
            active => {
                *self = active;
                None
            }
        }
    }

    pub(super) fn finish_capture(
        &mut self,
        menu: &mut crate::omni::MenuState,
        id: u64,
        generation: u64,
    ) -> Option<CalibrationCapture> {
        match std::mem::take(self) {
            Self::Capturing(request) if request.id == id => (menu.capture.finish(id, generation)
                == Some(crate::omni::CaptureKind::FullClient))
            .then_some(request),
            active => {
                *self = active;
                None
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SettingsHandoff {
    Calibrate,
    Test,
}

pub(super) struct SettingsCalibration {
    pub window_id: u64,
    pub stage: SettingsCalibrationStage,
}

impl SettingsCalibration {
    pub(super) fn window<'a, W>(
        &self,
        door: &'a crate::app::settings_door::SettingsDoor<W>,
    ) -> Option<&'a W> {
        door.open
            .as_ref()
            .filter(|(id, _)| *id == self.window_id)
            .map(|(_, window)| window)
    }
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

    use crate::omni::{self, CaptureKind, MenuState};
    use exile_core::detect::CaptureMethod;

    fn capture_request(id: u64, target: &str) -> CalibrationCapture {
        CalibrationCapture {
            id,
            context: None,
            target: omni::CalibrationTarget {
                id: target.into(),
                name: target.into(),
            },
        }
    }

    #[test]
    fn late_full_client_cannot_replace_newer_request() {
        let mut menu = MenuState::default();
        let old = menu.capture.begin(CaptureKind::FullClient, 0);
        let latest = menu.capture.begin(CaptureKind::FullClient, 0);
        let mut pending = CalibrationPhase::Capturing(capture_request(latest, "vendor"));
        assert!(pending.finish_capture(&mut menu, old, 0).is_none());
        assert_eq!(menu.capture.pending_id(), Some(latest));
        let request = pending.finish_capture(&mut menu, latest, 0).unwrap();
        assert_eq!(request.target.id, "vendor");
        assert!(pending.finish_capture(&mut menu, latest, 0).is_none());
        let old = menu.capture.begin(CaptureKind::FullClient, 0);
        pending = CalibrationPhase::Capturing(capture_request(old, "vendor"));
        menu.capture.clear();
        assert!(pending.finish_capture(&mut menu, old, 0).is_none());
        let old = menu.capture.begin(CaptureKind::FullClient, 0);
        pending = CalibrationPhase::Capturing(capture_request(old, "vendor"));
        let context = CaptureContext {
            method: CaptureMethod::GraphicsCapture,
            hdr: false,
            client_size: (32, 24),
            scale: 1.0,
        };
        let detect = menu.capture.begin(CaptureKind::Detect(context), 0);
        assert!(pending.finish_capture(&mut menu, old, 0).is_none());
        assert_eq!(menu.capture.pending_id(), Some(detect));
        assert!(matches!(pending, CalibrationPhase::Idle));
        let old = menu.capture.begin(CaptureKind::FullClient, 0);
        pending = CalibrationPhase::Capturing(capture_request(old, "vendor"));
        assert!(pending.finish_capture(&mut menu, old, 1).is_none());
    }

    #[test]
    fn late_capture_for_a_replaced_target_does_not_open_the_screen() {
        let mut menu = MenuState::default();
        let first = menu.capture.begin(CaptureKind::FullClient, 0);
        let mut pending = CalibrationPhase::Capturing(capture_request(first, "vendor"));
        assert!(matches!(&pending, CalibrationPhase::Capturing(c) if c.target.id == "vendor"));
        let second = menu.capture.begin(CaptureKind::FullClient, 0);
        pending = CalibrationPhase::Capturing(capture_request(second, "stash"));
        assert!(pending.finish_capture(&mut menu, first, 0).is_none());
        let request = pending.finish_capture(&mut menu, second, 0).unwrap();
        assert_eq!(request.target.id, "stash");
    }

    #[test]
    fn a_detection_test_outlives_capture_cancellation_and_consumes_only_its_reply() {
        let target = capture_request(7, "vendor").target;
        let mut phase = CalibrationPhase::Testing {
            id: 7,
            target: target.clone(),
        };
        phase.cancel_capture();
        assert_eq!(phase.editor_id(), None);
        assert_eq!(phase.take_test(6), None);
        assert_eq!(phase.take_test(7), Some(target));
        assert_eq!(phase.take_test(7), None);
        assert!(matches!(phase, CalibrationPhase::Idle));
    }

    #[test]
    fn calibration_result_belongs_to_the_window_that_requested_it() {
        let handoff = SettingsCalibration {
            window_id: 4,
            stage: SettingsCalibrationStage::Open,
        };
        let mut door = crate::app::settings_door::SettingsDoor::default();
        door.open = Some((4, "original"));
        assert_eq!(handoff.window(&door), Some(&"original"));
        door.open = None;
        assert!(handoff.window(&door).is_none());
        door.open = Some((5, "replacement"));
        assert!(handoff.window(&door).is_none());
    }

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
            stage.expired(deadline),
            Some("게임 전경 전환을 확인할 수 없습니다")
        );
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
        assert_eq!(stage.expired(deadline), Some("화면 캡처 응답이 없습니다"));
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
