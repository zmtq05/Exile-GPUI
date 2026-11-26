use std::{
    future::Future,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, SystemTime},
};

use exile_core::{
    guide::sources::{keep_copy, reset_act, stale_copies},
    input::{Action, ActionKey, OmniProfile},
    log::LogEvent,
    search_strings::SearchStrings,
    state::{GuideCopies, load_or_default, store::utc_civil},
};
use exile_platform::{
    hook::{HookEvent, HookHandle, tick_ms},
    log_reader::LogMessage,
};
use gpui::{App, AppContext as _, Entity, Task};

use super::{MenuInput, OmniInput};
use crate::{
    omni::{self, MenuState, PasteState, TemplateStore, TemplateUpdate},
    paste::PasteWorker,
    session::{NoticeAction, NoticeLevel, Session, UiNotice},
    ui::{DebugState, SessionModel, acquire_popup::Input as AcquireInput, toast::PublishedNotice},
    watch::{self, WatchResult},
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
                text: format!("기본 가이드 {act}막이 바뀌었습니다. 사용자 사본은 이전 기준입니다"),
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
                    format!("{act}막을 기본 가이드로 되돌렸습니다"),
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

pub(super) fn connect_hook<H: OmniProfileSink>(
    created: std::io::Result<(H, async_channel::Receiver<HookEvent>)>,
    session: &Session,
    debug: &mut DebugState,
) -> std::io::Result<(H, async_channel::Receiver<HookEvent>)> {
    debug.key_start_error = created.as_ref().err().map(ToString::to_string);
    let (hook, rx) = created?;
    restore_hook_profile(session, &hook);
    Ok((hook, rx))
}

pub(super) fn hook_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<HookEvent>,
    menu_tx: async_channel::Sender<MenuInput>,
    paste_worker: Rc<PasteWorker>,
    foreground_epoch: Rc<omni::ForegroundEpoch>,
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
                                view_generation: model.session.view_generation(),
                            }));
                        }
                        HookEvent::Action { .. }
                        | HookEvent::DismissItemMenu { .. }
                        | HookEvent::Mouse(_)
                        | HookEvent::ModeEnded(_) => {
                            let _ = menu_tx.try_send(MenuInput::Hook {
                                event: next,
                                generation: foreground_epoch.current(),
                            });
                        }
                        HookEvent::Record(_) => {}
                    }
                    match next {
                        HookEvent::Action { action, .. } => {
                            model.session.apply_action(action, tick_ms());
                            let (max, display) = model.session.max_and_display();
                            log::info!(
                                "action {:?} {:?}: max={max} display={display}",
                                action.key,
                                action.phase
                            );
                        }
                        HookEvent::Foreground(on) => {
                            model.debug.game_foreground = on;
                            log::info!("game foreground={on}");
                        }
                        HookEvent::Record(record) => model.debug.push_record(record),
                        HookEvent::AcquireDigit { .. }
                        | HookEvent::DismissItemMenu { .. }
                        | HookEvent::Mouse(_)
                        | HookEvent::ModeEnded(_) => {}
                    }
                    if model.force_redraw {
                        break;
                    }
                    event = rx.try_recv().ok();
                }
                cx.notify();
                model.force_redraw
            });
            // 한 update 안의 notify는 합쳐진다. 강제 모드는 이벤트마다 update를 끝내고
            // 전경 실행기를 양보해 그 사이 렌더링이 실행될 기회를 준다.
            if force_redraw {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
        }
    })
}

pub(super) fn log_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<LogMessage>,
    notice_tx: async_channel::Sender<PublishedNotice>,
    hook: Weak<dyn OmniProfileSink>,
    menu_tx: async_channel::Sender<MenuInput>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(first) = rx.recv().await {
            let force_redraw = model.update(cx, |model, cx| {
                let mut event = Some(first);
                let mut changed = false;
                while let Some(next) = event {
                    // 줄 시각만 바뀐 것은 다시 그릴 이유가 아니다. 디버그 패널은 통계 갱신 때 읽는다.
                    changed |= !matches!(next, LogMessage::LastLine(_));
                    match next {
                        LogMessage::Event(event) => {
                            let area_logged = matches!(&event, LogEvent::AreaGenerated { .. });
                            let was_coast = model.session.on_coast();
                            model.session.apply_log(&event, tick_ms());
                            if area_logged && !was_coast && model.session.on_coast() {
                                let _ = menu_tx.try_send(MenuInput::CoastEntered);
                            }
                            if area_logged && let Some(hook) = hook.upgrade() {
                                restore_hook_profile(&model.session, &*hook);
                            }
                            let (max, display) = model.session.max_and_display();
                            log::info!(
                                "log applied: max={max} display={display} area={}",
                                model.session.last_area().map_or("-", |a| a.0.as_str())
                            );
                        }
                        LogMessage::LastLine(time) => model.debug.last_log_line = Some(time),
                        LogMessage::StartPatch(patch) => {
                            model.session.apply_start_patch(patch.as_deref());
                            log::info!("start patch={}", patch.as_deref().unwrap_or("unknown"));
                        }
                        LogMessage::Oversized(_) => {
                            let _ = notice_tx.try_send(PublishedNotice::capture(UiNotice::new(
                                "oversized",
                                "로그 줄 크기 초과",
                                NoticeLevel::Error,
                            )));
                        }
                        LogMessage::Error(error) => log::error!("로그 읽기 실패: {error}"),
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
            UiNotice::new(
                "search-reload",
                "검색 문자열을 다시 읽었습니다",
                NoticeLevel::Info,
            )
        }
        Err(notice) => {
            log::warn!("{}", notice.text);
            notice
        }
    }
}

pub(super) fn watch_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<WatchResult>,
    menu_tx: async_channel::Sender<MenuInput>,
    notice_tx: async_channel::Sender<PublishedNotice>,
    templates: Arc<TemplateStore>,
    copy_tx: Option<async_channel::Sender<CopyNoticeInput>>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(result) = rx.recv().await {
            let notice = match result {
                WatchResult::Guide(result) => {
                    let (notice, applied) = model.update(cx, |model, cx| {
                        let generation = model.session.view_generation();
                        let notice = watch::apply_guide_reload(&mut model.session, result);
                        let applied = model.session.view_generation() != generation;
                        cx.notify();
                        (notice, applied)
                    });
                    if !applied && menu_tx.try_send(MenuInput::GuideReloadFailed).is_err() {
                        break;
                    }
                    if let Some(tx) = &copy_tx {
                        let _ = tx.try_send(CopyNoticeInput::Recheck);
                    }
                    notice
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
            };
            if notice_tx
                .try_send(PublishedNotice::capture(notice))
                .is_err()
            {
                break;
            }
        }
    })
}
