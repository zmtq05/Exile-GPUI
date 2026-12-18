use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use exile_core::{
    datapack::Names,
    log::LogEvent,
    map_tracker::{LeagueMechanic, MapNote, MapTracker, replace_map_run_note},
};
use exile_platform::keys::last_input_age;
use gpui::{AsyncApp, WindowId};

use super::{Coordinator, overlays::overlay_open_failed};
use crate::{
    app::{MenuInput, saved_at, windows::Attached},
    copy::feature,
    save_queue::SaveQueue,
    session::{NoticeLevel, UiNotice},
    ui::{
        map_tracker::{MapNoteAction, MapTrackerEvent, MapTrackerWindow, session_summary},
        settings_window::SettingsSection,
    },
};

pub(super) fn enqueue_map_runs(
    tracker: &mut MapTracker,
    path: &Path,
    queue: &SaveQueue,
    enabled: bool,
) {
    if !enabled {
        return;
    }
    for csv in tracker.take_finished_csv() {
        queue.append_csv(path.to_owned(), csv);
    }
    for edit in tracker.take_note_edits() {
        queue.edit_csv(
            path.to_owned(),
            Box::new(move |text| replace_map_run_note(text, &edit)),
        );
    }
}

/// 클립보드 글은 보통 그 판의 드롭이라 태그가 없으면 한 판만 남긴다.
fn clipboard_note(text: &str) -> Option<MapNote> {
    MapNote::parse(text).map(|note| MapNote {
        runs_left: note.runs_left.or(Some(1)),
        ..note
    })
}

fn apply_note_action(tracker: &mut MapTracker, action: &MapNoteAction) -> bool {
    match action {
        MapNoteAction::Add(text) => MapNote::parse(text).is_some_and(|note| tracker.add_note(note)),
        MapNoteAction::Remove(text) => tracker.remove_note(text),
        MapNoteAction::EditRun {
            started_at,
            area_id,
            note,
        } => tracker.edit_run_note(started_at, area_id, note),
    }
}

pub(super) fn tracker_status(paused: bool, log_ok: bool) -> Option<&'static str> {
    if paused {
        Some("로그 멈춤 중입니다. 맵을 기록하려면 트레이에서 해제하세요")
    } else if !log_ok {
        Some("게임 로그를 읽지 못해 맵을 기록하지 않습니다")
    } else {
        None
    }
}

fn accepts_tracker_input(
    enabled: bool,
    current_id: Option<u64>,
    paused: bool,
    attachment_id: u64,
) -> bool {
    enabled && !paused && current_id == Some(attachment_id)
}

fn apply_tracker_log(
    tracker: &mut MapTracker,
    names: &Names,
    event: &LogEvent,
    observed_at: Instant,
    foreground: bool,
    input_age: Option<Duration>,
) -> bool {
    tracker.on_log(event, names, observed_at, foreground, input_age, || {
        saved_at(SystemTime::now())
    })
}

fn apply_queued_tracker_input(
    tracker: &mut MapTracker,
    names: &Names,
    current_id: Option<u64>,
    paused: &mut bool,
    input: &MenuInput,
) {
    match *input {
        MenuInput::Log {
            ref event,
            attachment_id,
            observed_at,
            foreground,
            input_age,
        } if accepts_tracker_input(true, current_id, *paused, attachment_id) => {
            apply_tracker_log(tracker, names, event, observed_at, foreground, input_age);
        }
        MenuInput::TrackerForeground {
            attachment_id,
            on,
            observed_at,
            input_age,
        } if accepts_tracker_input(true, current_id, *paused, attachment_id) => {
            tracker.sample(observed_at, on, input_age);
        }
        MenuInput::ToggleTrackerLogPause {
            observed_at,
            foreground,
            input_age,
        } => {
            toggle_tracker_log_pause(tracker, paused, observed_at, foreground, input_age);
        }
        _ => {}
    }
}

