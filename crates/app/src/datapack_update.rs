//! Finish any automatic pack update before GPUI opens files from the live pack.

use std::{
    fmt::Write as _,
    fs::File,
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

use anyhow::{Result, anyhow, ensure};
use exile_core::{
    datapack::{
        install::{self, InstallError},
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

const RELEASE_URL: &str = "https://github.com/zmtq05/Exile-GPUI/releases/download/datapack/";
const MANIFEST_BYTES: u64 = 64 * 1024;
const MANIFEST_DEADLINE: Duration = Duration::from_secs(5);
const PACK_READ_TIMEOUT: Duration = Duration::from_secs(30);
const UPDATE_NOTICE: &str = "datapack-update";

/// `None` is a first-install cancellation and ends startup without a dialog.
pub(crate) fn ensure(
    home: &Path,
    game: Game,
    client: &Arc<ReqwestClient>,
    user_agent: &str,
) -> Result<Option<Vec<UiNotice>>, PublicStartupError> {
    let recovery = install::recover(home, game);
    let meta = home.join(datapack_dir_name(game)).join("meta.json");
    let has_pack = meta.is_file();
    if let Err(error) = recovery {
        log::warn!("{error}");
        return update_failure(game, has_pack);
    }
    let pack = match fetch_manifest(Arc::clone(client), game) {
        Ok(pack) => pack,
        Err(error) => return manifest_failure(game, has_pack, error),
    };
    if file_hash(&meta).is_ok_and(|hash| hash.eq_ignore_ascii_case(&pack.meta_sha256)) {
        return Ok(Some(Vec::new()));
    }
    match download_and_install(home, &pack, user_agent) {
        Ok(()) => Ok(Some(vec![UiNotice::new(
            UPDATE_NOTICE,
            format!("데이터 팩을 패치 {}로 갱신했습니다", pack.patch),
            NoticeLevel::Info,
        )])),
        Err(error) if error.downcast_ref() == Some(&InstallError::Cancelled) => {
            Ok(has_pack.then(Vec::new))
        }
        Err(error) => {
            log::warn!("데이터 팩 갱신 실패: {error}");
            update_failure(game, has_pack)
        }
    }
}

fn manifest_failure(
    game: Game,
    has_pack: bool,
    error: anyhow::Error,
) -> Result<Option<Vec<UiNotice>>, PublicStartupError> {
    let needs_newer = error.downcast_ref() == Some(&ManifestError::NeedsNewerApp);
    if !has_pack {
        return Err(startup_failure(game, needs_newer));
    }
    if needs_newer {
        return Ok(Some(vec![UiNotice::new(
            UPDATE_NOTICE,
            "새 데이터 팩은 더 최신 프로그램이 필요합니다",
            NoticeLevel::Info,
        )]));
    }
    log::warn!("데이터 팩 목록 확인 실패: {error}");
    Ok(Some(Vec::new()))
}

fn update_failure(game: Game, has_pack: bool) -> Result<Option<Vec<UiNotice>>, PublicStartupError> {
    if !has_pack {
        return Err(startup_failure(game, false));
    }
    Ok(Some(vec![UiNotice::new(
        UPDATE_NOTICE,
        "데이터 팩 갱신에 실패했습니다. 기존 팩을 사용합니다",
        NoticeLevel::Error,
    )]))
}

fn startup_failure(game: Game, needs_newer: bool) -> PublicStartupError {
    let message = if needs_newer {
        "프로그램을 최신 버전으로 업데이트하세요".to_owned()
    } else {
        let folder = datapack_dir_name(game);
        format!(
            "데이터 팩을 내려받지 못했습니다. 인터넷 연결을 확인하거나 릴리스 페이지에서 받은 팩을 %APPDATA%\\Exile-GPUI\\{folder}에 풀어 넣으세요"
        )
    };
    PublicStartupError(message)
}

fn fetch_manifest(client: Arc<ReqwestClient>, game: Game) -> Result<Pack> {
    let url = format!("{RELEASE_URL}manifest.json");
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
                    .map_err(|_| anyhow!("데이터 팩 목록을 읽지 못했습니다"))?;
                ensure!(
                    bytes.len() as u64 <= MANIFEST_BYTES,
                    "데이터 팩 목록 크기가 제한을 넘었습니다"
                );
                Ok(Manifest::parse(&bytes)?.select(game)?)
            });
            let _ = sender.send(result);
        })
        .map_err(|_| anyhow!("데이터 팩 확인 작업을 시작하지 못했습니다"))?;
    receiver
        .recv_timeout(MANIFEST_DEADLINE)
        .map_err(|_| anyhow!("데이터 팩 목록을 제시간에 받지 못했습니다"))?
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
        .map_err(|_| anyhow!("데이터 팩 요청 주소가 올바르지 않습니다"))?;
    let response = client
        .send(request)
        .await
        .map_err(|_| anyhow!("데이터 팩 서버에 연결하지 못했습니다"))?;
    ensure!(
        response.status().is_success(),
        "데이터 팩 서버가 HTTP {}로 응답했습니다",
        response.status().as_u16()
    );
    Ok(response.into_body())
}

