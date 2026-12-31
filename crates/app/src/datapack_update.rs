use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

use anyhow::Result;
use exile_core::{
    datapack::{
        install::{self, InstallCancellation, InstallError, StagedPack},
        manifest::{Manifest, ManifestError, Pack},
    },
    game::Game,
    guide::sources::file_hash,
    paths::datapack_dir_name,
};
use reqwest_client::ReqwestClient;

pub(crate) use crate::download::UpdateControl;
use crate::{
    download::{self, Cancelled, Expected, Failure, FailureKind, local},
    session::{NoticeLevel, UiNotice},
    startup_messages::PublicStartupError,
};

pub(crate) const RELEASE_URL: &str =
    "https://github.com/zmtq05/Exile-GPUI/releases/download/datapack/";
pub(crate) const UPDATE_NOTICE: &str = "datapack-update";

fn failure_kind(error: &anyhow::Error) -> FailureKind {
    if let Some(failure) = error.downcast_ref::<Failure>() {
        return failure.kind;
    }
    match error.downcast_ref::<InstallError>() {
        Some(InstallError::Replace | InstallError::Write | InstallError::Open) => {
            FailureKind::Local
        }
        Some(_) => FailureKind::Invalid,
        None if error.downcast_ref::<ManifestError>().is_some() => FailureKind::Invalid,
        None => FailureKind::Network,
    }
}

/// Where one game's managed pack lives and where it is downloaded from.
#[derive(Clone)]
pub(crate) struct PackSource {
    pub(crate) home: PathBuf,
    pub(crate) game: Game,
    pub(crate) client: Arc<ReqwestClient>,
    pub(crate) user_agent: String,
    pub(crate) release_url: String,
}

/// One cancellable run against a [`PackSource`]. It blocks, so it belongs on a worker thread.
pub(crate) struct PackJob<'a> {
    pub(crate) source: &'a PackSource,
    pub(crate) control: &'a UpdateControl,
    cancelled: Cancelled,
    report: &'a dyn Fn(UpdateState),
}

impl<'a> PackJob<'a> {
    pub(crate) fn new(
        source: &'a PackSource,
        control: &'a UpdateControl,
        cancelled: Cancelled,
        report: &'a dyn Fn(UpdateState),
    ) -> Self {
        Self {
            source,
            control,
            cancelled,
            report,
        }
    }

    /// 창 닫기는 이미 시작한 폴더 교체를 막지 못해도 다음 시작 단계는 막는다.
    pub(crate) fn stop_requested(&self) -> bool {
        self.cancelled.requested()
    }

    pub(crate) fn wait_for_retry(&self, delay: std::time::Duration) -> bool {
        let _runtime = reqwest_client::runtime().enter();
        self.cancelled
            .wait_for(async {
                tokio::time::sleep(delay).await;
                Ok(())
            })
            .is_ok()
    }

    fn fetch_manifest(&self) -> Result<Pack> {
        (self.report)(UpdateState::Checking);
        let url = format!("{}manifest.json", self.source.release_url);
        let pack = download::manifest(&self.source.client, &url, &self.cancelled)
            .and_then(|bytes| Ok(Manifest::parse(&bytes)?.select(self.source.game)?));
        self.control.cancelled_first(pack)
    }

    /// Downloads `pack` and installs it under `home`, which is either the live or the staging home.
    fn install(&self, home: &Path, pack: &Pack) -> Result<()> {
        let total = pack.size;
        (self.report)(UpdateState::Downloading { received: 0, total });
        let temporary = install::update_workspace(home)
            .map_err(|_| local("데이터 팩 다운로드 폴더를 만들지 못했습니다"))?;
        let zip = temporary.path().join("pack.zip");
        download::file(
            &self.source.user_agent,
            &Expected {
                url: &format!("{}{}", self.source.release_url, pack.file),
                size: total,
                sha256: &pack.sha256,
            },
            &zip,
            &self.cancelled,
            |received| (self.report)(UpdateState::Downloading { received, total }),
        )?;
        (self.report)(UpdateState::Installing);
        Ok(install::extract_and_install(
            home,
            &zip,
            pack,
            &self.control.cancel,
        )?)
    }