pub(super) fn finish_departing_tracker(
    tracker: &mut MapTracker,
    names: &Names,
    departing_id: Option<u64>,
    paused: &mut bool,
    pending: &mut Vec<MenuInput>,
    closed_at: Instant,
    input_age: Option<Duration>,
) {
    pending.retain(|input| {
        let observed_at = match *input {
            MenuInput::Log { observed_at, .. }
            | MenuInput::TrackerForeground { observed_at, .. }
            | MenuInput::ToggleTrackerLogPause { observed_at, .. } => observed_at,
            _ => return true,
        };
        let before_close = observed_at <= closed_at;
        if before_close {
            apply_queued_tracker_input(tracker, names, departing_id, paused, input);
        }
        match *input {
            MenuInput::TrackerForeground { attachment_id, .. } => {
                departing_id != Some(attachment_id)
            }
            MenuInput::ToggleTrackerLogPause { .. } => !before_close,
            _ => true,
        }
    });
    tracker.finish_active(closed_at, false, input_age);
}

fn toggle_tracker_log_pause(
    tracker: &mut MapTracker,
    paused: &mut bool,
    observed_at: Instant,
    foreground: bool,
    input_age: Option<Duration>,
) -> bool {
    *paused = !*paused;
    *paused && tracker.on_log_paused(observed_at, foreground, input_age)
}

fn tracker_event_allowed(
    epoch_matches: bool,
    window_matches: bool,
    event: MapTrackerEvent,
    foreground: impl FnOnce() -> bool,
) -> bool {
    epoch_matches && window_matches && (event == MapTrackerEvent::Close || foreground())
}

fn apply_tracker_action(
    tracker: &mut MapTracker,
    event: MapTrackerEvent,
    now: Instant,
    input_age: Option<Duration>,
) -> bool {
    match event {
        MapTrackerEvent::FinishCurrent(run_generation) => {
            tracker.finish_active_generation(run_generation, now, true, input_age)
        }
        MapTrackerEvent::ResetSession => {
            tracker.reset_session(now, true, input_age);
            true
        }
        MapTrackerEvent::ClearNotes => tracker.clear_notes(),
        MapTrackerEvent::Close
        | MapTrackerEvent::CopySession
        | MapTrackerEvent::EditNotes
        | MapTrackerEvent::AttachClipboardNote => false,
    }
}

fn portal_reminder_notice(mechanics: &[LeagueMechanic]) -> UiNotice {
    let labels = mechanics
        .iter()
        .map(|mechanic| mechanic.label())
        .collect::<Vec<_>>()
        .join(", ");
    UiNotice::new(
        "map-tracker-portal-reminder",
        format!("맵에서 {labels} 콘텐츠를 감지했습니다. 떠나기 전에 확인하세요"),
        NoticeLevel::Info,
    )
}

impl Coordinator {
    pub(super) fn toggle_map_tracker(&mut self, cx: &mut AsyncApp) {
        if !self.settings.map_tracker.enabled {
            return;
        }
        if self.overlays.map_tracker.is_open() {
            self.close_map_tracker(cx);
        } else {
            self.open_map_tracker(cx);
        }
    }

    /// 맵 안에서 게임 포털 키를 누르면 아직 남은 리그 콘텐츠를 알린다. 키는 게임에도 전달된다.
    pub(super) fn remind_portal(&mut self) {
        if !self.settings.map_tracker.enabled {
            return;
        }
        if let Some(mechanics) = self.map_tracker.portal_key_pressed() {
            self.windows
                .notices
                .push(portal_reminder_notice(&mechanics));
        }
    }

