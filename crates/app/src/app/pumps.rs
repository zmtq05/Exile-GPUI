use std::{
    cell::Cell,
    future::Future,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use exile_core::{
    Diagnostic, Severity,
    datapack::DataPack,
    guide::{
        sources::{SourceDirs, keep_copy, load_guide, reset_act, stale_copies},
        view::act_number,
    },
    input::{Action, ActionKey, OmniProfile},
    log::LogEvent,
    search_strings::SearchStrings,
    state::{GuideCopies, load_or_default, store::utc_civil},
};
use exile_platform::{
    game,
    hook::{HookEvent, HookHandle, HookInbox, InputRecord, tick_ms},
    keys::last_input_age,
    log_reader::LogMessage,
};
use gpui::{App, AppContext as _, Entity, Task};

use super::{MenuInput, OmniInput, state_recovery_notice};
use crate::{
    omni::{self, MenuState, PasteState, TemplateStore, TemplateUpdate},
    paste::PasteWorker,
    session::{CopyNoticeAction, NoticeAction, NoticeLevel, Session, UiNotice},
    ui::{
        DebugState, LastLogLineChanged, SessionModel,
        acquire_popup::Input as AcquireInput,
        cheatsheets::CHEATSHEET_DIGITS,
        guide_hint::{LAYOUT_DIGITS, LayoutAction},
        rank_digit::is_rank_digit,
        settings_window::SettingsStore,
        toast::PublishedNotice,
    },
    watch::WatchResult,
};

pub(super) fn stale_notices(
    copies: &GuideCopies,
    user_dir: &std::path::Path,
    pack_dir: &std::path::Path,
) -> Vec<UiNotice> {
    stale_copies(copies, user_dir, pack_dir)
        .into_iter()
        .map(|copy| {
            let act = copy.act;
            UiNotice {
                key: format!("stale-copy-{act}"),
                text: format!("{act}막 기본 가이드 변경됨"),
                detail: None,
                level: NoticeLevel::Info,
                actions: vec![
                    NoticeAction::GuideCopy(CopyNoticeAction::ResetCopy { act }),
                    NoticeAction::GuideCopy(CopyNoticeAction::KeepCopy { act }),
                ],
            }
        })
        .collect()
}

pub(super) fn datapack_update_pump(
    cx: &mut App,
    update: crate::datapack_update::UpdateProgress,
    settings: &Entity<SettingsStore>,
    notices: async_channel::Sender<PublishedNotice>,
    menu_tx: async_channel::Sender<MenuInput>,
) {
    settings.update(cx, |settings, cx| {
        settings.track_datapack_update(update.control);
        cx.notify();
    });
    let settings = settings.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(state) = update.states.recv().await {
            let ready = if let crate::datapack_update::UpdateState::Ready { patch } = &state {
                Some(patch.clone())
            } else {
                if let Some(notice) = state.notice() {
                    let _ = notices.try_send(PublishedNotice::capture(notice));
                }
                None
            };
            let updated = settings.update(cx, |settings, cx| {
                settings.set_datapack_state(state);
                cx.notify();
            });
            if updated.is_err() {
                break;
            }
            if let Some(patch) = ready {
                let _ = menu_tx.try_send(MenuInput::DatapackReady { patch });
            }
        }
    })
    .detach();
}

pub(super) struct CopyNoticeFiles {
    pub(super) user_dir: PathBuf,
    pub(super) pack_dir: PathBuf,
    pub(super) copies_file: PathBuf,
}

impl CopyNoticeFiles {
    pub(super) fn notices(&self) -> Vec<UiNotice> {
        let loaded = load_or_default::<GuideCopies>(&self.copies_file);
        let mut notices = loaded
            .notices
            .into_iter()
            .map(|notice| state_recovery_notice("state-guide-copies", &notice))
            .collect::<Vec<_>>();
        notices.extend(stale_notices(&loaded.value, &self.user_dir, &self.pack_dir));
        notices
    }
}

