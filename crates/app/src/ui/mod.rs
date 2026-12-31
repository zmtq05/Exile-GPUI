pub mod fonts;
pub mod icon_set;
pub mod icons;
pub mod theme;

pub mod acquire_popup;
pub mod anoints;
pub mod calibrate;
pub mod character_settings;
pub mod cheatsheets;
pub mod debug_panel;
pub mod debug_sections;
pub mod drag_handle;
pub mod essence_table;
pub mod gem_cut;
pub mod gem_links;
pub mod guide_hint;
pub mod guide_panel;
pub mod guide_select;
pub mod hotkey_record;
pub mod item_menu;
pub mod keep_all;
pub(crate) mod lab;
pub(crate) mod lab_import_banner;
pub mod map_info;
pub mod map_tracker;
pub mod menu_widget;
pub mod notepad;
pub mod pending_settings;
pub mod pob_notes;
pub(crate) mod rank_digit;

pub mod search_menu;
pub mod settings_window;
pub mod startup_window;
pub mod text_input;
mod text_rows;
pub mod toast;
pub mod tree_view;
pub mod widgets;

use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering},
};

use exile_core::detect::CaptureContext;
use exile_core::log::LogTime;
use exile_platform::hook::{InputRecord, StatsSnapshot};

use crate::omni::{DetectOutcome, LastDetect};
use crate::session::Session;

pub use debug_panel::DebugPanel;
pub use guide_panel::GuidePanel;

/// 순위 셀과 사용자 그림 목록은 같은 창 안에서도 숫자가 가리키는 대상이 바뀐다.
fn next_digit_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub struct SessionModel {
    pub session: Session,
    pub debug: DebugState,
    pub force_redraw: bool,
}

pub(crate) struct LastLogLineChanged;

impl gpui::EventEmitter<LastLogLineChanged> for SessionModel {}

#[derive(Default)]
pub struct InputRecordRing {
    records: VecDeque<InputRecord>,
}

impl InputRecordRing {
    pub const CAPACITY: usize = 500;

    pub fn push(&mut self, record: InputRecord) {
        while self.records.len() >= Self::CAPACITY {
            self.records.pop_front();
        }
        self.records.push_back(record);
    }

    pub fn newest_first(&self) -> impl Iterator<Item = &InputRecord> {
        self.records.iter().rev()
    }
}

#[derive(Default)]
pub struct DebugState {
    pub stats: Option<StatsSnapshot>,
    pub key_start_error: Option<String>,
    pub hook_ready: bool,
    pub game_foreground: bool,
    pub records: InputRecordRing,
    pub capture_context: Option<CaptureContext>,
    pub last_detect: Option<LastDetect>,
    pub last_log_line: Option<LogTime>,
}

impl DebugState {
    pub(crate) fn clear_hook(&mut self) {
        self.stats = None;
        self.key_start_error = None;
        self.hook_ready = false;
    }

    pub(crate) fn refresh_hook_install(&mut self, stats: StatsSnapshot) -> bool {
        let ready = stats.last_install_error.is_none();
        if self.hook_ready == ready
            && self
                .stats
                .is_none_or(|previous| previous.last_install_error == stats.last_install_error)
        {
            return false;
        }
        self.hook_ready = ready;
        self.key_start_error = stats.last_install_error.map(|code| format!("오류 {code}"));
        self.stats = self.stats.map(|_| stats);
        true
    }

    pub fn push_record(&mut self, record: InputRecord) {
        self.records.push(record);
    }

    pub(crate) fn record_context(&mut self, context: Option<CaptureContext>) -> bool {
        if context.is_some() && context != self.capture_context {
            self.capture_context = context;
            true
        } else {
            false
        }
    }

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
pub(crate) mod leak_check;

#[cfg(test)]
#[path = "../../tests/race_stress/mouse.rs"]
pub(crate) mod test_mouse;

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
        let times = debug.records.newest_first().map(|record| record.time);
        assert!(times.eq((3..=502).rev()));
    }
}

pub(crate) mod rune_ninja;
pub(crate) mod stash_ninja;

/// 스크린샷 테스트(`tests/ui_shots.rs`)가 비공개 창을 그리는 입구.
#[cfg(debug_assertions)]
pub mod gallery {
    pub use super::{
        lab::{gallery as lab, gallery_empty as lab_empty},
        lab_import_banner::gallery as lab_import,
        rune_ninja::{gallery as rune_ninja, gallery_debug as rune_ninja_debug},
        stash_ninja::gallery as stash_ninja,
    };
}