    pub(super) fn open_map_tracker(&mut self, cx: &mut AsyncApp) {
        if self.cancel_map_tracker_open_for_pause() {
            return;
        }
        if !self.settings.map_tracker.enabled {
            return;
        }
        let Some(current) = self.attached.as_ref().filter(|game| game.in_foreground()) else {
            return;
        };
        self.overlays.map_tracker.cancel_queued();
        let tx = self.menu_tx.clone();
        let generation = self.foreground_epoch.current();
        let log_ok = self
            .model
            .read_with(cx, |model, _| model.session.log_is_healthy());
        match MapTrackerWindow::open(
            cx,
            (self.settings.game, self.map_tracker.snapshot()),
            tracker_status(self.paused, log_ok),
            current.rect,
            current.scale,
            generation,
            move |window_id, event| {
                let _ = tx.try_send(MenuInput::MapTracker {
                    window_id,
                    generation,
                    event,
                });
            },
        ) {
            Ok(popup) => self.overlays.map_tracker.set_open(popup),
            Err(_) => {
                log::warn!("맵핑 트래커 창 열기 실패");
                self.windows
                    .notices
                    .push(overlay_open_failed(feature::MAP_TRACKER));
            }
        }
    }

    pub(super) fn close_map_tracker(&mut self, cx: &mut AsyncApp) {
        if let Some(popup) = self.overlays.map_tracker.take_open() {
            popup.close(cx);
        }
    }

    pub(super) fn sync_pending_map_tracker_open(&mut self, cx: &mut AsyncApp) {
        if !self.settings.map_tracker.enabled {
            return;
        }
        if self
            .overlays
            .map_tracker
            .take_queued(|| self.attached.as_ref().is_some_and(Attached::in_foreground))
        {
            self.open_map_tracker(cx);
        }
    }

    pub(super) fn map_tracker_foreground_lost(&mut self, cx: &mut AsyncApp) {
        if self.overlays.map_tracker.as_ref().is_some_and(|popup| {
            !self.foreground_epoch.accepts(popup.generation())
                || !self.attached.as_ref().is_some_and(Attached::in_foreground)
        }) {
            self.close_map_tracker(cx);
        }
    }

    pub(super) fn sync_map_tracker_view(&self, cx: &mut AsyncApp) {
        let snapshot = self.map_tracker.snapshot();
        if let Some((_, settings)) = self.settings_door.open.as_ref() {
            let _ = settings.handle().update(cx, |view, _, cx| {
                view.set_map_notes(
                    self.settings.map_tracker.enabled,
                    snapshot.notes.clone(),
                    snapshot.recent_runs.clone(),
                    cx,
                );
            });
        }
        if let Some(popup) = self.overlays.map_tracker.as_ref() {
            popup.sync_snapshot(cx, snapshot);
        }
    }

    pub(super) fn handle_map_note(&mut self, cx: &mut AsyncApp, action: &MapNoteAction) {
        if !self.settings.map_tracker.enabled {
            return;
        }
        if apply_note_action(&mut self.map_tracker, action) {
            self.flush_map_runs();
            self.sync_map_tracker_view(cx);
        } else if matches!(action, MapNoteAction::EditRun { .. }) {
            self.windows.notices.push(UiNotice::new(
                "map-tracker-run-note",
                "고칠 기록을 하나로 찾지 못해 메모를 바꾸지 않았습니다. 같은 시각에 시작한 기록이 여럿일 수 있습니다",
                NoticeLevel::Info,
            ));
        }
    }

    /// Holds finished rows until the saved history is read, so no row is counted twice.
    pub(super) fn flush_map_runs(&mut self) {
        if let Some(queue) = self.queue.borrow().as_ref() {
            enqueue_map_runs(
                &mut self.map_tracker,
                &self.map_runs_file,
                queue,
                self.settings.map_tracker.enabled && self.map_history_rx.is_none(),
            );
        }
    }

    pub(super) fn handle_map_tracker_log(
        &mut self,
        cx: &mut AsyncApp,
        event: &LogEvent,
        attachment_id: u64,
        observed_at: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) {
        if !accepts_tracker_input(
            self.settings.map_tracker.enabled,
            self.attached.as_ref().map(|a| a.attachment_id),
            self.paused,
            attachment_id,
        ) {
            return;
        }
        let pack = self
            .model
            .read_with(cx, |model, _| Arc::clone(model.session.pack()));
        let changed = apply_tracker_log(
            &mut self.map_tracker,
            &pack.names,
            event,
            observed_at,
            foreground,
            input_age,
        );
        self.flush_map_runs();
        if changed {
            self.sync_map_tracker_view(cx);
        }
    }

