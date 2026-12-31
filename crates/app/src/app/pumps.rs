use std::{
    cell::Cell,
    future::Future,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use exile_core::{
    Diagnostic, DiagnosticKind, Severity,
    datapack::DataPack,
    guide::{
        sources::{
            SourceDirs, keep_copy, load_guide, reset_act, reset_act_if_matches, stale_copies,
        },
        view::act_number,
    },
    input::OmniProfile,
    log::LogEvent,
    search_strings::SearchStrings,
    state::{GuideCopies, load_or_default, store::utc_civil},
};
use exile_platform::{
    game,
    hook::{HookEvent, HookHandle, InputRecord},
    keys::last_input_age,
    log_reader::LogMessage,
};
use gpui::{App, AppContext as _, Entity, Task};

use super::{MenuInput, TrackingInput, state_recovery_notice};
use crate::{
    app_update::{ReadyUpdate, UpdateEvent},
    datapack_update::UpdateProgress,
    omni::{self, MenuState, PasteState, TemplateStore, TemplateUpdate, hook_profile},
    paste::PasteWorker,
    session::{CopyNoticeAction, NoticeAction, NoticeLevel, Session, UiNotice},
    ui::{
        DebugState, LastLogLineChanged, SessionModel, settings_window::SettingsStore,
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
                detail_key_len: 0,
                level: NoticeLevel::Info,
                actions: vec![
                    NoticeAction::GuideCopy(CopyNoticeAction::ResetCopy {
                        act,
                        user_hash: copy.user_hash,
                    }),
                    NoticeAction::GuideCopy(CopyNoticeAction::KeepCopy { act }),
                ],
                top_center: false,
                large: false,
                hold_secs: None,
            }
        })
        .collect()
}

