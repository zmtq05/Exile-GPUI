//! 접속 줄에는 이름이 없어, 이름이 나올 때까지의 진행은 활성 슬롯에 잘못 쌓일 수 있다.
//! - **[`Login`] 시작:** 접속 줄, 로그 연결, 게임 로그 읽기 일시정지 해제, 활성 슬롯 삭제. PoB를 다시 불러와도 이어진다.
//! - **되돌림:** 다른 슬롯의 이름이 나올 때. **확정:** 이 슬롯의 이름, 직접 고치기나 고르기, 다음 시작, 종료.

use exile_core::{
    guide::{Guide, visible_steps},
    ids::AreaId,
    log::LogEvent,
};

use crate::slots::{LoginCopy, RuntimeSlot, build_plan};

use super::{GuideState, NoticeLevel, Session, UiNotice, campaign::FinishedRun};

/// 이름을 기다리는 접속. 늘 활성 슬롯의 것이라, 활성 슬롯을 바꾸는 `activate`와 `delete_slot`이 끝낸다.
pub(super) struct Login {
    before: LoginCopy,
    pub(super) areas: Vec<(AreaId, u32)>,
    /// 그동안 끝난 캠페인. 확정되면 기록하고 되돌리면 버린다.
    finished: Option<FinishedRun>,
    /// 이름 없이 얻거나 잃은 영구 보상. 되돌리면 이름이 나온 슬롯에 옮긴다.
    /// 이 슬롯에 이미 체크된 보상도 그 슬롯에는 없을 수 있어 바뀌지 않은 것도 담는다.
    pub(super) unnamed_rewards: Vec<(&'static str, bool)>,
}

impl Session {
    pub(crate) fn set_slot_switch(&mut self, enabled: bool) {
        self.slot_switch = enabled;
    }

    /// 레벨업 줄에 나온 이름. 최근 것이 먼저다.
    pub(crate) fn seen_characters(&self) -> &[String] {
        &self.seen_characters
    }

    /// 다른 캐릭터가 접속했을 수 있다. 마지막 지역은 남기지만 바뀐 슬롯에 옮기지는 않는다.
    pub(super) fn reconnect(&mut self) {
        self.begin_login();
        self.area_since_login = false;
        self.layout_waits_for_area = true;
    }

    pub(super) fn begin_login(&mut self) {
        self.selection_level = None;
        self.confirm_login();
        self.login = Some(Login {
            before: LoginCopy::of(&self.bank.current().saved_state()),
            areas: Vec::new(),
            finished: None,
            unnamed_rewards: Vec::new(),
        });
    }

    pub(super) fn login_accepts_guide(
        &self,
        slot: u8,
        runtime: &RuntimeSlot,
        guide: &Guide,
    ) -> bool {
        slot != self.bank.active
            || self
                .login
                .as_ref()
                .is_none_or(|login| login.before.accepts_guide(runtime, &self.pack, guide))
    }

    pub(super) fn confirm_login(&mut self) {
        if let Some(Login {
            before: _,
            areas: _,
            finished: Some(run),
            unnamed_rewards: _,
        }) = self.login.take()
        {
            self.record_campaign_run(run);
        }
    }

    pub(super) fn finish_campaign_run(&mut self, run: FinishedRun) {
        match &mut self.login {
            Some(login) => login.finished = Some(run),
            None => self.record_campaign_run(run),
        }
    }

    pub(super) fn follow_character(&mut self, event: &LogEvent, now: u32) {
        let Some(name) = event.character() else {
            return;
        };
        if let LogEvent::LevelUp { .. } = event {
            self.seen_characters.retain(|seen| seen != name);
            self.seen_characters.insert(0, name.to_owned());
        }
        if self.active_state().character_name == name {
            self.confirm_login();
            return;
        }
        if !self.slot_switch {
            return;
        }
        // 예전 파일에서 두 슬롯이 같은 이름이면 어느 쪽인지 알 수 없어 바꾸지 않는다.
        let mut tracking = self.bank.tracking(name);
        if let (Some(slot), None) = (tracking.next(), tracking.next()) {
            drop(tracking);
            self.switch_slot(slot, now);
        }
    }