pub(super) fn apply_notice_action(
    action: CopyNoticeAction,
    files: &CopyNoticeFiles,
    stamp: &str,
) -> Result<Option<UiNotice>, UiNotice> {
    let result = match action {
        CopyNoticeAction::ResetCopy { act } => {
            reset_act(act, &files.user_dir, &files.copies_file, stamp).map(|_| {
                Some(UiNotice::new(
                    format!("copy-action-{act}"),
                    format!("{act}막 기본 복원"),
                    NoticeLevel::Info,
                ))
            })
        }
        CopyNoticeAction::KeepCopy { act } => {
            keep_copy(act, &files.pack_dir, &files.copies_file).map(|()| None)
        }
    };
    result.map_err(|error| {
        UiNotice::new(
            format!("copy-action-{}", action.act()),
            error,
            NoticeLevel::Error,
        )
    })
}

/// 오류가 난 파일 가운데 사용자 사본의 막 번호를 오름차순으로 찾는다.
pub(super) fn broken_copy_acts(diagnostics: &[Diagnostic], user_dir: &Path) -> Vec<u8> {
    let mut acts: Vec<u8> = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.file.starts_with(user_dir))
        .filter_map(|d| act_number(&d.file.file_name()?.to_str()?.to_ascii_lowercase()))
        .collect();
    acts.sort_unstable();
    acts.dedup();
    acts
}

/// 되돌리기 재시도 버튼이 달린 실패 알림. 가이드가 켜지면 걷는다.
pub(super) const GUIDE_RESET_NOTICE: &str = "guide-reset";
/// 되돌리기 결과 알림. 가이드가 켜져도 남겨 복원한 막과 백업 위치를 보여 준다.
const GUIDE_RESET_DONE_NOTICE: &str = "guide-reset-done";

/// 가이드가 이미 켜졌으면 되돌리기 버튼이 달린 알림은 더는 맞지 않는다. 늦게 도착한 결과도 띄우지 않는다.
pub(super) fn outdated_guide_retry(notice: &UiNotice, guide_enabled: bool) -> bool {
    guide_enabled && notice.actions.contains(&NoticeAction::ResetBrokenGuide)
}

