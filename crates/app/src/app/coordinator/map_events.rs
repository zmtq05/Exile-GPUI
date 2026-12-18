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

fn map_event_notice(event: MapEvent) -> UiNotice {
    let text = match event {
        MapEvent::Hideout { tier } => format!("은신처 ({tier}등급)"),
        MapEvent::InfamousMercenary => "악명 높은 용병".to_owned(),
        MapEvent::Graftblood => "이식 피 거의 참".to_owned(),
    };
    UiNotice::new(event.notice_key(), text, NoticeLevel::Error)
}

impl Coordinator {
    pub(super) fn handle_map_event_log(
        &mut self,
        cx: &mut AsyncApp,
        event: &LogEvent,
        attachment_id: u64,
    ) {
        if self.settings.game != Game::Poe1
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

    pub(super) fn handle_map_event_due(&mut self, generation: u64) {
        let Some(event) = self.map_events.hideout_due(generation) else {
            return;
        };
        let settings = &self.settings.map_events;
        if let MapEvent::Hideout { tier } = event
            && settings.hideout
            && settings.tier(tier)
        {
            self.show_map_event(event);
        }
    }

    /// 게임 연결이나 로그 감시가 바뀌면 부른다. 예약한 은신처 확인과 아직 남은 맵 이벤트 알림을 버린다.
    pub(super) fn reset_map_events(&mut self) {
        self.map_events.reset();
        for event in [
            MapEvent::Hideout { tier: 1 },
            MapEvent::InfamousMercenary,
            MapEvent::Graftblood,
        ] {
            self.windows.notices.remove(event.notice_key());
        }
    }

    fn show_map_event(&mut self, event: MapEvent) {
        self.windows
            .notices
            .publish(PublishedNotice::new(map_event_notice(event), None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_name_the_event_and_hideout_tier() {
        let hideout = map_event_notice(MapEvent::Hideout { tier: 3 });
        assert_eq!(hideout.key, "map-event-hideout");
        assert_eq!(hideout.text, "은신처 (3등급)");
        assert_eq!(
            map_event_notice(MapEvent::InfamousMercenary).text,
            "악명 높은 용병"
        );
        assert_eq!(
            map_event_notice(MapEvent::Graftblood).text,
            "이식 피 거의 참"
        );
    }
}
