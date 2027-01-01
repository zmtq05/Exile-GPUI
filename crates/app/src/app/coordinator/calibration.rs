use std::time::Instant;

use exile_core::{
    detect::CaptureContext,
    geometry::{PhysicalRect, PhysicalSize},
};
use exile_platform::{Hwnd, window};
use gpui::{AsyncApp, Entity, Task};

use super::super::windows::{Attached, CalibrationCapture};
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

    pub(super) fn can_start(&self) -> bool {
        !self.is_active() && self.save.is_none() && self.settings_handoff.is_none()
    }

    pub(super) fn cancel(&mut self, cx: &mut AsyncApp) {
        self.phase = CalibrationPhase::Idle;
        self.view.update(cx, |view, cx| view.clear(cx));
    }

    pub(super) fn ready_to_restore_settings(&self) -> bool {
        self.settings_handoff.as_ref().is_some_and(|handoff| {
            !matches!(handoff.stage, SettingsCalibrationStage::Foreground { .. })
        }) && !self.is_active()
            && self.save.is_none()
    }

    pub(super) fn take_settings_for_activation<'a, W>(
        &mut self,
        door: &'a crate::app::settings_door::SettingsDoor<W>,
        game_foreground: bool,
        show_inactive: impl FnOnce(&W),
    ) -> Option<&'a W> {
        let window = self.settings_handoff.take()?.window(door)?;
        if game_foreground {
            Some(window)
        } else {
            show_inactive(window);
            None
        }
    }
}

#[derive(Default)]
pub(super) enum CalibrationPhase {
    #[default]
    Idle,
    Capturing(CalibrationCapture),
    Testing(CalibrationCapture),
    Editing {
        id: u64,
        context: CaptureContext,
    },
}

impl CalibrationPhase {
    pub(super) fn editor_id(&self) -> Option<u64> {
        match self {
            Self::Editing { id, .. } => Some(*id),
            Self::Idle | Self::Capturing(_) | Self::Testing(_) => None,
        }
    }

    pub(super) fn cancel_capture(&mut self) {
        match self {
            Self::Capturing(_) => *self = Self::Idle,
            // 검사 응답이 오면 숨긴 설정 창만 복구한다.
            Self::Testing(request) => request.context = None,
            Self::Idle | Self::Editing { .. } => {}
        }
    }

    pub(super) fn rebase_capture(&mut self, from: u64, to: u64) {
        if let Self::Capturing(request) = self
            && request.generation == from
        {
            request.generation = to;
        }
    }

    pub(super) fn reports_disconnect(&self, generation: u64) -> bool {
        match self {
            Self::Capturing(_) => true,
            Self::Testing(test) => test.context.is_some() && test.generation == generation,
            Self::Idle | Self::Editing { .. } => false,
        }
    }

    pub(super) fn take_reply(&mut self, id: u64, generation: u64) -> Option<Self> {
        let (Self::Capturing(request) | Self::Testing(request)) = self else {
            return None;
        };
        if request.id != id {
            return None;
        }
        if request.generation != generation {
            self.cancel_capture();
        }
        Some(std::mem::take(self))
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
            Self::Foreground { .. } | Self::Capture { .. } | Self::Open => None,
        }
    }
}

pub(super) struct SettingsCaptureContext {
    pub(super) key: SettingsCaptureKey,
    pub(super) context: Option<CaptureContext>,
}

#[derive(Debug, PartialEq)]
pub(super) struct SettingsCaptureKey {
    attachment_id: u64,
    client_size: PhysicalSize,
    scale: f32,
    monitor: Option<(usize, PhysicalRect)>,
}

impl SettingsCaptureKey {
    pub(super) fn read(current: &Attached) -> Self {
        Self {
            attachment_id: current.attachment_id,
            client_size: current.rect.size(),
            scale: current.scale,
            monitor: window::monitor_layout(current.game.hwnd).ok(),
        }
    }
}