/// The worker can finish while the window is being created, including on unwind.
struct SignalDone<'a>(&'a AtomicBool);

impl Drop for SignalDone<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn download_and_install(home: &Path, pack: &Pack, user_agent: &str) -> Result<()> {
    let received = AtomicU64::new(0);
    let done = AtomicBool::new(false);
    let cancel = AtomicBool::new(false);
    let (abort, registration) = AbortHandle::new_pair();
    thread::scope(|scope| {
        let signal_done = SignalDone(&done);
        let (received, cancel) = (&received, &cancel);
        let worker = thread::Builder::new()
            .name("datapack-install".into())
            .spawn_scoped(scope, move || {
                let _done = signal_done;
                let temporary = tempfile::tempdir_in(home)
                    .map_err(|_| anyhow!("데이터 팩 다운로드 폴더를 만들지 못했습니다"))?;
                let zip_path = temporary.path().join("pack.zip");
                // The pinned client spawns the request, but reqwest starts each idle timer
                // when its response body is polled on this worker.
                let _runtime = reqwest_client::runtime().enter();
                let client = ReqwestClient::proxy_user_agent_and_read_timeout(
                    None,
                    user_agent,
                    Some(PACK_READ_TIMEOUT),
                )
                .map_err(|_| anyhow!("데이터 팩 HTTP 클라이언트를 초기화하지 못했습니다"))?;
                block_on(Abortable::new(
                    download_zip(&client, pack, &zip_path, received),
                    registration,
                ))
                .map_err(|_| InstallError::Cancelled)??;
                Ok::<_, anyhow::Error>(install::extract_and_install(home, &zip_path, pack, cancel)?)
            })
            .map_err(|_| anyhow!("데이터 팩 다운로드 작업을 시작하지 못했습니다"))?;
        if exile_platform::progress::run_progress(
            "데이터 팩 다운로드",
            received,
            pack.size,
            &done,
            cancel,
        )
        .is_err()
        {
            log::warn!("데이터 팩 진행 창을 열거나 갱신하지 못했습니다");
        }
        if cancel.load(Ordering::Relaxed) {
            abort.abort();
        }
        worker
            .join()
            .map_err(|_| anyhow!("데이터 팩 다운로드 작업이 중단되었습니다"))?
    })
}

async fn download_zip(
    client: &ReqwestClient,
    pack: &Pack,
    destination: &Path,
    received: &AtomicU64,
) -> Result<()> {
    let url = format!("{RELEASE_URL}{}", pack.file);
    let mut body = response_body(client, &url, None).await?.take(pack.size + 1);
    let mut file =
        File::create_new(destination).map_err(|_| anyhow!("데이터 팩 ZIP을 만들지 못했습니다"))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 16 * 1024];
    let mut bytes = 0;
    loop {
        let count = body
            .read(&mut buffer)
            .await
            .map_err(|_| anyhow!("데이터 팩 ZIP을 받지 못했습니다"))?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        ensure!(
            bytes <= pack.size,
            "데이터 팩 ZIP 크기가 목록과 일치하지 않습니다"
        );
        let chunk = &buffer[..count];
        hash.update(chunk);
        file.write_all(chunk)
            .map_err(|_| anyhow!("데이터 팩 ZIP을 저장하지 못했습니다"))?;
        received.store(bytes, Ordering::Relaxed);
    }
    ensure!(
        bytes == pack.size,
        "데이터 팩 ZIP 크기가 목록과 일치하지 않습니다"
    );
    let mut actual = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(actual, "{byte:02x}").expect("문자열 쓰기는 실패하지 않습니다");
    }
    ensure!(
        actual.eq_ignore_ascii_case(&pack.sha256),
        "데이터 팩 ZIP 해시가 일치하지 않습니다"
    );
    file.flush()
        .map_err(|_| anyhow!("데이터 팩 ZIP을 저장하지 못했습니다"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_first_install_errors_omit_private_details() {
        let error = manifest_failure(Game::Poe2, false, anyhow!("private-url private-os-error"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("%APPDATA%\\Exile-GPUI\\datapack-poe2"));
        assert!(!error.contains("private-"));

        let error = manifest_failure(
            Game::Poe2,
            false,
            anyhow::Error::new(ManifestError::NeedsNewerApp).context("private-manifest-path"),
        )
        .unwrap_err()
        .to_string();
        assert_eq!(error, "프로그램을 최신 버전으로 업데이트하세요");
        assert!(!error.contains("private-"));
    }
}
