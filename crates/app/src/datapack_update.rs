use std::{
    fmt::Write as _,
    fs::{self, File},
    future::{Pending, pending},
    io::{self, Write},
    path::{Path, PathBuf},
    pin::pin,
    rc::Rc,
    sync::{Arc, mpsc},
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
    future::{AbortHandle, AbortRegistration, Abortable, Either, select},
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
    cancel: &'a InstallCancellation,
    // The requests share one abort waker and never wait concurrently.
    cancelled: Abortable<Pending<()>>,
    report: &'a dyn Fn(UpdateState),
}

impl<'a> PackJob<'a> {
    pub(crate) fn new(
        source: &'a PackSource,
        control: &'a UpdateControl,
        registration: AbortRegistration,
        report: &'a dyn Fn(UpdateState),
    ) -> Self {
        Self {
            source,
            cancel: &control.cancel,
            cancelled: Abortable::new(pending(), registration),
            report,
        }
    }

    fn fetch_manifest(&self) -> Result<Pack> {
        (self.report)(UpdateState::Checking);
        let manifest = fetch_manifest(
            Arc::clone(&self.source.client),
            self.source.game,
            &self.source.release_url,
            self.cancelled.clone(),
        );
        self.cancelled_first(manifest)
    }

    /// Downloads `pack` and installs it under `home`, which is either the live or the staging home.
    fn install(&self, home: &Path, pack: &Pack) -> Result<()> {
        let total = pack.size;
        (self.report)(UpdateState::Downloading { received: 0, total });
        let mut shown = 0;
        let installed = fetch_and_install(
            home,
            pack,
            &self.source.user_agent,
            &self.source.release_url,
            self.cancel,
            self.cancelled.clone(),
            |received| {
                let step = received >> 20;
                if step != shown || received == total {
                    shown = step;
                    (self.report)(UpdateState::Downloading { received, total });
                }
            },
            || (self.report)(UpdateState::Installing),
        );
        self.cancelled_first(installed)
    }

    /// An accepted cancellation outranks whatever error it caused.
    fn cancelled_first<T>(&self, result: Result<T>) -> Result<T> {
        if self.cancel.is_cancelled() {
            Err(InstallError::Cancelled.into())
        } else {
            result
        }
    }

    /// `Ok(None)` means the user cancelled.
    pub(crate) fn first_install(&self) -> Result<Option<UiNotice>> {
        let PackSource { home, game, .. } = self.source;
        if let Err(error) = restore_backup(home, *game) {
            log::warn!("{error}");
            return Err(startup_failure(*game, UpdateFailureKind::LocalInstall).into());
        }
        let installed = self
            .fetch_manifest()
            .and_then(|pack| self.install(home, &pack).map(|()| pack));
        match installed {
            Ok(pack) => Ok(Some(UiNotice::new(
                UPDATE_NOTICE,
                format!("데이터 팩 패치 {}를 설치했습니다", pack.patch),
                NoticeLevel::Info,
            ))),
            Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => Ok(None),
            Err(error) => {
                log::warn!("데이터 팩 설치 실패: {error}");
                Err(first_install_failure(*game, error))
            }
        }
    }

    pub(crate) fn repair(&self, update_attempted: &mut bool) -> RepairOutcome {
        let PackSource { home, game, .. } = self.source;
        match restore_loadable_backup(home, *game) {
            Ok(true) => {
                return RepairOutcome::Repaired(UiNotice::new(
                    UPDATE_NOTICE,
                    "손상된 데이터 팩 대신 이전 데이터 팩을 복원했습니다",
                    NoticeLevel::Info,
                ));
            }
            Ok(false) if !*update_attempted => {}
            Ok(false) => return RepairOutcome::Failed,
            Err(error) => {
                log::warn!("데이터 팩 복구 실패: {error}");
                return RepairOutcome::Failed;
            }
        }
        *update_attempted = true;
        let installed = self
            .fetch_manifest()
            .and_then(|pack| self.install(home, &pack).map(|()| pack));
        match installed {
            Ok(pack) => RepairOutcome::Repaired(UiNotice::new(
                UPDATE_NOTICE,
                format!("손상된 데이터 팩을 패치 {}로 다시 설치했습니다", pack.patch),
                NoticeLevel::Info,
            )),
            Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => {
                RepairOutcome::Cancelled
            }
            Err(error) if error.downcast_ref() == Some(&ManifestError::NeedsNewerApp) => {
                RepairOutcome::NeedsNewerApp
            }
            Err(error) => {
                log::warn!("데이터 팩 복구 실패: {error}");
                RepairOutcome::Failed
            }
        }
    }

