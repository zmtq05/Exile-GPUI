//! 본 UI를 시작하기 전에 데이터 팩을 준비한다. 팩을 바로 읽을 수 있으면 창을 띄우지 않는다.

use std::{path::Path, pin::pin, sync::Arc, thread};

use anyhow::{Context as _, Result, anyhow};
use exile_core::{datapack::DataPack, datapack::manifest::ManifestError, settings::Settings};
use exile_platform::instance::{open_folder, open_url};
use futures::future::{Either, select};
use gpui::AsyncApp;

use super::startup::{PublicStartupError, load_settings};
use crate::{
    datapack_update::{
        PackJob, PackSource, UpdateControl, UpdateState, UpdateWorker, applied_notice,
        apply_staged, has_user_pack,
    },
    dirs::AppDirs,
    overlay::OverlayWindow,
    pack_loader::{executable_directory, load_local_pack, load_managed_pack},
    session::UiNotice,
    ui::startup_window::{StartupInput, StartupState, StartupWindow},
};

const APP_RELEASES_URL: &str = "https://github.com/zmtq05/Exile-GPUI/releases/latest";

#[derive(Debug)]
pub(super) struct PreparedPack {
    pub(super) pack: DataPack,
    pub(super) pack_source: &'static str,
    pub(super) notices: Vec<UiNotice>,
    /// 이번 실행에서 아직 새 팩을 확인하지 않았다.
    pub(super) check_for_update: bool,
}

pub(super) enum PackEvent {
    Progress(UpdateState),
    /// 사용자가 설정을 고치고 재시도할 수 있는 팩 오류.
    Failed(anyhow::Error),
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
    datapack_dir: &str,
) -> Result<Option<PreparedPack>> {
    if job.stop_requested() {
        return Ok(None);
    }
    let PackSource { home, game, .. } = job.source;
    let override_dir = (!datapack_dir.is_empty()).then(|| Path::new(datapack_dir));
    if let Some((pack, pack_source)) = load_local_pack(exe_dir, home, *game, override_dir)? {
        log::info!("데이터 팩 자동 확인을 건너뜁니다 (지정 폴더 또는 번들)");
        return Ok(Some(PreparedPack {
            pack,
            pack_source,
            notices: Vec::new(),
            check_for_update: false,
        }));
    }
    let mut notices = Vec::new();
    let mut staged_apply_failed = false;
    let applied = apply_staged(home, *game).unwrap_or_else(|notice| {
        staged_apply_failed = true;
        notices.push(notice);
        false
    });
    let mut update_attempted = applied;
    if !has_user_pack(home, *game)? {
        let Some(notice) = job.first_install()? else {
            return Ok(None);
        };
        update_attempted = true;
        notices.push(notice);
    }
    let mut repair_notices = Vec::new();
    let loaded = load_managed_pack(home, *game, &mut repair_notices, || {
        job.repair(&mut update_attempted)
    })?;
    let Some((pack, pack_source)) = loaded else {
        return Ok(None);
    };
    if applied && repair_notices.is_empty() {
        repair_notices.push(applied_notice(&pack.meta.patch));
    }
    notices.extend(repair_notices);
    Ok(Some(PreparedPack {
        pack,
        pack_source,
        notices,
        check_for_update: !staged_apply_failed && !update_attempted,
    }))
}

