//! 공유 세션과 비활성 오버레이 뷰, 일반 설정 창. 창 수명과 표시 여부는 호출자가 관리한다.
pub mod fonts;
pub mod icon_set;
pub mod icons;
pub mod theme;

pub mod acquire_popup;
pub mod calibrate;
pub mod character_settings;
pub mod debug_panel;
pub mod debug_sections;
pub(crate) mod gem_cut;
pub mod gem_links;
pub(crate) mod guide_hint;
pub mod guide_panel;
pub mod guide_select;
pub mod hotkey_record;
pub mod item_menu;
pub(crate) mod lab;
pub(crate) mod menu_widget;
pub mod pending_settings;
pub mod search_menu;
pub mod settings_window;
pub mod text_input;
pub mod toast;
pub mod tree_view;

use std::collections::VecDeque;

use exile_core::detect::CaptureContext;
use exile_core::log::LogTime;
use exile_platform::hook::{InputRecord, StatsSnapshot};

use crate::omni::{DetectOutcome, LastDetect};
use crate::session::Session;

pub use debug_panel::DebugPanel;
pub use guide_panel::GuidePanel;

pub struct SessionModel {
    pub session: Session,
    pub debug: DebugState,
    pub force_redraw: bool,
}

#[derive(Default)]
pub struct DebugState {
    pub stats: Option<StatsSnapshot>,
    pub key_start_error: Option<String>,
    pub game_foreground: bool,
    /// 오래된 것이 앞이다. 통합 계층은 `push_record`로 최대 500개를 유지한다.
    pub records: VecDeque<InputRecord>,
    pub log_paused: bool,
    /// 감지·보정 때 마지막으로 확인한 캡처 맥락.
    pub capture_context: Option<CaptureContext>,
    pub last_detect: Option<LastDetect>,
    /// 로그에서 마지막으로 읽은 줄의 게임 로그 시각.
    pub last_log_line: Option<LogTime>,
}

impl DebugState {
    pub fn push_record(&mut self, record: InputRecord) {
        while self.records.len() >= 500 {
            self.records.pop_front();
        }
        self.records.push_back(record);
    }

    pub(crate) fn record_context(&mut self, context: Option<CaptureContext>) -> bool {
        if context.is_some() && context != self.capture_context {
            self.capture_context = context;
            true
        } else {
            false
        }
    }

    /// 감지 쪽에서 받은 맥락과 결과를 옮긴다. 결과가 있으면 `at_ms_of_day`(로컬 자정부터의
    /// 밀리초)를 시각으로 붙인다. 바뀐 것이 있으면 참이다.
    pub fn record_detect(
        &mut self,
        context: Option<CaptureContext>,
        outcome: Option<DetectOutcome>,
        at_ms_of_day: u32,
    ) -> bool {
        let mut changed = self.record_context(context);
        if let Some(outcome) = outcome {
            self.last_detect = Some(LastDetect {
                at_ms_of_day,
                outcome,
            });
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(time: u32) -> exile_platform::hook::InputRecord {
        exile_platform::hook::InputRecord {
            time,
            index: 42,
            pressed: true,
            injected: false,
            consumed: true,
            action: None,
        }
    }

    #[test]
    fn debug_records_evict_oldest_beyond_five_hundred() {
        let mut debug = DebugState::default();
        for time in 0..503 {
            debug.push_record(record(time));
        }
        assert_eq!(debug.records.len(), 500);
        assert_eq!(debug.records.front().unwrap().time, 3);
        assert_eq!(debug.records.back().unwrap().time, 502);
    }
}
