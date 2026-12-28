//! 본 UI를 시작하기 전에 데이터 팩을 준비한다. 팩을 바로 읽을 수 있으면 창을 띄우지 않는다.

use std::{io, path::Path, pin::pin};

use anyhow::{Context as _, Result, anyhow};
use exile_core::{
    datapack::{LoadError, manifest::ManifestError},
    paths::datapack_dir_name,
    settings::{Paths, Settings},
};
use exile_platform::instance::{open_folder, open_url};
use futures::future::{Either, select};
use gpui::AsyncApp;

use super::startup::{PublicStartupError, load_settings, startup_game};
use crate::{
    app_update::{AppSource, AppUpdateState, LATEST_RELEASE_URL, UpdateEvent},
    copy::notice,
    datapack_update::{
        PackJob, PackSource, UpdateProgress, UpdateState, UpdateWorker, apply_staged,
    },
    dirs::AppDirs,
    overlay::{OverlayHandle, OverlayWindow},
    pack_loader::{executable_directory, load_local_pack, load_when_unblocked, pack_load_failure},
    session::{NoticeLevel, UiNotice},
    ui::startup_window::{StartupInput, StartupState, StartupWindow},
};

pub(super) use crate::pack_loader::PreparedPack;

pub(super) enum PackEvent {
    Progress(UpdateEvent),
    /// 사용자가 설정을 고치고 재시도할 수 있는 팩 오류.
    Failed(anyhow::Error),
    /// 팩이 요구한 새 앱을 받아 두었거나 설정에서 게임이 바뀌었다. 재시작하지 못하면 이 오류를 보인다.
    Restart(anyhow::Error),
    /// `Ok(None)`은 사용자가 취소한 것이다. 세션 복원 오류는 기존처럼 시작을 중단한다.
    Finished(Result<Option<Box<super::Startup>>>),
}

pub(super) struct ReadyToLaunch {
    pub(super) startup: Box<super::Startup>,
    /// 본 UI의 창이 열린 뒤 닫아야 한다. 마지막 창이 닫히면 GPUI가 앱을 끝낸다.
    pub(super) window: Option<OverlayWindow<StartupWindow>>,
}

fn prepare_pack(
    job: &PackJob<'_>,
    exe_dir: &Path,
    paths: &Paths,
    settings_failed: bool,
) -> Result<Option<PreparedPack>> {
    if job.stop_requested() {
        return Ok(None);
    }
    let PackSource { home, game, .. } = job.source;
    let override_dir = (!paths.datapack_dir.is_empty()).then(|| Path::new(&paths.datapack_dir));
    if let Some((pack, pack_source)) = load_local_pack(exe_dir, home, *game, override_dir)? {
        log::info!("데이터 팩 자동 확인을 건너뜁니다 (지정 폴더 또는 번들)");
        return Ok(Some(PreparedPack {
            pack,
            pack_source,
            notices: Vec::new(),
            check_for_update: false,
        }));
    }

    // 이전 버전에서 이미 가져온 가이드는 예약 팩 적용이나 복구보다 먼저 보호한다.
    let paused = if settings_failed {
        Some(crate::copy::notice::SETTINGS_UPDATE_PAUSED)
    } else if crate::dirs::guide_at_risk(home, *game, &paths.guide_dir) {
        Some(crate::copy::notice::GUIDE_UPDATE_PAUSED)
    } else {
        None
    };
    let wait_for_retry = |delay| job.wait_for_retry(delay);
    if let Some(message) = paused {
        let dir = home.join(datapack_dir_name(*game));
        let Some(pack) = load_when_unblocked(&dir, *game, wait_for_retry) else {
            return Ok(None);
        };
        let pack = pack.map_err(|error| {
            if matches!(error, LoadError::NewerFormat { .. }) {
                return crate::datapack_update::needs_newer_app();
            }
            let reason = pack_load_failure(&error, &dir);
            PublicStartupError(format!("{reason}. {message}")).into()
        })?;
        return Ok(Some(PreparedPack {
            pack,
            pack_source: "사용자 폴더",
            notices: vec![UiNotice::new(
                "datapack-paused",
                message,
                NoticeLevel::Warning,
            )],
            check_for_update: false,
        }));
    }
    job.load_managed(apply_staged(home, *game), wait_for_retry)
}

/// 같은 스레드에서 재시도 설정과 팩, 세션까지 읽는다. 팩이 새 앱을 요구하면 앱을 먼저 업데이트한다. 작업이 끝날 때까지 시작 창은 닫기를 받는다.
pub(super) fn spawn_prepare(
    source: PackSource,
    app: Option<AppSource>,
    initial: Option<(Settings, Vec<UiNotice>)>,
    previous_crash: bool,
) -> (UpdateWorker, UpdateProgress<PackEvent>) {
    spawn_prepare_with_dir(source, app, initial, previous_crash, executable_directory)
}

