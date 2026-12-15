//! Keeps the managed pack current. A first install blocks startup behind the progress window;
//! a working pack is updated in the background and swapped in at the next start.

use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use anyhow::{Result, ensure};
use exile_core::{
    datapack::{
        DataPack, LoadError,
        install::{self, InstallCancellation, InstallError},
        manifest::{Manifest, ManifestError, Pack},
    },
    game::Game,
    guide::sources::file_hash,
    paths::datapack_dir_name,
};
use futures::{
    AsyncReadExt as _,
    executor::block_on,
    future::{AbortHandle, AbortRegistration, Abortable},
};
use http_client::{AsyncBody, HttpClient as _, HttpRequestExt as _, RedirectPolicy, Request};
use reqwest_client::ReqwestClient;
use sha2::{Digest, Sha256};

use crate::{
    session::{NoticeAction, NoticeLevel, UiNotice},
    startup_messages::PublicStartupError,
};

pub(crate) const RELEASE_URL: &str =
    "https://github.com/zmtq05/Exile-GPUI/releases/download/datapack/";
const MANIFEST_BYTES: u64 = 64 * 1024;
const MANIFEST_DEADLINE: Duration = Duration::from_secs(5);
const PACK_READ_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const UPDATE_NOTICE: &str = "datapack-update";

/// Display-only stage of a pack download, shown as the progress window title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdatePhase {
    Downloading,
    Installing,
}

impl UpdatePhase {
    fn title(self, game: Game) -> String {
        let game = game.label();
        match self {
            Self::Downloading => format!("{game} 데이터 팩 다운로드"),
            Self::Installing => format!("{game} 데이터 팩 설치 중"),
        }
    }
}

/// Picks the recovery step a first install names when it fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateFailureKind {
    Network,
    InvalidPack,
    LocalInstall,
}

impl UpdateFailureKind {
    fn of(error: &anyhow::Error) -> Self {
        if let Some(failure) = error.downcast_ref::<UpdateFailure>() {
            return failure.kind;
        }
        match error.downcast_ref::<InstallError>() {
            Some(InstallError::Replace | InstallError::Write | InstallError::Open) => {
                Self::LocalInstall
            }
            Some(_) => Self::InvalidPack,
            None if error.downcast_ref::<ManifestError>().is_some() => Self::InvalidPack,
            None => Self::Network,
        }
    }
}

/// An update error raised in this module, tagged with its failure kind.
#[derive(Debug)]
struct UpdateFailure {
    kind: UpdateFailureKind,
    message: &'static str,
}

impl std::fmt::Display for UpdateFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for UpdateFailure {}

fn fail(kind: UpdateFailureKind, message: &'static str) -> anyhow::Error {
    UpdateFailure { kind, message }.into()
}

fn network(message: &'static str) -> anyhow::Error {
    fail(UpdateFailureKind::Network, message)
}

fn invalid(message: &'static str) -> anyhow::Error {
    fail(UpdateFailureKind::InvalidPack, message)
}

fn local(message: &'static str) -> anyhow::Error {
    fail(UpdateFailureKind::LocalInstall, message)
}

/// Installs the first managed pack behind the progress window. `None` is a cancellation, which
/// ends startup without a dialog.
pub(crate) fn first_install(
    home: &Path,
    game: Game,
    client: &Arc<ReqwestClient>,
    user_agent: &str,
    release_url: &str,
) -> Result<Option<UiNotice>, PublicStartupError> {
    if let Err(error) = restore_backup(home, game) {
        log::warn!("{error}");
        return Err(startup_failure(game, UpdateFailureKind::LocalInstall));
    }
    let pack = fetch_manifest(Arc::clone(client), game, release_url)
        .map_err(|error| manifest_failure(game, &error))?;
    match download_and_install(home, game, &pack, user_agent, release_url) {
        Ok(()) => Ok(Some(UiNotice::new(
            UPDATE_NOTICE,
            format!("데이터 팩 패치 {}를 설치했습니다", pack.patch),
            NoticeLevel::Info,
        ))),
        Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => Ok(None),
        Err(error) => {
            log::warn!("데이터 팩 설치 실패: {error}");
            Err(startup_failure(game, UpdateFailureKind::of(&error)))
        }
    }
}