/// 누른 때 가이드를 다시 읽어 아직 오류가 있는 사용자 사본만 backup 폴더로 옮긴다.
/// 파일 감시가 기본 가이드를 다시 읽어 가이드를 켠다.
pub(super) fn reset_broken_guide(
    pack: &DataPack,
    files: &CopyNoticeFiles,
    stamp: &str,
) -> UiNotice {
    let sources = SourceDirs {
        guide_dir: None,
        user_dir: &files.user_dir,
        pack_dir: &pack.dir,
    };
    let acts = match load_guide(&sources, pack) {
        Ok(_) => Vec::new(),
        Err(diagnostics) => broken_copy_acts(&diagnostics, &files.user_dir),
    };
    if acts.is_empty() {
        return UiNotice::new(
            GUIDE_RESET_DONE_NOTICE,
            "되돌릴 오류 사본이 없습니다",
            NoticeLevel::Info,
        );
    }
    let names = |acts: &[u8]| {
        acts.iter()
            .map(|act| format!("{act}막"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut done = Vec::new();
    for act in acts {
        if let Err(error) = reset_act(act, &files.user_dir, &files.copies_file, stamp) {
            let mut detail = vec![error];
            if !done.is_empty() {
                detail.push(format!(
                    "{}은 되돌렸고 이전 사본은 backup 폴더에 있습니다",
                    names(&done)
                ));
            }
            detail.push("원인을 고친 뒤 다시 누르면 남은 사본만 되돌립니다".into());
            let mut notice = UiNotice::new(
                GUIDE_RESET_NOTICE,
                format!("{act}막 가이드를 되돌리지 못했습니다"),
                NoticeLevel::Error,
            )
            .with_detail(detail.join("\n"));
            notice.actions = vec![
                NoticeAction::ResetBrokenGuide,
                NoticeAction::DismissGuideError,
            ];
            return notice;
        }
        done.push(act);
    }
    UiNotice::new(
        GUIDE_RESET_DONE_NOTICE,
        format!(
            "{}을 기본 가이드로 되돌렸습니다. 이전 사본은 backup 폴더에 있습니다",
            names(&done)
        ),
        NoticeLevel::Info,
    )
}

pub(super) enum CopyNoticeInput {
    Recheck,
    Action(CopyNoticeAction),
    ResetBroken(Arc<DataPack>),
}

pub(super) fn copy_notice_pump(
    cx: &mut App,
    files: CopyNoticeFiles,
    rx: async_channel::Receiver<CopyNoticeInput>,
    tx: async_channel::Sender<MenuInput>,
) -> Task<()> {
    let files = Arc::new(files);
    cx.spawn(async move |cx| {
        while let Ok(input) = rx.recv().await {
            let files = Arc::clone(&files);
            let result = cx
                .background_spawn(async move {
                    let stamp = || {
                        let (y, m, d, h, min, s) = utc_civil(SystemTime::now());
                        format!("{y:04}{m:02}{d:02}{h:02}{min:02}{s:02}")
                    };
                    let (completed, outcome) = match input {
                        CopyNoticeInput::Recheck => (None, None),
                        CopyNoticeInput::ResetBroken(pack) => {
                            let notice = reset_broken_guide(&pack, &files, &stamp());
                            (None, Some(PublishedNotice::capture(notice)))
                        }
                        CopyNoticeInput::Action(action) => {
                            let outcome = match apply_notice_action(action, &files, &stamp()) {
                                Ok(notice) => notice,
                                Err(notice) => Some(notice),
                            };
                            (Some(action), outcome.map(PublishedNotice::capture))
                        }
                    };
                    MenuInput::CopyNotices {
                        notices: files
                            .notices()
                            .into_iter()
                            .map(PublishedNotice::capture)
                            .collect(),
                        outcome,
                        completed,
                    }
                })
                .await;
            if tx.try_send(result).is_err() {
                break;
            }
        }
    })
}

pub(super) fn restore_omni_profile(session: &Session, set_profile: impl FnOnce(OmniProfile)) {
    set_profile(omni::omni_profile(
        session.game(),
        session.last_area_for_omni(),
        &session.pack().names,
    ));
}

pub(super) trait OmniProfileSink {
    fn set_omni_profile(&self, profile: OmniProfile);
}

impl OmniProfileSink for HookHandle {
    fn set_omni_profile(&self, profile: OmniProfile) {
        HookHandle::set_omni_profile(self, profile);
    }
}

pub(super) trait DebugRecording {
    fn set_debug(&self, on: bool);
}

impl DebugRecording for HookHandle {
    fn set_debug(&self, on: bool) {
        HookHandle::set_debug(self, on);
    }
}

pub(super) fn restore_hook_profile(session: &Session, hook: &dyn OmniProfileSink) {
    restore_omni_profile(session, |profile| hook.set_omni_profile(profile));
}

#[cfg(test)]
pub(super) fn apply_log_event(
    session: &mut Session,
    event: &LogEvent,
    now: u32,
    hook: Option<&dyn OmniProfileSink>,
) -> bool {
    apply_sampled_log_event(session, event, now, hook, None)
}

pub(super) fn apply_sampled_log_event(
    session: &mut Session,
    event: &LogEvent,
    now: u32,
    hook: Option<&dyn OmniProfileSink>,
    sample: Option<(Instant, bool, Option<Duration>)>,
) -> bool {
    let area_logged = matches!(event, LogEvent::AreaGenerated { .. });
    if area_logged && let Some((at, foreground, input_age)) = sample {
        session.sample_campaign_timer(at, foreground, input_age);
    }
    session.apply_log(event, now);
    if area_logged && let Some(hook) = hook {
        restore_hook_profile(session, hook);
    }
    let (max, display) = session.max_and_display();
    log::info!(
        "log applied: max={max} display={display} area={}",
        session.last_area().map_or("-", |a| a.0.as_str())
    );
    session.take_slot_select_request()
}

pub(super) fn sample_campaign_timer(model: &mut SessionModel, foreground: bool) -> bool {
    if !model.session.campaign_timer_running() {
        return false;
    }
    let input_age = last_input_age();
    model
        .session
        .sample_campaign_timer(Instant::now(), foreground, input_age)
}

pub(super) fn queue_fallback_foreground(
    menu_tx: &async_channel::Sender<MenuInput>,
    game_foreground: &mut bool,
    attachment_id: u64,
    on: bool,
    observed_at: Instant,
    input_age: Option<Duration>,
) -> bool {
    if *game_foreground == on {
        return false;
    }
    *game_foreground = on;
    let _ = menu_tx.try_send(MenuInput::TrackerForeground {
        attachment_id,
        on,
        observed_at,
        input_age,
    });
    true
}

pub(super) fn sample_queued_foreground(
    session: &mut Session,
    current_id: Option<u64>,
    input: &MenuInput,
) -> bool {
    if let MenuInput::TrackerForeground {
        attachment_id,
        on,
        observed_at,
        input_age,
    } = *input
        && current_id == Some(attachment_id)
    {
        return session.sample_campaign_timer(observed_at, on, input_age);
    }
    false
}

pub(super) fn drain_departing_campaign(
    session: &mut Session,
    departing_id: Option<u64>,
    ready: Option<MenuInput>,
    menu_rx: &async_channel::Receiver<MenuInput>,
    closed_at: Instant,
    input_age_at_close: Option<Duration>,
) -> Vec<MenuInput> {
    let pending: Vec<_> = ready
        .into_iter()
        .chain(std::iter::from_fn(|| menu_rx.try_recv().ok()))
        .collect();
    for input in &pending {
        match *input {
            MenuInput::Log {
                ref event,
                attachment_id,
                observed_at,
                foreground,
                input_age,
            } => {
                if observed_at > closed_at && matches!(event, LogEvent::AreaGenerated { .. }) {
                    session.sample_campaign_timer(closed_at, false, input_age_at_close);
                }
                let sample = (departing_id == Some(attachment_id) && observed_at <= closed_at)
                    .then_some((observed_at, foreground, input_age));
                apply_sampled_log_event(session, event, tick_ms(), None, sample);
            }
            MenuInput::TrackerForeground { observed_at, .. } if observed_at <= closed_at => {
                sample_queued_foreground(session, departing_id, input);
            }
            MenuInput::ToggleTrackerLogPause {
                observed_at,
                input_age,
                ..
            } if observed_at <= closed_at => {
                session.set_campaign_log_paused(
                    !session.campaign_log_paused(),
                    observed_at,
                    input_age,
                );
            }
            MenuInput::StartPatch(ref patch) => session.apply_start_patch(patch.as_deref()),
            _ => {}
        }
    }
    session.sample_campaign_timer(closed_at, false, input_age_at_close);
    pending
}

pub(super) fn connect_hook<H: OmniProfileSink>(
    created: std::io::Result<(H, HookInbox)>,
    session: &Session,
    debug: &mut DebugState,
) -> std::io::Result<(H, HookInbox)> {
    debug.clear_hook();
    debug.key_start_error = created.as_ref().err().map(ToString::to_string);
    let (hook, inbox) = created?;
    restore_hook_profile(session, &hook);
    debug.hook_ready = true;
    Ok((hook, inbox))
}

pub(super) struct HookFeedback {
    hook: Weak<HookHandle>,
    attachment_id: u64,
    pub(super) exited_at: Cell<Option<Instant>>,
    last_overflow: Cell<(u32, u32)>,
    notices: async_channel::Sender<PublishedNotice>,
}

impl HookFeedback {
    pub(super) fn new(
        hook: Weak<HookHandle>,
        attachment_id: u64,
        notices: async_channel::Sender<PublishedNotice>,
    ) -> Self {
        Self {
            hook,
            attachment_id,
            exited_at: Cell::new(None),
            last_overflow: Cell::default(),
            notices,
        }
    }

    pub(super) fn check_overflow(&self) {
        if let Some(hook) = self.hook.upgrade() {
            let stats = hook.stats();
            self.report_overflow((stats.overflow, stats.passthrough));
        }
    }

    fn report_overflow(&self, counts: (u32, u32)) {
        let (last_overflow, last_passed) = self.last_overflow.replace(counts);
        let dropped = counts.0.wrapping_sub(last_overflow);
        let passed = counts.1.wrapping_sub(last_passed);
        if dropped != 0 || passed != 0 {
            log::warn!("훅 동작 큐 넘침: 버림 {dropped}, 통과 {passed}");
            let _ = self
                .notices
                .try_send(PublishedNotice::capture(UiNotice::new(
                    "hook-overflow",
                    "입력 처리가 밀려 단축키 입력을 놓쳤습니다",
                    NoticeLevel::Error,
                )));
        }
    }
}

pub(super) fn hook_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<HookEvent>,
    menu_tx: async_channel::Sender<MenuInput>,
    paste_worker: Rc<PasteWorker>,
    foreground_epoch: Rc<omni::ForegroundEpoch>,
    feedback: Rc<HookFeedback>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(first) = rx.recv().await {
            let force_redraw = model.update(cx, |model, cx| {
                let mut changed = false;
                let mut event = Some(first);
                while let Some(next) = event {
                    match next {
                        HookEvent::Foreground(on) => {
                            let _ = menu_tx.try_send(MenuInput::TrackerForeground {
                                attachment_id: feedback.attachment_id,
                                on,
                                observed_at: Instant::now(),
                                input_age: last_input_age(),
                            });
                            foreground_epoch.foreground(on);
                            paste_worker.set_foreground(on);
                            let _ = menu_tx.try_send(MenuInput::Hook {
                                event: next,
                                generation: foreground_epoch.current(),
                            });
                            changed |= model.debug.game_foreground != on;
                            model.debug.game_foreground = on;
                            log::info!("game foreground={on}");
                        }
                        HookEvent::AcquireDigit {
                            row,
                            generation: id,
                        } => {
                            let index = usize::from(row - 1);
                            let generation = foreground_epoch.current();
                            let _ = menu_tx.try_send(if is_rank_digit(id) {
                                MenuInput::RankDigit {
                                    id,
                                    index,
                                    generation,
                                }
                            } else if id == LAYOUT_DIGITS {
                                MenuInput::LayoutAction(LayoutAction::Key(row))
                            } else if id == CHEATSHEET_DIGITS {
                                MenuInput::CheatSheetDigit { index, generation }
                            } else if id == crate::stash_ninja::DIGITS {
                                MenuInput::StashNinjaDigit { index }
                            } else {
                                MenuInput::Acquire {
                                    id,
                                    event: AcquireInput::Toggle(index),
                                    generation,
                                }
                            });
                        }
                        HookEvent::Action {
                            action:
                                Action {
                                    key: key @ (ActionKey::Omni | ActionKey::RuneNinjaDebug),
                                    phase,
                                },
                            at,
                        } => {
                            let _ = menu_tx.try_send(MenuInput::Omni(OmniInput {
                                debug_chord: key == ActionKey::RuneNinjaDebug,
                                phase,
                                at,
                                generation: foreground_epoch.current(),
                            }));
                        }
                        HookEvent::Action { .. }
                        | HookEvent::DismissItemMenu { .. }
                        | HookEvent::EscapeLongPress
                        | HookEvent::DismissEscapeMenu { .. }
                        | HookEvent::GemCutEscape { .. }
                        | HookEvent::GemCutAlt { .. }
                        | HookEvent::OverlayEscape { .. }
                        | HookEvent::StashKey { .. }
                        | HookEvent::Mouse(_)
                        | HookEvent::Calibration { .. }
                        | HookEvent::ModeEnded(_) => {
                            let _ = menu_tx.try_send(MenuInput::Hook {
                                event: next,
                                generation: foreground_epoch.current(),
                            });
                        }
                    }
                    if model.force_redraw {
                        break;
                    }
                    event = rx.try_recv().ok();
                }
                if changed || model.force_redraw {
                    cx.notify();
                }
                model.force_redraw
            });
            feedback.check_overflow();
            if force_redraw {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
        }
        feedback.check_overflow();
        if feedback
            .hook
            .upgrade()
            .is_some_and(|hook| !hook.stop_requested())
        {
            feedback.exited_at.set(Some(Instant::now()));
        }
    })
}

pub(super) fn hook_record_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    records: async_channel::Receiver<InputRecord>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(first) = records.recv().await {
            model.update(cx, |model, cx| {
                model.debug.push_record(first);
                for record in std::iter::from_fn(|| records.try_recv().ok()).take(records.len()) {
                    model.debug.push_record(record);
                }
                cx.notify();
            });
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
        }
    })
}

