use std::{
    fmt::{self, Write as _},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::game::Game;

struct Campaign {
    acts: &'static [(u8, &'static str)],
    finish: u8,
}

const POE1: Campaign = Campaign {
    acts: &[
        (1, "1막"),
        (2, "2막"),
        (3, "3막"),
        (4, "4막"),
        (5, "5막"),
        (6, "6막"),
        (7, "7막"),
        (8, "8막"),
        (9, "9막"),
        (10, "10막"),
    ],
    finish: 11,
};

const POE2: Campaign = Campaign {
    acts: &[
        (1, "1막"),
        (2, "2막"),
        (3, "3막"),
        (4, "4막"),
        (5, "5막"),
        (6, "6막"),
    ],
    // G_Endgame_Town은 WorldAreas에서 막 번호가 10이다.
    finish: 10,
};

pub fn is_campaign_act(game: Game, act: u8) -> bool {
    campaign(game).acts.iter().any(|&(number, _)| number == act)
}

const IDLE_LIMIT: Duration = Duration::from_secs(10);

pub fn runs_filename(game: Game) -> &'static str {
    match game {
        Game::Poe1 => "campaign-runs.csv",
        Game::Poe2 => "campaign-runs-1.0.csv",
    }
}

fn campaign(game: Game) -> &'static Campaign {
    match game {
        Game::Poe1 => &POE1,
        Game::Poe2 => &POE2,
    }
}

/// 슬롯에 저장하는 값. 수동 실행 여부와 단조 시각은 저장하지 않는다.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CampaignTimer {
    started_at: Option<String>,
    splits: Vec<Duration>,
    act_index: usize,
    current: Duration,
    completed: bool,
}

impl<'de> Deserialize<'de> for CampaignTimer {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(remote = "CampaignTimer")]
        struct StoredTimer {
            started_at: Option<String>,
            splits: Vec<Duration>,
            act_index: usize,
            current: Duration,
            completed: bool,
        }

        let timer = StoredTimer::deserialize(d)?;
        timer
            .splits
            .iter()
            .copied()
            .try_fold(timer.current, Duration::checked_add)
            .ok_or_else(|| serde::de::Error::custom("캠페인 타이머의 총 시간이 범위를 넘습니다"))?;
        Ok(timer)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    Unchanged,
    Advanced,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerStatus {
    Stopped,
    Running,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerDisplay {
    pub total: u64,
    pub act: &'static str,
    pub current: u64,
    pub status: TimerStatus,
}

pub struct CampaignCsv {
    pub header: String,
    pub row: String,
}

impl CampaignTimer {
    pub fn is_completed(&self) -> bool {
        self.completed
    }

    pub fn has_started(&self) -> bool {
        self.started_at.is_some()
    }

    pub fn start(&mut self, started_at: impl FnOnce() -> String) -> bool {
        if self.completed {
            return false;
        }
        self.started_at.get_or_insert_with(started_at);
        true
    }

    pub fn elapse(&mut self, duration: Duration) {
        if self.has_started() && !self.completed {
            self.current = self.current.saturating_add(duration);
        }
    }

    pub fn enter_area(&mut self, game: Game, act: u8, is_hideout: bool) -> Split {
        if is_hideout || self.completed || !self.has_started() {
            return Split::Unchanged;
        }
        let campaign = campaign(game);
        let Some(rest) = campaign.acts.get(self.act_index..) else {
            return Split::Unchanged;
        };
        match rest {
            [_, (next, _), ..] if act == *next => {
                self.splits.push(std::mem::take(&mut self.current));
                self.act_index += 1;
                Split::Advanced
            }
            [_] if act == campaign.finish => {
                self.splits.push(std::mem::take(&mut self.current));
                self.completed = true;
                Split::Completed
            }
            _ => Split::Unchanged,
        }
    }

    fn total(&self) -> Duration {
        self.splits
            .iter()
            .copied()
            .fold(self.current, Duration::saturating_add)
    }

    pub fn display(&self, game: Game, running: bool) -> TimerDisplay {
        let act = campaign(game)
            .acts
            .get(self.act_index)
            .map_or("—", |&(_, label)| label);
        TimerDisplay {
            total: self.total().as_secs(),
            act,
            current: if self.completed {
                self.split_seconds().last().unwrap_or_default()
            } else {
                self.current.as_secs()
            },
            status: if self.completed {
                TimerStatus::Completed
            } else if running {
                TimerStatus::Running
            } else {
                TimerStatus::Stopped
            },
        }
    }

    fn split_boundaries(&self) -> impl Iterator<Item = u64> + '_ {
        self.splits.iter().scan(Duration::ZERO, |total, split| {
            *total = total.saturating_add(*split);
            Some(total.as_secs())
        })
    }

    fn split_seconds(&self) -> impl Iterator<Item = u64> + '_ {
        self.split_boundaries().scan(0, |previous, boundary| {
            let seconds = boundary - *previous;
            *previous = boundary;
            Some(seconds)
        })
    }

    /// Running total, in whole seconds, at the end of each finished act.
    pub fn cumulative_splits(&self) -> Vec<u64> {
        self.split_boundaries().collect()
    }

    /// The act just finished and the running total at its end.
    pub fn last_split(&self, game: Game) -> Option<(&'static str, u64)> {
        let index = self.splits.len().checked_sub(1)?;
        let &(_, label) = campaign(game).acts.get(index)?;
        Some((label, self.split_boundaries().last()?))
    }

    pub fn csv(&self, game: Game) -> Option<CampaignCsv> {
        let name = self.started_at.as_deref().filter(|_| self.completed)?;
        let mut header = String::from("시작 시각(UTC)");
        for &(_, label) in campaign(game).acts {
            write!(header, ",{label}").unwrap();
        }
        header.push_str(",총 시간\n");
        let mut row = format!("\"{}\"", name.replace('"', "\"\""));
        for seconds in self.split_seconds() {
            write!(row, ",{}", format_time(seconds)).unwrap();
        }
        writeln!(row, ",{}", format_time(self.total().as_secs())).unwrap();
        Some(CampaignCsv { header, row })
    }
}

