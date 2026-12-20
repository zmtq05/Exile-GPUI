//! 본 UI를 시작하기 전에 데이터 팩을 준비한다. 팩을 바로 읽을 수 있으면 창을 띄우지 않는다.

use std::{path::Path, pin::pin, rc::Rc, sync::Arc, thread};

use anyhow::{Context as _, Result, anyhow};
use exile_core::{datapack::DataPack, datapack::manifest::ManifestError, settings::Settings};
use exile_platform::instance::{open_folder, open_url};
use futures::future::{Either, select};
use gpui::AsyncApp;

use super::startup::{PublicStartupError, load_launch_pack, load_managed_pack, load_settings};
use crate::{
    datapack_update::{
        PackJob, PackSource, UpdateControl, UpdateState, UpdateWorker, applied_notice,
        apply_staged, has_user_pack,
    },
    dirs::{AppDirs, manages_pack},
    overlay::OverlayWindow,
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
    /// `Ok(None)`은 사용자가 취소한 것이다.
    Finished(Result<Option<Box<PreparedPack>>>),
}

/// 실패 뒤 다시 시도하면 설정 파일도 다시 읽으므로, 마지막에 쓴 설정과 알림을 함께 돌려준다.
pub(super) struct ReadyToLaunch {
    pub(super) settings: Settings,
    pub(super) settings_notices: Vec<UiNotice>,
    pub(super) prepared: PreparedPack,
    /// 본 UI의 창이 열린 뒤 닫아야 한다. 마지막 창이 닫히면 GPUI가 앱을 끝낸다.
    pub(super) window: Option<OverlayWindow<StartupWindow>>,
}

fn prepare_pack(
    job: &PackJob<'_>,
    exe_dir: &Path,
    datapack_dir: &str,
) -> Result<Option<PreparedPack>> {
    let PackSource { home, game, .. } = job.source;
    let override_dir = (!datapack_dir.is_empty()).then(|| Path::new(datapack_dir));
    if !manages_pack(exe_dir, override_dir, *game) {
        log::info!("데이터 팩 자동 확인을 건너뜁니다 (지정 폴더 또는 번들)");
        let (pack, pack_source) = load_launch_pack(home, *game, override_dir)?;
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
    if !has_user_pack(home, *game) {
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

/// 작업 스레드가 끝나면 마지막으로 `Finished`를 보낸다. 패닉하면 보내지 못하고 채널만 닫힌다.
/// 돌려준 `UpdateWorker`를 놓으면 작업을 취소하고 끝나기를 기다린다.
pub(super) fn spawn_prepare<G>(
    source: PackSource,
    datapack_dir: String,
    guard: Rc<G>,
) -> (
    UpdateWorker<G>,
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
            let report = |state| {
                let _ = sender.send_blocking(PackEvent::Progress(state));
            };
            let job = PackJob::new(&source, &worker, registration, &report);
            let prepared = super::startup::executable_directory()
                .and_then(|exe_dir| prepare_pack(&job, &exe_dir, &datapack_dir));
            let _ =
                sender.send_blocking(PackEvent::Finished(prepared.map(|pack| pack.map(Box::new))));
        });
    if let Err(error) = &spawned {
        log::error!(
            "데이터 팩 준비 작업을 시작하지 못했습니다 ({:?})",
            error.kind()
        );
    }
    let worker = UpdateWorker::new(Arc::clone(&control), spawned.ok(), guard);
    (worker, control, events)
}

struct Screen<O> {
    source: PackSource,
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
        let view = StartupWindow::new(self.source.game, state, self.sender.clone());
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
    source: PackSource,
    mut settings: Settings,
    mut settings_notices: Vec<UiNotice>,
    open: impl FnMut(
        &mut AsyncApp,
        StartupWindow,
        async_channel::Sender<StartupInput>,
    ) -> Result<OverlayWindow<StartupWindow>>,
    mut start: impl FnMut(
        PackSource,
        String,
    ) -> (Arc<UpdateControl>, async_channel::Receiver<PackEvent>),
) -> Result<Option<ReadyToLaunch>> {
    let (sender, inputs) = async_channel::unbounded();
    let mut screen = Screen {
        source: source.clone(),
        open,
        window: None,
        sender,
    };
    loop {
        let (control, events) = start(source.clone(), settings.paths.datapack_dir.clone());
        let mut closing = false;
        let finished = loop {
            match select(pin!(events.recv()), pin!(inputs.recv())).await {
                Either::Left((Ok(PackEvent::Progress(state)), _)) => {
                    if !closing {
                        screen.show(cx, working(&state))?;
                    }
                }
                Either::Left((Ok(PackEvent::Finished(result)), _)) => break result,
                Either::Left((Err(_), _)) => {
                    break Err(anyhow!(PublicStartupError(
                        "데이터 팩 준비 작업이 중단되었습니다".into()
                    )));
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
        // 결과와 함께 도착한 입력은 이전 화면의 것이다. 닫기만 따르고 나머지는 버린다.
        while let Ok(input) = inputs.try_recv() {
            closing |= input == StartupInput::Close;
        }
        if closing {
            return Ok(None);
        }
        let error = match finished {
            Ok(Some(prepared)) => {
                return Ok(Some(ReadyToLaunch {
                    settings,
                    settings_notices,
                    prepared: *prepared,
                    window: screen.window,
                }));
            }
            Ok(None) => return Ok(None),
            Err(error) => error,
        };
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
        // 안내에 따라 [paths] datapack_dir를 고치고 다시 시도할 수 있다.
        settings_notices.clear();
        settings = load_settings(&AppDirs::settings_path(&source.home), &mut settings_notices);
        settings.game = source.game;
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
