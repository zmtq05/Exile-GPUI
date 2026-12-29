use std::{
    path::Path,
    time::{Duration, Instant, SystemTime},
};

use exile_core::{
    datapack::Names,
    log::LogEvent,
    map_tracker::{LeagueMechanic, MapNote, MapTracker, run_stamp},
    settings::MapTrackerSettings,
};
use exile_platform::{clipboard, hook::tick_ms, keys::last_input_age, log_reader::LogStatus};
use futures::FutureExt as _;
use gpui::{AsyncApp, WindowId};

use super::{
    Coordinator, LOG_TARGET, LogCutoff, MapTracking, load_map_history,
    overlays::overlay_open_failed,
};
use crate::{
    app::{
        Inbox, MenuInput, OverlayInput, RuntimeAppState, TrackingInput,
        pumps::apply_sampled_log_event, windows::Attached,
    },
    copy::{feature, notice},
    save_queue::SaveQueue,
    session::{NoticeLevel, Session, UiNotice},
    ui::{
        map_tracker::{
            LOG_PAUSED, LOG_STALE, LOG_UNREADABLE, MapDisplay, MapNoteAction, MapTrackerEvent,
            MapTrackerView, MapTrackerWindow, session_summary,
        },
        settings_window::{SettingsEvent, SettingsSection},
        toast::NoticeWindows,
    },
};

pub(super) fn enqueue_map_runs(
    tracker: &mut MapTracker,
    path: &Path,
    queue: &SaveQueue,
    history_read: bool,
) {
    if history_read {
        queue.save_map_runs(path, tracker.take_run_changes());
    }
}

/// 지난 실행에서 남긴 메모와 남은 판 수를 이어받는다.
pub(super) fn restored_tracker(state: &RuntimeAppState) -> MapTracker {
    let mut tracker = MapTracker::for_game(state.game);
    tracker.restore_notes(&state.saved.value.map_notes);
    tracker
}

fn clipboard_note(
    busy: bool,
    expected: u32,
    read: impl FnOnce() -> Result<(u32, Option<String>), clipboard::ClipboardError>,
) -> Result<Option<MapNote>, &'static str> {
    if busy || expected == 0 {
        return Err(notice::RETRY_CLIPBOARD_NOTE);
    }
    let (sequence, text) = read().map_err(|_| notice::CLIPBOARD_READ_FAILED)?;
    if sequence != expected {
        return Err(notice::RETRY_CLIPBOARD_NOTE);
    }
    // 보통 그 판의 드롭이라 태그가 없으면 한 판만 남긴다.
    Ok(text
        .as_deref()
        .and_then(MapNote::parse)
        .map(|note| MapNote {
            runs_left: note.runs_left.or(Some(1)),
            ..note
        }))
}

fn apply_note_action(tracker: &mut MapTracker, action: &MapNoteAction) -> bool {
    match action {
        MapNoteAction::Add(text) => MapNote::parse(text)
            .is_some_and(|note| tracker.insert_note(tracker.notes().len(), note)),
        MapNoteAction::Remove(text) => tracker.remove_note(text),
        MapNoteAction::Restore { index, note } => tracker.insert_note(*index, note.clone()),
        MapNoteAction::EditRun {
            started_at,
            area_id,
            note,
        } => tracker.edit_run_note(started_at, area_id, note),
    }
}

pub(super) fn tracker_status(session: &Session) -> Option<&'static str> {
    if session.log_paused() {
        return Some(LOG_PAUSED);
    }
    match session.log_status() {
        LogStatus::Healthy => None,
        LogStatus::Stale { .. } => Some(LOG_STALE),
        LogStatus::Unreadable { .. } => Some(LOG_UNREADABLE),
    }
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
        run_stamp(SystemTime::now())
    })
}

fn apply_tracker_input(
    tracker: Option<&mut MapTracker>,
    session: &mut Session,
    current_id: Option<u64>,
    input: &TrackingInput,
) -> bool {
    match *input {
        TrackingInput::TogglePause {
            observed_at,
            foreground,
            input_age,
        } => {
            session.toggle_log_pause(observed_at, input_age);
            session.log_paused()
                && tracker.is_some_and(|t| t.on_log_paused(observed_at, foreground, input_age))
        }
        TrackingInput::Log {
            ref event,
            attachment_id,
            observed_at,
            foreground,
            input_age,
        } => {
            // 파티원의 사망도 같은 문구로 나온다.
            let mine = match event {
                LogEvent::PlayerDeath { character } => session.owns_character(character),
                LogEvent::AreaGenerated { .. }
                | LogEvent::AreaEntered { .. }
                | LogEvent::LoginServerConnected
                | LogEvent::LevelUp { .. }
                | LogEvent::PermanentReward { .. }
                | LogEvent::NpcDialogue { .. }
                | LogEvent::WebRoot { .. }
                | LogEvent::HideoutSpawned
                | LogEvent::InfamousMercenary
                | LogEvent::GraftbloodWarning => true,
            };
            mine && !session.log_paused()
                && current_id == Some(attachment_id)
                && tracker.is_some_and(|t| {
                    apply_tracker_log(
                        t,
                        &session.pack().names,
                        event,
                        observed_at,
                        foreground,
                        input_age,
                    )
                })
        }
        TrackingInput::Foreground {
            attachment_id,
            on,
            observed_at,
            input_age,
            ..
        } => {
            !session.log_paused()
                && current_id == Some(attachment_id)
                && tracker.is_some_and(|t| t.sample(observed_at, on, input_age))
        }
        TrackingInput::StartPatch(_) | TrackingInput::LogStatus { .. } => false,
    }
}