pub(super) fn update_pump(
    cx: &mut App,
    updates: UpdateProgress<UpdateEvent>,
    settings: &Entity<SettingsStore>,
    notices: async_channel::Sender<PublishedNotice>,
    menu_tx: async_channel::Sender<MenuInput>,
) {
    settings.update(cx, |settings, cx| {
        settings.track_updates(updates.control);
        cx.notify();
    });
    let settings = settings.downgrade();
    cx.spawn(async move |cx| {
        let mut ready = ReadyUpdate::default();
        while let Ok(event) = updates.states.recv().await {
            if let Some(notice) = event.notice() {
                let _ = notices.try_send(PublishedNotice::capture(notice));
            }
            ready.add(&event);
            let updated = settings.update(cx, |settings, cx| {
                match event {
                    UpdateEvent::App(state) => settings.set_app_state(state),
                    UpdateEvent::Pack(state) => settings.set_datapack_state(state),
                }
                cx.notify();
            });
            if updated.is_err() {
                return;
            }
        }
        // 앱과 데이터 팩을 모두 확인한 뒤에 알려 재시작을 한 번으로 묶는다.
        if !ready.is_empty() {
            let _ = menu_tx.try_send(MenuInput::UpdateReady(ready));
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
        CopyNoticeAction::ResetCopy { act, user_hash } => {
            reset_act_if_matches(act, &files.user_dir, &files.copies_file, stamp, user_hash).map(
                |_| {
                    Some(UiNotice::new(
                        format!("copy-action-{act}"),
                        format!("{act}막 기본 복원"),
                        NoticeLevel::Success,
                    ))
                },
            )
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
    if diagnostics
        .iter()
        .any(|d| d.kind == DiagnosticKind::ConflictingCopies)
    {
        return Vec::new();
    }
    let mut acts: Vec<u8> = diagnostics
        .iter()
        .filter(|d| {
            d.severity == Severity::Error
                && d.kind != DiagnosticKind::ReadBlocked
                && d.file.starts_with(user_dir)
        })
        .filter_map(|d| act_number(&d.file.file_name()?.to_str()?.to_ascii_lowercase()))
        .collect();
    acts.sort_unstable();
    acts.dedup();
    acts
}

/// 되돌리기 실패 알림. 가이드가 켜지면 걷는다.
pub(super) const GUIDE_RESET_NOTICE: &str = "guide-reset";
/// 되돌리기 결과 알림. 가이드가 켜져도 남겨 복원한 막과 백업 위치를 보여 준다.
const GUIDE_RESET_DONE_NOTICE: &str = "guide-reset-done";

/// 가이드가 이미 켜졌으면 늦게 도착한 되돌리기 오류도 띄우지 않는다.
pub(super) fn outdated_guide_retry(notice: &UiNotice, guide_enabled: bool) -> bool {
    guide_enabled && notice.key == GUIDE_RESET_NOTICE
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
    let failure = |text: String, detail: String, can_retry: bool| {
        let mut notice =
            UiNotice::new(GUIDE_RESET_NOTICE, text, NoticeLevel::Error).with_detail(detail);
        if can_retry {
            notice.actions.push(NoticeAction::ResetBrokenGuide);
        }
        notice.actions.push(NoticeAction::DismissGuideError);
        notice
    };
    let Err(diagnostics) = load_guide(&sources, pack) else {
        return UiNotice::new(
            GUIDE_RESET_DONE_NOTICE,
            "되돌릴 오류 사본이 없습니다",
            NoticeLevel::Info,
        );
    };
    let acts = broken_copy_acts(&diagnostics, &files.user_dir);
    if acts.is_empty() {
        return failure(
            "자동으로 되돌릴 수 없습니다. 가이드 파일을 확인하세요".into(),
            crate::watch::diagnostics_text(&diagnostics),
            false,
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
            return failure(
                format!("{act}막 가이드를 되돌리지 못했습니다"),
                detail.join("\n"),
                true,
            );
        }
        done.push(act);
    }
    // 기본 막을 다시 읽어야 다른 사본과의 충돌이 드러날 수 있다.
    if let Err(diagnostics) = load_guide(&sources, pack) {
        return failure(
            crate::copy::notice::guide_reset_incomplete(&names(&done)),
            crate::watch::diagnostics_text(&diagnostics),
            !broken_copy_acts(&diagnostics, &files.user_dir).is_empty(),
        );
    }
    UiNotice::new(
        GUIDE_RESET_DONE_NOTICE,
        format!(
            "{}을 기본 가이드로 되돌렸습니다. 이전 사본은 backup 폴더에 있습니다",
            names(&done)
        ),
        NoticeLevel::Success,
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

// 첫 지역 로그 전에는 활성 슬롯의 저장 지역이 Omni 입력 방식을 정한다.
pub(super) fn observe_hook_profile(
    cx: &mut App,
    model: &Entity<SessionModel>,
    set_profile: impl Fn(OmniProfile) + 'static,
) -> gpui::Subscription {
    cx.observe(model, move |model, cx| {
        set_profile(hook_profile(&model.read(cx).session));
    })
}

#[cfg(test)]
pub(super) fn apply_log_event(
    session: &mut Session,
    event: &LogEvent,
    now: u32,
    hook: Option<&HookHandle>,
) -> bool {
    apply_sampled_log_event(session, event, now, hook, None)
}

pub(super) fn apply_sampled_log_event(
    session: &mut Session,
    event: &LogEvent,
    now: u32,
    hook: Option<&HookHandle>,
    sample: Option<(Instant, bool, Option<Duration>)>,
) -> bool {
    let area_logged = matches!(event, LogEvent::AreaGenerated { .. });
    if (area_logged || matches!(event, LogEvent::LoginServerConnected))
        && let Some((at, foreground, input_age)) = sample
    {
        session.sample_campaign_timer(at, foreground, input_age);
    }
    session.apply_log(event, now);
    if area_logged && let Some(hook) = hook {
        hook.set_omni_profile(hook_profile(session));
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
    epoch: &omni::ForegroundEpoch,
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
    epoch.foreground(on);
    let _ = menu_tx.try_send(MenuInput::Tracking(TrackingInput::Foreground {
        generation: epoch.current(),
        attachment_id,
        on,
        observed_at,
        input_age,
    }));
    true
}

pub(super) fn record_hook_install(debug: &mut DebugState, error: Option<&std::io::Error>) {
    debug.clear_hook();
    debug.key_start_error = error.map(|error| {
        log::warn!("키 입력 감시를 시작하지 못했습니다: {error}");
        error.raw_os_error().map_or_else(
            || crate::startup_messages::io_reason(error.kind()).to_owned(),
            |code| format!("오류 {code}"),
        )
    });
    debug.hook_ready = error.is_none();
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
    let hook = feedback.hook.clone();
    let observer = observe_hook_profile(cx, &model, move |profile| {
        if let Some(hook) = hook.upgrade() {
            hook.set_omni_profile(profile);
        }
    });
    cx.spawn(async move |cx| {
        let _observer = observer;
        while let Ok(first) = rx.recv().await {
            let force_redraw = model.update(cx, |model, cx| {
                let mut changed = false;
                let mut event = Some(first);
                while let Some(next) = event {
                    match next {
                        HookEvent::Foreground(on) => {
                            foreground_epoch.foreground(on);
                            paste_worker.set_foreground(on);
                            let _ =
                                menu_tx.try_send(MenuInput::Tracking(TrackingInput::Foreground {
                                    attachment_id: feedback.attachment_id,
                                    generation: foreground_epoch.current(),
                                    on,
                                    observed_at: Instant::now(),
                                    input_age: last_input_age(),
                                }));
                            changed |= model.debug.game_foreground != on;
                            model.debug.game_foreground = on;
                            log::info!("game foreground={on}");
                        }
                        HookEvent::Action { .. }
                        | HookEvent::Digit { .. }
                        | HookEvent::DismissItemMenu { .. }
                        | HookEvent::EscapeLongPress
                        | HookEvent::ClickOutsideWidget { .. }
                        | HookEvent::Close(_)
                        | HookEvent::GemCutAlt { .. }
                        | HookEvent::StashKey { .. }
                        | HookEvent::Text { .. }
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
                let mut last_line_changed = false;
                let mut event = Some(first);
                while let Some(next) = event {
                    match next {
                        LogMessage::Event(event) => {
                            let _ = menu_tx.try_send(MenuInput::Tracking(TrackingInput::Log {
                                event,
                                attachment_id,
                                observed_at: Instant::now(),
                                foreground: game::foreground_pid() == Some(game_pid),
                                input_age: last_input_age(),
                            }));
                        }
                        LogMessage::LastLine(time) => {
                            last_line_changed |= model.debug.last_log_line != Some(time);
                            model.debug.last_log_line = Some(time);
                        }
                        LogMessage::StartPatch(patch) => {
                            let _ = menu_tx
                                .try_send(MenuInput::Tracking(TrackingInput::StartPatch(patch)));
                        }
                        LogMessage::InitialArea(area) => {
                            let _ =
                                menu_tx.try_send(MenuInput::Tracking(TrackingInput::InitialArea {
                                    attachment_id,
                                    area,
                                }));
                        }
                        LogMessage::Oversized(_) => {
                            let _ = notice_tx.try_send(PublishedNotice::capture(UiNotice::new(
                                "oversized",
                                "로그 줄 크기 초과",
                                NoticeLevel::Error,
                            )));
                        }
                        LogMessage::Status(status) => {
                            let _ =
                                menu_tx.try_send(MenuInput::Tracking(TrackingInput::LogStatus {
                                    attachment_id,
                                    status,
                                }));
                        }
                    }
                    if model.force_redraw {
                        break;
                    }
                    event = rx.try_recv().ok();
                }
                if model.force_redraw && last_line_changed {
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
    reload: WatchResult,
    load_templates: impl Future<Output = TemplateUpdate>,
) -> bool {
    if menu_tx.try_send(MenuInput::Reload(reload)).is_err() {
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
            UiNotice::new("search-reload", "정규식 갱신", NoticeLevel::Info)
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
            if let WatchResult::SearchStrings { result: Ok(_), .. } = result {
                let load_templates = async {
                    let templates = Arc::clone(&templates);
                    cx.background_executor()
                        .spawn(async move { templates.reload_templates() })
                        .await
                };
                if !publish_search_reload(&menu_tx, result, load_templates).await {
                    break;
                }
            } else if menu_tx.try_send(MenuInput::Reload(result)).is_err() {
                break;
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
mod update_tests {
    use super::*;
    use crate::{
        app_update::AppUpdateState,
        datapack_update::{UpdateControl, UpdateState},
    };

    #[gpui::test]
    fn pump_does_not_retain_settings_while_waiting(cx: &mut gpui::TestAppContext) {
        let settings = cx.new(|_| {
            SettingsStore::new(
                exile_core::settings::Settings::default(),
                PathBuf::new(),
                PathBuf::new(),
                |_| Ok(()),
            )
        });
        let weak_settings = settings.downgrade();
        let (tx, states) = async_channel::unbounded();
        let (notice_tx, _notices) = async_channel::unbounded();
        let (menu_tx, menu) = async_channel::unbounded();
        let (control, _registration) = UpdateControl::new();
        cx.update(|cx| {
            update_pump(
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

        tx.try_send(UpdateEvent::Pack(UpdateState::Ready {
            patch: "test".into(),
        }))
        .unwrap();
        drop(tx);
        cx.run_until_parked();
        assert!(matches!(
            menu.try_recv(),
            Err(async_channel::TryRecvError::Closed)
        ));
    }

    #[gpui::test]
    fn pump_reports_everything_ready_once_after_the_last_update(cx: &mut gpui::TestAppContext) {
        let settings = cx.new(|_| {
            SettingsStore::new(
                exile_core::settings::Settings::default(),
                PathBuf::new(),
                PathBuf::new(),
                |_| Ok(()),
            )
        });
        let (tx, states) = async_channel::unbounded();
        let (notice_tx, notices) = async_channel::unbounded();
        let (menu_tx, menu) = async_channel::unbounded();
        let (control, _registration) = UpdateControl::new();
        cx.update(|cx| {
            update_pump(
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
        let app = AppUpdateState::Ready {
            version: "0.2.0".into(),
        };
        let mut expected = ReadyUpdate::default();
        for (event, notified) in [
            (UpdateEvent::App(app.clone()), false),
            (UpdateEvent::Pack(UpdateState::Failed("test".into())), true),
            (UpdateEvent::Pack(UpdateState::NeedsNewerApp), true),
            (
                UpdateEvent::Pack(UpdateState::Ready {
                    patch: "test".into(),
                }),
                false,
            ),
        ] {
            tx.try_send(event.clone()).unwrap();
            cx.run_until_parked();
            expected.add(&event);
            assert_eq!(notices.try_recv().is_ok(), notified, "{event:?}");
            assert!(notices.is_empty() && menu.is_empty(), "{event:?}");
            settings.read_with(cx, |s, _| {
                assert_eq!(s.app_state(), Some(&app));
                if let UpdateEvent::Pack(state) = &event {
                    assert_eq!(s.datapack_state(), Some(state));
                }
            });
        }

        drop(tx);
        cx.run_until_parked();
        assert!(matches!(menu.try_recv(), Ok(MenuInput::UpdateReady(ready)) if ready == expected));
        assert!(menu.try_recv().is_err());
    }
}
