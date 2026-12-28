use std::time::Instant;

use exile_core::notepad::{ExpiredAlarm, NotepadStore};
use exile_core::settings::Feature;
use gpui::{AsyncApp, WindowId};

use super::Coordinator;
use crate::{
    app::{MenuInput, OverlayInput},
    copy::menu,
    session::{NoticeLevel, UiNotice},
    ui::{
        notepad::{AlarmWindow, QolModel},
        toast::{NoticeDelivery, NoticeWindows},
    },
};

fn poll_alarms(
    model: &mut QolModel,
    now: Instant,
    alarm_enabled: bool,
    attached: bool,
) -> Vec<ExpiredAlarm> {
    model
        .update_alarms(now, |clock| {
            let stopped = !alarm_enabled && clock.stop_repeats();
            // 게임이 없을 때 만료를 확정하면 자동 종료 시 메모리에만 남은 알림이 사라진다.
            let expired = if attached {
                clock.expired(now)
            } else {
                Vec::new()
            };
            (stopped || !expired.is_empty()).then_some(expired)
        })
        .unwrap_or_default()
}

pub(super) fn missing_pin_notice(notes: &NotepadStore) -> Option<UiNotice> {
    if notes.has_pinned_tab() {
        return None;
    }
    Some(
        UiNotice::new(
            "notepad-no-pin",
            "고정된 메모가 없습니다",
            NoticeLevel::Info,
        )
        .with_detail(format!(
            "설정 > 메모에서 메모 탭을 우클릭해 ‘{}’을 선택하세요",
            menu::PIN_NOTE
        )),
    )
}

fn alarm_notice_key(id: u64) -> String {
    format!("alarm-{id}")
}

pub(super) fn acknowledge_shown_alarms(model: &mut QolModel, windows: &NoticeWindows) {
    // 창 열기에 실패해 큐에서 사라진 알림은 미표시다.
    model.acknowledge_alarms(|id| windows.delivery(&alarm_notice_key(id)) == NoticeDelivery::Shown);
}

fn deliver_alarm_notices(
    pending: &mut Vec<UiNotice>,
    expired: Vec<ExpiredAlarm>,
    foreground: bool,
) -> Vec<UiNotice> {
    pending.extend(expired.into_iter().map(|alarm| {
        UiNotice::new(
            alarm_notice_key(alarm.id),
            if alarm.missed {
                format!("{} 완료 (재시작했을 때 이미 끝남)", alarm.label)
            } else {
                format!("{} 완료", alarm.label)
            },
            NoticeLevel::Info,
        )
    }));
    if foreground {
        std::mem::take(pending)
    } else {
        Vec::new()
    }
}

impl Coordinator {
    pub(super) fn apply_qol_settings(&mut self, cx: &mut AsyncApp) {
        if !Feature::Alarm.is_on(&self.settings) {
            self.overlays.alarm.cancel_queued();
            if let Some(alarm) = self.overlays.alarm.take_open() {
                alarm.close(cx);
            }
        }
        if !Feature::Notepad.is_on(&self.settings) {
            self.edit_quick_note(cx, QolModel::dismiss_quick_note);
        }
    }

    pub(super) fn edit_quick_note(
        &self,
        cx: &mut AsyncApp,
        edit: impl FnOnce(&mut QolModel) -> bool,
    ) {
        self.qol.model.update(cx, |model, cx| {
            if edit(model) {
                cx.notify();
            }
        });
    }

    pub(super) fn alarm_foreground(&self, cx: &AsyncApp) -> bool {
        self.attached
            .as_ref()
            .is_some_and(|current| current.in_foreground())
            && self
                .model
                .read_with(cx, |model, _| model.debug.game_foreground)
    }

    pub(super) async fn toggle_alarm(&mut self, cx: &mut AsyncApp) {
        if let Some(alarm) = self.overlays.alarm.take_open() {
            alarm.close(cx);
        } else if self.overlays.alarm.is_queued()
            || (Feature::Alarm.is_on(&self.settings) && self.attached.is_some())
        {
            if self.overlays.alarm.is_queued() {
                self.overlays.alarm.cancel_queued();
            } else {
                self.overlays.alarm.queue();
            }
            self.sync_alarm_foreground(cx).await;
        }
    }

    pub(super) fn close_alarm(&mut self, cx: &mut AsyncApp, window_id: WindowId) {
        if let Some(alarm) = self
            .overlays
            .alarm
            .take_open_if(|alarm| alarm.id() == window_id)
        {
            alarm.close(cx);
        }
    }

