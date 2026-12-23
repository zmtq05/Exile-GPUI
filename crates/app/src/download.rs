//! 데이터 팩과 앱 릴리스를 받는 HTTP 요청. 모두 작업 스레드를 막고, 취소하면 바로 돌아온다.

use std::{
    fmt::Write as _,
    fs::File,
    future::{Pending, pending},
    io::Write,
    path::Path,
    pin::pin,
    time::Duration,
};

use anyhow::{Result, ensure};
use exile_core::datapack::install::{InstallCancellation, InstallError};
use futures::{
    AsyncReadExt as _,
    executor::block_on,
    future::{AbortHandle, AbortRegistration, Abortable, Either, select},
};
use http_client::{AsyncBody, HttpClient as _, HttpRequestExt as _, RedirectPolicy, Request};
use reqwest_client::ReqwestClient;
use sha2::{Digest, Sha256};

const MANIFEST_BYTES: u64 = 64 * 1024;
pub(crate) const MANIFEST_DEADLINE: Duration = Duration::from_secs(5);
const FILE_READ_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FailureKind {
    Network,
    Invalid,
    Local,
}

#[derive(Debug)]
pub(crate) struct Failure {
    pub(crate) kind: FailureKind,
    message: &'static str,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for Failure {}

fn fail(kind: FailureKind, message: &'static str) -> anyhow::Error {
    Failure { kind, message }.into()
}

pub(crate) fn network(message: &'static str) -> anyhow::Error {
    fail(FailureKind::Network, message)
}

pub(crate) fn invalid(message: &'static str) -> anyhow::Error {
    fail(FailureKind::Invalid, message)
}

pub(crate) fn local(message: &'static str) -> anyhow::Error {
    fail(FailureKind::Local, message)
}

pub struct UpdateControl {
    pub(crate) cancel: InstallCancellation,
    abort: AbortHandle,
}

impl UpdateControl {
    pub fn new() -> (Self, Cancelled) {
        let (abort, registration) = AbortHandle::new_pair();
        (
            Self {
                cancel: InstallCancellation::default(),
                abort,
            },
            Cancelled::new(registration),
        )
    }

    /// Returns false once the disk swap has started and the run can only finish.
    pub fn cancel(&self) -> bool {
        let accepted = self.cancel.request_cancel();
        self.abort.abort();
        accepted
    }

    /// An accepted cancellation outranks whatever error it caused.
    pub(crate) fn cancelled_first<T>(&self, result: Result<T>) -> Result<T> {
        if self.cancel.is_cancelled() {
            Err(InstallError::Cancelled.into())
        } else {
            result
        }
    }
}

/// 취소되면 끝나는 신호. 한 작업의 요청들은 같은 신호를 쓰므로 동시에 기다리지 않는다.
#[derive(Clone)]
pub struct Cancelled(Abortable<Pending<()>>);

impl Cancelled {
    fn new(registration: AbortRegistration) -> Self {
        Self(Abortable::new(pending(), registration))
    }

    pub(crate) fn requested(&self) -> bool {
        self.0.is_aborted()
    }

    pub(crate) fn wait_for<T>(&self, request: impl Future<Output = Result<T>>) -> Result<T> {
        match block_on(select(pin!(self.0.clone()), pin!(request))) {
            Either::Left(_) => Err(InstallError::Cancelled.into()),
            Either::Right((result, _)) => result,
        }
    }
}

/// 작은 목록 파일을 통째로 읽는다.
pub(crate) fn manifest(
    client: &ReqwestClient,
    url: &str,
    cancelled: &Cancelled,
) -> Result<Vec<u8>> {
    cancelled.wait_for(async {
        let body = response_body(client, url, Some(MANIFEST_DEADLINE)).await?;
        let mut bytes = Vec::new();
        body.take(MANIFEST_BYTES + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| network("목록을 읽지 못했습니다"))?;
        ensure!(
            bytes.len() as u64 <= MANIFEST_BYTES,
            invalid("목록 크기가 제한을 넘었습니다")
        );
        Ok(bytes)
    })
}

/// 목록이 약속한 크기와 해시를 가진 파일.
pub(crate) struct Expected<'a> {
    pub(crate) url: &'a str,
    pub(crate) size: u64,
    pub(crate) sha256: &'a str,
}

/// `destination`에 받아 크기와 해시를 확인한다. `progress`는 1MiB마다, 그리고 다 받았을 때 부른다.
pub(crate) fn file(
    user_agent: &str,
    expected: &Expected<'_>,
    destination: &Path,
    cancelled: &Cancelled,
    progress: impl Fn(u64),
) -> Result<()> {
    // 본문을 폴링하는 이 작업 스레드에서 각 읽기의 유휴 타이머가 시작된다.
    let _runtime = reqwest_client::runtime().enter();
    let client =
        ReqwestClient::proxy_user_agent_and_read_timeout(None, user_agent, Some(FILE_READ_TIMEOUT))
            .map_err(|_| network("HTTP 클라이언트를 초기화하지 못했습니다"))?;
    let mut shown = 0;
    let on_bytes = |received: u64| {
        let step = received >> 20;
        if step != shown || received == expected.size {
            shown = step;
            progress(received);
        }
    };
    cancelled.wait_for(verified_file(&client, expected, destination, on_bytes))
}

pub(crate) fn progress_text(received: u64, total: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    format!(
        "다운로드 중 {:.1}/{:.1} MB",
        received as f64 / MIB,
        total as f64 / MIB
    )
}

/// 0~1.
pub(crate) fn fraction(received: u64, total: u64) -> f32 {
    received.min(total) as f32 / total.max(1) as f32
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
        .map_err(|_| network("요청 주소가 올바르지 않습니다"))?;
    let response = client
        .send(request)
        .await
        .map_err(|_| network("서버에 연결하지 못했습니다"))?;
    if !response.status().is_success() {
        log::warn!(
            "업데이트 서버가 HTTP {}로 응답했습니다",
            response.status().as_u16()
        );
        return Err(network("서버가 오류로 응답했습니다"));
    }
    Ok(response.into_body())
}

async fn verified_file(
    client: &ReqwestClient,
    expected: &Expected<'_>,
    destination: &Path,
    mut on_bytes: impl FnMut(u64),
) -> Result<()> {
    let size_mismatch = || invalid("ZIP 크기가 목록과 일치하지 않습니다");
    let mut body = response_body(client, expected.url, None)
        .await?
        .take(expected.size + 1);
    let mut file = File::create_new(destination).map_err(|_| local("ZIP을 만들지 못했습니다"))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 16 * 1024];
    let mut bytes = 0;
    loop {
        let count = body
            .read(&mut buffer)
            .await
            .map_err(|_| network("ZIP을 받지 못했습니다"))?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        ensure!(bytes <= expected.size, size_mismatch());
        let chunk = &buffer[..count];
        hash.update(chunk);
        file.write_all(chunk)
            .map_err(|_| local("ZIP을 저장하지 못했습니다"))?;
        on_bytes(bytes);
    }
    ensure!(bytes == expected.size, size_mismatch());
    let mut actual = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(actual, "{byte:02x}").expect("문자열 쓰기는 실패하지 않습니다");
    }
    ensure!(
        actual.eq_ignore_ascii_case(expected.sha256),
        invalid("ZIP 해시가 일치하지 않습니다")
    );
    file.flush().map_err(|_| local("ZIP을 저장하지 못했습니다"))
}