    pub(super) fn sample_map_tracker_at(
        &mut self,
        cx: &mut AsyncApp,
        attachment_id: u64,
        observed_at: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) {
        if accepts_tracker_input(
            self.settings.map_tracker.enabled,
            self.attached.as_ref().map(|a| a.attachment_id),
            self.paused,
            attachment_id,
        ) && self.map_tracker.sample(observed_at, foreground, input_age)
        {
            self.sync_map_tracker_view(cx);
        }
    }

    pub(super) fn toggle_tracker_log_pause(
        &mut self,
        cx: &mut AsyncApp,
        observed_at: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) {
        if !self.settings.map_tracker.enabled {
            self.paused = !self.paused;
        } else if toggle_tracker_log_pause(
            &mut self.map_tracker,
            &mut self.paused,
            observed_at,
            foreground,
            input_age,
        ) {
            self.sync_map_tracker_view(cx);
        }
        self.sync_log_pause(cx, observed_at, input_age);
    }

    pub(super) fn handle_map_tracker_event(
        &mut self,
        cx: &mut AsyncApp,
        window_id: WindowId,
        generation: u64,
        event: MapTrackerEvent,
    ) {
        if !self.settings.map_tracker.enabled
            || !tracker_event_allowed(
                self.foreground_epoch.accepts(generation),
                self.overlays
                    .map_tracker
                    .as_ref()
                    .is_some_and(|popup| popup.id() == window_id),
                event,
                || self.attached.as_ref().is_some_and(Attached::in_foreground),
            )
        {
            return;
        }
        if event == MapTrackerEvent::Close {
            self.close_map_tracker(cx);
        } else if event == MapTrackerEvent::CopySession {
            self.worker.write(
                session_summary(&self.map_tracker.snapshot().stats),
                "세션 요약을",
            );
        } else if event == MapTrackerEvent::EditNotes {
            let game = self.attached.as_ref().map(|current| current.game.hwnd);
            self.open_settings(cx, SettingsSection::MapTracker, game);
            if let Some((_, settings)) = self.settings_door.open.as_ref() {
                let _ = settings
                    .handle()
                    .update(cx, |view, window, cx| view.show_map_notes(window, cx));
            }
        } else if event == MapTrackerEvent::AttachClipboardNote {
            let message = match exile_platform::clipboard::try_read_text() {
                Ok((_, Some(text))) => match clipboard_note(&text) {
                    Some(note) => {
                        if self.map_tracker.add_note(note) {
                            self.sync_map_tracker_view(cx);
                            return;
                        }
                        "메모가 가득 찼거나 이미 있습니다. 메모 입력에서 정리하세요"
                    }
                    None => "클립보드에 메모로 사용할 텍스트가 없습니다",
                },
                Ok(_) => "클립보드에 메모로 사용할 텍스트가 없습니다",
                Err(_) => "클립보드 텍스트를 읽지 못했습니다",
            };
            self.windows.notices.push(UiNotice::new(
                "map-tracker-clipboard-note",
                message,
                NoticeLevel::Info,
            ));
        } else if apply_tracker_action(
            &mut self.map_tracker,
            event,
            Instant::now(),
            last_input_age(),
        ) {
            self.flush_map_runs();
            self.sync_map_tracker_view(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn recording_warning_prefers_manual_pause_and_clears_when_healthy() {
        use super::tracker_status;

        let paused = Some("로그 멈춤 중입니다. 맵을 기록하려면 트레이에서 해제하세요");
        assert_eq!(tracker_status(true, true), paused);
        assert_eq!(tracker_status(true, false), paused);
        assert_eq!(
            tracker_status(false, false),
            Some("게임 로그를 읽지 못해 맵을 기록하지 않습니다")
        );
        assert_eq!(tracker_status(false, true), None);
    }
    use exile_core::map_tracker::MAP_RUNS_CSV_HEADER;

    use super::*;

    #[test]
    fn detached_tracker_replays_final_death_and_leaves_logs_for_session_in_order() {
        let names = Names::default();
        let mut tracker = MapTracker::new();
        let now = Instant::now();
        let at = |secs| now + Duration::from_secs(secs);
        let area = |attachment_id, observed_at, id: &str| MenuInput::Log {
            event: LogEvent::AreaGenerated {
                level: 80,
                area: id.into(),
                seed: None,
            },
            attachment_id,
            observed_at,
            foreground: true,
            input_age: Some(Duration::ZERO),
        };
        let mut pending = vec![
            MenuInput::StartPatch(None),
            area(1, now, "MapSyntheticDetached"),
            MenuInput::TrackerForeground {
                attachment_id: 1,
                on: false,
                observed_at: at(2),
                input_age: None,
            },
            MenuInput::Log {
                event: LogEvent::PlayerDeath,
                attachment_id: 1,
                observed_at: at(3),
                foreground: false,
                input_age: None,
            },
            MenuInput::TrackerForeground {
                attachment_id: 2,
                on: true,
                observed_at: at(4),
                input_age: None,
            },
        ];
        let mut paused = false;
        finish_departing_tracker(
            &mut tracker,
            &names,
            Some(1),
            &mut paused,
            &mut pending,
            at(4),
            None,
        );
        assert!(matches!(
            pending.as_slice(),
            [
                MenuInput::StartPatch(None),
                MenuInput::Log {
                    event: LogEvent::AreaGenerated { .. },
                    attachment_id: 1,
                    ..
                },
                MenuInput::Log {
                    event: LogEvent::PlayerDeath,
                    attachment_id: 1,
                    ..
                },
                MenuInput::TrackerForeground {
                    attachment_id: 2,
                    ..
                },
            ]
        ));
        let csv = tracker.take_finished_csv();
        assert_eq!(csv.len(), 1);
        assert!(
            csv[0]
                .row
                .ends_with("\"MapSyntheticDetached\",80,2,1,1,\"\",\"\"\n")
        );

        for input in &pending {
            apply_queued_tracker_input(&mut tracker, &names, None, &mut paused, input);
        }
        assert!(!tracker.finish_active(at(5), false, None));
        assert!(tracker.take_finished_csv().is_empty());

        apply_queued_tracker_input(
            &mut tracker,
            &names,
            Some(2),
            &mut paused,
            &area(2, at(6), "MapSyntheticNew"),
        );
        let current = tracker.snapshot();
        for input in &pending[..3] {
            apply_queued_tracker_input(&mut tracker, &names, Some(2), &mut paused, input);
        }
        assert_eq!(tracker.snapshot(), current);
        assert!(tracker.take_finished_csv().is_empty());
    }

    #[test]
    fn quit_and_detach_record_only_the_time_and_events_through_the_cutoff() {
        let start = Instant::now();
        let cutoff = start + Duration::from_secs(5);
        let joined_at = start + Duration::from_secs(15);
        let names = Names::default();
        let log = |event, observed_at| MenuInput::Log {
            event,
            attachment_id: 1,
            observed_at,
            foreground: true,
            input_age: Some(Duration::ZERO),
        };

        for quitting in [true, false] {
            let mut tracker = MapTracker::new();
            let mut paused = false;
            apply_queued_tracker_input(
                &mut tracker,
                &names,
                Some(1),
                &mut paused,
                &log(
                    LogEvent::AreaGenerated {
                        level: 80,
                        area: "MapSyntheticDeparture".into(),
                        seed: None,
                    },
                    start,
                ),
            );
            let mut pending = vec![
                MenuInput::TrackerForeground {
                    attachment_id: 1,
                    on: true,
                    observed_at: start + Duration::from_secs(4),
                    input_age: Some(Duration::ZERO),
                },
                log(LogEvent::PlayerDeath, cutoff),
                MenuInput::TrackerForeground {
                    attachment_id: 1,
                    on: false,
                    observed_at: joined_at,
                    input_age: Some(Duration::from_secs(4)),
                },
                log(LogEvent::PlayerDeath, joined_at),
            ];
            finish_departing_tracker(
                &mut tracker,
                &names,
                Some(1),
                &mut paused,
                &mut pending,
                cutoff,
                Some(Duration::ZERO),
            );
            if !quitting {
                for input in &pending {
                    apply_queued_tracker_input(&mut tracker, &names, None, &mut paused, input);
                }
            }
            let snapshot = tracker.snapshot();
            assert!(snapshot.current.is_none());
            assert_eq!(snapshot.stats.completed_runs, 1);
            assert_eq!(snapshot.stats.total_secs, 5);
            assert_eq!(snapshot.stats.total_deaths, 1);
            let csv = tracker.take_finished_csv();
            assert_eq!(csv.len(), 1);
            assert!(
                csv[0]
                    .row
                    .ends_with("\"MapSyntheticDeparture\",80,5,1,1,\"\",\"\"\n")
            );
        }
    }

    #[test]
    fn queued_pause_keeps_the_map_before_it_and_ignores_maps_until_resume() {
        let mut tracker = MapTracker::new();
        let names = Names::default();
        let mut paused = false;
        let now = Instant::now();
        let at = |secs| now + Duration::from_secs(secs);
        let log = |secs, area: &str| MenuInput::Log {
            event: LogEvent::AreaGenerated {
                area: area.into(),
                level: 80,
                seed: None,
            },
            attachment_id: 1,
            observed_at: at(secs),
            foreground: true,
            input_age: Some(Duration::ZERO),
        };
        let toggle = |secs| MenuInput::ToggleTrackerLogPause {
            observed_at: at(secs),
            foreground: true,
            input_age: Some(Duration::ZERO),
        };
        apply_queued_tracker_input(
            &mut tracker,
            &names,
            Some(1),
            &mut paused,
            &log(0, "MapSyntheticA"),
        );
        let mut pending = vec![log(2, "MapSyntheticB"), toggle(3), log(4, "MapSyntheticC")];
        finish_departing_tracker(
            &mut tracker,
            &names,
            Some(1),
            &mut paused,
            &mut pending,
            at(4),
            Some(Duration::ZERO),
        );
        assert!(matches!(
            pending.as_slice(),
            [MenuInput::Log { .. }, MenuInput::Log { .. }]
        ));
        assert!(paused);
        let snapshot = tracker.snapshot();
        assert!(snapshot.current.is_none());
        assert_eq!(snapshot.stats.completed_runs, 2);

        assert!(!accepts_tracker_input(false, Some(1), false, 1));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let (done, done_rx) = async_channel::unbounded();
        let queue = SaveQueue::start(done);
        enqueue_map_runs(&mut tracker, &path, &queue, false);
        assert!(done_rx.is_empty());
        assert!(!path.exists());
        enqueue_map_runs(&mut tracker, &path, &queue, true);
        enqueue_map_runs(&mut tracker, &path, &queue, true);
        queue.shutdown();
        assert_eq!(done_rx.try_recv().unwrap().result, Ok(()));
        while let Ok(done) = done_rx.try_recv() {
            assert_eq!(done.result, Ok(()));
        }
        let csv = std::fs::read_to_string(path).unwrap();
        assert_eq!(csv.lines().count(), 3);
        assert!(csv.contains("\"MapSyntheticA\",\"MapSyntheticA\",80,2,0,1,\"\",\"\"\n"));
        assert!(csv.ends_with("\"MapSyntheticB\",\"MapSyntheticB\",80,1,0,1,\"\",\"\"\n"));

        for input in [toggle(5), log(6, "MapSyntheticD")] {
            apply_queued_tracker_input(&mut tracker, &names, Some(1), &mut paused, &input);
        }
        assert!(!paused);
        let current = tracker.snapshot().current.unwrap();
        assert_eq!(current.area_id, "MapSyntheticD");
        assert!(current.active);
    }

    #[test]
    fn tracker_actions_require_live_foreground_but_close_does_not() {
        for event in [
            MapTrackerEvent::FinishCurrent(1),
            MapTrackerEvent::ResetSession,
            MapTrackerEvent::CopySession,
            MapTrackerEvent::AttachClipboardNote,
            MapTrackerEvent::ClearNotes,
            MapTrackerEvent::EditNotes,
        ] {
            assert!(!tracker_event_allowed(true, true, event, || false));
            assert!(tracker_event_allowed(true, true, event, || true));
            assert!(!tracker_event_allowed(true, false, event, || true));
            assert!(!tracker_event_allowed(false, true, event, || true));
        }
        let close = MapTrackerEvent::Close;
        assert!(tracker_event_allowed(true, true, close, || false));
        assert!(!tracker_event_allowed(true, false, close, || false));
        assert!(!tracker_event_allowed(false, true, close, || false));
    }

    #[test]
    fn pending_tray_open_reconciles_with_live_foreground_without_an_edge() {
        use super::super::overlays::{OverlaySlot, OverlayToggle};

        let mut slot = OverlaySlot::<()>::default();
        assert_eq!(
            slot.request_tray_toggle(|| Some(false)),
            OverlayToggle::None
        );
        assert!(slot.take_queued(|| true));
        assert!(!slot.take_queued(|| panic!("request already consumed")));
    }

    #[test]
    fn rows_held_while_history_loads_are_counted_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        std::fs::write(&path, "stamp,MapSyntheticSaved,Saved,80,30,1,1\n").unwrap();
        let (done_tx, done_rx) = async_channel::unbounded();
        let queue = SaveQueue::start(done_tx);
        let names = Names::default();
        let now = Instant::now();
        let mut tracker = MapTracker::new();
        for area in ["MapSyntheticLive", "MapSyntheticNext"] {
            apply_tracker_log(
                &mut tracker,
                &names,
                &LogEvent::AreaGenerated {
                    level: 80,
                    area: area.into(),
                    seed: None,
                },
                now,
                true,
                Some(Duration::ZERO),
            );
        }
        enqueue_map_runs(&mut tracker, &path, &queue, false);

        let (_, saved) = super::super::read_map_runs_tail(&path, 1024).unwrap();
        assert!(tracker.seed_history_stats(saved));
        enqueue_map_runs(&mut tracker, &path, &queue, true);
        queue.shutdown();
        assert_eq!(done_rx.try_recv().unwrap().result, Ok(()));

        let history = tracker.snapshot().history;
        assert_eq!(history.total().runs, 2);
        let (_, reread) = super::super::read_map_runs_tail(&path, 1024).unwrap();
        assert_eq!(reread, history);
    }

    #[test]
    fn finishing_the_current_map_flushes_csv_without_waiting_for_another_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let (done_tx, done_rx) = async_channel::unbounded();
        let queue = SaveQueue::start(done_tx);
        let mut tracker = MapTracker::new();
        let now = Instant::now();
        tracker.on_log(
            &LogEvent::AreaGenerated {
                level: 80,
                area: "MapSyntheticFinish".into(),
                seed: None,
            },
            &Names::default(),
            now,
            true,
            Some(Duration::ZERO),
            || "2026-01-01T00:00:00Z".to_owned(),
        );

        let generation = tracker.snapshot().current.unwrap().generation;
        assert!(apply_tracker_action(
            &mut tracker,
            MapTrackerEvent::FinishCurrent(generation),
            now,
            Some(Duration::ZERO),
        ));
        enqueue_map_runs(&mut tracker, &path, &queue, true);
        assert!(tracker.snapshot().current.is_none());
        assert_eq!(tracker.snapshot().stats.completed_runs, 1);
        assert!(tracker.take_finished_csv().is_empty());
        queue.shutdown();

        let done = done_rx.try_recv().unwrap();
        assert_eq!(done.path, path);
        assert_eq!(done.result, Ok(()));
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            format!(
                "\u{FEFF}{MAP_RUNS_CSV_HEADER}\"2026-01-01T00:00:00Z\",\"MapSyntheticFinish\",\"MapSyntheticFinish\",80,0,0,1,\"\",\"\"\n"
            )
        );
    }