    pub(super) async fn sync_alarm_foreground(&mut self, cx: &mut AsyncApp) {
        let foreground = self.alarm_foreground(cx);
        for notice in
            deliver_alarm_notices(&mut self.qol.pending_alarm_notices, Vec::new(), foreground)
        {
            self.windows.notices.push(notice);
        }
        if !foreground {
            if let Some(alarm) = self.overlays.alarm.take_open() {
                alarm.close(cx);
            }
            return;
        }
        if self.overlays.alarm.take_queued(|| foreground)
            && Feature::Alarm.is_on(&self.settings)
            && let Some(current) = &self.attached
        {
            let tx = self.menu_tx.clone();
            match AlarmWindow::open(
                cx,
                self.qol.model.clone(),
                current.rect,
                current.scale,
                move |window_id, event| {
                    let _ = tx.try_send(MenuInput::Overlay(OverlayInput::Alarm(window_id, event)));
                },
            )
            .await
            {
                Ok(popup) => self.overlays.alarm.set_open(popup),
                Err(error) => self.windows.notices.push(UiNotice::failure(
                    "alarm-window",
                    "알람 창을 열지 못했습니다. 다시 시도하세요",
                    error,
                )),
            }
        }
    }

    pub(super) fn tick_alarms(&mut self, now: Instant, cx: &mut AsyncApp) {
        let enabled = Feature::Alarm.is_on(&self.settings);
        let attached = self.attached.is_some();
        let expired = self
            .qol
            .model
            .update(cx, |model, _| poll_alarms(model, now, enabled, attached));
        let foreground = self.alarm_foreground(cx);
        // Upstream keeps an ended timer blinking on screen even outside the game. Overlays here
        // stay hidden then, so the game's taskbar button blinks until the game is in front again.
        if !foreground
            && !expired.is_empty()
            && let Some(current) = &self.attached
        {
            exile_platform::window::flash_until_foreground(current.game.hwnd);
        }
        for notice in
            deliver_alarm_notices(&mut self.qol.pending_alarm_notices, expired, foreground)
        {
            self.windows.notices.push(notice);
        }
        if let Some(alarm) = self.overlays.alarm.as_ref() {
            alarm.refresh(cx);
        }
    }
}