    pub(crate) fn install_latest(&self) -> Result<Pack> {
        let pack = self.fetch_manifest()?;
        self.control
            .cancelled_first(self.install(&self.source.home, &pack))?;
        Ok(pack)
    }

    /// `Ok(None)` means the user cancelled.
    pub(crate) fn first_install(&self) -> Result<Option<UiNotice>> {
        match self.install_latest() {
            Ok(pack) => Ok(Some(UiNotice::new(
                UPDATE_NOTICE,
                format!("데이터 팩 패치 {}를 설치했습니다", pack.patch),
                NoticeLevel::Success,
            ))),
            Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => Ok(None),
            Err(error) => {
                log::warn!("데이터 팩 설치 실패: {error:#}");
                Err(first_install_failure(self.source.game, error))
            }
        }
    }

    /// Stages a newer pack next to the live one for [`apply_staged`] at the next start.
    pub(crate) fn stage_update(&self) -> UpdateState {
        let PackSource { home, game, .. } = self.source;
        let pack = match self.fetch_manifest() {
            Ok(pack) => pack,
            Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => {
                return UpdateState::Cancelled;
            }
            Err(error) if error.downcast_ref() == Some(&ManifestError::NeedsNewerApp) => {
                return UpdateState::NeedsNewerApp;
            }
            Err(error) => {
                log::warn!("데이터 팩 목록 확인 실패: {error:#}");
                return UpdateState::CheckFailed(error.to_string());
            }
        };
        let meta = home.join(datapack_dir_name(*game)).join("meta.json");
        let newer = match install::newer_pack_installed(home, *game, &pack.patch) {
            Ok(newer) => newer,
            Err(InstallError::NewerFormat) => return UpdateState::NeedsNewerApp,
            Err(error) => return UpdateState::Failed(error.to_string()),
        };
        if newer || file_hash(&meta).is_ok_and(|hash| hash.eq_ignore_ascii_case(&pack.meta_sha256))
        {
            return UpdateState::UpToDate;
        }
        let staged = StagedPack::prepare(home, *game)
            .map_err(anyhow::Error::from)
            .and_then(|staged| self.install(staged.checked_root()?, &pack));
        match self.control.cancelled_first(staged) {
            Ok(()) => UpdateState::Ready { patch: pack.patch },
            Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => {
                UpdateState::Cancelled
            }
            Err(error) => {
                log::warn!("데이터 팩 갱신 실패: {error:#}");
                UpdateState::Failed(error.to_string())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UpdateState {
    Checking,
    Downloading { received: u64, total: u64 },
    Installing,
    UpToDate,
    Ready { patch: String },
    NeedsNewerApp,
    Cancelled,
    CheckFailed(String),
    Failed(String),
}

impl UpdateState {
    pub(crate) fn is_running(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Installing
        )
    }

    pub(crate) fn text(&self) -> download::UpdateText {
        download::UpdateText::Message(match self {
            Self::Checking => "새 데이터 팩 확인 중".into(),
            Self::Downloading { received, total } => {
                return download::progress_text(*received, *total);
            }
            Self::Installing => "설치 중".into(),
            Self::UpToDate => "최신 데이터 팩을 사용 중입니다".into(),
            Self::Ready { patch } => format!("패치 {patch} 준비됨 | 재시작하면 적용됩니다"),
            Self::NeedsNewerApp => "새 데이터 팩을 사용하려면 앱을 업데이트하세요".into(),
            Self::Cancelled => "갱신을 취소했습니다. 기존 팩을 사용합니다".into(),
            Self::CheckFailed(reason) => format!("데이터 팩 확인 실패: {reason}"),
            Self::Failed(reason) => format!("갱신 실패: {reason}. 기존 팩을 사용합니다"),
        })
    }

    /// 0~1. 양을 모르는 단계는 `None`이다.
    pub(crate) fn fraction(&self) -> Option<f32> {
        match self {
            Self::Downloading { received, total } => Some(download::fraction(*received, *total)),
            Self::Checking
            | Self::Installing
            | Self::UpToDate
            | Self::Ready { .. }
            | Self::NeedsNewerApp
            | Self::Cancelled
            | Self::CheckFailed(_)
            | Self::Failed(_) => None,
        }
    }

    /// 준비된 팩은 앱 업데이트와 묶어 `ReadyUpdate`가 알린다.
    pub(crate) fn notice(&self) -> Option<UiNotice> {
        let (text, level): (&str, _) = match self {
            Self::NeedsNewerApp => (
                "새 데이터 팩을 사용하려면 앱을 업데이트하세요",
                NoticeLevel::Info,
            ),
            Self::Failed(_) => (
                "데이터 팩 갱신에 실패했습니다. 기존 팩을 사용합니다",
                NoticeLevel::Error,
            ),
            Self::Checking
            | Self::Downloading { .. }
            | Self::Installing
            | Self::UpToDate
            | Self::Ready { .. }
            | Self::Cancelled
            | Self::CheckFailed(_) => return None,
        };
        Some(UiNotice::new(UPDATE_NOTICE, text, level))
    }
}

pub(crate) struct UpdateProgress<E> {
    pub(crate) control: Arc<UpdateControl>,
    pub(crate) states: async_channel::Receiver<E>,
}

/// UI가 끝나면 단일 실행 잠금을 풀기 전에 작업을 취소하고 기다린다.
pub(crate) struct UpdateWorker {
    control: Arc<UpdateControl>,
    thread: Option<thread::JoinHandle<()>>,
}

impl UpdateWorker {
    pub(crate) fn spawn<E: Send + 'static>(
        name: &str,
        run: impl FnOnce(&UpdateControl, Cancelled, &dyn Fn(E)) + Send + 'static,
        on_error: impl FnOnce(io::Error, async_channel::Sender<E>),
    ) -> (Self, UpdateProgress<E>) {
        let (control, cancelled) = UpdateControl::new();
        let control = Arc::new(control);
        let worker = Arc::clone(&control);
        let (sender, states) = async_channel::unbounded();
        let events = sender.clone();
        let thread = thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                run(&worker, cancelled, &|event| {
                    let _ = events.try_send(event);
                })
            })
            .map_err(|error| on_error(error, sender))
            .ok();
        let progress = UpdateProgress {
            control: Arc::clone(&control),
            states,
        };
        (Self { control, thread }, progress)
    }
}