/// The background update of a working pack. Each state replaces the previous one; the last state
/// a worker reports is one of the finished states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UpdateState {
    Checking,
    Downloading {
        received: u64,
        total: u64,
    },
    Installing,
    UpToDate,
    /// A verified pack waits in the staging folder until the next start swaps it in.
    Ready {
        patch: String,
    },
    NeedsNewerApp,
    Cancelled,
    /// The release list could not be read; like an offline start, this raises no notice.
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

    pub(crate) fn text(&self) -> String {
        const MIB: f64 = 1024.0 * 1024.0;
        match self {
            Self::Checking => "새 데이터 팩 확인 중".into(),
            Self::Downloading { received, total } => format!(
                "다운로드 중 {:.1}/{:.1} MB",
                *received as f64 / MIB,
                *total as f64 / MIB
            ),
            Self::Installing => "설치 중".into(),
            Self::UpToDate => "최신 데이터 팩을 사용 중입니다".into(),
            Self::Ready { patch } => format!("패치 {patch} 준비됨 | 다시 시작하면 적용됩니다"),
            Self::NeedsNewerApp => "새 데이터 팩은 더 최신 프로그램이 필요합니다".into(),
            Self::Cancelled => "갱신을 취소했습니다. 기존 팩을 사용합니다".into(),
            Self::CheckFailed(reason) => format!("확인 실패: {reason}"),
            Self::Failed(reason) => format!("갱신 실패: {reason}. 기존 팩을 사용합니다"),
        }
    }

    pub(crate) fn notice(&self) -> Option<UiNotice> {
        let (text, level) = match self {
            Self::Ready { patch } => (
                format!("데이터 팩 패치 {patch}를 받았습니다. 다시 시작하면 적용됩니다"),
                NoticeLevel::Info,
            ),
            Self::NeedsNewerApp => (
                "새 데이터 팩은 더 최신 프로그램이 필요합니다".into(),
                NoticeLevel::Info,
            ),
            Self::Failed(_) => (
                "데이터 팩 갱신에 실패했습니다. 기존 팩을 사용합니다".into(),
                NoticeLevel::Error,
            ),
            _ => return None,
        };
        let mut notice = UiNotice::new(UPDATE_NOTICE, text, level);
        if matches!(self, Self::Ready { .. }) {
            notice.actions = vec![NoticeAction::RestartDatapack, NoticeAction::DismissDatapack];
        }
        Some(notice)
    }
}

/// Stops a background update until its install starts moving folders.
pub(crate) struct UpdateControl {
    cancel: InstallCancellation,
    abort: AbortHandle,
}

impl UpdateControl {
    pub(crate) fn new() -> (Self, AbortRegistration) {
        let (abort, registration) = AbortHandle::new_pair();
        (
            Self {
                cancel: InstallCancellation::default(),
                abort,
            },
            registration,
        )
    }

    pub(crate) fn cancel(&self) {
        if self.cancel.request_cancel() {
            self.abort.abort();
        }
    }
}

pub(crate) struct UpdateProgress {
    pub(crate) control: Arc<UpdateControl>,
    pub(crate) states: async_channel::Receiver<UpdateState>,
}

pub(crate) struct UpdateWorker {
    control: Arc<UpdateControl>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for UpdateWorker {
    fn drop(&mut self) {
        self.control.cancel();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::warn!("데이터 팩 갱신 작업이 중단되었습니다");
        }
    }
}

/// Checks for a newer pack while the app runs on the installed one, and stages it beside the live
/// folder. The live folder stays untouched: the running app keeps reading and watching it.
pub(crate) struct BackgroundUpdate {
    pub(crate) home: PathBuf,
    pub(crate) game: Game,
    pub(crate) client: Arc<ReqwestClient>,
    pub(crate) user_agent: String,
    pub(crate) release_url: String,
}

impl BackgroundUpdate {
    pub(crate) fn spawn(self) -> (UpdateWorker, UpdateProgress) {
        let (control, registration) = UpdateControl::new();
        let control = Arc::new(control);
        let (sender, receiver) = async_channel::unbounded();
        let worker = Arc::clone(&control);
        let report = sender.clone();
        let spawned = thread::Builder::new()
            .name("datapack-update".into())
            .spawn(move || {
                let last = self.run(&worker.cancel, registration, |state| {
                    let _ = report.send_blocking(state);
                });
                let _ = report.send_blocking(last);
            });
        if spawned.is_err() {
            let _ = sender.try_send(UpdateState::Failed(
                "데이터 팩 갱신 작업을 시작하지 못했습니다".into(),
            ));
        }
        (
            UpdateWorker {
                control: Arc::clone(&control),
                thread: spawned.ok(),
            },
            UpdateProgress {
                control,
                states: receiver,
            },
        )
    }

