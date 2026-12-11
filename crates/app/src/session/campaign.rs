use std::time::{Duration, Instant};

use exile_core::{
    datapack::is_hideout,
    game::Game,
    ids::AreaId,
    timer::{CampaignCsv, CampaignTimer, Split, TimerDisplay, format_time},
};

use crate::slots::read_only;

use super::{NoticeLevel, Session, UiNotice};

fn split_notice(act: &str, total: u64, best: Option<u64>) -> UiNotice {
    let notice = UiNotice::new(
        "campaign-split",
        format!("{act} 완료 · {}", format_time(total)),
        NoticeLevel::Info,
    );
    match best {
        Some(best) => {
            let (sign, gap) = if total <= best {
                ("−", best - total)
            } else {
                ("+", total - best)
            };
            notice.with_detail(format!(
                "최고 기록 대비 {sign}{} · 최고 {}",
                format_time(gap),
                format_time(best)
            ))
        }
        None => notice,
    }
}

impl Session {
    pub(crate) fn campaign_timer_enabled(&self) -> bool {
        self.campaign_timer_enabled
    }

    pub(crate) fn set_campaign_timer_enabled(&mut self, enabled: bool) {
        let enabled = self.guide_enabled && enabled;
        if !enabled {
            self.stop_campaign_timer();
        }
        self.campaign_timer_enabled = enabled;
    }

    pub(crate) fn campaign_timer_running(&self) -> bool {
        self.campaign_clock.running()
    }

    pub(crate) fn campaign_timer_display(&self) -> Option<TimerDisplay> {
        self.campaign_timer_enabled.then(|| {
            self.active_state()
                .campaign_timer
                .display(self.game(), self.campaign_clock.running())
        })
    }

    /// The best run's running total at the end of the act in progress, to race against.
    pub(crate) fn campaign_target(&self) -> Option<u64> {
        let timer = &self.active_state().campaign_timer;
        if !self.campaign_timer_enabled || !timer.has_started() {
            return None;
        }
        self.campaign_best
            .as_ref()?
            .get(timer.cumulative_splits().len())
            .copied()
    }

    pub(crate) fn toggle_campaign_timer(
        &mut self,
        stamp: impl FnOnce() -> String,
    ) -> Result<bool, UiNotice> {
        if !self.campaign_timer_enabled {
            return Ok(false);
        }
        if !self.bank.current().writable {
            return Err(read_only());
        }
        if self.campaign_clock.running() {
            self.stop_campaign_timer();
            return Ok(true);
        }
        if !self.active_state().campaign_timer.has_started()
            && self.game() == Game::Poe1
            && self
                .last_observed_area
                .as_ref()
                .and_then(|area| self.pack.names.areas.get(area))
                .is_some_and(|entry| entry.act >= 2)
        {
            return Err(UiNotice::new(
                "campaign-timer-start-act",
                "새 캠페인 타이머는 1막에서만 시작할 수 있습니다",
                NoticeLevel::Error,
            ));
        }
        if !self.bank.current_mut().state.campaign_timer.start(stamp) {
            return Ok(false);
        }
        self.campaign_clock.start();
        self.mark_campaign_dirty();
        Ok(true)
    }

    pub(crate) fn reset_campaign_timer(&mut self) -> Result<bool, UiNotice> {
        if !self.campaign_timer_enabled {
            return Ok(false);
        }
        if !self.bank.current().writable {
            return Err(read_only());
        }
        self.reset_guide_position();
        self.campaign_clock.stop();
        self.bank.current_mut().state.campaign_timer = CampaignTimer::default();
        self.mark_campaign_dirty();
        Ok(true)
    }

    pub(super) fn stop_campaign_timer(&mut self) {
        if self.campaign_clock.running() {
            self.campaign_clock.stop();
            self.mark_campaign_dirty();
        }
    }

    fn mark_campaign_dirty(&mut self) {
        self.campaign_since_save = Duration::ZERO;
        self.bank.current_mut().dirty = true;
    }

    pub(crate) fn campaign_log_paused(&self) -> bool {
        self.campaign_log_paused
    }

    pub(crate) fn set_campaign_log_paused(
        &mut self,
        paused: bool,
        now: Instant,
        input_age: Option<Duration>,
    ) {
        if paused && !self.campaign_log_paused {
            self.sample_campaign_timer(now, false, input_age);
        }
        self.campaign_log_paused = paused;
    }

    pub(crate) fn sample_campaign_timer(
        &mut self,
        now: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) -> bool {
        if self.campaign_log_paused || !self.campaign_timer_enabled() {
            return false;
        }
        let elapsed = self.campaign_clock.sample(now, foreground, input_age);
        if elapsed.is_zero() {
            return false;
        }
        let game = self.game();
        let timer = &mut self.bank.current_mut().state.campaign_timer;
        let before = timer.display(game, true);
        timer.elapse(elapsed);
        let changed = before != timer.display(game, true);
        self.campaign_since_save += elapsed;
        if self.campaign_since_save >= Duration::from_secs(60) {
            self.mark_campaign_dirty();
            true
        } else {
            changed
        }
    }

    pub(super) fn campaign_enter_area(&mut self, area: &AreaId) {
        if !self.campaign_clock.running() {
            return;
        }
        let Some(entry) = self.pack.names.areas.get(area) else {
            return;
        };
        let game = self.game();
        let timer = &mut self.bank.current_mut().state.campaign_timer;
        let split = timer.enter_area(game, entry.act, is_hideout(area));
        if split == Split::Unchanged {
            return;
        }
        if let Some((act, total)) = timer.last_split(game) {
            let best = self
                .campaign_best
                .as_ref()
                .and_then(|best| best.get(timer.cumulative_splits().len() - 1));
            let mut notice = split_notice(act, total, best.copied());
            if split != Split::Advanced && best.is_none_or(|&best| total < best) {
                notice.text.push_str(" · 새 최고 기록");
            }
            self.notices.push(notice);
        }
        if split == Split::Advanced {
            self.mark_campaign_dirty();
            return;
        }
        if let Some(csv) = timer.csv(game) {
            self.campaign_runs.push(csv);
        }
        let run = timer.cumulative_splits();
        if self
            .campaign_best
            .as_ref()
            .is_none_or(|best| run.last() < best.last())
        {
            self.campaign_best = Some(run);
        }
        self.stop_campaign_timer();
    }

    /// Seeds the act-by-act comparison from the saved `campaign-runs.csv`.
    pub(crate) fn set_campaign_best(&mut self, best: Option<Vec<u64>>) {
        self.campaign_best = best;
    }

    pub(crate) fn take_campaign_runs(&mut self) -> Vec<CampaignCsv> {
        std::mem::take(&mut self.campaign_runs)
    }
}
