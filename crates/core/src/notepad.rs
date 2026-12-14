use std::{
    path::Path,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::state::{
    Versioned,
    store::{self, Loaded, StoreError},
};

pub const FILE: &str = "notepad.json";
pub const MAX_NOTE_TABS: usize = 8;
pub const MAX_NOTE_LINES: usize = 40;
pub const MAX_NOTE_LINE_CHARS: usize = 200;
pub const MAX_ACTIVE_ALARMS: usize = 4;
pub const DEFAULT_PRESETS: [u16; 4] = [1, 5, 10, 30];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteTab {
    pub title: String,
    pub lines: Vec<String>,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotepadStore {
    pub tabs: Vec<NoteTab>,
    pub active_tab: usize,
    pub alarm_presets_mins: Vec<u16>,
    pub alarms: Vec<SavedAlarm>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedAlarm {
    pub label: String,
    pub total_secs: u64,
    pub ends_at_unix_secs: u64,
}

impl Versioned for NotepadStore {}

impl Default for NotepadStore {
    fn default() -> Self {
        let mut store = Self {
            tabs: Vec::new(),
            active_tab: 0,
            alarm_presets_mins: DEFAULT_PRESETS.into(),
            alarms: Vec::new(),
        };
        store.add_tab();
        store
    }
}

pub fn single_line(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .take(MAX_NOTE_LINE_CHARS)
        .collect()
}

/// An alarm length as people say it: `5분`, `2시간`, `1시간 30분`.
pub fn alarm_length_label(mins: u16) -> String {
    match (mins / 60, mins % 60) {
        (0, mins) => format!("{mins}분"),
        (hours, 0) => format!("{hours}시간"),
        (hours, mins) => format!("{hours}시간 {mins}분"),
    }
}

/// Time left on a running alarm: `mm:ss`, or `h:mm:ss` from an hour up.
pub fn format_remaining(secs: u64) -> String {
    let (hours, mins, secs) = (secs / 3600, secs / 60 % 60, secs % 60);
    if hours == 0 {
        format!("{mins:02}:{secs:02}")
    } else {
        format!("{hours}:{mins:02}:{secs:02}")
    }
}

fn valid_preset(mins: u16) -> bool {
    (1..=720).contains(&mins)
}

impl NotepadStore {
    pub fn load(path: &Path) -> Loaded<Self> {
        let mut loaded = store::load_or_default::<Self>(path);
        loaded.value.normalize();
        loaded
    }

    pub fn save(&self, path: &Path) -> Result<(), StoreError> {
        let mut value = self.clone();
        value.normalize();
        store::save_atomic(path, &value)
    }

    pub fn normalize(&mut self) {
        self.tabs.truncate(MAX_NOTE_TABS);
        for tab in &mut self.tabs {
            tab.title = single_line(&tab.title);
            tab.lines.truncate(MAX_NOTE_LINES);
            for line in &mut tab.lines {
                *line = single_line(line);
            }
        }
        self.active_tab = self.active_tab.min(self.tabs.len().saturating_sub(1));
        self.alarm_presets_mins.retain(|&mins| valid_preset(mins));
        self.alarm_presets_mins.sort_unstable();
        self.alarm_presets_mins.dedup();
        self.alarms.truncate(MAX_ACTIVE_ALARMS);
        for alarm in &mut self.alarms {
            alarm.label = single_line(&alarm.label);
        }
    }

    pub fn add_tab(&mut self) {
        if self.tabs.len() < MAX_NOTE_TABS {
            self.tabs.push(NoteTab {
                title: "새 메모".into(),
                lines: vec![String::new()],
                pinned: false,
            });
            self.active_tab = self.tabs.len() - 1;
        }
    }

    pub fn delete_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.tabs.remove(index);
            if index < self.active_tab {
                self.active_tab -= 1;
            }
            self.active_tab = self.active_tab.min(self.tabs.len().saturating_sub(1));
        }
    }

    pub fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active_tab = index;
        }
    }

    pub fn rename_tab(&mut self, title: &str) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.title = single_line(title);
        }
    }

    pub fn toggle_pin(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.pinned = !tab.pinned;
        }
    }

    pub fn add_line(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab)
            && tab.lines.len() < MAX_NOTE_LINES
        {
            tab.lines.push(String::new());
        }
    }

    pub fn edit_line(&mut self, index: usize, value: &str) {
        if let Some(line) = self
            .tabs
            .get_mut(self.active_tab)
            .and_then(|tab| tab.lines.get_mut(index))
        {
            *line = single_line(value);
        }
    }

    pub fn delete_line(&mut self, index: usize) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab)
            && index < tab.lines.len()
        {
            tab.lines.remove(index);
        }
    }

    pub fn add_preset(&mut self, mins: u16) -> bool {
        if !valid_preset(mins) {
            return false;
        }
        match self.alarm_presets_mins.binary_search(&mins) {
            Ok(_) => false,
            Err(index) => {
                self.alarm_presets_mins.insert(index, mins);
                true
            }
        }
    }

    pub fn delete_preset(&mut self, mins: u16) {
        self.alarm_presets_mins.retain(|&preset| preset != mins);
    }

    pub fn pinned_tabs(&self) -> impl Iterator<Item = &NoteTab> {
        self.tabs.iter().filter(|tab| tab.pinned)
    }

    pub fn has_pinned_tab(&self) -> bool {
        self.pinned_tabs().next().is_some()
    }
}