    /// Reports each running state and returns the finished one.
    fn run(
        &self,
        cancel: &InstallCancellation,
        registration: AbortRegistration,
        report: impl Fn(UpdateState),
    ) -> UpdateState {
        report(UpdateState::Checking);
        let manifest = fetch_manifest(Arc::clone(&self.client), self.game, &self.release_url);
        if cancel.is_cancelled() {
            return UpdateState::Cancelled;
        }
        let pack = match manifest {
            Ok(pack) => pack,
            Err(error) if error.downcast_ref() == Some(&ManifestError::NeedsNewerApp) => {
                return UpdateState::NeedsNewerApp;
            }
            Err(error) => {
                log::warn!("데이터 팩 목록 확인 실패: {error}");
                return UpdateState::CheckFailed(error.to_string());
            }
        };
        let meta = self
            .home
            .join(datapack_dir_name(self.game))
            .join("meta.json");
        if file_hash(&meta).is_ok_and(|hash| hash.eq_ignore_ascii_case(&pack.meta_sha256)) {
            return UpdateState::UpToDate;
        }
        let staging = staging_home(&self.home, self.game);
        let total = pack.size;
        report(UpdateState::Downloading { received: 0, total });
        let mut shown = 0;
        let result = fs::create_dir_all(&staging)
            .map_err(|_| local("데이터 팩 다운로드 폴더를 만들지 못했습니다"))
            .and_then(|()| {
                fetch_and_install(
                    &staging,
                    &pack,
                    &self.user_agent,
                    &self.release_url,
                    cancel,
                    registration,
                    |received| {
                        // One step per MiB is enough for an `n/m MB` label.
                        let step = received >> 20;
                        if step != shown || received == total {
                            shown = step;
                            report(UpdateState::Downloading { received, total });
                        }
                    },
                    || report(UpdateState::Installing),
                )
            });
        match result {
            Ok(()) => UpdateState::Ready { patch: pack.patch },
            Err(_) if cancel.is_cancelled() => UpdateState::Cancelled,
            Err(error) => {
                log::warn!("데이터 팩 갱신 실패: {error}");
                UpdateState::Failed(error.to_string())
            }
        }
    }
}

/// The background update installs into `<staging>/<pack folder>`, so the install step keeps its
/// temporary files on the same volume and its swap never touches the live folder.
fn staging_home(home: &Path, game: Game) -> PathBuf {
    home.join(format!("{}.staged", datapack_dir_name(game)))
}

/// Swaps a pack an earlier run staged into the live folder before anything reads it, returning
/// whether it did. A rollback copy stays as `.prev` until the new pack loads. Leftovers of an
/// interrupted download are removed either way.
pub(crate) fn apply_staged(home: &Path, game: Game) -> Result<bool, UiNotice> {
    let staging = staging_home(home, game);
    let staged = staging.join(datapack_dir_name(game));
    let result = if staged.join("meta.json").is_file() {
        DataPack::load(&staged, game)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))
            .and_then(|_| swap_in(home, &staged, &home.join(datapack_dir_name(game))))
            .map(|()| true)
            .map_err(|error| {
                log::warn!(
                    "받아 둔 데이터 팩을 적용하지 못했습니다 ({:?})",
                    error.kind()
                );
                UiNotice::new(
                    UPDATE_NOTICE,
                    "받아 둔 데이터 팩을 적용하지 못했습니다. 기존 팩을 사용합니다",
                    NoticeLevel::Error,
                )
            })
    } else {
        Ok(false)
    };
    match fs::remove_dir_all(&staging) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => log::warn!(
            "데이터 팩 임시 폴더를 지우지 못했습니다 ({:?})",
            error.kind()
        ),
        _ => {}
    }
    result
}

/// The notice for a staged pack that loaded at startup.
pub(crate) fn applied_notice(patch: &str) -> UiNotice {
    UiNotice::new(
        UPDATE_NOTICE,
        format!("데이터 팩을 패치 {patch}로 갱신했습니다"),
        NoticeLevel::Info,
    )
}