#[derive(Default)]
pub struct CampaignClock {
    running: bool,
    sample: Option<ClockSample>,
}

struct ClockSample {
    at: Instant,
    foreground: bool,
    deadline: Option<Instant>,
}

impl CampaignClock {
    pub fn running(&self) -> bool {
        self.running
    }

    pub fn start(&mut self) {
        self.running = true;
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// 전경에서 입력 유휴 기한 전까지의 실제 경과를 더한다. 전경을 잃는 표본은
    /// 직전 전경 구간을 닫고, 다시 전경이 되는 첫 표본은 새 구간을 연다.
    pub fn sample(
        &mut self,
        now: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) -> Duration {
        if !self.running || self.sample.as_ref().is_some_and(|prev| now < prev.at) {
            return Duration::ZERO;
        }
        let last_input = input_age.and_then(|age| now.checked_sub(age));
        let deadline = last_input.map(|input| input + IDLE_LIMIT);
        let previous = self.sample.take().filter(|prev| prev.foreground);
        let last_deadline = previous.as_ref().and_then(|prev| prev.deadline);
        self.sample = Some(ClockSample {
            at: now,
            foreground,
            deadline: deadline.max(last_deadline),
        });
        let Some(ClockSample { at: since, .. }) = previous else {
            return Duration::ZERO;
        };
        let old_end = last_deadline.map_or(since, |end| end.min(now).max(since));
        let old = old_end.saturating_duration_since(since);
        let new = last_input
            .zip(deadline)
            .map_or(Duration::ZERO, |(input, end)| {
                end.min(now).saturating_duration_since(old_end.max(input))
            });
        old + new
    }
}

/// Running totals at the end of each act of the fastest finished run in `campaign-runs.csv`.
/// Rows written for another act list (a different game or an older layout) are skipped.
pub fn best_run(csv: &str, game: Game) -> Option<Vec<u64>> {
    let acts = campaign(game).acts.len();
    let (_, mut rows) = csv.split_once('\n')?;
    std::iter::from_fn(|| {
        while !rows.is_empty() {
            if let Some(times) = campaign_times(&mut rows) {
                return Some(times);
            }
        }
        None
    })
    .filter_map(|times| {
        let mut fields = times.split(',');
        let mut sum = 0u64;
        let mut cumulative = Vec::with_capacity(acts);
        for _ in 0..acts {
            sum = sum.saturating_add(parse_time(fields.next()?)?);
            cumulative.push(sum);
        }
        let total = parse_time(fields.next()?)?;
        if fields.next().is_some() || total < sum {
            return None;
        }
        *cumulative.last_mut()? = total;
        Some((total, cumulative))
    })
    .min_by_key(|&(total, _)| total)
    .map(|(_, cumulative)| cumulative)
}

fn campaign_times<'a>(rows: &mut &'a str) -> Option<&'a str> {
    let input = *rows;
    // If the timestamp is malformed, retry at the next physical line.
    let line = take_line(rows);
    let Some(mut quoted) = input.strip_prefix('"') else {
        let (start, times) = line.split_once(',')?;
        return (!start.contains('"')).then_some(times);
    };
    let mut multiline = false;
    loop {
        let (part, rest) = quoted.split_once('"')?;
        multiline |= part.contains('\n');
        if let Some(mut times) = rest.strip_prefix(',') {
            let fields = take_line(&mut times);
            // An unclosed timestamp can borrow a quote from the next record.
            // Consume extra lines only if they end in splits and a total.
            if multiline
                && (!fields.contains(',')
                    || fields.split(',').any(|field| parse_time(field).is_none()))
            {
                return None;
            }
            *rows = times;
            return Some(fields);
        }
        quoted = rest.strip_prefix('"')?;
    }
}

fn take_line<'a>(text: &mut &'a str) -> &'a str {
    let (line, rest) = text.split_once('\n').unwrap_or((*text, ""));
    *text = rest;
    line
}

fn parse_time(text: &str) -> Option<u64> {
    let mut seconds = 0u64;
    let mut parts = 0;
    for part in text.trim().split(':') {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(part.parse().ok()?)?;
        parts += 1;
    }
    (2..=3).contains(&parts).then_some(seconds)
}

pub fn format_time(total: u64) -> impl fmt::Display {
    fmt::from_fn(move |f| {
        let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
        if hours == 0 {
            write!(f, "{minutes}:{seconds:02}")
        } else {
            write!(f, "{hours}:{minutes:02}:{seconds:02}")
        }
    })
}

#[cfg(test)]
#[path = "../tests/mutant_kills/campaign_csv.rs"]
mod record_tests;