pub(super) fn is_alarm_notice_key(key: &str) -> bool {
    key.strip_prefix("alarm-")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::{super::lifecycle::is_update_notice, *};
    use exile_core::notepad::{AlarmClock, AlarmKind, Reading};
    use std::time::Duration;

    fn mins(mins: u64) -> AlarmKind {
        AlarmKind::Countdown {
            total_secs: mins * 60,
            repeat: false,
        }
    }

    #[test]
    fn notepad_toggle_explains_how_to_pin_until_a_tab_is_pinned() {
        let mut notes = NotepadStore::default();
        let notice = missing_pin_notice(&notes)
            .expect("고정한 탭이 없으면 메모가 보이지 않는 이유를 안내해야 합니다");
        assert_eq!(notice.text, "고정된 메모가 없습니다");
        let detail = notice.detail.expect("메모를 고정하는 방법이 빠졌습니다");
        assert!(
            detail.contains("설정 > 메모")
                && detail.contains("탭을 우클릭")
                && detail.contains(crate::copy::menu::PIN_NOTE),
            "설정 위치와 탭 우클릭으로 고정하는 방법을 안내해야 합니다. 받은 안내는 ‘{detail}’입니다"
        );

        notes.toggle_pin(0);
        assert!(
            missing_pin_notice(&notes).is_none(),
            "이미 고정한 탭이 있으면 고정 안내가 필요 없습니다"
        );
    }

    #[test]
    fn crash_toast_blocks_only_when_displayable_or_already_shown() {
        let mut windows = crate::ui::toast::NoticeWindows::default();
        let key = crate::app::CRASH_NOTICE_KEY;
        let id = windows.queue_mut().push(crate::app::crash_notice(), None);
        assert!(!windows.has_passive_notice_except(false, is_update_notice, is_alarm_notice_key));
        assert!(windows.has_passive_notice_except(true, is_update_notice, is_alarm_notice_key));
        assert!(!windows.is_shown_or_gone(key));

        let shown = Instant::now();
        windows.queue_mut().first_shown(id, shown);
        assert!(windows.is_shown_or_gone(key));
        windows
            .queue_mut()
            .expire(shown + Duration::from_millis(3999));
        assert!(windows.has_passive_notice_except(false, is_update_notice, is_alarm_notice_key));
        windows.queue_mut().expire(shown + Duration::from_secs(4));
        assert!(!windows.has_passive_notice_except(false, is_update_notice, is_alarm_notice_key));
        assert!(windows.is_shown_or_gone(key));
    }

    #[test]
    fn chat_error_toast_blocks_until_four_seconds_after_first_show() {
        let now = Instant::now();
        let notice = UiNotice::new("chat-macro", "failed", NoticeLevel::Error);
        let mut windows = NoticeWindows::default();
        let id = windows.queue_mut().push(notice, None);
        let shown = now + Duration::from_secs(10);
        windows.queue_mut().expire(shown);
        assert!(windows.has_passive_notice_except(true, is_update_notice, is_alarm_notice_key));
        windows.queue_mut().first_shown(id, shown);
        windows
            .queue_mut()
            .expire(shown + Duration::from_millis(3999));
        assert!(windows.has_passive_notice_except(true, is_update_notice, is_alarm_notice_key));
        windows.queue_mut().expire(shown + Duration::from_secs(4));
        assert!(!windows.has_passive_notice_except(true, is_update_notice, is_alarm_notice_key));
    }

    #[test]
    fn datapack_self_notices_and_sticky_toasts_do_not_block_restart() {
        let mut windows = crate::ui::toast::NoticeWindows::default();
        for key in ["datapack-format", "datapack-update"] {
            windows.push(UiNotice::new(key, "pack", NoticeLevel::Info));
        }
        windows.push(UiNotice::missing_gem_pob(true));
        assert!(!windows.has_passive_notice_except(true, is_update_notice, is_alarm_notice_key));
    }

    #[test]
    fn unshown_alarm_window_error_does_not_block_background_restart() {
        assert!(!is_alarm_notice_key("alarm-window"));
        let mut windows = crate::ui::toast::NoticeWindows::default();
        windows.push(UiNotice::new("alarm-window", "failed", NoticeLevel::Error));
        assert!(!windows.has_passive_notice_except(false, is_update_notice, is_alarm_notice_key));
    }

    #[test]
    fn delivered_alarm_toast_blocks_until_two_seconds_after_first_show() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock.start(now, mins(1), None).unwrap();
        let deadline = now + Duration::from_secs(60);
        let mut pending = Vec::new();
        assert!(deliver_alarm_notices(&mut pending, clock.expired(deadline), false).is_empty());
        let notice = deliver_alarm_notices(&mut pending, vec![], true)
            .pop()
            .unwrap();
        assert_eq!(notice.key, "alarm-1");
        let mut windows = NoticeWindows::default();
        let id = windows.queue_mut().push(notice, None);
        let shown = deadline + Duration::from_secs(10);
        windows.queue_mut().expire(shown);
        assert!(windows.has_passive_notice_except(true, is_update_notice, is_alarm_notice_key));
        assert!(windows.has_passive_notice_except(false, is_update_notice, is_alarm_notice_key));
        windows.queue_mut().first_shown(id, shown);
        windows
            .queue_mut()
            .expire(shown + Duration::from_millis(1999));
        assert!(windows.has_passive_notice_except(true, is_update_notice, is_alarm_notice_key));
        assert!(windows.has_passive_notice_except(false, is_update_notice, is_alarm_notice_key));
        windows.queue_mut().expire(shown + Duration::from_secs(2));
        assert!(!windows.has_passive_notice_except(false, is_update_notice, is_alarm_notice_key));
        assert!(!windows.has_passive_notice_except(true, is_update_notice, is_alarm_notice_key));
    }

    #[test]
    fn background_expiration_is_delivered_once_on_foreground_return() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        let first = clock.start(now, mins(1), None).unwrap();
        let second = clock.start(now, mins(1), None).unwrap();
        let mut pending = Vec::new();
        let deadline = now + Duration::from_secs(60);
        for tick in [deadline, deadline + Duration::from_secs(1)] {
            assert!(deliver_alarm_notices(&mut pending, clock.expired(tick), false).is_empty());
        }
        assert_eq!(pending.len(), 2);
        let notices = deliver_alarm_notices(&mut pending, clock.expired(deadline), true);
        assert_eq!(
            notices
                .iter()
                .map(|notice| notice.key.clone())
                .collect::<Vec<_>>(),
            [format!("alarm-{first}"), format!("alarm-{second}"),]
        );
        assert!(pending.is_empty());
        assert!(deliver_alarm_notices(&mut pending, clock.expired(deadline), true).is_empty());
    }

    #[gpui::test]
    fn stopwatch_counts_immediately_after_clock_rollback(cx: &mut gpui::TestAppContext) {
        let now = cx.background_executor().now();
        let mut clock = AlarmClock::default();
        clock.start(now, AlarmKind::Stopwatch, None).unwrap();
        let mut restored = AlarmClock::default();
        restored.restore(&clock.saved(now, 4_600), now, 1_000);
        let watch = &restored.active()[0];
        assert_eq!(watch.reading(now), Reading::Elapsed(0));
        assert_eq!(
            watch.reading(now + Duration::from_secs(60)),
            Reading::Elapsed(60)
        );
    }

    #[gpui::test]
    fn clock_rollback_preserves_a_paused_countdown_on_disk(cx: &mut gpui::TestAppContext) {
        let now = cx.background_executor().now();
        let mut clock = AlarmClock::default();
        clock.start(now, mins(5), None).unwrap();
        let mut model = QolModel::default();
        model.clock.restore(&clock.saved(now, 1_060), now, 1_000);
        let alarm = &model.clock.active()[0];
        assert_eq!(alarm.reading(now), Reading::Remaining(300));
        assert!(model.clock.toggle_pause(alarm.id, now));

        model.notes.alarms = model.clock.saved(now, 1_000);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        std::fs::write(&path, model.notes.to_file_bytes()).unwrap();
        let saved = NotepadStore::load(&path).value.alarms;
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].paused_secs, Some(300));
    }

    #[gpui::test]
    fn unshown_alarm_survives_a_save_without_shutdown(cx: &mut gpui::TestAppContext) {
        let now = cx.background_executor().now();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let (queue, saves) = crate::ui::notepad::persistence_tests::save_queue();
        let mut model = QolModel::load(path.clone(), queue);
        model
            .update_alarms(now, |clock| clock.start(now, mins(1), None))
            .unwrap();
        saves.recv_blocking().unwrap().result.unwrap();
        let deadline = now + Duration::from_secs(60);
        let expired = poll_alarms(&mut model, deadline, true, true);
        assert_eq!(expired.len(), 1);
        assert!(poll_alarms(&mut model, deadline, true, true).is_empty());
        model
            .update_alarms(deadline, |clock| clock.start(deadline, mins(2), None))
            .unwrap();
        loop {
            let done = saves.recv_blocking().unwrap();
            done.result.as_ref().unwrap();
            if model.finish_save(&done) {
                break;
            }
        }
        let saved = NotepadStore::load(&path).value.alarms;
        assert_eq!(saved.len(), 2);
        assert!(!saved[0].notified);
        let mut restored = AlarmClock::default();
        restored.restore(&saved, deadline, saved[0].at_unix_secs);
        assert!(restored.expired(deadline)[0].missed);

        let mut windows = NoticeWindows::default();
        let notice = deliver_alarm_notices(&mut Vec::new(), expired, true)
            .pop()
            .unwrap();
        let id = windows.queue_mut().push(notice, None);
        acknowledge_shown_alarms(&mut model, &windows);
        assert!(!model.has_unsaved());
        windows.queue_mut().first_shown(id, deadline);
        acknowledge_shown_alarms(&mut model, &windows);
        assert!(model.has_unsaved());
        saves.recv_blocking().unwrap().result.unwrap();
        let shown = NotepadStore::load(&path).value.alarms;
        assert!(shown[0].notified);
        assert_eq!(shown[0].at_unix_secs, saved[0].at_unix_secs);
        assert_eq!(shown[1], saved[1]);
    }

    #[gpui::test]
    fn rollback_correction_is_written_before_the_next_restart(cx: &mut gpui::TestAppContext) {
        let now = cx.background_executor().now();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let mut model = QolModel::default();
        model.clock.start(now, AlarmKind::Stopwatch, None).unwrap();
        model.clock.start(now, mins(5), None).unwrap();
        model.notes.alarms = model.clock.saved(now, 4_102_444_800);
        std::fs::write(&path, model.notes.to_file_bytes()).unwrap();
        let (queue, saves) = crate::ui::notepad::persistence_tests::save_queue();
        let model = QolModel::load(path.clone(), queue);
        assert!(model.has_unsaved());
        saves.recv_blocking().unwrap().result.unwrap();
        let saved = NotepadStore::load(&path).value.alarms;
        let start = saved
            .iter()
            .find(|a| a.kind == AlarmKind::Stopwatch)
            .unwrap()
            .at_unix_secs;
        assert_ne!(start, 4_102_444_800);
        let mut restored = AlarmClock::default();
        restored.restore(&saved, now, start + 60);
        assert_eq!(restored.active()[0].reading(now), Reading::Remaining(240));
        assert_eq!(restored.active()[1].reading(now), Reading::Elapsed(60));
    }

    #[gpui::test]
    fn background_expiration_survives_manual_restart(cx: &mut gpui::TestAppContext) {
        let now = cx.background_executor().now();
        let mut model = QolModel::default();
        model.clock.start(now, mins(2), None).unwrap();
        model.clock.start(now, mins(1), None).unwrap();
        let repeat = AlarmKind::Countdown {
            total_secs: 120,
            repeat: true,
        };
        model.clock.start(now, repeat, None).unwrap();
        let mut pending = Vec::new();
        let mut windows = NoticeWindows::default();
        let first = now + Duration::from_secs(60);
        let shown = deliver_alarm_notices(&mut pending, model.clock.expired(first), true)
            .pop()
            .unwrap();
        let id = windows.queue_mut().push(shown, None);
        windows.queue_mut().first_shown(id, first);
        let second = now + Duration::from_secs(120);
        let expired = model.clock.expired(second);
        assert!(deliver_alarm_notices(&mut pending, expired, false).is_empty());

        // 전경 복귀 전과, 복귀해 큐로 옮겼지만 아직 표시하지 못한 때 모두 재시작한다.
        let restart = second + Duration::from_secs(10);
        for foreground in [false, true] {
            for notice in deliver_alarm_notices(&mut pending, Vec::new(), foreground) {
                windows.queue_mut().push(notice, None);
            }
            model.notes.alarms = model.clock.saved(second, 1_120);
            acknowledge_shown_alarms(&mut model, &windows);

            let saved: NotepadStore = serde_json::from_slice(&model.notes.to_file_bytes()).unwrap();
            assert_eq!(saved.alarms[1].at_unix_secs, 1_120);
            let mut restored = AlarmClock::default();
            restored.restore(&saved.alarms, restart, 1_130);
            let notices = deliver_alarm_notices(&mut Vec::new(), restored.expired(restart), true);
            assert_eq!(notices.len(), 1);
            assert_eq!(notices[0].text, "2분 알람 완료 (재시작했을 때 이미 끝남)");

            assert!(restored.mark_shown(|id| alarm_notice_key(id) == notices[0].key));
            let mut again = AlarmClock::default();
            again.restore(&restored.saved(restart, 1_130), restart, 1_130);
            assert!(again.expired(restart).is_empty());
            assert_eq!(again.active()[2].kind, repeat);
            assert_eq!(again.active()[2].reading(restart), Reading::Remaining(110));
        }
    }

    #[test]
    fn alarm_expiring_while_detached_is_delivered_once_after_restart() {
        let now = Instant::now();
        let mut model = QolModel::default();
        model
            .update_alarms(now, |clock| clock.start(now, mins(1), None))
            .unwrap();
        let saved = model.notes.alarms.clone();
        let deadline = now + Duration::from_secs(60);
        assert!(poll_alarms(&mut model, deadline, true, false).is_empty());
        assert_eq!(model.notes.alarms, saved);

        // 자동 종료 후에는 저장된 알람만 복원한다.
        let restart = deadline + Duration::from_secs(300);
        let restart_unix = saved[0].at_unix_secs + 300;
        model.clock = AlarmClock::default();
        model
            .clock
            .restore(&model.notes.alarms, restart, restart_unix);
        let expired = poll_alarms(&mut model, restart, true, true);
        let notices = deliver_alarm_notices(&mut Vec::new(), expired, true);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].text, "1분 알람 완료 (재시작했을 때 이미 끝남)");

        let mut windows = NoticeWindows::default();
        let id = windows
            .queue_mut()
            .push(notices.into_iter().next().unwrap(), None);
        windows.queue_mut().first_shown(id, restart);
        acknowledge_shown_alarms(&mut model, &windows);
        let mut again = AlarmClock::default();
        again.restore(&model.notes.alarms, restart, restart_unix);
        assert!(again.expired(restart).is_empty());
    }

    #[test]
    fn alarm_already_ended_on_restore_says_so() {
        let now = Instant::now();
        let mut clock = AlarmClock::default();
        clock.start(now, mins(1), Some("플라스크".into())).unwrap();
        clock.start(now, mins(5), None).unwrap();
        let saved = clock.saved(now, 1_000);
        let mut restored = AlarmClock::default();
        restored.restore(&saved, now, 1_060);
        let notices = deliver_alarm_notices(&mut Vec::new(), restored.expired(now), true);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].text, "플라스크 완료 (재시작했을 때 이미 끝남)");
        let later = now + Duration::from_secs(240);
        let notices = deliver_alarm_notices(&mut Vec::new(), restored.expired(later), true);
        assert_eq!(notices[0].text, "5분 알람 완료");
    }
}