    /// Stages a newer pack next to the live one for [`apply_staged`] at the next start.
    fn stage_update(&self) -> UpdateState {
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
                log::warn!("데이터 팩 목록 확인 실패: {error}");
                return UpdateState::CheckFailed(error.to_string());
            }
        };
        let meta = home.join(datapack_dir_name(*game)).join("meta.json");
        if file_hash(&meta).is_ok_and(|hash| hash.eq_ignore_ascii_case(&pack.meta_sha256)) {
            return UpdateState::UpToDate;
        }
        let staging = staging_home(home, *game);
        let staged = fs::create_dir_all(&staging)
            .map_err(|_| local("데이터 팩 다운로드 폴더를 만들지 못했습니다"))
            .and_then(|()| self.install(&staging, &pack));
        match staged {
            Ok(()) => UpdateState::Ready { patch: pack.patch },
            Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => {
                UpdateState::Cancelled
            }
            Err(error) => {
                log::warn!("데이터 팩 갱신 실패: {error}");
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
            Self::Ready { patch } => format!("패치 {patch} 준비됨 | 재시작하면 적용됩니다"),
            Self::NeedsNewerApp => "새 데이터 팩은 더 최신 프로그램이 필요합니다".into(),
            Self::Cancelled => "갱신을 취소했습니다. 기존 팩을 사용합니다".into(),
            Self::CheckFailed(reason) => format!("확인 실패: {reason}"),
            Self::Failed(reason) => format!("갱신 실패: {reason}. 기존 팩을 사용합니다"),
        }
    }

    pub(crate) fn notice(&self) -> Option<UiNotice> {
        let (text, level) = match self {
            Self::Ready { patch } => (
                format!("데이터 팩 패치 {patch}를 받았습니다. 재시작하면 적용됩니다"),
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

    /// Returns false once the disk swap has started and the run can only finish.
    pub(crate) fn cancel(&self) -> bool {
        let accepted = self.cancel.request_cancel();
        if accepted {
            self.abort.abort();
        }
        accepted
    }
}

pub(crate) struct UpdateProgress {
    pub(crate) control: Arc<UpdateControl>,
    pub(crate) states: async_channel::Receiver<UpdateState>,
}

/// Holds the single-instance guard until the worker thread has stopped touching the home folder.
pub(crate) struct UpdateWorker<G> {
    control: Arc<UpdateControl>,
    thread: Option<thread::JoinHandle<()>>,
    _guard: Rc<G>,
}

impl<G> UpdateWorker<G> {
    pub(crate) fn new(
        control: Arc<UpdateControl>,
        thread: Option<thread::JoinHandle<()>>,
        guard: Rc<G>,
    ) -> Self {
        Self {
            control,
            thread,
            _guard: guard,
        }
    }
}

impl<G> Drop for UpdateWorker<G> {
    fn drop(&mut self) {
        self.control.cancel();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::warn!("데이터 팩 작업이 중단되었습니다");
        }
    }
}

impl PackSource {
    pub(crate) fn spawn_update<G>(self, guard: Rc<G>) -> (UpdateWorker<G>, UpdateProgress) {
        let (control, registration) = UpdateControl::new();
        let control = Arc::new(control);
        let (sender, receiver) = async_channel::unbounded();
        let worker = Arc::clone(&control);
        let report = sender.clone();
        let spawned = thread::Builder::new()
            .name("datapack-update".into())
            .spawn(move || {
                let send = |state| {
                    let _ = report.send_blocking(state);
                };
                send(PackJob::new(&self, &worker, registration, &send).stage_update());
            });
        if spawned.is_err() {
            let _ = sender.try_send(UpdateState::Failed(
                "데이터 팩 갱신 작업을 시작하지 못했습니다".into(),
            ));
        }
        (
            UpdateWorker::new(Arc::clone(&control), spawned.ok(), guard),
            UpdateProgress {
                control,
                states: receiver,
            },
        )
    }
}

fn staging_home(home: &Path, game: Game) -> PathBuf {
    home.join(format!("{}.staged", datapack_dir_name(game)))
}

pub(crate) fn staged_pack_dir(home: &Path, game: Game) -> PathBuf {
    staging_home(home, game).join(datapack_dir_name(game))
}

pub(crate) fn apply_staged(home: &Path, game: Game) -> Result<bool, UiNotice> {
    let staging = staging_home(home, game);
    let staged = staged_pack_dir(home, game);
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
    Cancelled,
    NeedsNewerApp,
    Failed,
}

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
            let _ = trash.keep();
            log::warn!("손상된 데이터 팩을 되돌리지 못해 임시 폴더에 남겼습니다");
        }
        return Err(InstallError::Replace);
    }
    Ok(true)
}

pub(crate) fn needs_newer_app() -> anyhow::Error {
    anyhow::Error::new(ManifestError::NeedsNewerApp).context(PublicStartupError(
        "프로그램을 최신 버전으로 업데이트하세요".to_owned(),
    ))
}

fn first_install_failure(game: Game, error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref() == Some(&ManifestError::NeedsNewerApp) {
        needs_newer_app()
    } else {
        startup_failure(game, UpdateFailureKind::of(&error)).into()
    }
}

fn startup_failure(game: Game, kind: UpdateFailureKind) -> PublicStartupError {
    let label = game.label();
    let folder = datapack_dir_name(game);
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

fn request_or_cancel<T>(
    request: impl Future<Output = Result<T>>,
    cancelled: impl Future,
) -> Result<T> {
    match block_on(select(pin!(cancelled), pin!(request))) {
        Either::Left(_) => Err(InstallError::Cancelled.into()),
        Either::Right((result, _)) => result,
    }
}

fn fetch_manifest(
    client: Arc<ReqwestClient>,
    game: Game,
    release_url: &str,
    cancelled: impl Future + Send + 'static,
) -> Result<Pack> {
    let url = format!("{release_url}manifest.json");
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("datapack-manifest".into())
        .spawn(move || {
            let request = async {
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
            };
            let _ = sender.send(request_or_cancel(request, cancelled));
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

#[allow(clippy::too_many_arguments)]
fn fetch_and_install(
    home: &Path,
    pack: &Pack,
    user_agent: &str,
    release_url: &str,
    cancel: &InstallCancellation,
    cancelled: impl Future,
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
    request_or_cancel(
        download_zip(&client, release_url, pack, &zip_path, on_bytes),
        cancelled,
    )?;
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
