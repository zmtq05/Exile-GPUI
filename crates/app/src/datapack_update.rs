//! Finish any automatic pack update before GPUI opens files from the live pack.

use std::{
    fmt::Write as _,
    fs::{self, File},
    io::Write,
    path::Path,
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
    future::{AbortHandle, Abortable},
};
use http_client::{AsyncBody, HttpClient as _, HttpRequestExt as _, RedirectPolicy, Request};
use reqwest_client::ReqwestClient;
use sha2::{Digest, Sha256};

use crate::{
    app::PublicStartupError,
    session::{NoticeLevel, UiNotice},
};

pub(crate) const RELEASE_URL: &str =
    "https://github.com/zmtq05/Exile-GPUI/releases/download/datapack/";
const MANIFEST_BYTES: u64 = 64 * 1024;
const MANIFEST_DEADLINE: Duration = Duration::from_secs(5);
const PACK_READ_TIMEOUT: Duration = Duration::from_secs(30);
const UPDATE_NOTICE: &str = "datapack-update";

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

#[derive(Debug)]
pub(crate) struct Ensured {
    pub(crate) notices: Vec<UiNotice>,
    /// A download ran or was cancelled, so a load failure may only restore the local backup.
    pub(crate) downloaded: bool,
}

/// `None` is a first-install cancellation and ends startup without a dialog.
pub(crate) fn ensure(
    home: &Path,
    game: Game,
    client: &Arc<ReqwestClient>,
    user_agent: &str,
    release_url: &str,
) -> Result<Option<Ensured>, PublicStartupError> {
    let recovery = restore_backup(home, game);
    let meta = home.join(datapack_dir_name(game)).join("meta.json");
    let has_pack = meta.is_file();
    let checked = |notices| {
        Some(Ensured {
            notices,
            downloaded: false,
        })
    };
    if let Err(error) = recovery {
        log::warn!("{error}");
        return update_failure(game, has_pack, UpdateFailureKind::LocalInstall).map(checked);
    }
    let pack = match fetch_manifest(Arc::clone(client), game, release_url) {
        Ok(pack) => pack,
        Err(error) => return manifest_failure(game, has_pack, error).map(checked),
    };
    if file_hash(&meta).is_ok_and(|hash| hash.eq_ignore_ascii_case(&pack.meta_sha256)) {
        return Ok(checked(Vec::new()));
    }
    let downloaded = |notices| {
        Some(Ensured {
            notices,
            downloaded: true,
        })
    };
    match download_and_install(home, game, &pack, user_agent, release_url) {
        Ok(()) => Ok(downloaded(vec![UiNotice::new(
            UPDATE_NOTICE,
            format!("데이터 팩을 패치 {}로 갱신했습니다", pack.patch),
            NoticeLevel::Info,
        )])),
        Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => Ok(if has_pack {
            downloaded(Vec::new())
        } else {
            None
        }),
        Err(error) => {
            log::warn!("데이터 팩 갱신 실패: {error}");
            update_failure(game, has_pack, UpdateFailureKind::of(&error)).map(downloaded)
        }
    }
}

/// Puts back a loadable backup when the live folder holds no pack, then reports whether a user
/// pack exists. A failed restore is retried and reported by `ensure`.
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

/// Replaces a live pack whose files failed to load, from a loadable backup or else, when `download`
/// allows it, by reinstalling the current release even if `meta.json` already matches.
pub(crate) fn repair(
    home: &Path,
    game: Game,
    client: &Arc<ReqwestClient>,
    user_agent: &str,
    release_url: &str,
    download: bool,
) -> RepairOutcome {
    match restore_loadable_backup(home, game) {
        Ok(true) => {
            return RepairOutcome::Repaired(UiNotice::new(
                UPDATE_NOTICE,
                "손상된 데이터 팩 대신 이전 데이터 팩을 복원했습니다",
                NoticeLevel::Info,
            ));
        }
        Ok(false) if download => {}
        Ok(false) => return RepairOutcome::Failed,
        // The backup may still be good, so keep it rather than risk it for a download.
        Err(error) => {
            log::warn!("데이터 팩 복구 실패: {error}");
            return RepairOutcome::Failed;
        }
    }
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

fn manifest_failure(
    game: Game,
    has_pack: bool,
    error: anyhow::Error,
) -> Result<Vec<UiNotice>, PublicStartupError> {
    let needs_newer = error.downcast_ref() == Some(&ManifestError::NeedsNewerApp);
    if !has_pack {
        return Err(if needs_newer {
            PublicStartupError("프로그램을 최신 버전으로 업데이트하세요".to_owned())
        } else {
            startup_failure(game, UpdateFailureKind::of(&error))
        });
    }
    if needs_newer {
        return Ok(vec![UiNotice::new(
            UPDATE_NOTICE,
            "새 데이터 팩은 더 최신 프로그램이 필요합니다",
            NoticeLevel::Info,
        )]);
    }
    log::warn!("데이터 팩 목록 확인 실패: {error}");
    Ok(Vec::new())
}

fn update_failure(
    game: Game,
    has_pack: bool,
    kind: UpdateFailureKind,
) -> Result<Vec<UiNotice>, PublicStartupError> {
    if !has_pack {
        return Err(startup_failure(game, kind));
    }
    Ok(vec![UiNotice::new(
        UPDATE_NOTICE,
        "데이터 팩 갱신에 실패했습니다. 기존 팩을 사용합니다",
        NoticeLevel::Error,
    )])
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
                let temporary = tempfile::tempdir_in(home)
                    .map_err(|_| local("데이터 팩 다운로드 폴더를 만들지 못했습니다"))?;
                let zip_path = temporary.path().join("pack.zip");
                // The pinned client spawns the request, but reqwest starts each idle timer
                // when its response body is polled on this worker.
                let _runtime = reqwest_client::runtime().enter();
                let client = ReqwestClient::proxy_user_agent_and_read_timeout(
                    None,
                    user_agent,
                    Some(PACK_READ_TIMEOUT),
                )
                .map_err(|_| network("데이터 팩 HTTP 클라이언트를 초기화하지 못했습니다"))?;
                block_on(Abortable::new(
                    download_zip(&client, release_url, pack, &zip_path, received),
                    registration,
                ))
                .map_err(|_| InstallError::Cancelled)??;
                downloaded.store(true, Ordering::Relaxed);
                Ok::<_, anyhow::Error>(install::extract_and_install(home, &zip_path, pack, cancel)?)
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

async fn download_zip(
    client: &ReqwestClient,
    release_url: &str,
    pack: &Pack,
    destination: &Path,
    received: &AtomicU64,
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
        received.store(bytes, Ordering::Relaxed);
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