pub(super) fn log_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    attachment_id: u64,
    game_pid: u32,
    rx: async_channel::Receiver<LogMessage>,
    notice_tx: async_channel::Sender<PublishedNotice>,
    menu_tx: async_channel::Sender<MenuInput>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(first) = rx.recv().await {
            let force_redraw = model.update(cx, |model, cx| {
                let mut changed = false;
                let mut last_line_changed = false;
                let mut event = Some(first);
                while let Some(next) = event {
                    match next {
                        LogMessage::Event(event) => {
                            let _ = menu_tx.try_send(MenuInput::Log {
                                event,
                                attachment_id,
                                observed_at: Instant::now(),
                                foreground: game::foreground_pid() == Some(game_pid),
                                input_age: last_input_age(),
                            });
                        }
                        LogMessage::LastLine(time) => {
                            last_line_changed |= model.debug.last_log_line != Some(time);
                            model.debug.last_log_line = Some(time);
                        }
                        LogMessage::StartPatch(patch) => {
                            let _ = menu_tx.try_send(MenuInput::StartPatch(patch));
                        }
                        LogMessage::Oversized(_) => {
                            let _ = notice_tx.try_send(PublishedNotice::capture(UiNotice::new(
                                "oversized",
                                "로그 줄 크기 초과",
                                NoticeLevel::Error,
                            )));
                        }
                        LogMessage::Status(status) => {
                            changed |= model.session.apply_log_status(status);
                        }
                    }
                    if model.force_redraw {
                        break;
                    }
                    event = rx.try_recv().ok();
                }
                if changed || (model.force_redraw && last_line_changed) {
                    cx.notify();
                } else if last_line_changed {
                    cx.emit(LastLogLineChanged);
                }
                model.force_redraw
            });
            if force_redraw {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
        }
    })
}

