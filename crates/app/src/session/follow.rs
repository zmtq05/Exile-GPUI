//! 로그에 나온 이름을 따라 슬롯을 바꾼다.
//!
//! 접속 줄에는 캐릭터 이름이 없어, 이름이 나올 때까지의 진행은 활성 슬롯에 잘못 쌓일 수 있다.
//! 그래서 활성 슬롯은 [`LoginCopy`]를 하나 갖는다.
//!
//! - **뜬다:** 접속 줄, 로그 연결, 로그 멈춤 해제. 있던 사본은 버리고 새로 뜬다. 이름이 끝내
//!   나오지 않는 고레벨 캐릭터의 진행을 옛 사본이 지우지 않게 한다. 활성 슬롯을 지우면 이어받은
//!   슬롯에서도 뜬다. 고른 슬롯이 아니어서 접속한 캐릭터의 것인지 모른다.
//! - **버린다:** 슬롯의 캐릭터가 이름으로 확인될 때, 직접 슬롯을 고를 때, 진행·젬·보상·타이머를
//!   직접 고칠 때. 슬롯을 지우면 `RuntimeSlot`과 함께 사라진다.
//! - **옮긴다:** PoB를 다시 불러올 때. 불러오기가 바꾸는 값은 사본에 없어 되돌려도 남고, 되돌린
//!   진행은 새 PoB와 조건에 맞춰 다시 놓는다.
//! - **되돌린다:** 다른 슬롯의 추적 캐릭터가 이름으로 나올 때. 옛 슬롯에 되돌린 뒤 슬롯을 바꾼다.
//!
//! 사본이 있는 동안 끝난 캠페인은 `unsettled_run`에 두고, 되돌리면 버리고 그 밖에는 기록한다.

use exile_core::{guide::visible_steps, ids::AreaId, log::LogEvent};

use crate::slots::{LoginCopy, RuntimeSlot, build_plan, read_only};

use super::{GuideState, NoticeLevel, Session, UiNotice};

impl Session {
    pub(crate) fn set_slot_switch(&mut self, enabled: bool) {
        self.slot_switch = enabled;
    }

    /// 레벨업 줄에 나온 이름. 최근 것이 먼저다.
    pub(crate) fn seen_characters(&self) -> &[String] {
        &self.seen_characters
    }

    pub(super) fn take_login_copy(&mut self) {
        self.copy_active_slot();
        self.area_since_login = false;
    }

    pub(super) fn copy_active_slot(&mut self) {
        self.settle_campaign_run();
        let runtime = self.bank.current_mut();
        runtime.login_copy = Some(LoginCopy::of(&runtime.state));
    }

    pub(super) fn drop_login_copy(&mut self) {
        self.bank.current_mut().login_copy = None;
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
            self.drop_login_copy();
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
        self.restore_login_copy();
        self.bank.revoke_auto_select();
        self.activate(slot);
        self.resume_guide();
        if self.area_since_login
            && self.guide_state == GuideState::Running
            && let Some(area) = self.last_observed_area.clone()
        {
            self.follow_area(&area, now);
        }
        let mut notice = UiNotice::new(
            "slot-switched",
            format!("{slot}번 슬롯으로 전환했습니다"),
            NoticeLevel::Info,
        );
        if let Some(detail) = self.guide_location_detail() {
            notice = notice.with_detail(detail);
        }
        self.notices.push(notice);
    }

    fn restore_login_copy(&mut self) {
        let runtime = self.bank.current_mut();
        let Some(copy) = runtime.login_copy.take() else {
            return;
        };
        copy.restore(&mut runtime.state);
        self.unsettled_run = None;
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
        RuntimeSlot::relocate_progress(&mut runtime.state.progress, &view, &mut notices);
        runtime.dirty = true;
    }

    pub(super) fn follow_area(&mut self, area: &AreaId, now: u32) {
        let hides_guide = self.area_hides_guide();
        let runtime = self.bank.current_mut();
        if runtime.state.progress.area_hides_guide != hides_guide {
            runtime.state.progress.area_hides_guide = hides_guide;
            runtime.dirty = true;
        }
        if self.last_area() == Some(area) {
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
        runtime.dirty = true;
    }

    /// 슬롯의 추적 캐릭터를 바꾼다. 빈 이름이면 다음 레벨업이 채운다.
    pub fn track_character(&mut self, slot: u8, name: &str) -> Result<(), UiNotice> {
        let name = name.trim();
        if let Some(other) = self.bank.tracking(name).find(|&other| other != slot) {
            return Err(UiNotice::new(
                "tracked-character",
                format!("{other}번 슬롯에서 추적 중"),
                NoticeLevel::Error,
            ));
        }
        let runtime = self.bank.slot_mut(slot)?;
        if !runtime.writable {
            return Err(read_only());
        }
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