fn spawn_prepare_with_dir(
    source: PackSource,
    app: Option<AppSource>,
    initial: Option<(Settings, Vec<UiNotice>)>,
    previous_crash: bool,
    exe_dir: impl FnOnce() -> Result<std::path::PathBuf> + Send + 'static,
) -> (UpdateWorker, UpdateProgress<PackEvent>) {
    UpdateWorker::spawn(
        "datapack-startup",
        move |worker, cancelled, send| {
            let dirs = AppDirs::new(source.home.clone(), source.game);
            let (settings, mut notices) = initial.unwrap_or_else(|| {
                let mut notices = Vec::new();
                let mut settings = load_settings(&dirs.settings_file, &mut notices);
                settings.game = startup_game(&source.home, &settings.paths).0;
                (settings, notices)
            });
            if settings.game != source.game {
                // 게임별 폴더와 업데이트 대상도 새로 정해야 한다.
                let error = PublicStartupError(notice::GAME_SWITCH_FAILED.into());
                return send(PackEvent::Restart(error.into()));
            }
            let report = |state| send(PackEvent::Progress(UpdateEvent::Pack(state)));
            let job = PackJob::new(&source, worker, cancelled.clone(), &report);
            let settings_failed = notices
                .iter()
                .any(|notice| notice.key == super::SETTINGS_ERROR_KEY);
            let prepared = exe_dir()
                .and_then(|exe_dir| prepare_pack(&job, &exe_dir, &settings.paths, settings_failed));
            let event = match prepared {
                Err(error)
                    if needs_newer_app(&error)
                        && let Some(app) = app =>
                {
                    let report = |state| send(PackEvent::Progress(UpdateEvent::App(state)));
                    match app.stage_update(worker, &cancelled, &report) {
                        AppUpdateState::Ready { .. } => PackEvent::Restart(error),
                        AppUpdateState::Cancelled => PackEvent::Finished(Ok(None)),
                        AppUpdateState::Checking
                        | AppUpdateState::Downloading { .. }
                        | AppUpdateState::Verifying
                        | AppUpdateState::UpToDate
                        | AppUpdateState::NotWritable { .. }
                        | AppUpdateState::CheckFailed(_)
                        | AppUpdateState::Failed(_) => PackEvent::Failed(error),
                    }
                }
                Err(error) => PackEvent::Failed(error),
                Ok(Some(pack)) if !job.stop_requested() => {
                    if previous_crash {
                        notices.push(super::crash_notice());
                    }
                    let startup = super::load_startup(&dirs, settings, notices, pack);
                    PackEvent::Finished(startup.map(|startup| Some(Box::new(startup))))
                }
                Ok(_) => PackEvent::Finished(Ok(None)),
            };
            send(event);
        },
        startup_spawn_error,
    )
}

fn startup_spawn_error(error: std::io::Error, _: async_channel::Sender<PackEvent>) {
    log::error!("데이터 팩 준비 작업을 시작하지 못했습니다 ({error})");
}

struct Screen<O> {
    game: exile_core::game::Game,
    open: O,
    window: Option<OverlayWindow<StartupWindow>>,
    sender: async_channel::Sender<StartupInput>,
}

impl<O> Screen<O>
where
    O: AsyncFnMut(
        &mut AsyncApp,
        StartupWindow,
        async_channel::Sender<StartupInput>,
    ) -> Result<OverlayWindow<StartupWindow>>,
{
    async fn show(
        &mut self,
        cx: &mut AsyncApp,
        state: StartupState,
    ) -> Result<OverlayHandle<StartupWindow>> {
        if let Some(window) = &self.window {
            let handle = window.handle();
            handle.update(cx, |view, _, cx| view.set_state(state, cx))?;
            return Ok(handle);
        }
        let view = StartupWindow::new(self.game, state, self.sender.clone());
        let window = (self.open)(cx, view, self.sender.clone())
            .await
            .context(PublicStartupError("시작 창을 표시하지 못했습니다".into()))?;
        let handle = window.handle();
        self.window = Some(window);
        Ok(handle)
    }
}