pub(super) async fn publish_search_reload(
    menu_tx: &async_channel::Sender<MenuInput>,
    search: SearchStrings,
    load_templates: impl Future<Output = TemplateUpdate>,
) -> bool {
    if menu_tx
        .try_send(MenuInput::SearchReloaded(Ok(search)))
        .is_err()
    {
        return false;
    }
    let update = load_templates.await;
    menu_tx
        .try_send(MenuInput::TemplatesReloaded(update))
        .is_ok()
}

pub(super) fn apply_search_reload(
    menu: &mut MenuState,
    paste: &mut PasteState,
    search: &mut SearchStrings,
    result: Result<SearchStrings, UiNotice>,
) -> UiNotice {
    menu.invalidate(paste);
    match result {
        Ok(loaded) => {
            *search = loaded;
            UiNotice::new("search-reload", "검색 목록 갱신", NoticeLevel::Info)
        }
        Err(notice) => {
            log::warn!("{}", notice.text);
            notice
        }
    }
}

pub(super) fn watch_pump(
    cx: &mut App,
    rx: async_channel::Receiver<WatchResult>,
    menu_tx: async_channel::Sender<MenuInput>,
    templates: Arc<TemplateStore>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(result) = rx.recv().await {
            match result {
                WatchResult::Guide(result) => {
                    if menu_tx.try_send(MenuInput::GuideReload(result)).is_err() {
                        break;
                    }
                    continue;
                }
                WatchResult::SearchStrings(Ok(search)) => {
                    let load_templates = async {
                        let templates = Arc::clone(&templates);
                        cx.background_executor()
                            .spawn(async move { templates.reload_templates() })
                            .await
                    };
                    if !publish_search_reload(&menu_tx, search, load_templates).await {
                        break;
                    }
                    continue;
                }
                WatchResult::SearchStrings(Err(notice)) => {
                    if menu_tx
                        .try_send(MenuInput::SearchReloaded(Err(notice)))
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
            }
        }
    })
}

