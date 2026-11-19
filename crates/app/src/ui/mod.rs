//! 공유 세션과 비활성 오버레이 뷰. 창 수명과 표시 여부는 호출자가 관리한다.
//!
//! `DebugState::push_record`로 입력을 보관한다. 통합 계층은 `ToastView::is_empty`로
//! 알림 창 표시·숨김 전이를 결정한다.
pub mod icons;
pub mod theme;

pub mod calibrate;
pub mod debug_panel;
pub mod guide_panel;
pub mod regex_menu;
pub mod search_menu;
pub mod slot_screen;
pub mod toast;

use std::collections::VecDeque;

use exile_platform::hook::{InputRecord, StatsSnapshot};

use crate::session::Session;

pub use debug_panel::DebugPanel;
pub use guide_panel::GuidePanel;
pub use toast::ToastView;

pub struct SessionModel {
    pub session: Session,
    pub debug: DebugState,
    pub force_redraw: bool,
}

#[derive(Default)]
pub struct DebugState {
    pub stats: Option<StatsSnapshot>,
    pub game_foreground: bool,
    /// 오래된 것이 앞이다. 통합 계층은 `push_record`로 최대 500개를 유지한다.
    pub records: VecDeque<InputRecord>,
    pub log_paused: bool,
}

impl DebugState {
    pub fn push_record(&mut self, record: InputRecord) {
        while self.records.len() >= 500 {
            self.records.pop_front();
        }
        self.records.push_back(record);
    }

    pub fn latest_records(&self) -> impl Iterator<Item = &InputRecord> {
        self.records.iter().rev().take(20)
    }
}

fn panel(scale: f32) -> gpui::Div {
    use gpui::{Styled, div};
    div()
        .size_full()
        .flex()
        .flex_col()
        .p(theme::px(theme::PADDING, scale))
        .gap(theme::px(theme::GAP, scale))
        .bg(theme::BACKGROUND)
        .border(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(theme::BORDER)
        .font_family(theme::FONT_FAMILY)
        .text_size(theme::px(theme::FONT_SIZE, scale))
        .text_color(theme::TEXT)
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
    fn debug_records_evict_oldest_and_display_latest_twenty() {
        let mut debug = DebugState::default();
        for time in 0..503 {
            debug.push_record(record(time));
        }
        assert_eq!(debug.records.len(), 500);
        assert_eq!(debug.records.front().unwrap().time, 3);
        let times: Vec<_> = debug.latest_records().map(|r| r.time).collect();
        assert_eq!(times.len(), 20);
        assert_eq!(times[0], 502);
        assert_eq!(times[19], 483);
    }
}