#[derive(Clone, Debug)]
pub struct ActiveAlarm {
    pub id: u64,
    pub label: String,
    pub total_secs: u64,
    pub deadline: Instant,
    pub notified: bool,
    /// Restored with its end already past, so it had ended by the time the app started again.
    pub missed: bool,
}

impl ActiveAlarm {
    pub fn remaining_secs(&self, now: Instant) -> u64 {
        let remaining = self.deadline.saturating_duration_since(now);
        remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ExpiredAlarm {
    pub id: u64,
    pub label: String,
    pub total_secs: u64,
    pub missed: bool,
}

#[derive(Clone, Default)]
pub struct AlarmClock {
    active: Vec<ActiveAlarm>,
    next_id: u64,
}

impl AlarmClock {
    pub fn start(&mut self, now: Instant, mins: u16, label: Option<String>) -> Option<u64> {
        if mins == 0 || self.active.len() >= MAX_ACTIVE_ALARMS {
            return None;
        }
        let total_secs = u64::from(mins) * 60;
        let deadline = now.checked_add(Duration::from_secs(total_secs))?;
        self.next_id = self.next_id.checked_add(1)?;
        self.insert(ActiveAlarm {
            id: self.next_id,
            label: label.unwrap_or_else(|| format!("{} 알람", alarm_length_label(mins))),
            total_secs,
            deadline,
            notified: false,
            missed: false,
        });
        Some(self.next_id)
    }

    /// Keeps the soonest alarm first. Alarms ending together keep the order they were
    /// added in: start order while running, saved order when restored.
    fn insert(&mut self, alarm: ActiveAlarm) {
        let at = self
            .active
            .partition_point(|other| other.deadline <= alarm.deadline);
        self.active.insert(at, alarm);
    }

    pub fn cancel(&mut self, id: u64) -> bool {
        let count = self.active.len();
        self.active.retain(|alarm| alarm.id != id);
        self.active.len() != count
    }

    pub fn active(&self) -> &[ActiveAlarm] {
        &self.active
    }

    pub fn restore(&mut self, saved: &[SavedAlarm], now: Instant, now_unix: u64) {
        for alarm in saved {
            if self.active.len() >= MAX_ACTIVE_ALARMS {
                break;
            }
            let remaining = Duration::from_secs(alarm.ends_at_unix_secs.saturating_sub(now_unix));
            let (Some(deadline), Some(id)) =
                (now.checked_add(remaining), self.next_id.checked_add(1))
            else {
                break;
            };
            self.next_id = id;
            self.insert(ActiveAlarm {
                id,
                label: alarm.label.clone(),
                total_secs: alarm.total_secs,
                deadline,
                notified: false,
                missed: alarm.ends_at_unix_secs <= now_unix,
            });
        }
    }

    pub fn saved(&self, now: Instant, now_unix: u64) -> Vec<SavedAlarm> {
        self.active
            .iter()
            .map(|alarm| SavedAlarm {
                label: alarm.label.clone(),
                total_secs: alarm.total_secs,
                ends_at_unix_secs: now_unix.saturating_add(alarm.remaining_secs(now)),
            })
            .collect()
    }

    pub fn expired(&mut self, now: Instant) -> Vec<ExpiredAlarm> {
        let mut expired = Vec::new();
        self.active.retain_mut(|alarm| {
            if alarm.deadline <= now && !alarm.notified {
                alarm.notified = true;
                expired.push(ExpiredAlarm {
                    id: alarm.id,
                    label: std::mem::take(&mut alarm.label),
                    total_secs: alarm.total_secs,
                    missed: alarm.missed,
                });
            }
            !alarm.notified
        });
        expired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alarm_lengths_read_in_hours_from_an_hour_up() {
        assert_eq!(alarm_length_label(5), "5분");
        assert_eq!(alarm_length_label(59), "59분");
        assert_eq!(alarm_length_label(60), "1시간");
        assert_eq!(alarm_length_label(90), "1시간 30분");
        assert_eq!(alarm_length_label(720), "12시간");

        assert_eq!(format_remaining(0), "00:00");
        assert_eq!(format_remaining(3599), "59:59");
        assert_eq!(format_remaining(3600), "1:00:00");
        assert_eq!(format_remaining(720 * 60), "12:00:00");

        let mut clock = AlarmClock::default();
        clock.start(Instant::now(), 90, None).unwrap();
        assert_eq!(clock.active()[0].label, "1시간 30분 알람");
    }

    #[test]
    fn saved_alarms_restore_remaining_time_and_fire_if_ended_while_closed() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock.start(now, 5, None).unwrap();
        clock.start(now, 1, Some("플라스크".into())).unwrap();
        let saved = clock.saved(now + Duration::from_secs(30), 1_000);
        assert_eq!(
            saved,
            [
                SavedAlarm {
                    label: "플라스크".into(),
                    total_secs: 60,
                    ends_at_unix_secs: 1_030
                },
                SavedAlarm {
                    label: "5분 알람".into(),
                    total_secs: 300,
                    ends_at_unix_secs: 1_270
                },
            ]
        );

        let later = Instant::now();
        let mut restored = AlarmClock::default();
        restored.restore(&saved, later, 1_100);
        assert_eq!(restored.active()[1].remaining_secs(later), 170);
        assert_eq!(
            restored.expired(later),
            [ExpiredAlarm {
                id: 1,
                label: "플라스크".into(),
                total_secs: 60,
                missed: true,
            }]
        );
        assert_eq!(restored.active().len(), 1);
    }

    #[test]
    fn running_alarms_list_the_soonest_first() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock.start(now, 30, Some("30".into())).unwrap();
        clock.start(now, 5, Some("5a".into())).unwrap();
        clock
            .start(now + Duration::from_secs(60), 10, Some("10".into()))
            .unwrap();
        clock.start(now, 5, Some("5b".into())).unwrap();
        let labels = |clock: &AlarmClock| -> Vec<String> {
            clock
                .active()
                .iter()
                .map(|alarm| alarm.label.clone())
                .collect()
        };
        assert_eq!(labels(&clock), ["5a", "5b", "10", "30"]);

        // An older notepad.json may have saved them in start order.
        let saved = [
            SavedAlarm {
                label: "늦음".into(),
                total_secs: 600,
                ends_at_unix_secs: 1_600,
            },
            SavedAlarm {
                label: "빠름".into(),
                total_secs: 60,
                ends_at_unix_secs: 1_060,
            },
        ];
        let mut restored = AlarmClock::default();
        restored.restore(&saved, now, 1_000);
        assert_eq!(labels(&restored), ["빠름", "늦음"]);
    }

    #[test]
    fn edits_enforce_note_limits_and_support_empty_store() {
        let mut notes = NotepadStore::default();
        for _ in 0..MAX_NOTE_TABS {
            notes.add_tab();
        }
        assert_eq!(notes.tabs.len(), MAX_NOTE_TABS);
        assert_eq!(notes.active_tab, MAX_NOTE_TABS - 1);
        notes.select_tab(1);
        notes.rename_tab("준\n비");
        notes.toggle_pin();
        for _ in 0..MAX_NOTE_LINES {
            notes.add_line();
        }
        notes.edit_line(0, &"한\r\n".repeat(220));
        let pinned = notes.pinned_tabs().next().unwrap();
        assert_eq!(pinned.title, "준비");
        assert_eq!(pinned.lines.len(), MAX_NOTE_LINES);
        assert_eq!(pinned.lines[0], "한".repeat(MAX_NOTE_LINE_CHARS));
        notes.delete_line(0);
        assert_eq!(notes.tabs[1].lines.len(), MAX_NOTE_LINES - 1);
        notes.delete_tab(0);
        assert_eq!(notes.active_tab, 0);
        assert!(notes.tabs[0].pinned);
        while !notes.tabs.is_empty() {
            notes.delete_tab(0);
        }
        notes.edit_line(0, "ignored");
        assert!(!notes.has_pinned_tab());
        notes.add_tab();
        assert_eq!(notes.active_tab, 0);
    }

    #[test]
    fn load_normalizes_and_atomic_save_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let untrusted = NotepadStore {
            tabs: vec![
                NoteTab {
                    title: "예\r\n시".into(),
                    lines: vec!["한\n".repeat(210); 42],
                    pinned: true
                };
                9
            ],
            active_tab: 100,
            alarm_presets_mins: vec![720, 0, 25, 721, 25, 1],
            alarms: vec![
                SavedAlarm {
                    label: "알
람"
                    .into(),
                    total_secs: 60,
                    ends_at_unix_secs: 1,
                };
                MAX_ACTIVE_ALARMS + 1
            ],
        };
        store::save_atomic(&path, &untrusted).unwrap();
        let mut notes = NotepadStore::load(&path).value;
        assert_eq!(notes.tabs.len(), MAX_NOTE_TABS);
        assert_eq!(notes.active_tab, MAX_NOTE_TABS - 1);
        assert_eq!(notes.tabs[0].title, "예시");
        assert_eq!(notes.tabs[0].lines.len(), MAX_NOTE_LINES);
        assert_eq!(notes.tabs[0].lines[0], "한".repeat(MAX_NOTE_LINE_CHARS));
        assert_eq!(notes.alarm_presets_mins, [1, 25, 720]);
        assert_eq!(notes.alarms.len(), MAX_ACTIVE_ALARMS);
        assert_eq!(notes.alarms[0].label, "알람");
        assert!(!notes.add_preset(25));
        assert!(!notes.add_preset(721));
        assert!(notes.add_preset(5));
        notes.delete_preset(25);
        assert_eq!(notes.alarm_presets_mins, [1, 5, 720]);
        notes.save(&path).unwrap();
        assert_eq!(NotepadStore::load(&path).value, notes);
    }

    #[test]
    fn deadline_expiration_is_exact_and_emitted_once() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        assert!(clock.start(now, 0, None).is_none());
        let first = clock.start(now, 1, Some("예시".into())).unwrap();
        let cancelled = clock.start(now, 1, None).unwrap();
        clock.start(now, 5, None).unwrap();
        clock.start(now, 10, None).unwrap();
        assert!(clock.start(now, 30, None).is_none());
        assert!(clock.cancel(cancelled));
        assert!(!clock.cancel(cancelled));
        assert!(clock.start(now, 30, None).is_some());
        let deadline = now + Duration::from_secs(60);
        let before = deadline - Duration::from_millis(1);
        assert_eq!(clock.active()[0].remaining_secs(before), 1);
        assert!(clock.expired(before).is_empty());
        assert_eq!(
            clock.expired(deadline),
            [ExpiredAlarm {
                id: first,
                label: "예시".into(),
                total_secs: 60,
                missed: false,
            }]
        );
        assert!(clock.expired(deadline).is_empty());
        assert_eq!(clock.active().len(), 3);
    }
}