impl LogCutoff {
    /// 창을 닫는 중에도 로그 펌프가 남은 줄을 보낼 수 있다. 세션에는 반영하되 종료 이후의 시간과 사망은 세지 않는다.
    pub(in crate::app) fn replay(
        &self,
        session: &mut Session,
        mut tracker: Option<&mut MapTracker>,
        departing: Option<u64>,
        inbox: &mut Inbox,
    ) {
        inbox.retain_commands(|event| {
            if let MenuInput::Settings(_, SettingsEvent::MapNote(action)) = event
                && let Some(tracker) = tracker.as_deref_mut()
            {
                apply_note_action(tracker, action);
                return false;
            }
            let MenuInput::Tracking(input) = event else {
                return true;
            };
            let in_time = match *input {
                TrackingInput::Log { observed_at, .. }
                | TrackingInput::Foreground { observed_at, .. }
                | TrackingInput::TogglePause { observed_at, .. } => observed_at <= self.closed_at,
                TrackingInput::StartPatch(_) | TrackingInput::LogStatus { .. } => true,
            };
            if in_time {
                apply_tracker_input(tracker.as_deref_mut(), session, departing, input);
            }
            match *input {
                TrackingInput::Log {
                    ref event,
                    attachment_id,
                    observed_at,
                    foreground,
                    input_age,
                } => {
                    if !in_time && matches!(event, LogEvent::AreaGenerated { .. }) {
                        session.sample_campaign_timer(self.closed_at, false, self.input_age);
                    }
                    let sample = (in_time && departing == Some(attachment_id)).then_some((
                        observed_at,
                        foreground,
                        input_age,
                    ));
                    apply_sampled_log_event(session, event, tick_ms(), None, sample);
                }
                TrackingInput::Foreground {
                    attachment_id,
                    observed_at,
                    on,
                    input_age,
                    ..
                } => {
                    if departing != Some(attachment_id) {
                        return true;
                    }
                    if in_time {
                        session.sample_campaign_timer(observed_at, on, input_age);
                    }
                }
                TrackingInput::TogglePause { .. } => return !in_time,
                TrackingInput::LogStatus {
                    attachment_id,
                    ref status,
                } => {
                    if departing == Some(attachment_id) {
                        session.apply_log_status(status.clone());
                    }
                }
                TrackingInput::StartPatch(ref patch) => session.apply_start_patch(patch.as_deref()),
            }
            false
        });
        session.sample_campaign_timer(self.closed_at, false, self.input_age);
    }
}

fn tracker_event_allowed(
    epoch_matches: bool,
    window_matches: bool,
    event: &MapTrackerEvent,
    foreground: impl FnOnce() -> bool,
) -> bool {
    epoch_matches && window_matches && (*event == MapTrackerEvent::Close || foreground())
}

