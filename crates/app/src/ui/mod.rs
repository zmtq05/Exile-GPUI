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
pub(crate) mod gem_cut;
pub mod gem_links;
pub(crate) mod guide_hint;
pub mod guide_panel;
pub mod guide_select;
pub mod hotkey_record;
pub mod item_menu;
pub mod keep_all;
pub(crate) mod lab;
pub mod map_info;
pub mod map_tracker;
pub mod menu_widget;
pub mod notepad;
pub mod pending_settings;
pub mod pob_notes;
pub(crate) mod scrollbar;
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

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn oldest(&self) -> Option<&InputRecord> {
        self.records.front()
    }

    pub fn newest(&self) -> Option<&InputRecord> {
        self.records.back()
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
    pub log_paused: bool,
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
        assert_eq!(debug.records.oldest().unwrap().time, 3);
        assert_eq!(debug.records.newest().unwrap().time, 502);
    }
}