impl Drop for UpdateWorker {
    fn drop(&mut self) {
        self.control.cancel();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::warn!("데이터 팩 작업이 중단되었습니다");
        }
    }
}

pub(crate) fn apply_staged(
    home: &Path,
    game: Game,
) -> impl FnOnce(&InstallCancellation) -> Result<bool, UiNotice> + '_ {
    move |cancel| activate_staged(home, game, cancel)
}

fn activate_staged(
    home: &Path,
    game: Game,
    cancel: &InstallCancellation,
) -> Result<bool, UiNotice> {
    let failed = |error| {
        log::warn!("받아 둔 데이터 팩을 적용하지 못했습니다 ({error})");
        UiNotice::new(
            UPDATE_NOTICE,
            "받아 둔 데이터 팩을 적용하지 못했습니다. 기존 팩을 사용합니다",
            NoticeLevel::Error,
        )
    };
    let Some(staged) = StagedPack::open(home, game).map_err(failed)? else {
        return Ok(false);
    };
    let result = staged.activate(cancel);
    if cancel.is_cancelled() {
        return Ok(false);
    }
    // 검증이 끝난 팩은 경로가 다시 열리면 다음 시작에서 오프라인으로 적용한다.
    if let Err(error @ (InstallError::Replace | InstallError::NewerFormat)) = result {
        return Err(failed(error));
    }
    match staged.cleanup() {
        Err(error) if error.kind() != io::ErrorKind::NotFound => log::warn!(
            "데이터 팩 임시 폴더를 지우지 못했습니다 ({:?})",
            error.kind()
        ),
        _ => {}
    }
    result.map_err(failed)
}