    #[test]
    fn queued_finish_for_previous_map_does_not_finish_the_next_map() {
        let mut tracker = MapTracker::new();
        let names = Names::default();
        let now = Instant::now();
        let start_map = |tracker: &mut MapTracker, area: &str| {
            apply_tracker_log(
                tracker,
                &names,
                &LogEvent::AreaGenerated {
                    level: 80,
                    area: area.into(),
                    seed: None,
                },
                now,
                true,
                Some(Duration::ZERO),
            )
        };
        assert!(start_map(&mut tracker, "MapSyntheticFirst"));
        let generation = tracker.snapshot().current.unwrap().generation;
        assert_eq!(generation, 1);
        let queued = MapTrackerEvent::FinishCurrent(generation);

        assert!(start_map(&mut tracker, "MapSyntheticSecond"));
        let current = tracker.snapshot().current.unwrap();
        assert_eq!(current.area_id, "MapSyntheticSecond");
        assert_eq!(current.generation, 2);
        assert!(current.active);

        assert!(!apply_tracker_action(
            &mut tracker,
            queued,
            now + Duration::from_secs(1),
            Some(Duration::ZERO),
        ));
        let snapshot = tracker.snapshot();
        assert_eq!(snapshot.current, Some(current));
        assert_eq!(snapshot.stats.completed_runs, 1);
        let csv = tracker.take_finished_csv();
        assert_eq!(csv.len(), 1);
        assert!(
            csv[0]
                .row
                .ends_with("\"MapSyntheticFirst\",\"MapSyntheticFirst\",80,0,0,1,\"\",\"\"\n")
        );
    }