fn swap_in(home: &Path, staged: &Path, live: &Path) -> io::Result<()> {
    let previous = live.with_extension("prev");
    let trash = (live.is_dir() && previous.exists())
        .then(|| tempfile::tempdir_in(home))
        .transpose()?;
    let displaced = trash
        .as_ref()
        .map_or(previous, |dir| dir.path().join("replaced"));
    let had_live = live.exists();
    if had_live {
        fs::rename(live, &displaced)?;
    }
    fs::rename(staged, live).inspect_err(|_| {
        if had_live && fs::rename(&displaced, live).is_err() {
            if let Some(trash) = trash {
                let _ = trash.keep();
            }
            log::warn!(
                "기존 데이터 팩 이름을 되돌리지 못했습니다. 다음 시작 때 백업에서 복원합니다"
            );
        }
    })
}

/// Puts back a loadable backup when the live folder holds no pack, then reports whether a user
/// pack exists. A failed restore is retried and reported by `first_install`.
pub(crate) fn has_user_pack(home: &Path, game: Game) -> bool {
    if let Err(error) = restore_backup(home, game) {
        log::warn!("{error}");
    }
    home.join(datapack_dir_name(game))
        .join("meta.json")
        .is_file()
}

fn restore_backup(home: &Path, game: Game) -> Result<(), InstallError> {
    if home
        .join(datapack_dir_name(game))
        .join("meta.json")
        .is_file()
    {
        return Ok(());
    }
    restore_loadable_backup(home, game).map(drop)
}

pub(crate) enum RepairOutcome {
    Repaired(UiNotice),
    /// The user closed the download window; startup ends like a cancelled first install.
    Cancelled,
    Failed,
}

/// Restores a loadable backup or, if startup has yet to try a download, reinstalls the current
/// release even when `meta.json` already matches.
pub(crate) fn repair(
    home: &Path,
    game: Game,
    client: &Arc<ReqwestClient>,
    user_agent: &str,
    release_url: &str,
    update_attempted: &mut bool,
) -> RepairOutcome {
    match restore_loadable_backup(home, game) {
        Ok(true) => {
            return RepairOutcome::Repaired(UiNotice::new(
                UPDATE_NOTICE,
                "손상된 데이터 팩 대신 이전 데이터 팩을 복원했습니다",
                NoticeLevel::Info,
            ));
        }
        Ok(false) if !*update_attempted => {}
        Ok(false) => return RepairOutcome::Failed,
        // The backup may still be good, so keep it rather than risk it for a download.
        Err(error) => {
            log::warn!("데이터 팩 복구 실패: {error}");
            return RepairOutcome::Failed;
        }
    }
    *update_attempted = true;
    let result = fetch_manifest(Arc::clone(client), game, release_url).and_then(|pack| {
        download_and_install(home, game, &pack, user_agent, release_url)?;
        Ok(pack)
    });
    match result {
        Ok(pack) => RepairOutcome::Repaired(UiNotice::new(
            UPDATE_NOTICE,
            format!("손상된 데이터 팩을 패치 {}로 다시 설치했습니다", pack.patch),
            NoticeLevel::Info,
        )),
        Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => {
            RepairOutcome::Cancelled
        }
        Err(error) => {
            log::warn!("데이터 팩 복구 실패: {error}");
            RepairOutcome::Failed
        }
    }
}

/// Swaps a loadable backup in for a live pack that holds no pack or failed to load. A backup that
/// could not be read is kept, since the failure may pass.
fn restore_loadable_backup(home: &Path, game: Game) -> Result<bool, InstallError> {
    let live = home.join(datapack_dir_name(game));
    let previous = live.with_extension("prev");
    match DataPack::load(&previous, game) {
        Ok(_) => {}
        Err(LoadError::Io { .. }) => return Err(InstallError::Replace),
        Err(_) => return Ok(false),
    }
    // Dropping the temporary directory deletes the damaged pack.
    let trash = tempfile::tempdir_in(home).map_err(|_| InstallError::Replace)?;
    let damaged = trash.path().join("damaged");
    let had_live = live.exists();
    if had_live {
        fs::rename(&live, &damaged).map_err(|_| InstallError::Replace)?;
    }
    if fs::rename(&previous, &live).is_err() {
        if had_live && fs::rename(&damaged, &live).is_err() {
            // Neither pack is at the live name; keep the moved one on disk rather than delete it.
            let _ = trash.keep();
            log::warn!("손상된 데이터 팩을 되돌리지 못해 임시 폴더에 남겼습니다");
        }
        return Err(InstallError::Replace);
    }
    Ok(true)
}

