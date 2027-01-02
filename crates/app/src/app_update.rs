//! 새 앱 버전을 실행 파일 옆에 받아 두고, 데이터 팩 갱신과 한 작업으로 묶는다.
//!
//! 파일 교체는 `exile_core::app_release`가, 재시작 시점은 코디네이터가 맡는다.

use std::{
    io::{self, Read as _, Seek as _},
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use exile_core::app_release::{AppFolder, AppRelease, PartialUpdate};
use reqwest_client::ReqwestClient;

use crate::{
    datapack_update::{
        PackJob, PackSource, UPDATE_NOTICE, UpdateProgress, UpdateState, UpdateWorker,
    },
    download::{self, Cancelled, Expected, UpdateControl, invalid, local},
    session::{NoticeAction, NoticeLevel, UiNotice},
};

pub(crate) const RELEASES_URL: &str = "https://github.com/zmtq05/Exile-GPUI/releases/";
pub(crate) const LATEST_RELEASE_URL: &str = "https://github.com/zmtq05/Exile-GPUI/releases/latest";
pub(crate) const APP_NOTICE: &str = "app-update";
const VERSION_DEADLINE: Duration = Duration::from_secs(20);

/// 실행 중인 앱과 새 버전을 받을 곳.
#[derive(Clone)]
pub struct AppSource {
    pub folder: AppFolder,
    pub version: &'static str,
    pub client: Arc<ReqwestClient>,
    pub user_agent: String,
    pub releases_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppUpdateState {
    Checking,
    Downloading {
        received: u64,
        total: u64,
    },
    Verifying,
    UpToDate,
    Ready {
        version: String,
    },
    /// 새 버전이 있지만 앱 폴더에 쓸 수 없어 사용자가 직접 받아야 한다.
    NotWritable {
        version: String,
    },
    Cancelled,
    CheckFailed(String),
    Failed(String),
}

impl AppUpdateState {
    pub(crate) fn is_running(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Verifying
        )
    }

    pub(crate) fn text(&self) -> download::UpdateText {
        download::UpdateText::Message(match self {
            Self::Checking => "새 앱 버전 확인 중".into(),
            Self::Downloading { received, total } => {
                return download::progress_text(*received, *total);
            }
            Self::Verifying => "받은 앱 확인 중".into(),
            Self::UpToDate => format!("최신 버전 {}을 사용 중입니다", env!("CARGO_PKG_VERSION")),
            Self::Ready { version } => format!("버전 {version} 준비됨 | 재시작하면 적용됩니다"),
            Self::NotWritable { version } => {
                format!("버전 {version}이 있지만 앱 폴더에 쓸 수 없습니다")
            }
            Self::Cancelled => "업데이트를 취소했습니다".into(),
            Self::CheckFailed(reason) => format!("앱 버전 확인 실패: {reason}"),
            Self::Failed(reason) => format!("업데이트 실패: {reason}"),
        })
    }

    /// 0~1. 양을 모르는 단계는 `None`이다.
    pub(crate) fn fraction(&self) -> Option<f32> {
        match self {
            Self::Downloading { received, total } => Some(download::fraction(*received, *total)),
            Self::Checking
            | Self::Verifying
            | Self::UpToDate
            | Self::Ready { .. }
            | Self::NotWritable { .. }
            | Self::Cancelled
            | Self::CheckFailed(_)
            | Self::Failed(_) => None,
        }
    }

    /// 준비된 앱은 데이터 팩과 묶어 `ReadyUpdate`가 알린다.
    pub(crate) fn notice(&self) -> Option<UiNotice> {
        match self {
            Self::NotWritable { version } => {
                let mut notice = UiNotice::new(
                    APP_NOTICE,
                    format!(
                        "새 버전 {version}이 있지만 앱 폴더에 쓸 수 없습니다. 직접 받아 바꾸세요"
                    ),
                    NoticeLevel::Info,
                );
                notice.actions = vec![NoticeAction::OpenReleases, NoticeAction::DismissUpdate];
                Some(notice)
            }
            Self::Failed(_) => Some(UiNotice::new(
                APP_NOTICE,
                "앱 업데이트에 실패했습니다. 지금 버전을 계속 사용합니다",
                NoticeLevel::Error,
            )),
            Self::Checking
            | Self::Downloading { .. }
            | Self::Verifying
            | Self::UpToDate
            | Self::Ready { .. }
            | Self::Cancelled
            | Self::CheckFailed(_) => None,
        }
    }
}

impl AppSource {
    /// 새 버전이 있으면 받아서 실행해 보고, 다음 시작 때 적용하도록 남긴다.
    pub fn stage_update(
        &self,
        control: &UpdateControl,
        cancelled: &Cancelled,
        report: &dyn Fn(AppUpdateState),
    ) -> AppUpdateState {
        report(AppUpdateState::Checking);
        let url = format!("{}latest/download/app-manifest.json", self.releases_url);
        let release = download::manifest(&self.client, &url, cancelled)
            .and_then(|bytes| Ok(AppRelease::parse(&bytes)?));
        let release = match control.cancelled_first(release) {
            Ok(release) => release,
            Err(error) if download::is_cancelled(&error) => return AppUpdateState::Cancelled,
            Err(error) => {
                if error.downcast_ref::<http_client::StatusCode>()
                    == Some(&http_client::StatusCode::NOT_FOUND)
                {
                    log::info!("앱 릴리스 목록이 없습니다 (HTTP 404)");
                } else {
                    log::warn!("새 앱 버전 확인 실패: {error:#}");
                }
                return AppUpdateState::CheckFailed(error.to_string());
            }
        };
        if !release.is_newer_than(self.version) {
            return AppUpdateState::UpToDate;
        }
        let version = release.version.clone();
        match control.cancelled_first(self.stage(&release, control, cancelled, report)) {
            Ok(()) => AppUpdateState::Ready { version },
            Err(error) if download::is_cancelled(&error) => {
                // 적용 표시를 쓰는 사이에 취소했으면 다음 시작 때 적용되지 않게 지운다.
                match self.folder.discard_staged() {
                    Ok(()) => AppUpdateState::Cancelled,
                    Err(error) => {
                        log::warn!(
                            "취소한 앱 업데이트를 지우지 못했습니다 ({:?})",
                            error.kind()
                        );
                        AppUpdateState::Failed("받은 앱을 지우지 못했습니다".into())
                    }
                }
            }
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::PermissionDenied) =>
            {
                log::warn!("앱 폴더에 쓸 수 없어 업데이트를 받지 않습니다");
                AppUpdateState::NotWritable { version }
            }
            Err(error) => {
                log::warn!("앱 업데이트 실패: {error:#}");
                AppUpdateState::Failed(error.to_string())
            }
        }
    }

    /// 앱 폴더에 쓸 수 없을 때만 `io::Error`로 실패한다.
    fn stage(
        &self,
        release: &AppRelease,
        control: &UpdateControl,
        cancelled: &Cancelled,
        report: &dyn Fn(AppUpdateState),
    ) -> Result<()> {
        let total = release.size;
        report(AppUpdateState::Downloading { received: 0, total });
        let update = match self.folder.begin() {
            Err(error) if error.kind() != io::ErrorKind::PermissionDenied => {
                return Err(local("받을 폴더를 만들지 못했습니다"));
            }
            begun => begun?,
        };
        let AppRelease { version, file, .. } = release;
        download::file(
            &self.user_agent,
            &Expected {
                url: &format!("{}download/v{version}/{file}", self.releases_url),
                size: total,
                sha256: &release.sha256,
            },
            &update.zip(),
            cancelled,
            |received| report(AppUpdateState::Downloading { received, total }),
        )?;
        report(AppUpdateState::Verifying);
        verify(&update, version, control)?;
        update
            .finish(version)
            .map_err(|_| local("받은 앱을 저장하지 못했습니다"))
    }
}