#[cfg(test)]
mod hook_tests {
    use super::*;

    #[test]
    fn hook_pass_count_reports_without_an_action_and_dedupes_next_sample() {
        let (tx, rx) = async_channel::bounded(1);
        let feedback = HookFeedback::new(Weak::new(), 1, tx);
        feedback.report_overflow((0, 1));
        assert!(rx.try_recv().is_ok());
        feedback.report_overflow((0, 1));
        assert!(matches!(
            rx.try_recv(),
            Err(async_channel::TryRecvError::Empty)
        ));
        feedback.report_overflow((0, 2));
        assert!(rx.try_recv().is_ok());
    }
}

#[cfg(test)]
mod datapack_tests {
    use super::*;
    use crate::datapack_update::{UpdateControl, UpdateProgress, UpdateState};

    #[gpui::test]
    fn datapack_pump_does_not_retain_settings_while_waiting(cx: &mut gpui::TestAppContext) {
        let settings = cx.new(|_| {
            SettingsStore::new(Default::default(), PathBuf::new(), PathBuf::new(), |_| {
                Ok(())
            })
        });
        let weak_settings = settings.downgrade();
        let (tx, states) = async_channel::unbounded();
        let (notice_tx, _notices) = async_channel::unbounded();
        let (menu_tx, menu) = async_channel::unbounded();
        let (control, _registration) = UpdateControl::new();
        cx.update(|cx| {
            datapack_update_pump(
                cx,
                UpdateProgress {
                    control: Arc::new(control),
                    states,
                },
                &settings,
                notice_tx,
                menu_tx,
            )
        });

        cx.run_until_parked();
        drop(settings);
        cx.run_until_parked();
        assert!(weak_settings.upgrade().is_none());

        tx.try_send(UpdateState::Ready {
            patch: "test".into(),
        })
        .unwrap();
        cx.run_until_parked();
        assert!(matches!(
            menu.try_recv(),
            Err(async_channel::TryRecvError::Closed)
        ));
    }