fn manifest_failure(game: Game, error: &anyhow::Error) -> PublicStartupError {
    if error.downcast_ref() == Some(&ManifestError::NeedsNewerApp) {
        PublicStartupError("프로그램을 최신 버전으로 업데이트하세요".to_owned())
    } else {
        startup_failure(game, UpdateFailureKind::of(error))
    }
}

fn startup_failure(game: Game, kind: UpdateFailureKind) -> PublicStartupError {
    let label = game.label();
    let folder = datapack_dir_name(game);
    // The release ZIP already holds the `{folder}` directory.
    let manual = format!(
        "릴리스 페이지에서 받은 ZIP을 %APPDATA%\\Exile-GPUI 폴더에 그대로 풀어 {folder} 폴더를 만드세요"
    );
    PublicStartupError(match kind {
        UpdateFailureKind::Network => {
            format!("{label} 데이터 팩을 내려받지 못했습니다. 인터넷 연결을 확인하거나 {manual}")
        }
        UpdateFailureKind::InvalidPack => {
            format!("{label} 데이터 팩 파일이 올바르지 않습니다. 잠시 후 다시 시도하거나 {manual}")
        }
        UpdateFailureKind::LocalInstall => format!(
            "{label} 데이터 팩을 설치하지 못했습니다. %APPDATA%\\Exile-GPUI 폴더의 쓰기 권한과 백신 차단을 확인하거나 받은 팩 폴더를 [paths] datapack_dir에 지정하세요"
        ),
    })
}

fn fetch_manifest(client: Arc<ReqwestClient>, game: Game, release_url: &str) -> Result<Pack> {
    let url = format!("{release_url}manifest.json");
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("datapack-manifest".into())
        .spawn(move || {
            let result = block_on(async {
                let body = response_body(&client, &url, Some(MANIFEST_DEADLINE)).await?;
                let mut bytes = Vec::new();
                body.take(MANIFEST_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .await
                    .map_err(|_| network("데이터 팩 목록을 읽지 못했습니다"))?;
                ensure!(
                    bytes.len() as u64 <= MANIFEST_BYTES,
                    invalid("데이터 팩 목록 크기가 제한을 넘었습니다")
                );
                Ok(Manifest::parse(&bytes)?.select(game)?)
            });
            let _ = sender.send(result);
        })
        .map_err(|_| local("데이터 팩 확인 작업을 시작하지 못했습니다"))?;
    receiver
        .recv_timeout(MANIFEST_DEADLINE)
        .map_err(|_| network("데이터 팩 목록을 제시간에 받지 못했습니다"))?
}

async fn response_body(
    client: &ReqwestClient,
    url: &str,
    deadline: Option<Duration>,
) -> Result<AsyncBody> {
    let request = Request::get(url)
        .follow_redirects(RedirectPolicy::FollowLimit(5))
        .when_some(deadline, |request, deadline| request.timeout(deadline))
        .body(AsyncBody::empty())
        .map_err(|_| network("데이터 팩 요청 주소가 올바르지 않습니다"))?;
    let response = client
        .send(request)
        .await
        .map_err(|_| network("데이터 팩 서버에 연결하지 못했습니다"))?;
    if !response.status().is_success() {
        log::warn!(
            "데이터 팩 서버가 HTTP {}로 응답했습니다",
            response.status().as_u16()
        );
        return Err(network("데이터 팩 서버가 오류로 응답했습니다"));
    }
    Ok(response.into_body())
}

/// The worker can finish while the progress window is being created, including on unwind.
struct SignalDone<'a>(&'a AtomicBool);

impl Drop for SignalDone<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// One window covers both phases, so a Cancel press is never lost between them.
fn show_progress(
    game: Game,
    received: &AtomicU64,
    total: u64,
    downloaded: &AtomicBool,
    done: &AtomicBool,
    cancel: &InstallCancellation,
) {
    let titles = [UpdatePhase::Downloading, UpdatePhase::Installing].map(|phase| phase.title(game));
    if exile_platform::progress::run_progress(
        [&titles[0], &titles[1]],
        received,
        total,
        downloaded,
        done,
        cancel,
    )
    .is_err()
    {
        log::warn!("데이터 팩 진행 창을 열거나 갱신하지 못했습니다");
    }
}