fn apply_tracker_action(
    tracker: &mut MapTracker,
    event: &MapTrackerEvent,
    now: Instant,
    input_age: Option<Duration>,
) -> bool {
    match event {
        MapTrackerEvent::FinishCurrent(run_generation) => {
            tracker.finish_active_generation(*run_generation, now, true, input_age)
        }
        MapTrackerEvent::ResetSession => {
            tracker.reset_session(now, true, input_age);
            true
        }
        MapTrackerEvent::ClearNotes { revision, notes } => {
            tracker.clear_notes_if_unchanged(*revision, notes)
        }
        MapTrackerEvent::RestoreNotes(notes) => {
            // 그사이 새로 적은 메모가 있으면 섞지 않는다.
            let restores = tracker.notes().is_empty();
            if restores {
                tracker.restore_notes(notes);
            }
            restores
        }
        MapTrackerEvent::Close
        | MapTrackerEvent::CopySession(_)
        | MapTrackerEvent::EditNotes
        | MapTrackerEvent::AttachClipboardNote { .. } => false,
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

const HISTORY_NOTICE: &str = "map-history-unread";

fn history_unread_notice() -> UiNotice {
    UiNotice::new(
        HISTORY_NOTICE,
        "이전 맵 기록을 읽지 못해 앱을 실행한 뒤의 기록만 표시합니다. 파일 접근 권한을 확인한 뒤 앱을 재시작하세요",
        NoticeLevel::Info,
    )
}

impl MapTracking {
    /// 맵 기록 읽기가 끝났으면 결과를 반영하고 true를 돌려준다.
    pub(super) fn poll_history(
        &mut self,
        cx: &mut AsyncApp,
        enabled: bool,
        notices: &mut NoticeWindows,
    ) -> bool {
        let Some(result) = self.history.as_mut().and_then(|task| task.now_or_never()) else {
            return false;
        };
        self.history = None;
        match result {
            Ok((runs, stats)) => {
                notices.remove(HISTORY_NOTICE);
                if self.tracker.seed_history(runs, stats) {
                    cx.update(|cx| self.publish(cx, enabled));
                }
            }
            Err(error) => {
                log::warn!(target: LOG_TARGET, "맵 기록을 읽지 못했습니다: {error}");
                if enabled {
                    notices.push(history_unread_notice());
                }
            }
        }
        true
    }

    /// 새 로그는 끝부터 읽어 그사이 옮긴 지역을 모른다. 다음 지역 줄이 나올 때까지 시간과 사망을 세지 않는다.
    pub(super) fn suspend_for_new_log(
        &mut self,
        cx: &mut gpui::App,
        enabled: bool,
        cutoff: &LogCutoff,
    ) {
        if self
            .tracker
            .on_log_paused(cutoff.closed_at, false, cutoff.input_age)
        {
            self.publish(cx, enabled);
        }
    }

    pub(super) fn publish(&self, cx: &mut gpui::App, enabled: bool) {
        cx.set_global(MapDisplay {
            enabled,
            notes_writable: self.notes_writable,
            snapshot: self.tracker.snapshot().into(),
        });
    }

    pub(super) fn configure(&mut self, settings: &MapTrackerSettings) {
        self.tracker.set_track_side_areas(settings.track_side_areas);
        self.tracker.set_untracked_mechanics(
            settings
                .untracked_mechanics
                .iter()
                .filter_map(|id| LeagueMechanic::from_id(id))
                .collect(),
        );
    }
}

impl Coordinator {
    pub(super) fn apply_map_tracker_settings(
        &mut self,
        cx: &mut AsyncApp,
        previous: &MapTrackerSettings,
    ) {
        if self.settings.map_tracker == *previous {
            return;
        }
        self.apply_map_tracker_switch(cx, previous.enabled);
        self.map.configure(&self.settings.map_tracker);
        if self.cancel_map_tracker_open_for_pause(cx) {
            self.close_map_tracker(cx);
        }
        cx.update(|cx| self.map.publish(cx, self.settings.map_tracker.enabled));
    }

    /// 맵 트래커를 끄면 진행 중인 판만 버린다. 끝난 판과 기록 목록은 남아 다시 켜면 이어서 보인다.
    /// 저장한 기록을 아직 못 읽었으면 켤 때 읽는다. 시작 때 읽기에 실패한 뒤 끝낸 판이 있으면
    /// 그 판이 파일에도 있어 두 번 세므로 읽지 않고 알린다.
    fn apply_map_tracker_switch(&mut self, cx: &mut AsyncApp, was_enabled: bool) {
        if self.settings.map_tracker.enabled == was_enabled {
            return;
        }
        if !self.settings.map_tracker.enabled {
            self.map.tracker.discard_active();
            self.flush_map_tracker(cx);
            self.overlays.map_tracker.cancel_queued();
            self.close_map_tracker(cx);
            return;
        }
        if self.map.history.is_some() || self.map.tracker.history_seeded() {
            return;
        }
        if self.map.tracker.can_seed_history() {
            self.map.history = Some(load_map_history(
                cx.background_executor(),
                self.map.runs_file.clone(),
            ));
        } else {
            self.windows.notices.push(history_unread_notice());
        }
    }

    pub(super) async fn toggle_map_tracker(&mut self, cx: &mut AsyncApp) {
        if !self.settings.map_tracker.enabled {
            return;
        }
        if self.overlays.map_tracker.is_open() {
            self.close_map_tracker(cx);
        } else if self.cancel_map_tracker_open_for_pause(cx) {
            self.windows.notices.push(UiNotice::new(
                "map-tracker-paused",
                "맵을 기록하려면 트레이 메뉴에서 ‘로그 멈춤’을 해제하세요",
                NoticeLevel::Info,
            ));
        } else {
            self.open_map_tracker(cx).await;
        }
    }

    /// 맵 안에서 게임 포털 키를 누르면 아직 남은 리그 콘텐츠를 알린다. 키는 게임에도 전달된다.
    pub(super) fn remind_portal(&mut self) {
        if !self.settings.map_tracker.enabled {
            return;
        }
        if let Some(mechanics) = self.map.tracker.portal_key_pressed() {
            self.windows
                .notices
                .push(portal_reminder_notice(&mechanics));
        }
    }

    pub(super) async fn open_map_tracker(&mut self, cx: &mut AsyncApp) {
        if self.cancel_map_tracker_open_for_pause(cx) {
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
        let status = self
            .model
            .read_with(cx, |model, _| tracker_status(&model.session));
        let snapshot = cx.update(|cx| {
            self.map.publish(cx, true);
            cx.global::<MapDisplay>().snapshot.clone()
        });
        let model = self.model.downgrade();
        let pid = current.game.pid;
        match MapTrackerWindow::open(
            cx,
            MapTrackerView::new(snapshot)
                .of_game(self.settings.game, status)
                .with_game_in_front(move |cx| {
                    model
                        .read_with(cx, |model, _| model.debug.game_foreground)
                        .unwrap_or(false)
                        && exile_platform::game::foreground_pid() == Some(pid)
                }),
            current.rect,
            current.scale,
            generation,
            move |window_id, event| {
                let _ = tx.try_send(MenuInput::Overlay(OverlayInput::MapTracker(
                    window_id, generation, event,
                )));
            },
        )
        .await
        {
            Ok(popup) => self.overlays.map_tracker.set_open(popup),
            Err(_) => {
                log::warn!("맵 기록 창 열기 실패");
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

    pub(super) async fn sync_pending_map_tracker_open(&mut self, cx: &mut AsyncApp) {
        if !self.settings.map_tracker.enabled {
            return;
        }
        if self
            .overlays
            .map_tracker
            .take_queued(|| self.attached.as_ref().is_some_and(Attached::in_foreground))
        {
            self.open_map_tracker(cx).await;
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

    pub(super) fn handle_map_note(&mut self, cx: &mut AsyncApp, action: &MapNoteAction) {
        if !self.settings.map_tracker.enabled {
            return;
        }
        if !matches!(action, MapNoteAction::EditRun { .. }) {
            if !self.app_state.saved.writable {
                return;
            }
            self.map.clipboard_note.cancel();
        }
        if apply_note_action(&mut self.map.tracker, action) {
            self.flush_map_tracker(cx);
            cx.update(|cx| self.map.publish(cx, self.settings.map_tracker.enabled));
        } else if matches!(action, MapNoteAction::EditRun { .. }) {
            self.windows.notices.push(UiNotice::new(
                "map-tracker-run-note",
                "어느 맵 기록인지 확인할 수 없어 메모를 바꾸지 않았습니다. 같은 시각에 시작한 기록이 여럿일 수 있습니다",
                NoticeLevel::Info,
            ));
        }
    }

    /// Holds finished rows until the saved history is read, so no row is counted twice.
    /// Rows finished before the tracker was turned off are still written.
    pub(super) fn flush_map_tracker(&mut self, cx: &AsyncApp) {
        if let Some(queue) = self.saves.queue.borrow().as_ref() {
            enqueue_map_runs(
                &mut self.map.tracker,
                &self.map.runs_file,
                queue,
                self.map.history.is_none(),
            );
        }
        let active_slot = self.model.read_with(cx, |m, _| m.session.active_slot());
        if let Some(generation) = self.app_state.save_map_notes(
            self.map.tracker.notes(),
            active_slot,
            &self.app_file,
            self.saves.queue.borrow().as_ref(),
        ) {
            self.saves.placement_save = Some(generation);
        }
    }

    pub(super) fn track_input(&mut self, cx: &mut AsyncApp, input: &TrackingInput) {
        let current = self.attached.as_ref().map(|a| a.attachment_id);
        let tracker = self
            .settings
            .map_tracker
            .enabled
            .then_some(&mut self.map.tracker);
        let toggle_pause = matches!(input, TrackingInput::TogglePause { .. });
        if tracker.is_none() && !toggle_pause {
            return;
        }
        let changed = self.model.update(cx, |model, cx| {
            let changed = apply_tracker_input(tracker, &mut model.session, current, input);
            if toggle_pause {
                cx.notify();
            }
            changed
        });
        if !changed
            || (matches!(input, TrackingInput::Foreground { .. })
                && !self.overlays.map_tracker.is_open())
        {
            return;
        }
        if matches!(input, TrackingInput::Log { .. }) {
            self.flush_map_tracker(cx);
        }
        cx.update(|cx| self.map.publish(cx, self.settings.map_tracker.enabled));
    }

    pub(super) async fn handle_map_tracker_event(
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
                &event,
                || self.attached.as_ref().is_some_and(Attached::in_foreground),
            )
        {
            return;
        }
        if event == MapTrackerEvent::Close {
            self.close_map_tracker(cx);
        } else if let MapTrackerEvent::CopySession(seq) = event {
            self.worker.write(
                session_summary(self.map.tracker.session_stats()),
                "세션 요약을",
                seq,
            );
        } else if event == MapTrackerEvent::EditNotes {
            self.open_settings(cx, SettingsSection::MapTracker, None)
                .await;
            if let Some((_, settings)) = self.settings_door.open.as_ref() {
                let _ = settings
                    .handle()
                    .update(cx, |view, window, cx| view.show_map_notes(window, cx));
            }
        } else if let MapTrackerEvent::AttachClipboardNote { run, seq } = event {
            let tx = self.menu_tx.clone();
            let request = self.map.clipboard_note.start(run);
            let busy = self.worker.has_pending() || self.worker.is_unrestored_search(seq);
            // 다른 프로그램이 클립보드를 쥐고 있으면 다시 열어 보며 기다린다.
            cx.background_executor()
                .spawn(async move {
                    let read = clipboard_note(busy, seq, clipboard::try_read_text);
                    let _ = tx.try_send(MenuInput::ClipboardNote { request, read });
                })
                .detach();
        } else {
            let clearing = matches!(event, MapTrackerEvent::ClearNotes { .. });
            let applied = apply_tracker_action(
                &mut self.map.tracker,
                &event,
                Instant::now(),
                last_input_age(),
            );
            if applied {
                if clearing || matches!(event, MapTrackerEvent::RestoreNotes(_)) {
                    self.map.clipboard_note.cancel();
                }
                if let MapTrackerEvent::ClearNotes { notes, .. } = event
                    && let Some(popup) = self.overlays.map_tracker.as_ref()
                {
                    popup.notes_cleared(cx, notes);
                }
                self.flush_map_tracker(cx);
            }
            if applied || clearing {
                cx.update(|cx| self.map.publish(cx, self.settings.map_tracker.enabled));
            }
        }
    }

    pub(super) fn attach_clipboard_note(
        &mut self,
        cx: &mut AsyncApp,
        request: u64,
        read: Result<Option<MapNote>, &'static str>,
    ) {
        let run = self.map.tracker.active_run();
        let state = self.map.clipboard_note.finish(request, run);
        if state == ClipboardRead::Dropped || !self.settings.map_tracker.enabled {
            return;
        }
        let message = match read {
            Ok(Some(_)) if !self.app_state.saved.writable => notice::MAP_NOTES_READ_ONLY,
            Ok(Some(_)) if state == ClipboardRead::MapEnded => {
                "클립보드를 읽는 동안 맵이 끝나 메모를 붙이지 않았습니다. 다시 누르세요"
            }
            Ok(Some(note)) => {
                let tracker = &mut self.map.tracker;
                if tracker.insert_note(tracker.notes().len(), note) {
                    self.flush_map_tracker(cx);
                    cx.update(|cx| self.map.publish(cx, true));
                    return;
                }
                "메모가 가득 찼거나 같은 메모가 있습니다. 메모 입력에서 확인하세요"
            }
            Ok(None) => "클립보드에 메모로 사용할 텍스트가 없습니다",
            Err(message) => message,
        };
        self.windows.notices.push(UiNotice::new(
            "map-tracker-clipboard-note",
            message,
            NoticeLevel::Info,
        ));
    }
}

/// 클립보드에서 읽고 있는 맵 메모.
#[derive(Default)]
pub(super) struct ClipboardNote {
    last: u64,
    waiting: Option<WaitingNote>,
}

struct WaitingNote {
    request: u64,
    /// 버튼을 누를 때 돌던 맵.
    run: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
enum ClipboardRead {
    Current,
    /// 붙이려던 맵이 그사이 끝났다. 맵 밖에서 누른 메모는 다음 맵에 붙는다.
    MapEnded,
    /// 그사이 다시 누르거나 메모를 고쳤다.
    Dropped,
}

impl ClipboardNote {
    fn start(&mut self, run: Option<u64>) -> u64 {
        self.last += 1;
        self.waiting = Some(WaitingNote {
            request: self.last,
            run,
        });
        self.last
    }

    /// 메모를 지우거나 고친 뒤에는 그 전에 누른 메모를 붙이지 않는다.
    fn cancel(&mut self) {
        self.waiting = None;
    }

    fn finish(&mut self, request: u64, run: Option<u64>) -> ClipboardRead {
        let Some(waiting) = self.waiting.take_if(|waiting| waiting.request == request) else {
            return ClipboardRead::Dropped;
        };
        if waiting.run.is_some() && waiting.run != run {
            ClipboardRead::MapEnded
        } else {
            ClipboardRead::Current
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stale_map_note_add_cannot_overwrite_an_existing_count() {
        let mut tracker = super::MapTracker::new();
        let add = |raw: &str| super::MapNoteAction::Add(raw.into());
        assert!(super::apply_note_action(&mut tracker, &add("2#보스")));
        assert!(!super::apply_note_action(&mut tracker, &add("3# 보스 ")));
        assert_eq!(tracker.notes()[0].runs_left, Some(2));
    }

    #[cfg(windows)]
    #[test]
    fn duplicate_clipboard_note_preserves_runs_and_notifies() {
        let mut app = gpui::TestAppContext::single();
        let mut c = super::super::user_window_tests::coordinator(&mut app);
        let mut cx = app.to_async();
        std::sync::Arc::make_mut(&mut c.settings)
            .map_tracker
            .enabled = true;
        assert!(c.app_state.saved.writable);
        let original = super::MapNote::parse("3#보스").unwrap();
        assert!(c.map.tracker.add_note(original.clone()));
        let request = c.map.clipboard_note.start(None);
        let read = super::clipboard_note(false, 5, || Ok((5, Some("보스".into()))));
        c.attach_clipboard_note(&mut cx, request, read);
        assert_eq!(c.map.tracker.notes(), [original]);
        assert_eq!(
            c.windows.notices.delivery("map-tracker-clipboard-note"),
            crate::ui::toast::NoticeDelivery::Waiting
        );
    }

    #[cfg(windows)]
    #[test]
    fn read_only_app_state_rejects_typed_and_clipboard_notes() {
        let mut app = gpui::TestAppContext::single();
        let mut c = super::super::user_window_tests::coordinator(&mut app);
        let mut cx = app.to_async();
        c.app_state.saved.writable = false;
        std::sync::Arc::make_mut(&mut c.settings)
            .map_tracker
            .enabled = true;
        c.handle_map_note(&mut cx, &super::MapNoteAction::Add("3#보스".into()));
        let request = c.map.clipboard_note.start(None);
        c.attach_clipboard_note(&mut cx, request, Ok(super::MapNote::parse("상자")));
        assert!(c.map.tracker.snapshot().notes.is_empty());
    }

    #[test]
    fn clipboard_note_never_saves_a_temporary_search() {
        for (busy, expected, actual) in [(true, 6, 6), (false, 5, 6), (false, 0, 0)] {
            assert_eq!(
                clipboard_note(busy, expected, || Ok((actual, Some("chaos".into())))),
                Err(notice::RETRY_CLIPBOARD_NOTE)
            );
        }
        for (text, runs) in [("boss drop", 1), ("3#boss drop", 3)] {
            assert_eq!(
                clipboard_note(false, 5, || Ok((5, Some(text.into())))),
                Ok(Some(MapNote {
                    text: "boss drop".into(),
                    runs_left: Some(runs),
                }))
            );
        }
    }

    #[test]
    fn a_clipboard_note_stays_off_the_next_map() {
        use super::{ClipboardNote, ClipboardRead};

        for (pressed, read, expected) in [
            (Some(1), Some(1), ClipboardRead::Current),
            (Some(1), Some(2), ClipboardRead::MapEnded),
            (Some(1), None, ClipboardRead::MapEnded),
            (None, Some(1), ClipboardRead::Current),
            (None, None, ClipboardRead::Current),
        ] {
            let mut note = ClipboardNote::default();
            let request = note.start(pressed);
            assert_eq!(note.finish(request, read), expected);
        }
    }

    #[test]
    fn a_clipboard_note_is_dropped_after_another_press_or_an_edit() {
        use super::{ClipboardNote, ClipboardRead};

        let mut note = ClipboardNote::default();
        let first = note.start(None);
        let second = note.start(None);
        assert_eq!(note.finish(first, None), ClipboardRead::Dropped);
        assert_eq!(note.finish(second, None), ClipboardRead::Current);
        let edited = note.start(None);
        note.cancel();
        assert_eq!(note.finish(edited, None), ClipboardRead::Dropped);
    }

    #[gpui::test]
    fn recording_warning_prefers_manual_pause_and_clears_when_healthy(cx: &mut gpui::App) {
        let now = cx.background_executor().now();
        let mut session = empty_session();
        for (status, shown) in [
            (LogStatus::Healthy, None),
            (
                LogStatus::Unreadable {
                    path: "fixture.log".into(),
                    kind: std::io::ErrorKind::PermissionDenied,
                    reason: String::new(),
                },
                Some(LOG_UNREADABLE),
            ),
            (
                LogStatus::Stale {
                    path: "fixture.log".into(),
                },
                Some(LOG_STALE),
            ),
            (LogStatus::Healthy, None),
        ] {
            session.apply_log_status(status);
            assert_eq!(tracker_status(&session), shown);
            session.toggle_log_pause(now, None);
            assert_eq!(tracker_status(&session), Some(LOG_PAUSED));
            session.toggle_log_pause(now, None);
        }
    }
    use exile_core::map_tracker::MAP_RUNS_CSV_HEADER;

    use super::*;
    use crate::{app::tests::empty_session, ui::toast::NoticeDelivery};

    #[test]
    fn shutdown_replays_map_notes_in_order_with_the_last_map() {
        let mut tracker = MapTracker::new();
        let (recent, stats) =
            exile_core::map_tracker::parse_map_history_csv("saved,MapSaved,Saved,80,30,1,1,,\n");
        tracker.seed_history(recent, stats);
        let mut session = empty_session();
        let now = Instant::now();
        let (tx, rx) = async_channel::unbounded();
        let mut inbox = Inbox::new(rx);
        let add =
            |s: &str| MenuInput::Settings(1, SettingsEvent::MapNote(MapNoteAction::Add(s.into())));
        inbox.ready.push_back(add("1#이번 판"));
        for area in ["MapSyntheticA", "MapSyntheticB"] {
            tx.try_send(MenuInput::Tracking(TrackingInput::Log {
                event: LogEvent::AreaGenerated {
                    area: area.into(),
                    level: 80,
                    seed: None,
                },
                attachment_id: 1,
                observed_at: now,
                foreground: true,
                input_age: None,
            }))
            .unwrap();
        }
        tx.try_send(add("1#다음 판")).unwrap();
        tx.try_send(MenuInput::Settings(
            1,
            SettingsEvent::MapNote(MapNoteAction::EditRun {
                started_at: "saved".into(),
                area_id: "MapSaved".into(),
                note: "지난 판".into(),
            }),
        ))
        .unwrap();
        LogCutoff {
            closed_at: now,
            input_age: None,
        }
        .replay(&mut session, Some(&mut tracker), Some(1), &mut inbox);
        tracker.finish_active(now, false, None);
        let changes = tracker.take_run_changes();
        assert_eq!(changes.notes.values().next().unwrap(), "지난 판");
        let rows = changes.finished;
        assert_eq!(rows[0].note, "이번 판");
        assert_eq!(rows[1].note, "다음 판");
        assert!(inbox.next(None, || false).is_none());
    }

    #[test]
    fn detach_replays_final_death_and_consumes_session_logs_once() {
        let mut tracker = MapTracker::new();
        let now = Instant::now();
        let at = |secs| now + Duration::from_secs(secs);
        let area = |attachment_id, observed_at, id: &str| TrackingInput::Log {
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
        let pending = [
            TrackingInput::StartPatch(None),
            area(1, now, "MapSyntheticDetached"),
            TrackingInput::Foreground {
                generation: 0,
                attachment_id: 1,
                on: false,
                observed_at: at(2),
                input_age: None,
            },
            TrackingInput::Log {
                event: death("가짜인물"),
                attachment_id: 1,
                observed_at: at(3),
                foreground: false,
                input_age: None,
            },
            TrackingInput::LogStatus {
                attachment_id: 1,
                status: LogStatus::Stale {
                    path: "synthetic.log".into(),
                },
            },
            TrackingInput::LogStatus {
                attachment_id: 2,
                status: LogStatus::Healthy,
            },
            TrackingInput::Foreground {
                generation: 0,
                attachment_id: 2,
                on: true,
                observed_at: at(4),
                input_age: None,
            },
        ];
        let mut session = empty_session();
        let before = session.area_generation();
        let (tx, rx) = async_channel::unbounded();
        for input in pending {
            tx.try_send(MenuInput::Tracking(input)).unwrap();
        }
        let mut inbox = Inbox::new(rx);
        let cutoff = LogCutoff {
            closed_at: at(4),
            input_age: None,
        };
        cutoff.replay(&mut session, Some(&mut tracker), Some(1), &mut inbox);
        tracker.finish_active(at(4), false, None);
        assert_eq!(session.area_generation(), before + 1);
        assert!(matches!(session.log_status(), LogStatus::Stale { .. }));
        let Some(MenuInput::Tracking(
            foreground @ TrackingInput::Foreground {
                attachment_id: 2, ..
            },
        )) = inbox.next(None, || false)
        else {
            panic!("다른 연결의 전경 알림이 사라졌다");
        };
        assert!(inbox.next(None, || false).is_none());
        let csv = tracker.take_run_changes().finished;
        assert_eq!(csv.len(), 1);
        assert!(
            exile_core::map_tracker::map_run_row(&csv[0])
                .ends_with("\"MapSyntheticDetached\",80,2,1,1,\"\",\"\"\n")
        );

        apply_tracker_input(Some(&mut tracker), &mut session, None, &foreground);
        assert!(!tracker.finish_active(at(5), false, None));
        assert!(tracker.take_run_changes().finished.is_empty());

        apply_tracker_input(
            Some(&mut tracker),
            &mut session,
            Some(2),
            &area(2, at(6), "MapSyntheticNew"),
        );
        let current = tracker.snapshot();
        let stale = area(1, at(7), "MapSyntheticStale");
        apply_tracker_input(Some(&mut tracker), &mut session, Some(2), &stale);
        assert_eq!(tracker.snapshot(), current);
        assert!(tracker.take_run_changes().finished.is_empty());
    }

    fn death(character: &str) -> LogEvent {
        LogEvent::PlayerDeath {
            character: character.into(),
        }
    }

    #[test]
    fn deaths_of_party_members_are_not_counted_once_my_character_is_known() {
        let mut tracker = MapTracker::new();
        let mut session = empty_session();
        let now = Instant::now();
        let mut deaths_after = |session: &mut Session, event| {
            apply_tracker_input(
                Some(&mut tracker),
                session,
                Some(1),
                &TrackingInput::Log {
                    event,
                    attachment_id: 1,
                    observed_at: now,
                    foreground: true,
                    input_age: Some(Duration::ZERO),
                },
            );
            tracker.snapshot().current.unwrap().deaths
        };
        let map = LogEvent::AreaGenerated {
            level: 80,
            area: "MapSyntheticParty".into(),
            seed: None,
        };
        assert_eq!(deaths_after(&mut session, map), 0);
        assert_eq!(
            deaths_after(&mut session, death("가짜파티원")),
            1,
            "내 캐릭터를 모르면 모두 센다"
        );
        apply_sampled_log_event(
            &mut session,
            &LogEvent::LevelUp {
                character: "가짜인물".into(),
                level: 80,
            },
            tick_ms(),
            None,
            None,
        );
        assert_eq!(deaths_after(&mut session, death("가짜파티원")), 1);
        assert_eq!(deaths_after(&mut session, death("가짜인물")), 2);
    }

    #[test]
    fn quit_and_detach_record_only_the_time_and_events_through_the_cutoff() {
        let start = Instant::now();
        let cutoff = start + Duration::from_secs(5);
        let joined_at = start + Duration::from_secs(15);
        let log = |event, observed_at| TrackingInput::Log {
            event,
            attachment_id: 1,
            observed_at,
            foreground: true,
            input_age: Some(Duration::ZERO),
        };

        for quitting in [true, false] {
            let mut tracker = MapTracker::new();
            let mut session = empty_session();
            apply_tracker_input(
                Some(&mut tracker),
                &mut session,
                Some(1),
                &log(
                    LogEvent::AreaGenerated {
                        level: 80,
                        area: "MapSyntheticDeparture".into(),
                        seed: None,
                    },
                    start,
                ),
            );
            let pending = [
                TrackingInput::Foreground {
                    generation: 0,
                    attachment_id: 1,
                    on: true,
                    observed_at: start + Duration::from_secs(4),
                    input_age: Some(Duration::ZERO),
                },
                log(death("가짜인물"), cutoff),
                TrackingInput::Foreground {
                    generation: 0,
                    attachment_id: 1,
                    on: false,
                    observed_at: joined_at,
                    input_age: Some(Duration::from_secs(4)),
                },
                log(death("가짜인물"), joined_at),
            ];
            let (tx, rx) = async_channel::unbounded();
            for input in pending {
                tx.try_send(MenuInput::Tracking(input)).unwrap();
            }
            let mut inbox = Inbox::new(rx);
            let end = LogCutoff {
                closed_at: cutoff,
                input_age: Some(Duration::ZERO),
            };
            end.replay(&mut session, Some(&mut tracker), Some(1), &mut inbox);
            if !quitting {
                end.replay(&mut session, Some(&mut tracker), Some(1), &mut inbox);
            }
            tracker.finish_active(cutoff, false, Some(Duration::ZERO));
            assert!(inbox.next(None, || false).is_none());
            let snapshot = tracker.snapshot();
            assert!(snapshot.current.is_none());
            assert_eq!(snapshot.stats.completed_runs, 1);
            assert_eq!(snapshot.stats.total_secs, 5);
            assert_eq!(snapshot.stats.total_deaths, 1);
            let csv = tracker.take_run_changes().finished;
            assert_eq!(csv.len(), 1);
            assert!(
                exile_core::map_tracker::map_run_row(&csv[0])
                    .ends_with("\"MapSyntheticDeparture\",80,5,1,1,\"\",\"\"\n")
            );
        }
    }

    #[test]
    fn queued_pause_keeps_the_map_before_it_and_ignores_maps_until_resume() {
        let mut tracker = MapTracker::new();
        let mut session = empty_session();
        let now = Instant::now();
        let at = |secs| now + Duration::from_secs(secs);
        let log = |secs, area: &str| TrackingInput::Log {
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
        let toggle = |secs| TrackingInput::TogglePause {
            observed_at: at(secs),
            foreground: true,
            input_age: Some(Duration::ZERO),
        };
        apply_tracker_input(
            Some(&mut tracker),
            &mut session,
            Some(1),
            &log(0, "MapSyntheticA"),
        );
        let (tx, rx) = async_channel::unbounded();
        for input in [log(2, "MapSyntheticB"), toggle(3), log(4, "MapSyntheticC")] {
            tx.try_send(MenuInput::Tracking(input)).unwrap();
        }
        let mut inbox = Inbox::new(rx);
        let cutoff = LogCutoff {
            closed_at: at(4),
            input_age: Some(Duration::ZERO),
        };
        cutoff.replay(&mut session, Some(&mut tracker), Some(1), &mut inbox);
        tracker.finish_active(at(4), false, Some(Duration::ZERO));
        assert!(inbox.next(None, || false).is_none());
        assert!(session.log_paused());
        let snapshot = tracker.snapshot();
        assert!(snapshot.current.is_none());
        assert_eq!(snapshot.stats.completed_runs, 2);

        assert!(!apply_tracker_input(
            None,
            &mut session,
            Some(1),
            &log(4, "MapSyntheticDisabled")
        ));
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
            apply_tracker_input(Some(&mut tracker), &mut session, Some(1), &input);
        }
        assert!(!session.log_paused());
        let current = tracker.snapshot().current.unwrap();
        assert_eq!(current.area_id, "MapSyntheticD");
        assert!(current.active);
    }

    #[test]
    fn tracker_actions_require_live_foreground_but_close_does_not() {
        for event in [
            MapTrackerEvent::FinishCurrent(1),
            MapTrackerEvent::ResetSession,
            MapTrackerEvent::CopySession(5),
            MapTrackerEvent::AttachClipboardNote { run: None, seq: 5 },
            MapTrackerEvent::ClearNotes {
                revision: 1,
                notes: vec![MapNote::parse("fixture").unwrap()],
            },
            MapTrackerEvent::RestoreNotes(Vec::new()),
            MapTrackerEvent::EditNotes,
        ] {
            assert!(!tracker_event_allowed(true, true, &event, || false));
            assert!(tracker_event_allowed(true, true, &event, || true));
            assert!(!tracker_event_allowed(true, false, &event, || true));
            assert!(!tracker_event_allowed(false, true, &event, || true));
        }
        let close = MapTrackerEvent::Close;
        assert!(tracker_event_allowed(true, true, &close, || false));
        assert!(!tracker_event_allowed(true, false, &close, || false));
        assert!(!tracker_event_allowed(false, true, &close, || false));
    }

    fn map_tracking() -> MapTracking {
        MapTracking {
            notes_writable: true,
            runs_file: "map-runs.csv".into(),
            tracker: MapTracker::new(),
            history: None,
            clipboard_note: ClipboardNote::default(),
        }
    }

    #[gpui::test]
    fn a_failed_history_read_is_told_before_any_run(cx: &mut gpui::TestAppContext) {
        let mut cx = cx.to_async();
        let mut notices = NoticeWindows::default();
        let mut map = map_tracking();
        let failed = || {
            Some(gpui::Task::ready(Err(
                std::io::ErrorKind::PermissionDenied.into()
            )))
        };

        map.history = failed();
        assert!(map.poll_history(&mut cx, false, &mut notices));
        assert_eq!(notices.delivery(HISTORY_NOTICE), NoticeDelivery::Gone);

        map.history = failed();
        assert!(map.poll_history(&mut cx, true, &mut notices));
        assert_eq!(notices.delivery(HISTORY_NOTICE), NoticeDelivery::Waiting);
        assert!(history_unread_notice().text.contains("접근 권한"));
        assert!(!map.poll_history(&mut cx, true, &mut notices));

        map.history = Some(gpui::Task::ready(Ok(Default::default())));
        assert!(map.poll_history(&mut cx, true, &mut notices));
        assert_eq!(notices.delivery(HISTORY_NOTICE), NoticeDelivery::Gone);
    }

    #[gpui::test]
    fn a_new_log_stops_time_and_deaths_until_the_next_map(cx: &mut gpui::App) {
        let mut map = map_tracking();
        let now = cx.background_executor().now();
        let at = |secs| now + Duration::from_secs(secs);
        let input = Some(Duration::ZERO);
        let names = Names::default();
        let enter = |tracker: &mut MapTracker, area: &str, at| {
            let entered = LogEvent::AreaGenerated {
                level: 80,
                area: area.into(),
                seed: Some(1),
            };
            tracker.on_log(&entered, &names, at, true, input, String::new);
        };
        enter(&mut map.tracker, "MapFirst", now);
        map.suspend_for_new_log(
            cx,
            true,
            &LogCutoff {
                closed_at: at(2),
                input_age: input,
            },
        );
        let shown = cx.global::<MapDisplay>().snapshot.clone();
        assert!(!shown.current.as_ref().unwrap().active);

        map.tracker.sample(at(3), true, input);
        let death = death("가짜인물");
        map.tracker
            .on_log(&death, &names, at(4), true, input, String::new);
        enter(&mut map.tracker, "MapNext", at(5));
        let runs = map.tracker.take_run_changes().finished;
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].elapsed_secs, runs[0].deaths), (2, 0));
    }

    #[test]
    fn rows_held_while_history_loads_are_counted_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map-runs.csv");
        std::fs::write(&path, "stamp,MapSyntheticSaved,Saved,80,30,1,1,,\n").unwrap();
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
        assert!(tracker.seed_history(Vec::new(), saved));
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
            &MapTrackerEvent::FinishCurrent(generation),
            now,
            Some(Duration::ZERO),
        ));
        enqueue_map_runs(&mut tracker, &path, &queue, true);
        assert!(tracker.snapshot().current.is_none());
        assert_eq!(tracker.snapshot().stats.completed_runs, 1);
        assert!(tracker.take_run_changes().finished.is_empty());
        queue.shutdown();

        let done = done_rx.try_recv().unwrap();
        assert_eq!(done.target, crate::save_queue::SaveTarget::MapRuns);
        assert_eq!(done.path, path);
        assert_eq!(done.result, Ok(()));
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            format!(
                "\u{FEFF}{MAP_RUNS_CSV_HEADER}\"2026-01-01T00:00:00Z\",\"MapSyntheticFinish\",\"MapSyntheticFinish\",80,0,0,1,\"\",\"\"\n"
            )
        );
    }

    fn clear_request(tracker: &MapTracker) -> MapTrackerEvent {
        let snapshot = tracker.snapshot();
        MapTrackerEvent::ClearNotes {
            revision: snapshot.notes_revision,
            notes: snapshot.notes,
        }
    }

    fn click_clear(app: &mut gpui::TestAppContext, tracker: &MapTracker) -> MapTrackerEvent {
        use crate::ui::theme;
        use futures::{FutureExt as _, StreamExt as _};
        theme::install_test_theme(app, theme::FONT_FAMILY, 14);
        let (view, mut cx) = app.add_window_view(|_, _| {
            MapTrackerView::new(tracker.snapshot()).with_game_in_front(|_| true)
        });
        let mut events = cx.events(&view);
        cx.run_until_parked_with_frame();
        let center = cx.debug_bounds("map-tracker-clear-notes").unwrap().center();
        cx.simulate_click(center, gpui::Modifiers::default());
        cx.run_until_parked();
        let queued = events.next().now_or_never().flatten().unwrap();
        assert_eq!(queued, clear_request(tracker));
        queued
    }

    #[gpui::test]
    fn queued_clear_notes_rechecks_the_list_before_deleting(app: &mut gpui::TestAppContext) {
        let mut tracker = MapTracker::new();
        let original = ["first", "3#second"].map(|raw| MapNote::parse(raw).unwrap());
        tracker.restore_notes(&original);
        let queued = click_clear(app, &tracker);

        for latest in [
            vec!["first", "3#second", "third"],
            vec!["first"],
            vec!["first", "3#other"],
            vec!["first", "2#second"],
            vec!["3#second", "first"],
            vec![],
        ] {
            let mut tracker = MapTracker::new();
            for raw in latest {
                assert!(tracker.add_note(MapNote::parse(raw).unwrap()));
            }
            let before = tracker.notes().to_vec();
            assert!(
                !apply_tracker_action(&mut tracker, &queued, Instant::now(), None),
                "{before:?}"
            );
            assert_eq!(tracker.notes(), before);
        }
        assert!(apply_tracker_action(
            &mut tracker,
            &queued,
            Instant::now(),
            None
        ));
        assert!(tracker.notes().is_empty());
        assert!(!apply_tracker_action(
            &mut tracker,
            &queued,
            Instant::now(),
            None
        ));
    }

    fn tracker_with_note(raw: &str) -> MapTracker {
        let mut tracker = MapTracker::new();
        tracker.on_log(
            &LogEvent::AreaGenerated {
                level: 80,
                area: "MapSyntheticRefresh".into(),
                seed: None,
            },
            &Names::default(),
            Instant::now(),
            true,
            None,
            String::new,
        );
        assert!(tracker.add_note(MapNote::parse(raw).unwrap()));
        tracker
    }

    #[gpui::test]
    fn queued_clear_notes_rejects_edits_that_return_to_the_same_list(
        app: &mut gpui::TestAppContext,
    ) {
        let edits: [fn(&mut MapTracker); 4] = [
            |tracker| {
                assert!(tracker.add_note(MapNote::parse("3#fixture").unwrap()));
                assert!(tracker.finish_active(Instant::now(), true, None));
            },
            |tracker| {
                assert!(tracker.remove_note("fixture"));
                assert!(tracker.insert_note(0, MapNote::parse("2#fixture").unwrap()));
            },
            |tracker| {
                assert!(tracker.add_note(MapNote::parse("3#fixture").unwrap()));
                assert!(tracker.add_note(MapNote::parse("2#fixture").unwrap()));
            },
            |tracker| {
                assert!(tracker.add_note(MapNote::parse("temporary").unwrap()));
                assert!(tracker.remove_note("temporary"));
            },
        ];
        for edit in edits {
            let mut tracker = tracker_with_note("2#fixture");
            let original = tracker.notes().to_vec();
            let queued = click_clear(app, &tracker);
            edit(&mut tracker);
            assert_eq!(tracker.notes(), original);
            assert!(!apply_tracker_action(
                &mut tracker,
                &queued,
                Instant::now(),
                None
            ));
            assert_eq!(tracker.notes(), original);
        }
    }

    #[gpui::test]
    fn queued_clear_notes_accepts_unchanged_notes(app: &mut gpui::TestAppContext) {
        let unchanged: [fn(&mut MapTracker); 3] = [
            |_| {},
            |tracker| assert!(!tracker.add_note(MapNote::parse("fixture").unwrap())),
            |tracker| assert!(tracker.finish_active(Instant::now(), true, None)),
        ];
        for action in unchanged {
            let mut tracker = tracker_with_note("fixture");
            let queued = click_clear(app, &tracker);
            action(&mut tracker);
            assert!(apply_tracker_action(
                &mut tracker,
                &queued,
                Instant::now(),
                None
            ));
            assert!(tracker.notes().is_empty());
        }
    }

    #[test]
    fn deleted_notes_return_together_unless_a_new_note_was_written() {
        let mut tracker = MapTracker::new();
        let act = |tracker: &mut MapTracker, event: &MapTrackerEvent| {
            apply_tracker_action(tracker, event, Instant::now(), Some(Duration::ZERO))
        };
        for raw in ["하나", "3#둘"] {
            assert!(tracker.add_note(MapNote::parse(raw).unwrap()));
        }
        let notes = tracker.notes().to_vec();
        let clear = clear_request(&tracker);
        let restore = MapTrackerEvent::RestoreNotes(notes.clone());
        assert!(act(&mut tracker, &clear));
        assert!(act(&mut tracker, &restore));
        assert_eq!(tracker.notes(), notes);

        assert!(!act(&mut tracker, &clear));
        let clear = clear_request(&tracker);
        assert!(act(&mut tracker, &clear));
        let new = MapNote::parse("새 메모").unwrap();
        assert!(tracker.add_note(new.clone()));
        assert!(!act(&mut tracker, &restore));
        assert_eq!(tracker.notes(), [new]);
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
            &queued,
            now + Duration::from_secs(1),
            Some(Duration::ZERO),
        ));
        let snapshot = tracker.snapshot();
        assert_eq!(snapshot.current, Some(current));
        assert_eq!(snapshot.stats.completed_runs, 1);
        let csv = tracker.take_run_changes().finished;
        assert_eq!(csv.len(), 1);
        assert!(
            exile_core::map_tracker::map_run_row(&csv[0])
                .ends_with("\"MapSyntheticFirst\",\"MapSyntheticFirst\",80,0,0,1,\"\",\"\"\n")
        );
    }

    #[test]
    fn map_notes_and_their_remaining_runs_survive_a_restart() {
        use exile_core::state::{AppState, load_or_default};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.json");
        let start = || RuntimeAppState {
            game: exile_core::game::Game::Poe1,
            saved: load_or_default::<AppState>(&path),
            guide_fade: Default::default(),
            debug_open: false,
            tray_calibration: false,
        };
        let save = |state: &mut RuntimeAppState, tracker: &MapTracker| {
            let (done, _done_rx) = async_channel::unbounded();
            let queue = SaveQueue::start(done);
            let saved = state.save_map_notes(tracker.notes(), 1, &path, Some(&queue));
            queue.shutdown();
            saved.is_some()
        };

        let mut state = start();
        let mut tracker = restored_tracker(&state);
        assert!(!save(&mut state, &tracker), "메모가 없으면 저장하지 않는다");
        for text in ["키락 모드", "2#보스"] {
            assert!(tracker.add_note(MapNote::parse(text).unwrap()));
        }
        assert!(save(&mut state, &tracker));
        assert!(!save(&mut state, &tracker), "바뀌지 않으면 저장하지 않는다");

        let mut state = start();
        let mut tracker = restored_tracker(&state);
        let finish = |tracker: &mut MapTracker| {
            let now = Instant::now();
            let event = LogEvent::AreaGenerated {
                level: 80,
                area: "MapSyntheticFirst".into(),
                seed: None,
            };
            tracker.on_log(&event, &Names::default(), now, true, None, String::new);
            assert!(tracker.finish_active(now, true, None));
            tracker.snapshot().recent_runs[0].note.clone()
        };
        let queued = clear_request(&tracker);
        assert_eq!(finish(&mut tracker), "키락 모드; 보스");
        assert!(save(&mut state, &tracker));
        assert!(!apply_tracker_action(
            &mut tracker,
            &queued,
            Instant::now(),
            None
        ));
        assert!(!save(&mut state, &tracker));
        assert_eq!(restored_tracker(&start()).notes(), tracker.notes());

        let mut tracker = restored_tracker(&start());
        assert_eq!(finish(&mut tracker), "키락 모드; 보스");
        assert_eq!(finish(&mut tracker), "키락 모드", "남은 판 수가 되살아났다");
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
        assert_eq!(done.target, crate::save_queue::SaveTarget::MapRuns);
        assert_eq!(done.path, path);
        assert_eq!(done.result, Ok(()));
        assert_eq!(done.generation, 1);
        assert_eq!(done_rx.try_recv(), Err(async_channel::TryRecvError::Closed));
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            format!(
                "\u{FEFF}{MAP_RUNS_CSV_HEADER}\"2026-01-01T00:00:00Z\",\"MapSyntheticFirst\",\"MapSyntheticFirst\",80,0,0,1,\"\",\"\"\n\"2026-01-01T00:00:00Z\",\"MapSyntheticSecond\",\"MapSyntheticSecond\",80,0,0,1,\"\",\"\"\n"
            )
        );
    }
}