/// `None`은 사용자가 취소하거나 종료를 고른 것이다.
pub(super) async fn prepare(
    cx: &mut AsyncApp,
    source: &PackSource,
    open: impl AsyncFnMut(
        &mut AsyncApp,
        StartupWindow,
        async_channel::Sender<StartupInput>,
    ) -> Result<OverlayWindow<StartupWindow>>,
    mut start: impl FnMut() -> UpdateProgress<PackEvent>,
    restart: impl Fn() -> io::Result<()> + Clone + Send + 'static,
) -> Result<Option<ReadyToLaunch>> {
    let (sender, inputs) = async_channel::unbounded();
    let mut screen = Screen {
        game: source.game,
        open,
        window: None,
        sender,
    };
    // 이전 화면의 다른 입력은 버리되 닫기는 결과와 함께 왔어도 따른다.
    let close_pending =
        || std::iter::from_fn(|| inputs.try_recv().ok()).any(|input| input == StartupInput::Close);
    loop {
        let progress = start();
        let mut closing = false;
        let error = loop {
            match select(pin!(progress.states.recv()), pin!(inputs.recv())).await {
                Either::Left((Ok(PackEvent::Progress(state)), _)) => {
                    if !closing {
                        screen.show(cx, working(&state)).await?;
                    }
                }
                Either::Left((Ok(PackEvent::Finished(result)), _)) => {
                    if closing || close_pending() {
                        return Ok(None);
                    }
                    return Ok(result?.map(|startup| ReadyToLaunch {
                        startup,
                        window: screen.window,
                    }));
                }
                Either::Left((Ok(PackEvent::Restart(error)), _)) => {
                    // 새 프로세스를 띄운 뒤에는 종료를 되돌릴 수 없으므로 먼저 닫기를 확인한다.
                    if closing || close_pending() {
                        return Ok(None);
                    }
                    let restart = restart.clone();
                    match cx
                        .background_executor()
                        .spawn(async move { restart() })
                        .await
                    {
                        Ok(()) => return Ok(None),
                        Err(spawn) => {
                            log::warn!("새 앱으로 재시작하지 못했습니다 ({:?})", spawn.kind());
                            break error;
                        }
                    }
                }
                Either::Left((Ok(PackEvent::Failed(error)), _)) => break error,
                Either::Left((Err(_), _)) => {
                    break anyhow!(PublicStartupError(
                        "데이터 팩 준비 작업이 중단되었습니다".into()
                    ));
                }
                Either::Right((Ok(StartupInput::Close), _)) => {
                    closing = true;
                    progress.control.cancel();
                    let state = StartupState::Working {
                        text: "작업이 끝나면 종료합니다".into(),
                        progress: None,
                        can_cancel: false,
                    };
                    screen.show(cx, state).await?;
                }
                // 이전 실패 화면에서 온 입력이다.
                Either::Right((
                    Ok(StartupInput::Retry | StartupInput::OpenFolder | StartupInput::OpenReleases)
                    | Err(_),
                    _,
                )) => {}
            }
        };
        if closing || close_pending() {
            return Ok(None);
        }
        let failed = failed(&error);
        if let StartupState::Failed { message, .. } = &failed {
            log::error!("{message}");
        }
        let window = screen.show(cx, failed).await.map_err(|window_error| {
            // 버튼을 누를 창이 없으면 이유를 오류 대화상자로 알리고 끝낸다.
            log::error!("시작 창 표시 실패: {window_error:#}");
            error
        })?;
        loop {
            match inputs.recv().await.context("시작 창 입력이 끊겼습니다")? {
                StartupInput::Close => return Ok(None),
                StartupInput::Retry => break,
                StartupInput::OpenFolder => {
                    let home = source.home.clone();
                    window.update(cx, |view, _, cx| {
                        view.open_link(
                            notice::SETTINGS_FOLDER_OPEN_FAILED,
                            move || open_folder(&home),
                            cx,
                        );
                    })?;
                }
                StartupInput::OpenReleases => {
                    window.update(cx, |view, _, cx| {
                        view.open_link(
                            notice::RELEASES_OPEN_FAILED,
                            || open_url(LATEST_RELEASE_URL),
                            cx,
                        );
                    })?;
                }
            }
        }
        // 같은 화면에서 이미 받은 종료 입력이 있으면 새 작업을 시작하지 않는다.
        if close_pending() {
            return Ok(None);
        }
        let reading = StartupState::Working {
            text: "데이터 팩을 읽는 중".into(),
            progress: None,
            can_cancel: true,
        };
        screen.show(cx, reading).await?;
    }
}

fn working(event: &UpdateEvent) -> StartupState {
    let installing = matches!(
        event,
        UpdateEvent::Pack(UpdateState::Installing) | UpdateEvent::App(AppUpdateState::Verifying)
    );
    StartupState::Working {
        text: event.text(),
        progress: if installing {
            Some(1.)
        } else {
            event.fraction()
        },
        can_cancel: true,
    }
}

fn needs_newer_app(error: &anyhow::Error) -> bool {
    error.downcast_ref() == Some(&ManifestError::NeedsNewerApp)
}

fn failed(error: &anyhow::Error) -> StartupState {
    StartupState::Failed {
        message: error.downcast_ref::<PublicStartupError>().map_or_else(
            || "데이터 팩을 준비하지 못했습니다".to_owned(),
            ToString::to_string,
        ),
        needs_newer_app: needs_newer_app(error),
    }
}

#[cfg(test)]
mod tests;
