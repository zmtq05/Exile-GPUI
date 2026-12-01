use std::{
    cell::Cell,
    future::Future,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use exile_core::{
    guide::sources::{keep_copy, reset_act, stale_copies},
    input::{Action, ActionKey, OmniProfile},
    log::LogEvent,
    search_strings::SearchStrings,
    state::{GuideCopies, load_or_default, store::utc_civil},
};
use exile_platform::{
    hook::{HookEvent, HookHandle, HookInbox, InputRecord},
    log_reader::LogMessage,
};
use gpui::{App, AppContext as _, Entity, Task};

use super::{MenuInput, OmniInput};
use crate::{
    omni::{self, MenuState, PasteState, TemplateStore, TemplateUpdate},
    paste::PasteWorker,
    session::{NoticeAction, NoticeLevel, Session, UiNotice},
    ui::{DebugState, SessionModel, acquire_popup::Input as AcquireInput, toast::PublishedNotice},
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
                level: NoticeLevel::Info,
                actions: vec![
                    NoticeAction::ResetCopy { act },
                    NoticeAction::KeepCopy { act },
                ],
            }
        })
        .collect()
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
            .map(|notice| {
                UiNotice::new(
                    notice.file.to_string_lossy(),
                    notice.message,
                    NoticeLevel::Error,
                )
            })
            .collect::<Vec<_>>();
        notices.extend(stale_notices(&loaded.value, &self.user_dir, &self.pack_dir));
        notices
    }
}

