use std::time::{Duration, Instant};

use exile_core::{
    datapack::is_hideout,
    ids::AreaId,
    timer::{CampaignCsv, CampaignTimer, Split, TimerDisplay, format_time},
};

use crate::{slots::read_only, ui::theme::glyph};

use super::{NoticeLevel, Session, UiNotice};

pub(super) struct FinishedRun {
    act: &'static str,
    csv: CampaignCsv,
    splits: Vec<u64>,
}

fn split_notice(act: &str, total: u64, best: Option<u64>) -> UiNotice {
    let notice = UiNotice::new(
        "campaign-split",
        format!("{act} 완료 | {}", format_time(total)),
        NoticeLevel::Info,
    );
    match best {
        Some(best) => {
            let (sign, gap) = if total <= best {
                (glyph::MINUS, best - total)
            } else {
                (glyph::PLUS, total - best)
            };
            notice.with_detail(format!(
                "최고 기록 대비 {sign}{} | 최고 {}",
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
        let enabled = self.guide_enabled() && enabled;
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

    pub(crate) fn campaign_target(&self) -> Option<u64> {
        let timer = &self.active_state().campaign_timer;
        if !self.campaign_timer_enabled || !timer.has_started() || timer.is_completed() {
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
        if self.guide_paused() || !self.campaign_timer_enabled {
            return Ok(false);
        }
        if !self.bank.current().writable {
            return Err(read_only());
        }
        if self.campaign_clock.running() {
            self.confirm_login();
            self.stop_campaign_timer();
            return Ok(true);
        }
        if !self.active_state().campaign_timer.has_started()
            && self
                .last_area_for_omni()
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
        self.confirm_login();
        self.campaign_clock.start();
        self.mark_campaign_dirty();
        Ok(true)
    }

    /// `view`는 초기화를 확인한 화면의 번호다. 그 뒤 슬롯이 바뀌었으면 다른 진행을 지우므로 따르지 않는다.
    pub(crate) fn reset_campaign_timer(&mut self, view: u64) -> Result<bool, UiNotice> {
        if view != self.view_generation() {
            return Ok(false);
        }
        if self.guide_paused() || !self.campaign_timer_enabled {
            return Ok(false);
        }
        if !self.bank.current().writable {
            return Err(read_only());
        }
        self.confirm_login();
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
        let runtime = self.bank.current_mut();
        runtime.dirty |= runtime.writable;
    }

    pub(crate) fn log_paused(&self) -> bool {
        self.log_paused
    }

    pub(crate) fn toggle_log_pause(&mut self, now: Instant, input_age: Option<Duration>) {
        if !self.log_paused {
            self.sample_campaign_timer(now, false, input_age);
        }
        self.log_paused = !self.log_paused;
        self.initial_area_allowed = false;
        if !self.log_paused {
            // 멈춘 동안의 접속 줄은 버려진다.
            self.reconnect();
        }
    }

    pub(crate) fn sample_campaign_timer(
        &mut self,
        now: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) -> bool {
        if self.log_paused || !self.campaign_timer_enabled() || !self.bank.current().writable {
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
        if !self.campaign_clock.running() || !self.bank.current().writable {
            return;
        }
        let Some(entry) = self.pack.names.areas.get(area) else {
            return;
        };
        let game = self.game();
        let timer = &mut self.bank.current_mut().state.campaign_timer;
        let split = timer.enter_area(game, entry.act, is_hideout(area));
        let Some((act, total)) = timer.last_split(game) else {
            return;
        };
        let splits = timer.cumulative_splits();
        match split {
            Split::Unchanged => {}
            Split::Advanced => {
                let best = self
                    .campaign_best
                    .as_ref()
                    .and_then(|best| best.get(splits.len() - 1));
                self.notices.push(split_notice(act, total, best.copied()));
                self.mark_campaign_dirty();
            }
            Split::Completed => {
                if let Some(csv) = timer.csv(game) {
                    self.finish_campaign_run(FinishedRun { act, csv, splits });
                }
                self.stop_campaign_timer();
            }
        }
    }

    /// 완주 알림도 여기서 띄운다. 이름을 기다리는 접속의 기록은 다른 캐릭터의 것이라 버릴 수 있다.
    pub(super) fn record_campaign_run(&mut self, FinishedRun { act, csv, splits }: FinishedRun) {
        self.campaign_runs.push(csv);
        let total = splits.last().copied().unwrap_or_default();
        let best = self
            .campaign_best
            .as_ref()
            .and_then(|best| best.last().copied());
        let mut notice = split_notice(act, total, best);
        if !self.campaign_history_unreadable && best.is_none_or(|best| total < best) {
            notice.text.push_str(" | 새 최고 기록");
            self.campaign_best = Some(splits);
        }
        self.notices.push(notice);
    }

    pub(crate) fn set_campaign_best(&mut self, best: Option<Vec<u64>>) {
        self.campaign_best = best;
    }

    pub(crate) fn take_campaign_runs(&mut self) -> Vec<CampaignCsv> {
        std::mem::take(&mut self.campaign_runs)
    }
}