fn verify(update: &PartialUpdate, version: &str, control: &UpdateControl) -> Result<()> {
    control.cancelled_first(Ok(()))?;
    update.unpack()?;
    let reported = reported_version(&update.exe(), control)
        .map_err(|_| local("받은 앱을 실행하지 못했습니다"))?;
    ensure!(
        reported.as_deref() == Some(version),
        invalid("받은 앱의 버전이 릴리스와 다릅니다")
    );
    control.cancelled_first(Ok(()))
}

/// `exe --version`이 출력한 버전. 시간 안에 끝나지 않거나 취소되면 멈추고 `None`이다.
fn reported_version(exe: &Path, control: &UpdateControl) -> io::Result<Option<String>> {
    if control.cancel.is_cancelled() {
        return Ok(None);
    }
    // 잘못된 exe는 Windows가 16비트 앱 경고 창을 띄워 spawn 자체가 반환되지 않을 수 있다.
    #[cfg(windows)]
    if !exile_platform::process::is_windows_executable(exe) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    run_version(
        Command::new(exe).arg("--version"),
        control,
        VERSION_DEADLINE,
    )
}

fn run_version(
    command: &mut Command,
    control: &UpdateControl,
    timeout: Duration,
) -> io::Result<Option<String>> {
    const MAX_OUTPUT: u64 = 1024;
    // 자손 프로세스가 표준 출력을 상속해도 파이프의 EOF를 기다리지 않는다.
    let mut stdout = tempfile::tempfile()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    loop {
        if started.elapsed() >= timeout
            || control.cancel.is_cancelled()
            || stdout.metadata()?.len() > MAX_OUTPUT
        {
            child.kill()?;
            child.wait()?;
            return Ok(None);
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Ok(None);
            }
            break;
        }
        thread::sleep(Duration::from_millis(50).min(timeout.saturating_sub(started.elapsed())));
    }
    stdout.rewind()?;
    let mut output = String::new();
    stdout.take(MAX_OUTPUT + 1).read_to_string(&mut output)?;
    if output.len() as u64 > MAX_OUTPUT {
        return Ok(None);
    }
    Ok(output
        .trim_end()
        .strip_prefix("exile-gpui ")
        .map(str::to_owned))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UpdateEvent {
    App(AppUpdateState),
    Pack(UpdateState),
}