pub(super) fn apply_notice_action(
    action: NoticeAction,
    files: &CopyNoticeFiles,
    stamp: &str,
) -> Result<Option<UiNotice>, UiNotice> {
    let result = match action {
        NoticeAction::ResetCopy { act } => {
            reset_act(act, &files.user_dir, &files.copies_file, stamp).map(|_| {
                Some(UiNotice::new(
                    format!("copy-action-{act}"),
                    format!("{act}막 기본 복원"),
                    NoticeLevel::Info,
                ))
            })
        }
        NoticeAction::KeepCopy { act } => {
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

pub(super) enum CopyNoticeInput {
    Recheck,
    Action(NoticeAction),
}

pub(super) fn copy_notice_pump(
    cx: &mut App,
    files: CopyNoticeFiles,
    rx: async_channel::Receiver<CopyNoticeInput>,
    tx: async_channel::Sender<MenuInput>,
) -> Task<()> {
    let files = Arc::new(files);
    cx.spawn(async move |cx| {
        // 재판정과 파일 수정을 직렬화하여 늦은 결과가 해결한 알림을 되살리지 않는다.
        while let Ok(input) = rx.recv().await {
            let files = Arc::clone(&files);
            let result = cx
                .background_spawn(async move {
                    let (completed, outcome) = match input {
                        CopyNoticeInput::Recheck => (None, None),
                        CopyNoticeInput::Action(action) => {
                            let (y, m, d, h, min, s) = utc_civil(SystemTime::now());
                            let stamp = format!("{y:04}{m:02}{d:02}{h:02}{min:02}{s:02}");
                            let outcome = match apply_notice_action(action, &files, &stamp) {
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

/// Restore the input profile from the live area, or saved progress before the first log.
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

/// The hook's switch for recording recent inputs; the debug panel shows them.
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

/// 로그 사건 하나를 세션에 적용한다. 지역 생성이면 훅의 입력 방식을 다시 맞춘다.
/// 이 사건으로 `on_coast()`가 거짓에서 참이 되었으면 `true`를 돌려준다.
pub(super) fn apply_log_event(
    session: &mut Session,
    event: &LogEvent,
    now: u32,
    hook: Option<&dyn OmniProfileSink>,
) -> bool {
    let area_logged = matches!(event, LogEvent::AreaGenerated { .. });
    let was_coast = session.on_coast();
    session.apply_log(event, now);
    if area_logged && let Some(hook) = hook {
        restore_hook_profile(session, hook);
    }
    let (max, display) = session.max_and_display();
    log::info!(
        "log applied: max={max} display={display} area={}",
        session.last_area().map_or("-", |a| a.0.as_str())
    );
    area_logged && !was_coast && session.on_coast()
}

/// 정지한 타이머는 Windows 입력 시간을 조회하지 않는다.
pub(super) fn sample_campaign_timer(model: &mut SessionModel, foreground: bool) -> bool {
    if !model.session.campaign_timer_running() {
        return false;
    }
    let input_age = exile_platform::keys::last_input_age();
    model
        .session
        .sample_campaign_timer(Instant::now(), foreground, input_age)
}

pub(super) fn connect_hook<H: OmniProfileSink>(
    created: std::io::Result<(H, HookInbox)>,
    session: &Session,
    debug: &mut DebugState,
) -> std::io::Result<(H, HookInbox)> {
    debug.key_start_error = created.as_ref().err().map(ToString::to_string);
    let (hook, inbox) = created?;
    restore_hook_profile(session, &hook);
    Ok((hook, inbox))
}

pub(super) struct HookFeedback {
    hook: Weak<HookHandle>,
    pub(super) exited_at: Cell<Option<Instant>>,
    last_overflow: Cell<(u32, u32)>,
    notices: async_channel::Sender<PublishedNotice>,
}

impl HookFeedback {
    pub(super) fn new(
        hook: Weak<HookHandle>,
        notices: async_channel::Sender<PublishedNotice>,
    ) -> Self {
        Self {
            hook,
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
                let mut event = Some(first);
                while let Some(next) = event {
                    match next {
                        HookEvent::Foreground(on) => {
                            foreground_epoch.foreground(on);
                            paste_worker.set_foreground(on);
                            let _ = menu_tx.try_send(MenuInput::Hook {
                                event: next,
                                generation: foreground_epoch.current(),
                            });
                            sample_campaign_timer(model, on);
                            model.debug.game_foreground = on;
                            log::info!("game foreground={on}");
                        }
                        HookEvent::AcquireDigit {
                            row,
                            generation: id,
                        } => {
                            let _ = menu_tx.try_send(MenuInput::Acquire {
                                id,
                                event: AcquireInput::Toggle(usize::from(row - 1)),
                                generation: foreground_epoch.current(),
                            });
                        }
                        HookEvent::Action {
                            action:
                                Action {
                                    key: ActionKey::Omni,
                                    phase,
                                },
                            at,
                        } => {
                            let _ = menu_tx.try_send(MenuInput::Omni(OmniInput {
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
                        | HookEvent::Mouse(_)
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
                cx.notify();
                model.force_redraw
            });
            feedback.check_overflow();
            // 한 update 안의 notify는 합쳐진다. 강제 모드는 이벤트마다 update를 끝내고
            // 전경 실행기를 양보해 그 사이 렌더링이 실행될 기회를 준다.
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
            // 기록이 밀려도 동작 펌프가 먼저 실행될 기회를 준다.
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
        }
    })
}

pub(super) fn log_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<LogMessage>,
    notice_tx: async_channel::Sender<PublishedNotice>,
    menu_tx: async_channel::Sender<MenuInput>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(first) = rx.recv().await {
            let force_redraw = model.update(cx, |model, cx| {
                let mut changed = false;
                let mut event = Some(first);
                while let Some(next) = event {
                    match next {
                        LogMessage::Event(event) => {
                            let _ = menu_tx.try_send(MenuInput::Log(event));
                        }
                        LogMessage::LastLine(time) => {
                            changed |= model.debug.last_log_line != Some(time);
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
                if changed {
                    cx.notify();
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
    // The coordinator drains this queue before Done. Do not wait for disk I/O
    // to invalidate the old menu and paste selection.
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
        let feedback = HookFeedback::new(Weak::new(), tx);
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
