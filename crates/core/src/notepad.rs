use std::{
    path::Path,
    time::{Duration, Instant, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    colored_text::ColoredText,
    number::{clock_seconds, parse_digits},
    state::{
        Versioned,
        store::{self, Loaded},
    },
};

pub const FILE: &str = "notepad.json";
pub const MAX_NOTE_TABS: usize = 8;
pub const MAX_NOTE_LINES: usize = 40;
pub const MAX_NOTE_LINE_CHARS: usize = 200;
pub const NOTEPAD_FORMAT: u32 = 2;
pub const MAX_ACTIVE_ALARMS: usize = 4;
pub const MAX_ALARM_SECS: u64 = 720 * 60;
pub const DEFAULT_TIMERS: [u64; 4] = [60, 5 * 60, 10 * 60, 30 * 60];
pub const MAX_SAVED_TIMERS: usize = 12;
pub const MAX_TIMER_NAME_CHARS: usize = 24;
/// 원본 Exile-UI처럼 이 글자만 있는 줄이 고정 메모의 페이지를 나눈다.
pub const PAGE_BREAK: &str = "#";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteTab {
    pub title: String,
    pub lines: Vec<ColoredText>,
    pub pinned: bool,
    /// 탭 배경색(`RRGGBB`). 없으면 기본색이다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
}

impl NoteTab {
    /// 편집기에 보이는 본문. 줄 사이를 `\n`으로 잇는다.
    pub fn body(&self) -> ColoredText {
        let mut body = ColoredText::default();
        for (index, line) in self.lines.iter().enumerate() {
            if index > 0 {
                body.push_str("\n", None);
            }
            body.push(line);
        }
        body
    }

    /// 앞뒤에 다른 줄이 있는 `#` 줄에서 나눈 페이지들. 원본이 `\n#\n`을 찾아 나누듯
    /// 첫 줄, 마지막 줄, 방금 나눈 자리 바로 뒤의 `#`은 글자로 남는다.
    pub fn pages(&self) -> Vec<&[ColoredText]> {
        let mut pages = Vec::new();
        let mut start = 0;
        for (index, line) in self.lines.iter().enumerate() {
            if line.text() == PAGE_BREAK && index > start && index + 1 < self.lines.len() {
                pages.push(&self.lines[start..index]);
                start = index + 1;
            }
        }
        pages.push(&self.lines[start..]);
        pages
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotepadStore {
    /// 이전 버전은 이름 없는 타이머와 9번째부터의 타이머를 버리고 저장하므로, 더 새 형식으로
    /// 적어 그 버전에서는 읽기 전용이 되게 한다. 읽을 때는 보지 않는다.
    #[serde(skip_deserializing)]
    format_version: u32,
    pub tabs: Vec<NoteTab>,
    pub active_tab: usize,
    /// An entry this version cannot read, such as one saved in an older format, is dropped
    /// alone so it does not take the notes down with it.
    #[serde(deserialize_with = "readable_alarms")]
    pub alarms: Vec<SavedAlarm>,
    /// 저장한 카운트다운 목록. 이름이 비면 프리셋처럼 동작한다.
    pub timers: Vec<SavedTimer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTimer {
    pub name: String,
    pub total_secs: u64,
}

impl SavedTimer {
    fn new(name: &str, total_secs: u64) -> Option<Self> {
        valid_alarm_secs(total_secs).then(|| Self {
            name: timer_name(name),
            total_secs,
        })
    }

    fn duplicate_in(&self, timers: &[Self]) -> Option<usize> {
        timer_index(timers, &self.name, Some(self.total_secs))
    }
}

fn timer_index(timers: &[SavedTimer], name: &str, secs: Option<u64>) -> Option<usize> {
    timers.iter().position(|timer| {
        timer.name == name && (!name.is_empty() || Some(timer.total_secs) == secs)
    })
}

pub struct TimerCheck {
    pub full: bool,
    pub duplicate: Option<usize>,
    replace: Option<usize>,
}

impl TimerCheck {
    pub fn has_conflict(&self) -> bool {
        self.full || self.duplicate.is_some()
    }
}

fn readable_alarms<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<SavedAlarm>, D::Error> {
    let entries = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(entries
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AlarmKind {
    Countdown { total_secs: u64, repeat: bool },
    Stopwatch,
}

impl AlarmKind {
    fn is_valid(self) -> bool {
        match self {
            Self::Countdown { total_secs, .. } => valid_alarm_secs(total_secs),
            Self::Stopwatch => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedAlarm {
    pub label: String,
    #[serde(flatten)]
    pub kind: AlarmKind,
    /// Countdown: when it reads 0:00. Stopwatch: when it started.
    pub at_unix_secs: u64,
    /// Seconds left on a paused countdown; `at_unix_secs` is not read then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_secs: Option<u64>,
    pub notified: bool,
    /// The saved timer this alarm was started from. Older files have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timer: Option<String>,
}

impl SavedAlarm {
    pub fn restored_at(&self, now_unix: u64) -> u64 {
        // 시계를 되돌려도 시작 시각이 미래가 되거나 끝난 알람이 되살아나지 않게 한다.
        match self.kind {
            AlarmKind::Countdown { .. } if self.paused_secs.is_some() => self.at_unix_secs,
            AlarmKind::Countdown { total_secs, .. } if !self.notified => {
                self.at_unix_secs.min(now_unix.saturating_add(total_secs))
            }
            AlarmKind::Countdown { .. } | AlarmKind::Stopwatch => self.at_unix_secs.min(now_unix),
        }
    }

    fn is_valid(&self) -> bool {
        self.kind.is_valid()
            && UNIX_EPOCH
                .checked_add(Duration::from_secs(self.at_unix_secs))
                .is_some()
            && self.paused_secs.is_none_or(|left| match self.kind {
                AlarmKind::Countdown { total_secs, .. } => (1..=total_secs).contains(&left),
                AlarmKind::Stopwatch => false,
            })
    }
}

impl Versioned for NotepadStore {
    const SUPPORTED_FORMAT: u32 = NOTEPAD_FORMAT;
}

fn default_timers() -> impl Iterator<Item = SavedTimer> {
    DEFAULT_TIMERS.into_iter().map(|total_secs| SavedTimer {
        name: String::new(),
        total_secs,
    })
}

impl Default for NotepadStore {
    fn default() -> Self {
        let mut store = Self {
            format_version: NOTEPAD_FORMAT,
            tabs: Vec::new(),
            active_tab: 0,
            alarms: Vec::new(),
            timers: default_timers().collect(),
        };
        store.add_tab();
        store
    }
}

pub use crate::colored_text::{hex_label, parse_hex};

pub fn single_line(text: &str) -> String {
    crate::colored_text::single_line_text(text, MAX_NOTE_LINE_CHARS)
}

/// An alarm length as people say it: `45초`, `5분`, `1시간 30분`, `1분 30초`.
pub fn duration_label(secs: u64) -> String {
    let parts = [
        (secs / 3600, "시간"),
        (secs / 60 % 60, "분"),
        (secs % 60, "초"),
    ];
    let label = parts
        .iter()
        .filter(|(value, _)| *value != 0)
        .map(|(value, unit)| format!("{value}{unit}"))
        .collect::<Vec<_>>()
        .join(" ");
    if label.is_empty() {
        "0초".to_owned()
    } else {
        label
    }
}

/// A stopwatch-style reading: `mm:ss`, or `h:mm:ss` from an hour up.
pub fn format_clock(secs: u64) -> String {
    let (hours, mins, secs) = (secs / 3600, secs / 60 % 60, secs % 60);
    if hours == 0 {
        format!("{mins:02}:{secs:02}")
    } else {
        format!("{hours}:{mins:02}:{secs:02}")
    }
}

fn valid_alarm_secs(secs: u64) -> bool {
    (1..=MAX_ALARM_SECS).contains(&secs)
}

/// Moves an alarm length by one `unit`, or `None` when that leaves 0 to 12 hours.
pub fn step_alarm_secs(secs: u64, unit: u64, up: bool) -> Option<u64> {
    let stepped = if up {
        secs.checked_add(unit)
    } else {
        secs.checked_sub(unit)
    };
    stepped.filter(|&secs| secs <= MAX_ALARM_SECS)
}

/// A named timer's name: one line, trimmed, at most [`MAX_TIMER_NAME_CHARS`] characters.
pub fn timer_name(text: &str) -> String {
    single_line(text)
        .trim()
        .chars()
        .take(MAX_TIMER_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// A typed alarm length, up to 12 hours. A bare number is minutes. `5:00` is five minutes and
/// `1:30:00` an hour and a half, where a space works like a colon. Units can be spelled out from
/// the largest down: `45초`, `5분`, `1시간 30분`.
pub fn parse_alarm_time(text: &str) -> Option<u64> {
    let text = text.trim();
    let secs = if text.contains(['시', '분', '초']) {
        parse_unit_secs(text)?
    } else if text.contains([':', ' ']) {
        clock_seconds(text.split([':', ' ']))?
    } else {
        parse_digits(text)?.checked_mul(60)?
    };
    valid_alarm_secs(secs).then_some(secs)
}

fn parse_unit_secs(text: &str) -> Option<u64> {
    let mut rest = text;
    let mut secs = 0u64;
    for (unit, unit_secs) in [("시간", 3600), ("분", 60), ("초", 1)] {
        if let Some((value, after)) = rest.split_once(unit) {
            let value = parse_digits(value.trim())?;
            secs = secs.checked_add(value.checked_mul(unit_secs)?)?;
            rest = after;
        }
    }
    rest.trim().is_empty().then_some(secs)
}

impl NotepadStore {
    pub fn load(path: &Path) -> Loaded<Self> {
        let mut loaded = store::load_or_default::<Self>(path);
        loaded.value.normalize();
        loaded
    }

    /// 파일에 쓸 내용.
    pub fn to_file_bytes(&self) -> Vec<u8> {
        self.clone().into_file_bytes()
    }

    /// 저장용 사본을 다시 복제하지 않고 정규화한다.
    pub fn into_file_bytes(mut self) -> Vec<u8> {
        self.normalize();
        store::to_json_bytes(&self)
    }

    pub fn normalize(&mut self) {
        self.tabs.truncate(MAX_NOTE_TABS);
        for tab in &mut self.tabs {
            tab.title = single_line(&tab.title);
            tab.lines.truncate(MAX_NOTE_LINES);
            for line in &mut tab.lines {
                *line = line.single_line(MAX_NOTE_LINE_CHARS);
            }
            tab.background = tab.background.as_deref().and_then(parse_hex).map(hex_label);
        }
        self.active_tab = self.active_tab.min(self.tabs.len().saturating_sub(1));
        self.alarms.retain(SavedAlarm::is_valid);
        self.alarms.truncate(MAX_ACTIVE_ALARMS);
        for alarm in &mut self.alarms {
            alarm.label = single_line(&alarm.label);
            alarm.timer = alarm
                .timer
                .as_deref()
                .map(timer_name)
                .filter(|name| !name.is_empty());
        }
        let mut kept = 0;
        for index in 0..self.timers.len() {
            let timer = &self.timers[index];
            let Some(timer) = SavedTimer::new(&timer.name, timer.total_secs) else {
                continue;
            };
            if timer.duplicate_in(&self.timers[..kept]).is_none() {
                self.timers[kept] = timer;
                kept += 1;
                if kept == MAX_SAVED_TIMERS {
                    break;
                }
            }
        }
        self.timers.truncate(kept);
    }

    pub fn add_tab(&mut self) {
        if self.tabs.len() < MAX_NOTE_TABS {
            self.tabs.push(NoteTab {
                title: "새 메모".into(),
                lines: vec![ColoredText::default()],
                pinned: false,
                background: None,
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

    pub fn toggle_pin(&mut self, index: usize) {
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.pinned = !tab.pinned;
        }
    }

    /// 지금 탭의 배경색. `None`은 기본색으로 되돌린다.
    pub fn set_tab_background(&mut self, background: Option<u32>) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.background = background.map(hex_label);
        }
    }

    /// 지금 탭의 본문을 바꾼다. 줄 수와 줄 길이 한도를 넘는 부분은 버린다.
    pub fn set_body(&mut self, body: impl Into<ColoredText>) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.lines = body
                .into()
                .lines()
                .take(MAX_NOTE_LINES)
                .map(|line| line.single_line(MAX_NOTE_LINE_CHARS))
                .collect();
        }
    }

    /// 이름은 timer_name으로 정리한 값이다. 시간을 입력하기 전에도 목록이 가득 찼는지 확인한다.
    pub fn check_timer(&self, name: &str, secs: Option<u64>) -> TimerCheck {
        let found = timer_index(&self.timers, name, secs);
        let (replace, duplicate) = if name.is_empty() {
            (None, found)
        } else {
            (found, None)
        };
        TimerCheck {
            full: self.timers.len() >= MAX_SAVED_TIMERS && replace.is_none(),
            duplicate,
            replace,
        }
    }

    /// 타이머를 저장한다. 이름이 있으면 같은 이름의 시간을 덮어쓰고, 이름이 비면 같은 시간의
    /// 이름 없는 타이머와 중복을 막는다.
    pub fn save_timer(&mut self, name: &str, total_secs: u64) -> bool {
        let Some(timer) = SavedTimer::new(name, total_secs) else {
            return false;
        };
        let check = self.check_timer(&timer.name, Some(total_secs));
        if check.has_conflict() {
            return false;
        }
        if let Some(index) = check.replace {
            self.timers[index].total_secs = total_secs;
        } else {
            self.timers.push(timer);
        }
        true
    }

    pub fn delete_timer(&mut self, index: usize) -> Option<SavedTimer> {
        if index >= self.timers.len() {
            return None;
        }
        let removed = self.timers.remove(index);
        if !removed.name.is_empty() {
            self.alarms
                .retain(|alarm| alarm.timer.as_deref() != Some(removed.name.as_str()));
        }
        Some(removed)
    }

    /// 목록이 가득 찼거나 같은 타이머가 있으면 받지 않는다.
    pub fn accepts_timer(&self, timer: &SavedTimer) -> bool {
        self.timers.len() < MAX_SAVED_TIMERS && timer.duplicate_in(&self.timers).is_none()
    }

    /// 방금 지운 타이머를 있던 자리에 되돌린다. 넣었으면 true.
    pub fn insert_timer(&mut self, index: usize, timer: SavedTimer) -> bool {
        let accepted = self.accepts_timer(&timer);
        if accepted {
            self.timers.insert(index.min(self.timers.len()), timer);
        }
        accepted
    }

    /// 이름 없는 기본 타이머 4개를 되돌리고, 이름 붙인 타이머는 그대로 남긴다.
    pub fn restore_default_timers(&mut self) {
        let named: Vec<SavedTimer> = self
            .timers
            .drain(..)
            .filter(|timer| !timer.name.is_empty())
            .collect();
        let room = MAX_SAVED_TIMERS.saturating_sub(named.len());
        self.timers = default_timers().take(room).chain(named).collect();
    }

    pub fn pinned_tabs(&self) -> impl Iterator<Item = &NoteTab> {
        self.tabs.iter().filter(|tab| tab.pinned)
    }

    pub fn has_pinned_tab(&self) -> bool {
        self.pinned_tabs().next().is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlarmNotice {
    Ready,
    Pending,
    Shown,
}

#[derive(Clone, Debug)]
pub struct ActiveAlarm {
    pub id: u64,
    pub label: String,
    pub kind: AlarmKind,
    /// Countdown: the moment it reads 0:00. Stopwatch: the moment it started.
    pub at: Instant,
    /// Time left on a paused countdown. `at` is stale until it resumes.
    paused: Option<Duration>,
    pub notice: AlarmNotice,
    /// Restored with its end already past, so it had ended by the time the app started again.
    pub missed: bool,
    /// The saved timer this alarm was started from. A label alone never says this, since a
    /// timer may be named like a plain alarm.
    pub timer: Option<String>,
}

/// What an alarm row shows, in whole seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Remaining(u64),
    Paused(u64),
    Overtime(u64),
    Elapsed(u64),
}

fn ceil_secs(duration: Duration) -> u64 {
    duration.as_secs() + u64::from(duration.subsec_nanos() != 0)
}

impl ActiveAlarm {
    pub fn reading(&self, now: Instant) -> Reading {
        if let Some(left) = self.paused {
            return Reading::Paused(ceil_secs(left));
        }
        let since = now.saturating_duration_since(self.at).as_secs();
        match self.kind {
            AlarmKind::Stopwatch => Reading::Elapsed(since),
            AlarmKind::Countdown { .. } if now < self.at => {
                Reading::Remaining(ceil_secs(self.at - now))
            }
            AlarmKind::Countdown { .. } => Reading::Overtime(since),
        }
    }

    fn sort_key(&self) -> (bool, Option<Duration>, Instant) {
        (self.kind == AlarmKind::Stopwatch, self.paused, self.at)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ExpiredAlarm {
    pub id: u64,
    pub label: String,
    pub missed: bool,
}

#[derive(Clone, Default)]
pub struct AlarmClock {
    active: Vec<ActiveAlarm>,
    next_id: u64,
}

impl AlarmClock {
    pub fn start(&mut self, now: Instant, kind: AlarmKind, label: Option<String>) -> Option<u64> {
        if !kind.is_valid() || self.active.len() >= MAX_ACTIVE_ALARMS {
            return None;
        }
        let (at, default_label) = match kind {
            AlarmKind::Countdown { total_secs, .. } => (
                now.checked_add(Duration::from_secs(total_secs))?,
                format!("{} 알람", duration_label(total_secs)),
            ),
            AlarmKind::Stopwatch => (now, "스톱워치".to_owned()),
        };
        self.next_id = self.next_id.checked_add(1)?;
        self.insert(ActiveAlarm {
            id: self.next_id,
            label: label.unwrap_or(default_label),
            kind,
            at,
            paused: None,
            notice: AlarmNotice::Ready,
            missed: false,
            timer: None,
        });
        Some(self.next_id)
    }

    /// Starts the saved timer `name`, replacing the alarm it started before. Upstream restarts a
    /// named timer this way instead of running it twice. Other alarms stay even when their label
    /// reads the same.
    pub fn restart(&mut self, now: Instant, kind: AlarmKind, name: String) -> Option<u64> {
        let mut next = self.clone();
        next.cancel_timer(&name);
        let id = next.start(now, kind, Some(name.clone()))?;
        if let Some(alarm) = next.active.iter_mut().find(|alarm| alarm.id == id) {
            alarm.timer = Some(name);
        }
        *self = next;
        Some(id)
    }

    /// 저장한 타이머 `name`이 시작한 알람을 멈추고 돌려준다.
    pub fn cancel_timer(&mut self, name: &str) -> Option<ActiveAlarm> {
        let (canceled, active): (Vec<_>, Vec<_>) = std::mem::take(&mut self.active)
            .into_iter()
            .partition(|alarm| alarm.timer.as_deref() == Some(name));
        self.active = active;
        canceled.into_iter().next()
    }

    /// 멈춘 알람을 끝나는 시각 그대로 다시 돌린다. 이미 끝났을 알람은 울리지 않게 받지 않고,
    /// 알람이 가득 찼을 때도 받지 않는다.
    pub fn resume(&mut self, alarm: ActiveAlarm, now: Instant) -> bool {
        let due = alarm.paused.is_none() && alarm.at <= now;
        if due || self.active.len() >= MAX_ACTIVE_ALARMS {
            return false;
        }
        self.insert(alarm);
        true
    }

    pub fn runs_timer(&self, name: &str) -> bool {
        self.active
            .iter()
            .any(|alarm| alarm.timer.as_deref() == Some(name))
    }

    fn insert(&mut self, alarm: ActiveAlarm) {
        let at = self
            .active
            .partition_point(|other| other.sort_key() <= alarm.sort_key());
        self.active.insert(at, alarm);
    }

    pub fn cancel(&mut self, id: u64) -> bool {
        let count = self.active.len();
        self.active.retain(|alarm| alarm.id != id);
        self.active.len() != count
    }

    /// Freezes a running countdown or lets a paused one run on. An ended countdown and a
    /// stopwatch cannot be paused.
    pub fn toggle_pause(&mut self, id: u64, now: Instant) -> bool {
        let Some(alarm) = self.active.iter_mut().find(|alarm| alarm.id == id) else {
            return false;
        };
        if let Some(left) = alarm.paused {
            let Some(at) = now.checked_add(left) else {
                return false;
            };
            alarm.at = at;
            alarm.paused = None;
        } else if alarm.kind != AlarmKind::Stopwatch && alarm.at > now {
            alarm.paused = Some(alarm.at - now);
        } else {
            return false;
        }
        self.active.sort_by_key(ActiveAlarm::sort_key);
        true
    }

    pub fn active(&self) -> &[ActiveAlarm] {
        &self.active
    }

    pub fn restore(&mut self, saved: &[SavedAlarm], now: Instant, now_unix: u64) {
        for alarm in saved {
            if self.active.len() >= MAX_ACTIVE_ALARMS {
                break;
            }
            if !alarm.is_valid() {
                continue;
            }
            let countdown = matches!(alarm.kind, AlarmKind::Countdown { .. });
            let paused = alarm.paused_secs.map(Duration::from_secs);
            let notified = countdown && paused.is_none() && alarm.notified;
            let at_unix = alarm.restored_at(now_unix);
            let at = if at_unix >= now_unix {
                now.checked_add(Duration::from_secs(at_unix - now_unix))
            } else {
                // An `Instant` cannot reach before boot; such a stopwatch restarts from now.
                Some(
                    now.checked_sub(Duration::from_secs(now_unix - at_unix))
                        .unwrap_or(now),
                )
            };
            let Some(at) = at else { continue };
            let Some(id) = self.next_id.checked_add(1) else {
                break;
            };
            self.next_id = id;
            self.insert(ActiveAlarm {
                id,
                label: alarm.label.clone(),
                kind: alarm.kind,
                at,
                paused,
                notice: if notified {
                    AlarmNotice::Shown
                } else {
                    AlarmNotice::Ready
                },
                missed: countdown && paused.is_none() && !notified && at_unix <= now_unix,
                timer: alarm.timer.clone(),
            });
        }
    }

    pub fn saved(&self, now: Instant, now_unix: u64) -> Vec<SavedAlarm> {
        self.active
            .iter()
            .map(|alarm| SavedAlarm {
                label: alarm.label.clone(),
                kind: alarm.kind,
                paused_secs: alarm.paused.map(ceil_secs),
                at_unix_secs: match alarm.reading(now) {
                    Reading::Remaining(secs) | Reading::Paused(secs) => {
                        now_unix.saturating_add(secs)
                    }
                    Reading::Overtime(secs) | Reading::Elapsed(secs) => {
                        now_unix.saturating_sub(secs)
                    }
                },
                notified: alarm.notice == AlarmNotice::Shown,
                timer: alarm.timer.clone(),
            })
            .collect()
    }

    /// Turns repeating countdowns into ones that end at their next 0:00. Used while the
    /// alarm feature is off, so no alarm keeps firing without a window to cancel it in.
    pub fn stop_repeats(&mut self) -> bool {
        let mut changed = false;
        for alarm in &mut self.active {
            if let AlarmKind::Countdown { repeat, .. } = &mut alarm.kind {
                changed |= std::mem::replace(repeat, false);
            }
        }
        changed
    }

    /// 표시를 기다리는 알람만 확정한다. 같은 이름으로 다시 시작한 타이머는 ID가 다르다.
    pub fn mark_shown(&mut self, shown: impl Fn(u64) -> bool) -> bool {
        let mut changed = false;
        for alarm in &mut self.active {
            if alarm.notice == AlarmNotice::Pending && shown(alarm.id) {
                alarm.notice = AlarmNotice::Shown;
                changed = true;
            }
        }
        changed
    }

    /// Countdowns that reached 0:00 since the last call. A repeating one starts its next
    /// round; any other stays listed and counts overtime until it is cancelled.
    pub fn expired(&mut self, now: Instant) -> Vec<ExpiredAlarm> {
        let mut expired = Vec::new();
        for alarm in &mut self.active {
            let AlarmKind::Countdown { total_secs, repeat } = alarm.kind else {
                continue;
            };
            if alarm.paused.is_some() || alarm.notice != AlarmNotice::Ready || alarm.at > now {
                continue;
            }
            expired.push(ExpiredAlarm {
                id: alarm.id,
                label: alarm.label.clone(),
                missed: alarm.missed,
            });
            let rounds = (now - alarm.at).as_secs() / total_secs + 1;
            match repeat
                .then(|| {
                    alarm
                        .at
                        .checked_add(Duration::from_secs(rounds * total_secs))
                })
                .flatten()
            {
                Some(next) => {
                    alarm.at = next;
                    alarm.missed = false;
                }
                None => alarm.notice = AlarmNotice::Pending,
            }
        }
        if !expired.is_empty() {
            self.active.sort_by_key(ActiveAlarm::sort_key);
        }
        expired
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn countdown(total_secs: u64, repeat: bool) -> AlarmKind {
        AlarmKind::Countdown { total_secs, repeat }
    }

    fn stopwatch() -> AlarmKind {
        AlarmKind::Stopwatch
    }

    fn mins(mins: u64) -> AlarmKind {
        countdown(mins * 60, false)
    }

    fn labels(clock: &AlarmClock) -> Vec<String> {
        clock
            .active()
            .iter()
            .map(|alarm| alarm.label.clone())
            .collect()
    }

    #[test]
    fn alarm_lengths_read_as_people_say_them() {
        assert_eq!(duration_label(45), "45초");
        assert_eq!(duration_label(300), "5분");
        assert_eq!(duration_label(90), "1분 30초");
        assert_eq!(duration_label(3600), "1시간");
        assert_eq!(duration_label(5400), "1시간 30분");
        assert_eq!(duration_label(3605), "1시간 5초");
        assert_eq!(duration_label(MAX_ALARM_SECS), "12시간");

        assert_eq!(format_clock(0), "00:00");
        assert_eq!(format_clock(3599), "59:59");
        assert_eq!(format_clock(3600), "1:00:00");
        assert_eq!(format_clock(MAX_ALARM_SECS), "12:00:00");

        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock.start(now, mins(90), None).unwrap();
        clock.start(now, countdown(90, true), None).unwrap();
        clock.start(now, stopwatch(), None).unwrap();
        assert_eq!(
            labels(&clock),
            ["1분 30초 알람", "1시간 30분 알람", "스톱워치"]
        );
        assert!(
            clock
                .start(now, countdown(MAX_ALARM_SECS + 1, false), None)
                .is_none()
        );
    }

    #[test]
    fn countdown_counts_overtime_after_zero_until_cancelled() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        let id = clock.start(now, countdown(10, false), None).unwrap();
        let deadline = now + Duration::from_secs(10);
        assert_eq!(
            clock.active()[0].reading(deadline - Duration::from_millis(1)),
            Reading::Remaining(1)
        );
        assert_eq!(clock.expired(deadline).len(), 1);
        assert_eq!(clock.active()[0].reading(deadline), Reading::Overtime(0));
        let later = deadline + Duration::from_millis(65_500);
        assert_eq!(clock.active()[0].reading(later), Reading::Overtime(65));
        assert!(clock.expired(later).is_empty());

        assert!(!clock.saved(later, 1_000)[0].notified);
        assert!(clock.mark_shown(|shown| shown == id));
        let saved = clock.saved(later, 1_000);
        assert_eq!(saved[0].at_unix_secs, 935);
        assert!(saved[0].notified);
        let mut restored = AlarmClock::default();
        restored.restore(&saved, now, 1_010);
        assert!(restored.expired(now).is_empty());
        assert_eq!(restored.active()[0].reading(now), Reading::Overtime(75));

        assert!(clock.cancel(id));
        assert!(clock.active().is_empty());
    }

    #[test]
    fn repeating_countdown_rearms_and_skips_rounds_missed_while_closed() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock
            .start(now, countdown(10, true), Some("버프".into()))
            .unwrap();
        clock.start(now, mins(1), None).unwrap();
        let first = now + Duration::from_secs(10);
        assert_eq!(clock.expired(first).len(), 1);
        assert!(clock.expired(first).is_empty());
        assert_eq!(clock.active()[0].reading(first), Reading::Remaining(10));
        let late = now + Duration::from_secs(25);
        assert_eq!(clock.expired(late).len(), 1);
        assert_eq!(clock.active()[0].reading(late), Reading::Remaining(5));

        let saved = clock.saved(late, 1_000);
        let mut restored = AlarmClock::default();
        restored.restore(&saved, now, 1_032);
        assert_eq!(
            restored.expired(now),
            [ExpiredAlarm {
                id: 1,
                label: "버프".into(),
                missed: true,
            }]
        );
        assert_eq!(restored.active()[0].reading(now), Reading::Remaining(3));
        let next = now + Duration::from_secs(3);
        assert!(!restored.expired(next)[0].missed);
    }

    #[test]
    fn stopwatch_counts_up_and_survives_a_restart() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock.start(now, stopwatch(), None).unwrap();
        clock.start(now, mins(5), None).unwrap();
        let later = now + Duration::from_millis(61_900);
        assert_eq!(labels(&clock), ["5분 알람", "스톱워치"]);
        assert_eq!(clock.active()[1].reading(later), Reading::Elapsed(61));
        assert!(clock.expired(now + Duration::from_secs(3600)).len() == 1);

        let saved = clock.saved(later, 1_000);
        assert_eq!(saved[1].at_unix_secs, 939);
        let restart = Instant::now();
        let mut restored = AlarmClock::default();
        restored.restore(&saved, restart, 1_100);
        let watch = &restored.active()[1];
        assert_eq!(watch.kind, stopwatch());
        assert!(!watch.missed && watch.notice == AlarmNotice::Ready);
        assert_eq!(watch.reading(restart), Reading::Elapsed(161));
    }

    #[test]
    fn saved_alarms_restore_remaining_time_and_fire_if_ended_while_closed() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock.start(now, mins(5), None).unwrap();
        clock.start(now, mins(1), Some("플라스크".into())).unwrap();
        let saved = clock.saved(now + Duration::from_secs(30), 1_000);
        assert_eq!(
            saved,
            [
                SavedAlarm {
                    label: "플라스크".into(),
                    kind: mins(1),
                    at_unix_secs: 1_030,
                    paused_secs: None,
                    notified: false,
                    timer: None,
                },
                SavedAlarm {
                    label: "5분 알람".into(),
                    kind: mins(5),
                    at_unix_secs: 1_270,
                    paused_secs: None,
                    notified: false,
                    timer: None,
                },
            ]
        );

        let later = Instant::now();
        let mut restored = AlarmClock::default();
        restored.restore(&saved, later, 1_100);
        assert_eq!(restored.active()[1].reading(later), Reading::Remaining(170));
        assert_eq!(
            restored.expired(later),
            [ExpiredAlarm {
                id: 1,
                label: "플라스크".into(),
                missed: true,
            }]
        );
        assert_eq!(restored.active()[0].reading(later), Reading::Overtime(70));
    }

    #[test]
    fn a_paused_countdown_keeps_its_time_until_resumed() {
        let now = Instant::now();
        let secs = Duration::from_secs;
        let mut clock = AlarmClock::default();
        let id = clock
            .start(now, countdown(60, true), Some("버프".into()))
            .unwrap();
        let watch = clock.start(now, stopwatch(), Some("워치".into())).unwrap();
        clock.start(now, mins(5), Some("5".into())).unwrap();
        assert!(!clock.toggle_pause(watch, now));

        assert!(clock.toggle_pause(id, now + secs(20)));
        assert_eq!(labels(&clock), ["5", "버프", "워치"]);
        let later = now + secs(200);
        assert!(clock.expired(later).is_empty());
        assert_eq!(clock.active()[1].reading(later), Reading::Paused(40));

        // 앱을 껐다 켜도 멈춘 채 남은 시간을 지킨다.
        let json = serde_json::to_string(&clock.saved(later, 1_000)).unwrap();
        let saved: Vec<SavedAlarm> = serde_json::from_str(&json).unwrap();
        let mut restored = AlarmClock::default();
        restored.restore(&saved, later, 9_000);
        assert_eq!(restored.expired(later).len(), 1, "only the running 5 ended");
        let paused = restored
            .active()
            .iter()
            .find(|alarm| alarm.label == "버프")
            .unwrap();
        assert_eq!(paused.reading(later), Reading::Paused(40));

        assert!(clock.toggle_pause(id, later));
        assert_eq!(labels(&clock), ["버프", "5", "워치"]);
        assert_eq!(clock.active()[0].reading(later), Reading::Remaining(40));
        assert_eq!(clock.expired(later + secs(40)).len(), 1);
        assert_eq!(
            clock.active()[0].reading(later + secs(40)),
            Reading::Remaining(60),
            "the next round runs its full length"
        );
    }

    #[test]
    fn an_ended_countdown_cannot_be_paused() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        let id = clock.start(now, countdown(10, false), None).unwrap();
        let end = now + Duration::from_secs(10);
        assert!(!clock.toggle_pause(id, end));
        clock.expired(end);
        assert!(!clock.toggle_pause(id, end));
        assert_eq!(clock.active()[0].reading(end), Reading::Overtime(0));
    }

    #[test]
    fn alarm_time_steps_stay_within_zero_and_the_limit() {
        assert_eq!(step_alarm_secs(0, 600, true), Some(600));
        assert_eq!(step_alarm_secs(3600, 600, false), Some(3000));
        assert_eq!(step_alarm_secs(2700, 3600, false), None);
        assert_eq!(step_alarm_secs(MAX_ALARM_SECS, 10, true), None);
        assert_eq!(
            step_alarm_secs(MAX_ALARM_SECS - 60, 60, true),
            Some(MAX_ALARM_SECS)
        );
    }

    #[test]
    fn running_alarms_list_overtime_then_soonest_then_stopwatches() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock.start(now, stopwatch(), Some("워치".into())).unwrap();
        clock.start(now, mins(30), Some("30".into())).unwrap();
        clock.start(now, mins(5), Some("5a".into())).unwrap();
        clock
            .start(now + Duration::from_secs(60), mins(10), Some("10".into()))
            .unwrap();
        assert_eq!(labels(&clock), ["5a", "10", "30", "워치"]);
        clock.cancel(3);
        clock
            .start(now, countdown(20, true), Some("반복".into()))
            .unwrap();
        let tick = now + Duration::from_secs(20);
        clock.expired(tick);
        assert_eq!(labels(&clock), ["반복", "10", "30", "워치"]);

        let saved = [
            SavedAlarm {
                label: "늦음".into(),
                kind: mins(10),
                at_unix_secs: 1_600,
                paused_secs: None,
                notified: false,
                timer: None,
            },
            SavedAlarm {
                label: "빠름".into(),
                kind: mins(1),
                at_unix_secs: 1_060,
                paused_secs: None,
                notified: false,
                timer: None,
            },
        ];
        let mut restored = AlarmClock::default();
        restored.restore(&saved, now, 1_000);
        assert_eq!(labels(&restored), ["빠름", "늦음"]);
    }

    #[test]
    fn tab_background_is_saved_as_hex_and_cleared_to_default() {
        let mut notes = NotepadStore::default();
        notes.set_tab_background(Some(0x101010));
        assert_eq!(notes.tabs[0].background.as_deref(), Some("101010"));
        assert_eq!(parse_hex(" #ff8800 "), Some(0xFF8800));
        assert_eq!(parse_hex("FF880"), None);
        notes.set_tab_background(None);
        assert_eq!(notes.tabs[0].background, None);
    }

    #[test]
    fn hash_lines_split_pages_like_upstream() {
        let tab = |lines: &[&str]| NoteTab {
            title: "막".into(),
            lines: lines.iter().map(|&line| line.into()).collect(),
            pinned: true,
            background: None,
        };
        let pages = |lines: &[&str]| -> Vec<Vec<ColoredText>> {
            tab(lines)
                .pages()
                .into_iter()
                .map(<[ColoredText]>::to_vec)
                .collect()
        };
        let owned = |lines: &[&str]| {
            lines
                .iter()
                .map(|&line| line.into())
                .collect::<Vec<ColoredText>>()
        };

        assert_eq!(
            pages(&["1막", "#", "2막", "보스"]),
            [owned(&["1막"]), owned(&["2막", "보스"])]
        );
        // 첫 줄과 마지막 줄의 `#`, 나눈 자리 바로 뒤의 `#`은 페이지를 나누지 않는다.
        assert_eq!(pages(&["#", "a"]), [owned(&["#", "a"])]);
        assert_eq!(pages(&["a", "#"]), [owned(&["a", "#"])]);
        assert_eq!(
            pages(&["a", "#", "#", "b"]),
            [owned(&["a"]), owned(&["#", "b"])]
        );
        assert_eq!(pages(&["a", " # ", "b"]), [owned(&["a", " # ", "b"])]);
        assert_eq!(pages(&[]), [Vec::<ColoredText>::new()]);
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
        notes.toggle_pin(notes.active_tab);
        let line = "한".repeat(MAX_NOTE_LINE_CHARS + 1);
        notes.set_body(vec![line; MAX_NOTE_LINES + 1].join("\r\n"));
        let pinned = notes.pinned_tabs().next().unwrap();
        assert_eq!(pinned.title, "준비");
        assert_eq!(pinned.lines.len(), MAX_NOTE_LINES);
        assert_eq!(pinned.lines[0].text(), "한".repeat(MAX_NOTE_LINE_CHARS));
        notes.set_body("장비\n\n#\n보스");
        assert_eq!(notes.tabs[1].lines.len(), 4);
        assert_eq!(notes.tabs[1].body(), "장비\n\n#\n보스".into());
        notes.delete_tab(0);
        assert_eq!(notes.active_tab, 0);
        assert!(notes.tabs[0].pinned);
        while !notes.tabs.is_empty() {
            notes.delete_tab(0);
        }
        notes.set_body("ignored");
        assert!(!notes.has_pinned_tab());
        notes.add_tab();
        assert_eq!(notes.active_tab, 0);
    }

    #[test]
    fn load_normalizes_and_atomic_save_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let untrusted = NotepadStore {
            format_version: NOTEPAD_FORMAT,
            tabs: vec![
                NoteTab {
                    title: "예\r\n시".into(),
                    lines: vec!["한\n".repeat(210).into(); 42],
                    pinned: true,
                    background: Some("#112233".into()),
                };
                9
            ],
            active_tab: 100,
            alarms: [countdown(0, false), stopwatch()]
                .into_iter()
                .chain([countdown(60, false); MAX_ACTIVE_ALARMS])
                .map(|kind| SavedAlarm {
                    label: "알\n람".into(),
                    kind,
                    at_unix_secs: 1,
                    paused_secs: None,
                    notified: false,
                    timer: Some(" ".into()),
                })
                .collect(),
            timers: vec![
                SavedTimer {
                    name: "  오니\n고로시  ".into(),
                    total_secs: 90,
                },
                SavedTimer {
                    name: "오니고로시".into(),
                    total_secs: 30,
                },
                SavedTimer {
                    name: " ".into(),
                    total_secs: 30,
                },
                SavedTimer {
                    name: "".into(),
                    total_secs: 30,
                },
                SavedTimer {
                    name: "".into(),
                    total_secs: 60,
                },
                SavedTimer {
                    name: "0초".into(),
                    total_secs: 0,
                },
            ],
        };
        store::save_atomic(&path, &untrusted).unwrap();
        let mut notes = NotepadStore::load(&path).value;
        assert_eq!(notes.tabs.len(), MAX_NOTE_TABS);
        assert_eq!(notes.active_tab, MAX_NOTE_TABS - 1);
        assert_eq!(notes.tabs[0].title, "예시");
        assert_eq!(notes.tabs[0].lines.len(), MAX_NOTE_LINES);
        assert_eq!(
            notes.tabs[0].lines[0].text(),
            "한".repeat(MAX_NOTE_LINE_CHARS)
        );
        assert_eq!(notes.tabs[0].background.as_deref(), Some("112233"));
        notes.set_tab_background(None);
        assert_eq!(notes.tabs[notes.active_tab].background, None);
        assert_eq!(notes.alarms.len(), MAX_ACTIVE_ALARMS);
        assert_eq!(notes.alarms[0].label, "알람");
        assert_eq!(notes.alarms[0].kind, stopwatch());
        assert_eq!(notes.alarms[0].timer, None);
        assert_eq!(
            notes.timers,
            [
                SavedTimer {
                    name: "오니고로시".into(),
                    total_secs: 90,
                },
                SavedTimer {
                    name: String::new(),
                    total_secs: 30,
                },
                SavedTimer {
                    name: String::new(),
                    total_secs: 60,
                },
            ]
        );
        let mut body = ColoredText::from("불 저항\n#\n보스");
        body.set_color(0..body.text().len(), Some(0xFF5555));
        notes.set_body(body.clone());
        assert_eq!(notes.tabs[notes.active_tab].body(), body);
        // 색을 칠한 `#` 줄도 페이지를 나눈다.
        assert_eq!(notes.tabs[notes.active_tab].pages().len(), 2);
        std::fs::write(&path, notes.to_file_bytes()).unwrap();
        assert_eq!(NotepadStore::load(&path).value, notes);
    }

    /// 저장 형식을 바꾸기 전의 파일. 이름 없는 시간과 메모 전체 글자색만 없어진다.
    #[test]
    fn a_file_from_before_the_redesign_loses_only_unnamed_timers_and_the_note_text_color() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(
            &path,
            r#"{"tabs":[{"title":"목표","lines":[[{"text":"저","color":"FF5555"},{"text":"항"}]],"pinned":true,
                "text_color":"FF8800","background":"112233"}],"active_tab":0,
               "alarm_presets_mins":[3],"timers":[{"name":"보스","total_secs":90}],"alarms":[]}"#,
        )
        .unwrap();
        let loaded = NotepadStore::load(&path);
        assert!(loaded.notices.is_empty());
        let notes = loaded.value;
        let mut body = ColoredText::from("저항");
        body.set_color(0.."저".len(), Some(0xFF5555));
        assert_eq!(notes.tabs[0].body(), body);
        assert_eq!(notes.tabs[0].background.as_deref(), Some("112233"));
        assert_eq!(
            notes.timers,
            [SavedTimer {
                name: "보스".into(),
                total_secs: 90,
            }]
        );
    }

    #[test]
    fn alarms_in_an_older_format_are_dropped_without_losing_notes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(
            &path,
            r#"{"tabs":[{"title":"목표","lines":["저항"],"pinned":true}],"active_tab":0,
               "alarm_presets_mins":[3],
               "alarms":[{"label":"옛 알람","total_secs":60,"ends_at_unix_secs":1},
                         {"label":"새 알람","kind":"stopwatch","at_unix_secs":1,"notified":false}]}"#,
        )
        .unwrap();
        let loaded = NotepadStore::load(&path);
        assert!(loaded.notices.is_empty());
        let notes = loaded.value;
        assert_eq!(notes.tabs[0].title, "목표");
        assert_eq!(notes.tabs[0].body().text(), "저항");
        assert!(notes.tabs[0].pinned);
        assert_eq!(notes.alarms.len(), 1);
        assert_eq!(notes.alarms[0].label, "새 알람");
    }

    #[test]
    fn ended_countdown_stays_ended_when_the_system_clock_goes_back() {
        let now = Instant::now();
        let saved = [SavedAlarm {
            label: "끝남".into(),
            kind: mins(1),
            at_unix_secs: 1_000,
            paused_secs: None,
            notified: true,
            timer: None,
        }];
        let mut restored = AlarmClock::default();
        restored.restore(&saved, now, 900);
        assert_eq!(restored.active()[0].reading(now), Reading::Overtime(0));
        assert!(restored.expired(now + Duration::from_secs(200)).is_empty());
    }

    #[test]
    fn an_unrepresentable_deadline_does_not_discard_later_alarms() {
        let now = Instant::now();
        let saved = [u64::MAX, 1_010, 1_020, 1_030, 1_040].map(|at_unix_secs| SavedAlarm {
            label: "알람".into(),
            kind: mins(1),
            at_unix_secs,
            paused_secs: None,
            notified: false,
            timer: None,
        });
        let mut restored = AlarmClock::default();
        restored.restore(&saved, now, 1_000);
        assert_eq!(restored.saved(now, 1_000), saved[1..]);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let notes = NotepadStore {
            alarms: saved.to_vec(),
            ..Default::default()
        };
        store::save_atomic(&path, &notes).unwrap();
        assert_eq!(NotepadStore::load(&path).value.alarms, saved[1..]);
    }

    #[test]
    fn stopping_repeats_lets_a_repeating_alarm_end_once() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock.start(now, countdown(10, true), None).unwrap();
        clock.start(now, mins(1), None).unwrap();
        assert!(clock.stop_repeats());
        assert!(!clock.stop_repeats());
        assert_eq!(clock.active()[0].kind, countdown(10, false));
        let end = now + Duration::from_secs(10);
        assert_eq!(clock.expired(end).len(), 1);
        assert!(clock.expired(end + Duration::from_secs(10)).is_empty());
        assert_eq!(clock.active()[0].reading(end), Reading::Overtime(0));
    }

    #[test]
    fn deadline_expiration_is_exact_and_emitted_once() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        assert!(clock.start(now, mins(0), None).is_none());
        let first = clock.start(now, mins(1), Some("예시".into())).unwrap();
        let cancelled = clock.start(now, mins(1), None).unwrap();
        clock.start(now, mins(5), None).unwrap();
        clock.start(now, stopwatch(), None).unwrap();
        assert!(clock.start(now, mins(30), None).is_none());
        assert!(clock.cancel(cancelled));
        assert!(!clock.cancel(cancelled));
        assert!(clock.start(now, mins(30), None).is_some());
        let deadline = now + Duration::from_secs(60);
        let before = deadline - Duration::from_millis(1);
        assert_eq!(clock.active()[0].reading(before), Reading::Remaining(1));
        assert!(clock.expired(before).is_empty());
        assert_eq!(
            clock.expired(deadline),
            [ExpiredAlarm {
                id: first,
                label: "예시".into(),
                missed: false,
            }]
        );
        assert!(clock.expired(deadline).is_empty());
        assert_eq!(clock.active().len(), MAX_ACTIVE_ALARMS);
    }

    #[test]
    fn alarm_input_and_countdowns_share_the_same_time_limits() {
        for (text, secs) in [
            ("0:00", 0),
            ("0:01", 1),
            ("12:00:00", MAX_ALARM_SECS),
            ("12:00:01", MAX_ALARM_SECS + 1),
        ] {
            assert_eq!(
                parse_alarm_time(text).is_some(),
                countdown(secs, true).is_valid()
            );
        }
        assert_eq!(parse_alarm_time("1 00"), Some(60));
        assert_eq!(parse_alarm_time("1:00 00"), Some(3600));
        assert_eq!(parse_alarm_time("+1:00"), None);
        assert_eq!(parse_alarm_time("18446744073709551615:00"), None);
    }

    #[test]
    fn alarm_time_reads_a_bare_number_as_minutes() {
        for (text, secs) in [
            ("5", 300),
            ("720", MAX_ALARM_SECS),
            ("5:00", 300),
            ("0:45", 45),
            (" 1 30 ", 90),
            ("1:30:00", 5400),
            ("90:00", 5400),
            ("12:00:00", MAX_ALARM_SECS),
            ("45초", 45),
            ("5분", 300),
            ("5 분", 300),
            ("1시간", 3600),
            ("1시간 30분", 5400),
            ("1시간30분", 5400),
            ("1분 30초", 90),
            ("1시간 5초", 3605),
        ] {
            assert_eq!(parse_alarm_time(text), Some(secs), "{text:?}");
        }
        for bad in [
            "",
            "0",
            "0:00",
            "721",
            "12:00:01",
            "1:2:3:4",
            "5:",
            ":5",
            "1.5",
            "-5",
            "분",
            "0분",
            "5분 30",
            "30분 1시간",
            "5분 5분",
            "1시 30분",
            "5분 뒤",
            "13시간",
        ] {
            assert_eq!(parse_alarm_time(bad), None, "{bad:?}");
        }
        for secs in [1, 45, 300, 5400, 3605, MAX_ALARM_SECS] {
            assert_eq!(parse_alarm_time(&duration_label(secs)), Some(secs));
        }
    }

    #[test]
    fn saved_timers_keep_unnamed_and_named_entries_up_to_the_limit() {
        let mut notes = NotepadStore::default();
        notes.timers.clear();
        assert!(notes.save_timer(" 플라스크\n ", 30));
        assert!(notes.save_timer("플라스크", 45));
        assert!(notes.save_timer("  ", 45));
        assert!(!notes.save_timer("", 45));
        assert!(!notes.save_timer("버프", 0));
        assert!(!notes.save_timer("버프", MAX_ALARM_SECS + 1));
        assert_eq!(
            notes.timers,
            [
                SavedTimer {
                    name: "플라스크".into(),
                    total_secs: 45,
                },
                SavedTimer {
                    name: String::new(),
                    total_secs: 45,
                },
            ]
        );
        let long = "가".repeat(MAX_TIMER_NAME_CHARS + 5);
        assert!(notes.save_timer(&long, 60));
        assert_eq!(notes.timers[2].name, "가".repeat(MAX_TIMER_NAME_CHARS));
        for index in 3..MAX_SAVED_TIMERS {
            assert!(notes.save_timer(&format!("타이머 {index}"), 60));
        }
        assert!(!notes.save_timer("하나 더", 60));
        assert!(notes.save_timer("플라스크", 10));
        assert_eq!(notes.delete_timer(0).unwrap().name, "플라스크");
        assert_eq!(notes.timers.len(), MAX_SAVED_TIMERS - 1);
        assert!(notes.save_timer("하나 더", 60));
    }

    #[test]
    fn full_timers_keep_duplicate_and_replacement_feedback_independent() {
        let mut notes = NotepadStore::default();
        let seconds = notes.timers[0].total_secs;
        for i in notes.timers.len()..MAX_SAVED_TIMERS {
            assert!(notes.save_timer(&format!("이름{i}"), seconds));
        }
        let duplicate = notes.check_timer("", Some(seconds));
        assert!(duplicate.full);
        assert_eq!(duplicate.duplicate, Some(0));
        assert!(duplicate.has_conflict());
        assert!(!notes.save_timer("", seconds));
        assert!(!notes.save_timer("", 37));
        assert!(notes.check_timer("", None).duplicate.is_none());
        assert!(notes.check_timer("새 이름", None).full);
        let last = format!("이름{}", MAX_SAVED_TIMERS - 1);
        assert!(!notes.check_timer(&last, None).full);
        assert!(notes.save_timer(&last, 37));
        assert_eq!(notes.timers.len(), MAX_SAVED_TIMERS);
        let updated = notes.timers.last().unwrap();
        assert_eq!(updated.name, last);
        assert_eq!(updated.total_secs, 37);
    }

    #[test]
    fn restoring_default_timers_puts_back_four_unnamed_and_keeps_named() {
        let mut notes = NotepadStore {
            timers: vec![
                SavedTimer {
                    name: String::new(),
                    total_secs: 120,
                },
                SavedTimer {
                    name: "보스".into(),
                    total_secs: 90,
                },
            ],
            ..Default::default()
        };
        notes.restore_default_timers();
        assert_eq!(
            notes.timers,
            [
                SavedTimer {
                    name: String::new(),
                    total_secs: 60,
                },
                SavedTimer {
                    name: String::new(),
                    total_secs: 300,
                },
                SavedTimer {
                    name: String::new(),
                    total_secs: 600,
                },
                SavedTimer {
                    name: String::new(),
                    total_secs: 1800,
                },
                SavedTimer {
                    name: "보스".into(),
                    total_secs: 90,
                },
            ]
        );
        // 이름 붙인 타이머가 많아도 복원이 이름 붙인 타이머를 지우지 않는다.
        notes.timers = (0..10)
            .map(|i| SavedTimer {
                name: format!("이름 {i}"),
                total_secs: 60,
            })
            .collect();
        notes.restore_default_timers();
        assert_eq!(notes.timers.len(), MAX_SAVED_TIMERS);
        assert_eq!(
            notes.timers.iter().filter(|t| !t.name.is_empty()).count(),
            10
        );
        assert_eq!(notes.timers.iter().filter(|t| t.name.is_empty()).count(), 2);
    }

    #[test]
    fn restarting_a_named_timer_replaces_the_running_one() {
        let now = Instant::now();
        let later = now + Duration::from_secs(120);
        // 이름이 같은 일반 알람은 저장 타이머가 아니므로 남는다.
        let mut clock = AlarmClock::default();
        clock.restart(now, mins(5), "오니".into()).unwrap();
        clock.start(now, mins(1), Some("오니".into())).unwrap();
        clock.start(now, mins(1), None).unwrap();
        clock.restart(now, mins(5), "1분 알람".into()).unwrap();
        assert!(clock.restart(later, mins(5), "1분 알람".into()).is_some());
        assert!(clock.restart(later, mins(5), "오니".into()).is_some());
        let count = |clock: &AlarmClock, label: &str| {
            clock
                .active()
                .iter()
                .filter(|alarm| alarm.label == label)
                .count()
        };
        assert_eq!(clock.active().len(), MAX_ACTIVE_ALARMS);
        assert_eq!((count(&clock, "오니"), count(&clock, "1분 알람")), (2, 2));
        let saved = clock.saved(now, 1_000);
        let mut restored = AlarmClock::default();
        restored.restore(&saved, now, 1_000);
        assert!(restored.runs_timer("오니") && restored.runs_timer("1분 알람"));
        clock = AlarmClock::default();
        clock.restart(now, mins(5), "오니".into()).unwrap();
        clock.start(now, mins(1), Some("다른".into())).unwrap();
        let id = clock.restart(later, mins(5), "오니".into()).unwrap();
        assert_eq!(labels(&clock), ["다른", "오니"]);
        assert_eq!(clock.active()[1].id, id);
        assert_eq!(clock.active()[1].reading(later), Reading::Remaining(300));

        clock.start(now, stopwatch(), None).unwrap();
        clock.start(now, stopwatch(), None).unwrap();
        assert!(clock.restart(later, mins(1), "새것".into()).is_none());
        assert!(clock.restart(later, mins(1), "오니".into()).is_some());
        assert!(
            clock
                .restart(later, countdown(0, false), "오니".into())
                .is_none()
        );
        assert_eq!(clock.active().len(), MAX_ACTIVE_ALARMS);
        assert!(clock.active().iter().any(|alarm| alarm.label == "오니"));
    }

    #[test]
    fn a_canceled_timer_alarm_resumes_unless_it_is_due_or_the_clock_is_full() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock
            .restart(now, countdown(60, false), "오니".into())
            .unwrap();
        let end = clock.active()[0].at;
        let alarm = clock.cancel_timer("오니").unwrap();
        assert!(clock.active().is_empty());
        assert!(clock.cancel_timer("오니").is_none());

        assert!(!clock.resume(alarm.clone(), end), "already due");
        assert!(clock.active().is_empty());

        let before_end = end - Duration::from_secs(1);
        assert!(clock.resume(alarm, before_end));
        assert!(clock.runs_timer("오니"));
        assert_eq!(clock.active()[0].at, end);

        let id = clock.active()[0].id;
        assert!(clock.toggle_pause(id, before_end));
        let paused = clock.cancel_timer("오니").unwrap();
        for _ in 0..MAX_ACTIVE_ALARMS {
            clock.start(now, countdown(600, false), None).unwrap();
        }
        assert!(!clock.resume(paused.clone(), end), "full");
        assert_eq!(clock.active().len(), MAX_ACTIVE_ALARMS);
        let first = clock.active()[0].id;
        clock.cancel(first);
        // 일시정지한 알람은 시간이 흘러도 끝나지 않는다.
        assert!(clock.resume(paused, end + Duration::from_secs(60)));
    }

    #[test]
    fn a_deleted_timer_returns_to_its_place_unless_it_would_repeat_another() {
        let mut notes = NotepadStore::default();
        let before = notes.timers.clone();
        let removed = notes.delete_timer(1).unwrap();
        notes.insert_timer(1, removed.clone());
        assert_eq!(notes.timers, before);

        notes.insert_timer(1, removed);
        assert_eq!(notes.timers, before);

        notes.save_timer("오니", 60);
        let named = notes.delete_timer(before.len()).unwrap();
        notes.save_timer("오니", 90);
        notes.insert_timer(0, named);
        assert_eq!(notes.timers.len(), before.len() + 1);

        while notes.timers.len() < MAX_SAVED_TIMERS {
            let secs = 1_000 + notes.timers.len() as u64;
            assert!(notes.save_timer("", secs));
        }
        notes.insert_timer(
            0,
            SavedTimer {
                name: "새 타이머".into(),
                total_secs: 45,
            },
        );
        assert_eq!(notes.timers.len(), MAX_SAVED_TIMERS);
    }
}