    #[gpui::test]
    fn datapack_pump_routes_ready_only_to_coordinator(cx: &mut gpui::TestAppContext) {
        let settings = cx.new(|_| {
            SettingsStore::new(Default::default(), PathBuf::new(), PathBuf::new(), |_| {
                Ok(())
            })
        });
        let (tx, states) = async_channel::unbounded();
        let (notice_tx, notices) = async_channel::unbounded();
        let (menu_tx, menu) = async_channel::unbounded();
        let (control, _registration) = UpdateControl::new();
        cx.update(|cx| {
            datapack_update_pump(
                cx,
                UpdateProgress {
                    control: Arc::new(control),
                    states,
                },
                &settings,
                notice_tx,
                menu_tx,
            )
        });
        for state in [
            UpdateState::Failed("test".into()),
            UpdateState::NeedsNewerApp,
            UpdateState::Ready {
                patch: "test".into(),
            },
        ] {
            tx.try_send(state.clone()).unwrap();
            cx.run_until_parked();
            assert_eq!(
                settings.read_with(cx, |s, _| s.datapack_state().cloned()),
                Some(state.clone())
            );
            if matches!(state, UpdateState::Ready { .. }) {
                assert!(
                    matches!(menu.try_recv(), Ok(MenuInput::DatapackReady { patch }) if patch == "test")
                );
            } else {
                assert!(notices.try_recv().is_ok());
            }
            assert!(notices.is_empty() && menu.is_empty());
        }
    }
}