/// 같은 스레드에서 재시도 설정과 팩, 세션까지 읽는다. 작업이 끝날 때까지 시작 창은 닫기를 받는다.
pub(super) fn spawn_prepare(
    source: PackSource,
    initial: Option<(Settings, Vec<UiNotice>)>,
    previous_crash: bool,
) -> (
    UpdateWorker,
    Arc<UpdateControl>,
    async_channel::Receiver<PackEvent>,
) {
    let (control, registration) = UpdateControl::new();
    let control = Arc::new(control);
    let (sender, events) = async_channel::unbounded();
    let worker = Arc::clone(&control);
    let spawned = thread::Builder::new()
        .name("datapack-startup".into())
        .spawn(move || {
            let dirs = AppDirs::new(source.home.clone(), source.game);
            let (settings, mut notices) = initial.unwrap_or_else(|| {
                let mut notices = Vec::new();
                let mut settings = load_settings(&dirs.settings_file, &mut notices);
                settings.game = source.game;
                (settings, notices)
            });
            let report = |state| {
                let _ = sender.try_send(PackEvent::Progress(state));
            };
            let job = PackJob::new(&source, &worker, registration, &report);
            let prepared = executable_directory()
                .and_then(|exe_dir| prepare_pack(&job, &exe_dir, &settings.paths.datapack_dir));
            let event = match prepared {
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
            let _ = sender.try_send(event);
        });
    if let Err(error) = &spawned {
        log::error!(
            "데이터 팩 준비 작업을 시작하지 못했습니다 ({:?})",
            error.kind()
        );
    }
    let worker = UpdateWorker::new(Arc::clone(&control), spawned.ok());
    (worker, control, events)
}

struct Screen<O> {
    game: exile_core::game::Game,
    open: O,
    window: Option<OverlayWindow<StartupWindow>>,
    sender: async_channel::Sender<StartupInput>,
}

impl<O> Screen<O>
where
    O: FnMut(
        &mut AsyncApp,
        StartupWindow,
        async_channel::Sender<StartupInput>,
    ) -> Result<OverlayWindow<StartupWindow>>,
{
    fn show(&mut self, cx: &mut AsyncApp, state: StartupState) -> Result<()> {
        if let Some(window) = &self.window {
            return window
                .handle()
                .update(cx, |view, _, cx| view.set_state(state, cx));
        }
        let view = StartupWindow::new(self.game, state, self.sender.clone());
        let closes = self.sender.clone();
        self.window = Some(
            (self.open)(cx, view, closes)
                .context(PublicStartupError("시작 창을 표시하지 못했습니다".into()))?,
        );
        Ok(())
    }
}

/// `None`은 사용자가 취소하거나 종료를 고른 것이다.
pub(super) async fn prepare(
    cx: &mut AsyncApp,
    source: &PackSource,
    open: impl FnMut(
        &mut AsyncApp,
        StartupWindow,
        async_channel::Sender<StartupInput>,
    ) -> Result<OverlayWindow<StartupWindow>>,
    mut start: impl FnMut() -> (Arc<UpdateControl>, async_channel::Receiver<PackEvent>),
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
        let (control, events) = start();
        let mut closing = false;
        let error = loop {
            match select(pin!(events.recv()), pin!(inputs.recv())).await {
                Either::Left((Ok(PackEvent::Progress(state)), _)) => {
                    if !closing {
                        screen.show(cx, working(&state))?;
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
                Either::Left((Ok(PackEvent::Failed(error)), _)) => break error,
                Either::Left((Err(_), _)) => {
                    break anyhow!(PublicStartupError(
                        "데이터 팩 준비 작업이 중단되었습니다".into()
                    ));
                }
                Either::Right((Ok(StartupInput::Close), _)) => {
                    closing = true;
                    control.cancel();
                    let state = StartupState::Working {
                        text: "작업이 끝나면 종료합니다".into(),
                        progress: None,
                        can_cancel: false,
                    };
                    screen.show(cx, state)?;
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
        if let Err(window_error) = screen.show(cx, failed) {
            // 버튼을 누를 창이 없으면 이유를 오류 대화상자로 알리고 끝낸다.
            log::error!("시작 창 표시 실패: {window_error:#}");
            return Err(error);
        }
        loop {
            match inputs.recv().await.context("시작 창 입력이 끊겼습니다")? {
                StartupInput::Close => return Ok(None),
                StartupInput::Retry => break,
                StartupInput::OpenFolder => {
                    let home = source.home.clone();
                    open_in_background(cx, "설정 폴더", move || open_folder(&home));
                }
                StartupInput::OpenReleases => {
                    open_in_background(cx, "다운로드 페이지", || open_url(APP_RELEASES_URL));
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
        screen.show(cx, reading)?;
    }
}

fn open_in_background<E: Send + 'static>(
    cx: &AsyncApp,
    target: &'static str,
    open: impl FnOnce() -> Result<(), E> + Send + 'static,
) {
    cx.background_executor()
        .spawn(async move {
            if open().is_err() {
                log::warn!("{target}를 열지 못했습니다");
            }
        })
        .detach();
}

fn working(state: &UpdateState) -> StartupState {
    let progress = match state {
        UpdateState::Downloading { received, total } if *total > 0 => {
            Some(*received as f32 / *total as f32)
        }
        UpdateState::Installing => Some(1.),
        _ => None,
    };
    StartupState::Working {
        text: state.text(),
        progress,
        can_cancel: true,
    }
}

fn failed(error: &anyhow::Error) -> StartupState {
    StartupState::Failed {
        message: error.downcast_ref::<PublicStartupError>().map_or_else(
            || "데이터 팩을 준비하지 못했습니다".to_owned(),
            ToString::to_string,
        ),
        needs_newer_app: error.downcast_ref() == Some(&ManifestError::NeedsNewerApp),
    }
}

#[cfg(test)]
mod tests;
