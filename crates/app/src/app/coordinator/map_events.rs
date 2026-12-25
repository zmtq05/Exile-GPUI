//! PoE1 맵 이벤트 알림. 감지는 [`exile_core::map_events`]가 하고 여기서는 알림만 띄운다.

use std::time::Duration;

use exile_core::{
    game::Game,
    log::LogEvent,
    map_events::{HIDEOUT_DELAY_SECS, MapEvent, MapEventStep},
};
use gpui::AsyncApp;

use super::Coordinator;
use crate::{
    app::MenuInput,
    session::{NoticeLevel, UiNotice},
    ui::toast::PublishedNotice,
};

/// 맵 안에서 놓치지 않게 화면 위쪽 가운데에 큰 글자로 띄운다. 커서 옆에 뜨면 전투 중에 가려지기 쉽다.
fn map_event_notice(event: MapEvent, hold_secs: u32) -> UiNotice {
    let text = match event {
        MapEvent::Hideout { tier } => format!("맵에 은신처 발견 ({tier}등급)"),
        MapEvent::InfamousMercenary => "맵에 악명 높은 용병 출현".to_owned(),
        MapEvent::Graftblood => "벌레집 피가 거의 참".to_owned(),
    };
    UiNotice::new(event.notice_key(), text, NoticeLevel::Warning).banner(hold_secs)
}

impl Coordinator {
    pub(super) fn handle_map_event_log(
        &mut self,
        cx: &mut AsyncApp,
        event: &LogEvent,
        attachment_id: u64,
    ) {
        // 로그 감시를 멈춘 뒤 처리되는, 멈추기 전에 받은 줄로 새 예약을 만들지 않는다.
        if self.log_paused(cx)
            || self.settings.game != Game::Poe1
            || self.attached.as_ref().map(|a| a.attachment_id) != Some(attachment_id)
        {
            return;
        }
        match self.map_events.on_log(event, &self.settings.map_events) {
            None => {}
            Some(MapEventStep::Show(event)) => self.show_map_event(event),
            Some(MapEventStep::CheckHideoutLater(generation)) => {
                let executor = cx.background_executor().clone();
                let tx = self.menu_tx.clone();
                cx.background_executor()
                    .spawn(async move {
                        executor
                            .timer(Duration::from_secs(HIDEOUT_DELAY_SECS))
                            .await;
                        let _ = tx.try_send(MenuInput::MapEventDue(generation));
                    })
                    .detach();
            }
        }
    }

    pub(super) fn handle_map_event_due(&mut self, cx: &AsyncApp, generation: u64) {
        let Some(event) = self.map_events.hideout_due(generation) else {
            return;
        };
        if !self.log_paused(cx)
            && self.settings.game == Game::Poe1
            && event.is_enabled(&self.settings.map_events)
        {
            self.show_map_event(event);
        }
    }

    /// 게임 연결이나 로그 감시가 바뀌면 부른다. 예약한 은신처 확인과 아직 남은 맵 이벤트 알림을 버린다.
    pub(super) fn reset_map_events(&mut self) {
        self.map_events.reset();
        for event in MapEvent::ALL {
            self.windows.notices.remove(event.notice_key());
        }
    }

    /// 설정을 적용할 때 부른다. 꺼진 종류의 알림은 아직 보이기 전이라도 지운다.
    pub(super) fn drop_disabled_map_event_notices(&mut self) {
        for event in MapEvent::ALL {
            if self.settings.game != Game::Poe1 || !event.is_enabled(&self.settings.map_events) {
                self.windows.notices.remove(event.notice_key());
            }
        }
    }

    fn show_map_event(&mut self, event: MapEvent) {
        self.windows.notices.publish(PublishedNotice::new(
            map_event_notice(event, self.settings.map_events.notice_secs),
            None,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_name_the_event_and_hideout_tier() {
        let hideout = map_event_notice(MapEvent::Hideout { tier: 3 }, 5);
        assert_eq!(hideout.key, "map-event-hideout-3");
        assert_eq!(hideout.text, "맵에 은신처 발견 (3등급)");
        assert_eq!(hideout.level, NoticeLevel::Warning);
        let mercenary = map_event_notice(MapEvent::InfamousMercenary, 5);
        assert_eq!(mercenary.text, "맵에 악명 높은 용병 출현");
        assert_eq!(mercenary.level, NoticeLevel::Warning);
        let graftblood = map_event_notice(MapEvent::Graftblood, 5);
        assert_eq!(graftblood.text, "벌레집 피가 거의 참");
        assert_eq!(graftblood.level, NoticeLevel::Warning);
    }

    #[test]
    fn notices_are_large_top_center_banners_for_the_chosen_time() {
        for event in MapEvent::ALL {
            let notice = map_event_notice(event, 8);
            assert!(notice.top_center && notice.large, "{event:?}");
            assert_eq!(notice.hold_secs, Some(8), "{event:?}");
        }
    }
}