    #[test]
    fn map_runs_flush_in_order_and_only_once_on_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        let (done_tx, done_rx) = async_channel::unbounded();
        let queue = SaveQueue::start(done_tx);
        let mut tracker = MapTracker::new();
        let now = Instant::now();
        let names = Names::default();

        for area in ["MapSyntheticFirst", "MapSyntheticSecond"] {
            tracker.on_log(
                &LogEvent::AreaGenerated {
                    level: 80,
                    area: area.into(),
                    seed: None,
                },
                &names,
                now,
                false,
                None,
                || "2026-01-01T00:00:00Z".to_owned(),
            );
        }
        tracker.finish_active(now, false, None);
        enqueue_map_runs(&mut tracker, &path, &queue, true);
        enqueue_map_runs(&mut tracker, &path, &queue, true);
        queue.shutdown();

        let done = done_rx.try_recv().unwrap();
        assert_eq!(done.path, path);
        assert_eq!(done.result, Ok(()));
        while let Ok(done) = done_rx.try_recv() {
            assert_eq!(done.path, path);
            assert_eq!(done.result, Ok(()));
        }
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            format!(
                "\u{FEFF}{MAP_RUNS_CSV_HEADER}\"2026-01-01T00:00:00Z\",\"MapSyntheticFirst\",\"MapSyntheticFirst\",80,0,0,1,\"\",\"\"\n\"2026-01-01T00:00:00Z\",\"MapSyntheticSecond\",\"MapSyntheticSecond\",80,0,0,1,\"\",\"\"\n"
            )
        );
    }
}