pub(crate) fn applied_notice(patch: &str) -> UiNotice {
    UiNotice::new(
        UPDATE_NOTICE,
        format!("데이터 팩을 패치 {patch}로 갱신했습니다"),
        NoticeLevel::Success,
    )
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum UserPack {
    Present,
    Restored,
    Missing,
}

pub(crate) fn user_pack(home: &Path, game: Game, cancel: &InstallCancellation) -> Result<UserPack> {
    if home
        .join(datapack_dir_name(game))
        .join("meta.json")
        .is_file()
    {
        return Ok(UserPack::Present);
    }
    if restore_backup(home, game, cancel)? {
        Ok(UserPack::Restored)
    } else {
        Ok(UserPack::Missing)
    }
}

/// 복구가 막히면 다운로드도 시작할 수 없다. 현재 팩의 메타데이터 유무와 관계없이 같은 조치를 안내한다.
pub(crate) fn restore_backup(
    home: &Path,
    game: Game,
    cancel: &InstallCancellation,
) -> Result<bool> {
    install::restore_loadable_backup(home, game, cancel).map_err(|error| {
        if error == InstallError::Cancelled {
            return error.into();
        }
        log::warn!("데이터 팩 복구 실패: {error}");
        if error == InstallError::NewerFormat {
            return needs_newer_app().context(PublicStartupError(error.to_string()));
        }
        let message = if error == InstallError::Replace {
            let label = game.label();
            let folder = datapack_dir_name(game);
            format!(
                "{label} 데이터 팩을 설치하지 못했습니다. 설정 폴더의 {folder} 폴더와 {folder}.prev 폴더를 사용하는 프로그램을 닫고 쓰기 권한을 확인하세요. 복구를 막는 잔여 파일이나 폴더가 있으면 이름을 바꾼 뒤 다시 시도하세요"
            )
        } else {
            error.to_string()
        };
        PublicStartupError(message).into()
    })
}

pub(crate) fn needs_newer_app() -> anyhow::Error {
    anyhow::Error::new(ManifestError::NeedsNewerApp).context(PublicStartupError(
        "앱을 최신 버전으로 업데이트하세요".to_owned(),
    ))
}

fn first_install_failure(game: Game, error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref() == Some(&ManifestError::NeedsNewerApp) {
        needs_newer_app()
    } else {
        startup_failure(game, failure_kind(&error)).into()
    }
}

fn startup_failure(game: Game, kind: FailureKind) -> PublicStartupError {
    let label = game.label();
    let folder = datapack_dir_name(game);
    let open = crate::copy::action::OPEN_SETTINGS_FOLDER;
    let manual = format!(
        "릴리스 페이지에서 받은 ZIP을 ‘{open}’로 연 폴더에 그대로 풀어 {folder} 폴더를 만드세요"
    );
    PublicStartupError(match kind {
        FailureKind::Network => {
            format!("{label} 데이터 팩을 내려받지 못했습니다. 인터넷 연결을 확인하거나 {manual}")
        }
        FailureKind::Invalid => {
            format!("{label} 데이터 팩 파일이 올바르지 않습니다. 잠시 후 다시 시도하거나 {manual}")
        }
        FailureKind::Local => format!(
            "{label} 데이터 팩을 설치하지 못했습니다. ‘{open}’로 연 폴더의 쓰기 권한과 백신 차단을 확인하거나 설정 폴더의 settings.toml에서 datapack_dir 값에 받은 팩 폴더의 경로를 적으세요"
        ),
    })
}

#[cfg(test)]
pub(crate) mod tests;