impl UpdateEvent {
    pub(crate) fn text(&self) -> download::UpdateText {
        match self {
            Self::App(state) => state.text(),
            Self::Pack(state) => state.text(),
        }
    }

    pub(crate) fn fraction(&self) -> Option<f32> {
        match self {
            Self::App(state) => state.fraction(),
            Self::Pack(state) => state.fraction(),
        }
    }

    pub(crate) fn notice(&self) -> Option<UiNotice> {
        match self {
            Self::App(state) => state.notice(),
            Self::Pack(state) => state.notice(),
        }
    }
}

/// 재시작하면 적용되는 것. 앱과 데이터 팩이 모두 준비돼도 재시작은 한 번이다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReadyUpdate {
    app: Option<String>,
    patch: Option<String>,
}

impl ReadyUpdate {
    pub(crate) fn add(&mut self, event: &UpdateEvent) {
        match event {
            UpdateEvent::App(AppUpdateState::Ready { version }) => {
                self.app = Some(version.clone());
            }
            UpdateEvent::Pack(UpdateState::Ready { patch }) => self.patch = Some(patch.clone()),
            UpdateEvent::App(_) | UpdateEvent::Pack(_) => {}
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn notice(&self) -> UiNotice {
        let what = match (&self.app, &self.patch) {
            (Some(app), Some(patch)) => format!("앱 버전 {app}, 데이터 팩 패치 {patch}"),
            (Some(app), None) => format!("앱 버전 {app}"),
            (None, Some(patch)) => format!("데이터 팩 패치 {patch}"),
            (None, None) => {
                return UiNotice::new(
                    UPDATE_NOTICE,
                    "적용할 업데이트가 없습니다",
                    NoticeLevel::Info,
                );
            }
        };
        let mut notice = UiNotice::new(
            UPDATE_NOTICE,
            format!("업데이트를 받았습니다. 재시작하면 적용됩니다 ({what})"),
            NoticeLevel::Info,
        );
        notice.actions = vec![NoticeAction::RestartToUpdate, NoticeAction::DismissUpdate];
        notice
    }
}

/// 앱을 먼저 받고 데이터 팩을 받는다. 상태 채널이 닫히면 둘 다 끝난 것이다.
pub(crate) fn spawn_updates(
    app: Option<AppSource>,
    pack: Option<PackSource>,
) -> (UpdateWorker, UpdateProgress<UpdateEvent>) {
    let (has_app, has_pack) = (app.is_some(), pack.is_some());
    UpdateWorker::spawn(
        "update",
        move |control, cancelled, send| {
            if pack.is_some() {
                send(UpdateEvent::Pack(UpdateState::Checking));
            }
            if let Some(app) = app {
                let report = |state| send(UpdateEvent::App(state));
                report(app.stage_update(control, &cancelled, &report));
            }
            if let Some(pack) = pack {
                let report = |state| send(UpdateEvent::Pack(state));
                report(PackJob::new(&pack, control, cancelled, &report).stage_update());
            }
        },
        move |_, sender| {
            const FAILED: &str = "작업을 시작하지 못했습니다";
            let app = has_app.then(|| UpdateEvent::App(AppUpdateState::Failed(FAILED.into())));
            let pack = has_pack.then(|| UpdateEvent::Pack(UpdateState::Failed(FAILED.into())));
            for event in app.into_iter().chain(pack) {
                let _ = sender.try_send(event);
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::datapack::install::InstallError;

    #[cfg(windows)]
    #[test]
    fn version_requires_a_successful_exit_even_with_matching_output() {
        let (control, _) = UpdateControl::new();
        let reported = run_version(
            Command::new("cmd").args(["/d", "/c", "echo exile-gpui 0.2.0&exit /b 1"]),
            &control,
            VERSION_DEADLINE,
        )
        .unwrap();
        assert_eq!(reported, None);
    }

    #[cfg(windows)]
    #[test]
    fn version_rejects_excessive_output() {
        let (control, _) = UpdateControl::new();
        let line = format!("echo exile-gpui 0.2.{}", "1".repeat(1024));
        let reported = run_version(
            Command::new("cmd").args(["/d", "/c", &line]),
            &control,
            VERSION_DEADLINE,
        )
        .unwrap();
        assert!(
            reported.is_none(),
            "accepted {} bytes",
            reported.unwrap().len()
        );
    }

    #[cfg(windows)]
    #[test]
    fn version_does_not_wait_for_inherited_stdout() {
        let (control, _) = UpdateControl::new();
        let start = Instant::now();
        // cmd는 즉시 끝나고, 백그라운드의 ping만 표준 출력을 4초 더 붙잡는다.
        let result = run_version(
            Command::new("cmd").args(["/d", "/c", "start /b ping -n 5 127.0.0.1"]),
            &control,
            Duration::from_millis(500),
        );
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        assert_eq!(result.unwrap(), None);
    }

    #[test]
    fn cancelled_verification_needs_neither_the_archive_nor_the_executable() {
        let dir = tempfile::tempdir().unwrap();
        let folder = AppFolder::new(dir.path().join("exile-gpui.exe"));
        let update = folder.begin().unwrap();
        let (control, _) = UpdateControl::new();
        assert!(control.cancel());

        let error = verify(&update, "0.2.0", &control).unwrap_err();
        assert_eq!(error.downcast_ref(), Some(&InstallError::Cancelled));
        assert_eq!(reported_version(&update.exe(), &control).unwrap(), None);
    }

    #[test]
    fn one_notice_names_everything_a_restart_applies() {
        let app = UpdateEvent::App(AppUpdateState::Ready {
            version: "0.2.0".into(),
        });
        let pack = UpdateEvent::Pack(UpdateState::Ready {
            patch: "3.29.3.5".into(),
        });
        for (events, what) in [
            (vec![app.clone()], "앱 버전 0.2.0"),
            (vec![pack.clone()], "데이터 팩 패치 3.29.3.5"),
            (vec![app, pack], "앱 버전 0.2.0, 데이터 팩 패치 3.29.3.5"),
        ] {
            let mut ready = ReadyUpdate::default();
            assert!(ready.is_empty());
            for event in &events {
                assert_eq!(event.notice(), None);
                ready.add(event);
            }
            let notice = ready.notice();
            assert_eq!(
                notice.text,
                format!("업데이트를 받았습니다. 재시작하면 적용됩니다 ({what})")
            );
            assert_eq!(
                notice.actions,
                [NoticeAction::RestartToUpdate, NoticeAction::DismissUpdate]
            );
        }
    }

    #[test]
    fn unfinished_updates_are_never_ready() {
        let mut ready = ReadyUpdate::default();
        for event in [
            UpdateEvent::App(AppUpdateState::NotWritable {
                version: "0.2.0".into(),
            }),
            UpdateEvent::App(AppUpdateState::Failed("x".into())),
            UpdateEvent::Pack(UpdateState::NeedsNewerApp),
        ] {
            ready.add(&event);
            assert!(event.notice().is_some(), "{event:?}");
        }
        for event in [
            UpdateEvent::App(AppUpdateState::CheckFailed("x".into())),
            UpdateEvent::App(AppUpdateState::UpToDate),
            UpdateEvent::Pack(UpdateState::Cancelled),
        ] {
            ready.add(&event);
            assert_eq!(event.notice(), None, "{event:?}");
        }
        assert!(ready.is_empty());
    }
}