#[cfg(all(test, windows))]
#[path = "../../../tests/race_stress/calibration.rs"]
mod race_stress;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use crate::omni::{self, MenuState};
    use exile_core::detect::CaptureMethod;

    #[cfg(windows)]
    #[test]
    fn settings_capture_key_ignores_position_but_tracks_resize_scale_and_reattachment() {
        let mut game = super::super::user_window_tests::attached();
        let key = SettingsCaptureKey::read(&game);
        game.rect.x += 50;
        assert_eq!(SettingsCaptureKey::read(&game), key);
        game.rect.width += 1;
        assert_ne!(SettingsCaptureKey::read(&game), key);
        game.rect.width -= 1;
        game.scale = 1.5;
        assert_ne!(SettingsCaptureKey::read(&game), key);
        game.scale = key.scale;
        game.attachment_id += 1;
        assert_ne!(SettingsCaptureKey::read(&game), key);
    }

    fn capture_request(id: u64, target: &str) -> CalibrationCapture {
        CalibrationCapture {
            id,
            generation: 0,
            context: None,
            target: omni::CalibrationTarget {
                id: target.into(),
                name: target.into(),
            },
        }
    }

    #[test]
    fn full_client_result_does_not_recheck_context() {
        use crate::{
            capture_worker::CaptureResult,
            omni::{MenuEffect, OmniContext, TemplateCache},
        };
        use exile_core::{item_text::NotParsed, search_strings::SearchStrings};
        let data = SearchStrings { lists: vec![] };
        let templates = TemplateCache::default();
        let mut menu = MenuState::default();
        let id = menu.reserve_capture_id();
        let mut phase = CalibrationPhase::Capturing(capture_request(id, "vendor"));
        assert!(!menu.complete_capture(
            id,
            0,
            CaptureResult::FullClient(
                exile_core::detect::Image::new(1, 1, vec![0, 0, 0, 255]).unwrap()
            ),
        ));
        assert!(
            matches!(phase.take_reply(id, 0), Some(CalibrationPhase::Capturing(r)) if r.id == id)
        );
        assert!(phase.take_reply(id, 0).is_none());
        assert!(matches!(
            menu.omni_effect(
                OmniContext::new(&Default::default()),
                0,
                |_| Err(NotParsed::NotItem),
                &data,
                || panic!("보정용 전체 캡처가 omni 감지 맥락을 다시 읽지 않는다"),
                &templates
            ),
            MenuEffect::None
        ));
        assert!(menu.open.is_none());
        assert!(menu.take_notices().is_empty());
    }

    #[test]
    fn late_full_client_cannot_replace_newer_request() {
        let mut menu = MenuState::default();
        let old = menu.reserve_capture_id();
        let latest = menu.reserve_capture_id();
        let mut phase = CalibrationPhase::Capturing(capture_request(latest, "vendor"));
        assert!(phase.take_reply(old, 0).is_none());
        assert!(matches!(&phase, CalibrationPhase::Capturing(r) if r.id == latest));
        assert!(
            matches!(phase.take_reply(latest, 0), Some(CalibrationPhase::Capturing(r)) if r.target.id == "vendor")
        );
        assert!(phase.take_reply(latest, 0).is_none());

        let old = menu.reserve_capture_id();
        phase = CalibrationPhase::Capturing(capture_request(old, "vendor"));
        phase.cancel_capture();
        assert!(phase.take_reply(old, 0).is_none());
        let test = menu.reserve_capture_id();
        phase = CalibrationPhase::Testing(capture_request(test, "stash"));
        assert!(phase.take_reply(old, 0).is_none());
        assert!(
            matches!(phase.take_reply(test, 0), Some(CalibrationPhase::Testing(r)) if r.id == test)
        );
        assert!(matches!(phase, CalibrationPhase::Idle));
        let old = menu.reserve_capture_id();
        phase = CalibrationPhase::Capturing(capture_request(old, "vendor"));
        assert!(matches!(
            phase.take_reply(old, 1),
            Some(CalibrationPhase::Idle)
        ));
        assert!(phase.take_reply(old, 0).is_none());
    }

    #[test]
    fn late_capture_for_a_replaced_target_does_not_open_the_screen() {
        let mut menu = MenuState::default();
        let first = menu.reserve_capture_id();
        let mut phase = CalibrationPhase::Capturing(capture_request(first, "vendor"));
        assert!(matches!(&phase, CalibrationPhase::Capturing(c) if c.target.id == "vendor"));
        let second = menu.reserve_capture_id();
        phase = CalibrationPhase::Capturing(capture_request(second, "stash"));
        assert!(phase.take_reply(first, 0).is_none());
        assert!(
            matches!(phase.take_reply(second, 0), Some(CalibrationPhase::Capturing(r)) if r.target.id == "stash")
        );
        let third = menu.reserve_capture_id();
        phase = CalibrationPhase::Capturing(capture_request(third, "vendor"));
        assert!(phase.take_reply(first, 0).is_none());
        assert!(phase.take_reply(second, 0).is_none());
        assert!(
            matches!(phase.take_reply(third, 0), Some(CalibrationPhase::Capturing(r)) if r.target.id == "vendor")
        );
    }

    #[test]
    fn reload_only_rebases_current_full_capture() {
        for (old, valid) in [(3, true), (2, false)] {
            let mut request = capture_request(1, "vendor");
            request.generation = old;
            let mut pending = CalibrationPhase::Capturing(request);
            pending.rebase_capture(3, 4);
            assert_eq!(
                matches!(
                    pending.take_reply(1, 4),
                    Some(CalibrationPhase::Capturing(_))
                ),
                valid
            );
            assert!(pending.take_reply(1, old).is_none());
        }
    }

    #[test]
    fn a_detection_test_outlives_capture_cancellation_and_consumes_only_its_reply() {
        for (cancel, generation) in [(true, 0), (false, 1), (false, 0)] {
            let mut test = capture_request(7, "vendor");
            test.context = Some(CaptureContext {
                method: CaptureMethod::GraphicsCapture,
                hdr: false,
                client_size: (32, 24),
                scale: 1.,
            });
            let target = test.target.clone();
            let mut phase = CalibrationPhase::Testing(test);
            assert!(phase.reports_disconnect(0));
            assert!(!phase.reports_disconnect(1));
            if cancel {
                phase.cancel_capture();
            } else if generation == 1 {
                phase.rebase_capture(0, 1);
            }
            assert_eq!(phase.editor_id(), None);
            assert!(phase.take_reply(6, 0).is_none());
            let Some(CalibrationPhase::Testing(request)) = phase.take_reply(7, generation) else {
                panic!()
            };
            assert_eq!(request.target, target);
            assert_eq!(request.context.is_none(), cancel || generation != 0);
            assert!(phase.take_reply(7, 0).is_none());
            assert!(matches!(phase, CalibrationPhase::Idle));
        }
    }

    #[test]
    fn cancelled_capture_restores_settings_once_without_taking_focus() {
        use gpui::AppContext as _;

        let mut app = gpui::TestAppContext::single();
        let mut door = crate::app::settings_door::SettingsDoor::new();
        door.open = Some((4, "original"));
        let mut calibration = Calibration {
            view: app.new(|_| CalibrateView::default()),
            hwnd: Hwnd(0),
            settings_handoff: Some(SettingsCalibration {
                window_id: 4,
                stage: SettingsCalibrationStage::Capture {
                    deadline: app.background_executor().now() + Duration::from_secs(5),
                },
            }),
            settings_context: None,
            phase: CalibrationPhase::Capturing(capture_request(7, "vendor")),
            save: None,
        };
        assert!(!calibration.ready_to_restore_settings());
        assert!(!calibration.can_start());
        calibration.phase.cancel_capture();
        assert!(calibration.ready_to_restore_settings());
        assert!(!calibration.can_start());
        let mut inactive = Vec::new();
        for _ in 0..2 {
            let activate = calibration.take_settings_for_activation(&door, false, |window| {
                inactive.push(*window);
            });
            assert!(activate.is_none());
        }
        assert_eq!(inactive, ["original"]);
        assert!(!calibration.ready_to_restore_settings());
        assert!(calibration.can_start());
        calibration.save = Some(Task::ready(()));
        assert!(!calibration.can_start());
        calibration.save = None;

        calibration.settings_handoff = Some(SettingsCalibration {
            window_id: 4,
            stage: SettingsCalibrationStage::Open,
        });
        assert_eq!(
            calibration.take_settings_for_activation(&door, true, |_| panic!()),
            Some(&"original")
        );
    }

    #[test]
    fn calibration_result_belongs_to_the_window_that_requested_it() {
        let handoff = SettingsCalibration {
            window_id: 4,
            stage: SettingsCalibrationStage::Open,
        };
        let mut door = crate::app::settings_door::SettingsDoor::new();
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