    fn switch_slot(&mut self, slot: u8, now: u32) {
        self.stop_campaign_timer();
        let (rewards, areas) = self
            .login
            .take()
            .map(|login| {
                self.undo_login(login.before);
                (login.unnamed_rewards, login.areas)
            })
            .unwrap_or_default();
        self.bank.revoke_auto_select();
        self.activate(slot);
        self.resume_guide();
        for (id, gained) in rewards {
            let _ = self.record_permanent_bonus(id, gained);
        }
        if self.area_since_login && self.guide_state == GuideState::Running {
            for (area, at) in areas {
                self.follow_area(&area, at);
            }
            // 시작 지역에서 안내가 멈췄거나 직접 수정해 접속 사본을 버렸어도 현재 위치는 반영한다.
            if let Some(area) = self.last_observed_area.clone() {
                self.follow_area(&area, now);
            }
        }
        let mut notice = UiNotice::new(
            "slot-switched",
            format!("{}번 슬롯으로 전환했습니다", self.slot_rank(slot)),
            NoticeLevel::Info,
        );
        if let Some(detail) = self.guide_location_detail() {
            notice = notice.with_detail(detail);
        }
        self.notices.push(notice);
    }

    fn undo_login(&mut self, before: LoginCopy) {
        let runtime = self.bank.current_mut();
        before.restore(&mut runtime.state);
        // 떠나는 슬롯의 계획 오류와 재배치는 그 슬롯을 다시 고를 때 문제가 되지 않아 알리지 않는다.
        let mut notices = Vec::new();
        runtime.build = build_plan(
            &runtime.state,
            runtime.pob.as_ref(),
            &self.pack,
            &self.guide,
            &mut notices,
        );
        let view = visible_steps(
            &self.guide,
            &runtime.state.conditions,
            runtime.build.as_ref(),
        );
        RuntimeSlot::relocate_progress(
            &mut runtime.state.progress,
            &mut runtime.unsaved_start,
            &view,
            &mut notices,
        );
        runtime.dirty |= runtime.writable;
    }

    pub(super) fn follow_area(&mut self, area: &AreaId, now: u32) {
        let hides_guide = self.area_hides_guide();
        let runtime = self.bank.current_mut();
        if runtime.writable && runtime.state.area_hides_guide != hides_guide {
            runtime.state.area_hides_guide = hides_guide;
            runtime.dirty = true;
        }
        if std::mem::take(&mut runtime.unsaved_start) {
            runtime.state.progress.last_area = None;
        } else if self.last_area() == Some(area) {
            return;
        }
        let lookahead = self.lookahead;
        self.navigate(|progress, view, pack| {
            progress.on_area(area, now, view, &pack.names.areas, lookahead)
        });
        let runtime = self.bank.current_mut();
        match &mut runtime.state.progress.last_area {
            Some(last) if last == area => {}
            Some(last) => last.0.clone_from(&area.0),
            None => runtime.state.progress.last_area = Some(area.clone()),
        }
        runtime.dirty |= runtime.writable;
    }

    pub(crate) fn tracking_conflict(&self, slot: u8, name: &str) -> Option<UiNotice> {
        let other = self.bank.tracking(name).find(|&other| other != slot)?;
        Some(UiNotice::new(
            "tracked-character",
            format!("{}번 슬롯에서 추적 중", self.slot_rank(other)),
            NoticeLevel::Error,
        ))
    }

    /// 슬롯의 추적 캐릭터를 바꾼다. 빈 이름이면 다음 레벨업이 채운다.
    pub fn track_character(&mut self, slot: u8, name: &str) -> Result<(), UiNotice> {
        let name = name.trim();
        if let Some(error) = self.tracking_conflict(slot, name) {
            return Err(error);
        }
        let runtime = self.bank.editable_slot(slot)?;
        if runtime.state.character_name == name {
            return Ok(());
        }
        runtime.state.character_name = name.to_owned();
        runtime.state.last_level = None;
        runtime.state.last_league = None;
        runtime.dirty = true;
        if slot == self.bank.active {
            self.bank.revoke_auto_select();
            self.resume_guide();
            self.clear_vendor_alert();
            self.other_characters.clear();
        }
        Ok(())
    }
}