fn download_and_install(
    home: &Path,
    game: Game,
    pack: &Pack,
    user_agent: &str,
    release_url: &str,
) -> Result<()> {
    let received = AtomicU64::new(0);
    let downloaded = AtomicBool::new(false);
    let done = AtomicBool::new(false);
    let cancel = InstallCancellation::default();
    let (abort, registration) = AbortHandle::new_pair();
    thread::scope(|scope| {
        let signal_done = SignalDone(&done);
        let (received, downloaded, cancel) = (&received, &downloaded, &cancel);
        let worker = thread::Builder::new()
            .name("datapack-install".into())
            .spawn_scoped(scope, move || {
                let _done = signal_done;
                fetch_and_install(
                    home,
                    pack,
                    user_agent,
                    release_url,
                    cancel,
                    registration,
                    |bytes| received.store(bytes, Ordering::Relaxed),
                    || downloaded.store(true, Ordering::Relaxed),
                )
            })
            .map_err(|_| local("데이터 팩 다운로드 작업을 시작하지 못했습니다"))?;
        show_progress(game, received, pack.size, downloaded, &done, cancel);
        if cancel.is_cancelled() {
            abort.abort();
        }
        let result = worker
            .join()
            .map_err(|_| local("데이터 팩 다운로드 작업이 중단되었습니다"))?;
        // Cancellation wins even if the worker encountered an error before the pump closed.
        result.map_err(|error| {
            if cancel.is_cancelled() {
                InstallError::Cancelled.into()
            } else {
                error
            }
        })
    })
}

/// Downloads `pack` into a temporary folder under `home`, then installs it as `home`'s pack.
#[allow(clippy::too_many_arguments)]
fn fetch_and_install(
    home: &Path,
    pack: &Pack,
    user_agent: &str,
    release_url: &str,
    cancel: &InstallCancellation,
    registration: AbortRegistration,
    on_bytes: impl FnMut(u64),
    on_downloaded: impl FnOnce(),
) -> Result<()> {
    let temporary = tempfile::tempdir_in(home)
        .map_err(|_| local("데이터 팩 다운로드 폴더를 만들지 못했습니다"))?;
    let zip_path = temporary.path().join("pack.zip");
    // The pinned client spawns the request, but reqwest starts each idle timer
    // when its response body is polled on this worker.
    let _runtime = reqwest_client::runtime().enter();
    let client =
        ReqwestClient::proxy_user_agent_and_read_timeout(None, user_agent, Some(PACK_READ_TIMEOUT))
            .map_err(|_| network("데이터 팩 HTTP 클라이언트를 초기화하지 못했습니다"))?;
    block_on(Abortable::new(
        download_zip(&client, release_url, pack, &zip_path, on_bytes),
        registration,
    ))
    .map_err(|_| InstallError::Cancelled)??;
    on_downloaded();
    Ok(install::extract_and_install(home, &zip_path, pack, cancel)?)
}

async fn download_zip(
    client: &ReqwestClient,
    release_url: &str,
    pack: &Pack,
    destination: &Path,
    mut on_bytes: impl FnMut(u64),
) -> Result<()> {
    let url = format!("{release_url}{}", pack.file);
    let mut body = response_body(client, &url, None).await?.take(pack.size + 1);
    let mut file =
        File::create_new(destination).map_err(|_| local("데이터 팩 ZIP을 만들지 못했습니다"))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 16 * 1024];
    let mut bytes = 0;
    loop {
        let count = body
            .read(&mut buffer)
            .await
            .map_err(|_| network("데이터 팩 ZIP을 받지 못했습니다"))?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        ensure!(
            bytes <= pack.size,
            invalid("데이터 팩 ZIP 크기가 목록과 일치하지 않습니다")
        );
        let chunk = &buffer[..count];
        hash.update(chunk);
        file.write_all(chunk)
            .map_err(|_| local("데이터 팩 ZIP을 저장하지 못했습니다"))?;
        on_bytes(bytes);
    }
    ensure!(
        bytes == pack.size,
        invalid("데이터 팩 ZIP 크기가 목록과 일치하지 않습니다")
    );
    let mut actual = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(actual, "{byte:02x}").expect("문자열 쓰기는 실패하지 않습니다");
    }
    ensure!(
        actual.eq_ignore_ascii_case(&pack.sha256),
        invalid("데이터 팩 ZIP 해시가 일치하지 않습니다")
    );
    file.flush()
        .map_err(|_| local("데이터 팩 ZIP을 저장하지 못했습니다"))?;
    Ok(())
}

#[cfg(test)]
mod tests;
