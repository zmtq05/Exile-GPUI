//! 데이터 팩과 앱 릴리스를 받는 HTTP 요청. 모두 작업 스레드를 막고, 취소하면 바로 돌아온다.

use std::{
    fs::File,
    future::{Pending, pending},
    io::{self, Write},
    path::Path,
    pin::pin,
    time::Duration,
};

use crate::startup_messages::LogDetail as _;
use anyhow::{Context as _, Result, ensure};
use exile_core::datapack::install::{InstallCancellation, InstallError};
use futures::{
    AsyncReadExt as _,
    executor::block_on,
    future::{AbortHandle, AbortRegistration, Abortable, Either, select},
};
use http_client::{AsyncBody, HttpClient as _, HttpRequestExt as _, RedirectPolicy, Request};
use reqwest_client::ReqwestClient;
use sha2::{Digest, Sha256};
use url::Url;

const MANIFEST_BYTES: usize = 64 * 1024;
pub(crate) const MANIFEST_DEADLINE: Duration = Duration::from_secs(5);
const FILE_READ_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_DELAY: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 500 });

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

fn fail(kind: FailureKind, message: &'static str) -> Failure {
    Failure { kind, message }
}

pub(crate) fn network(message: &'static str) -> Failure {
    fail(FailureKind::Network, message)
}

pub(crate) fn invalid(message: &'static str) -> anyhow::Error {
    fail(FailureKind::Invalid, message).into()
}

pub(crate) fn local(message: &'static str) -> anyhow::Error {
    fail(FailureKind::Local, message).into()
}

#[derive(Debug)]
struct Transport {
    causes: String,
    /// 다시 받아도 같은 이유로 실패한다.
    permanent: bool,
}

impl std::fmt::Display for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.causes)
    }
}

const REDIRECT_ERROR: &str = "error following redirect";

/// 같은 요청을 다시 보내도 똑같이 거절되는 오류.
const PERMANENT_TEXTS: &[&str] = &[
    REDIRECT_ERROR,
    "builder error",
    "proxy authentication required",
];

/// HTTP 라이브러리가 형을 공개하지 않은 오류의 문구. 주소나 이름이 섞이지 않는 것만 둔다.
const SAFE_TEXTS: &[&str] = &[
    "operation timed out",
    "error sending request",
    "builder error",
    REDIRECT_ERROR,
    "too many redirects",
    "error decoding response body",
    "request or response body error",
    "client error (Connect)",
    "client error (SendRequest)",
    "dns error",
    "tcp connect error",
    "deadline has elapsed",
    "end of file before message length reached",
    "tls handshake eof",
    "proxy authentication required",
    "proxy headers too long for tunnel",
    "unsuccessful tunnel",
    "unexpected eof while tunneling",
];

// 원문에는 서명된 URL이나 사용자 경로가 들어갈 수 있어 오류 종류만 남긴다.
fn transport(error: impl Into<anyhow::Error>) -> anyhow::Error {
    let error = error.into();
    let mut causes = Vec::new();
    let mut permanent = false;
    let mut next: Option<&(dyn std::error::Error + 'static)> = Some(error.as_ref());
    while let Some(cause) = next {
        next = cause.source();
        causes.push(if let Some(io) = cause.downcast_ref::<io::Error>() {
            // `io::Error::source`는 감싼 오류를 건너뛰고 그 오류의 원인을 준다.
            next = io.get_ref().map(|inner| inner as _);
            io.log_detail()
        } else if let Some(http) = cause.downcast_ref::<hyper::Error>() {
            http.to_string()
        } else if let Some(tls) = cause.downcast_ref::<rustls::Error>() {
            permanent |= matches!(tls, rustls::Error::InvalidCertificate(_));
            tls_label(tls).into()
        } else if cause.is::<http_client::http::header::InvalidHeaderValue>() {
            "invalid header value".into()
        } else if cause.is::<tokio::task::JoinError>() {
            "JoinError".into()
        } else {
            let text = cause.to_string();
            let kind = text.split(" for url (").next().unwrap_or_default();
            permanent |= PERMANENT_TEXTS.contains(&kind);
            if SAFE_TEXTS.contains(&kind) {
                kind.into()
            } else {
                "unknown error".into()
            }
        });
    }
    anyhow::Error::msg(Transport {
        causes: causes.join(" -> "),
        permanent,
    })
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "rustls의 non_exhaustive enum이라 변형이 계속 늘어난다"
)]
fn tls_label(error: &rustls::Error) -> &'static str {
    use rustls::{CertificateError::*, Error::InvalidCertificate};

    match error {
        InvalidCertificate(Expired | ExpiredContext { .. }) => "certificate expired",
        InvalidCertificate(UnknownIssuer) => "certificate issuer unknown",
        InvalidCertificate(NotValidForName | NotValidForNameContext { .. }) => {
            "certificate name mismatch"
        }
        InvalidCertificate(_) => "certificate rejected",
        _ => "TLS error",
    }
}

fn disk(message: &'static str, error: io::Error) -> anyhow::Error {
    anyhow::Error::msg(error.log_detail()).context(fail(FailureKind::Local, message))
}

pub(crate) fn is_cancelled(error: &anyhow::Error) -> bool {
    error.downcast_ref() == Some(&InstallError::Cancelled)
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

/// 전송이 끊기면 처음부터 한 번만 다시 받는다. `restarting`은 기다리기 전에 부른다.
async fn retry_once<T>(
    what: &str,
    delay: Duration,
    restarting: impl Fn(),
    attempt: impl AsyncFn() -> Result<T>,
) -> Result<T> {
    match attempt().await {
        Err(error)
            if error
                .downcast_ref::<Transport>()
                .is_some_and(|cause| !cause.permanent) =>
        {
            log::warn!("{what} 다운로드 재시도: {error:#}");
            restarting();
            tokio::time::sleep(delay).await;
            attempt().await
        }
        result => result,
    }
}

/// 작은 목록 파일을 통째로 읽는다. 다시 받는 시간까지 `MANIFEST_DEADLINE` 안에 끝난다.
pub(crate) fn manifest(
    client: &ReqwestClient,
    url: &str,
    cancelled: &Cancelled,
) -> Result<Vec<u8>> {
    let _runtime = reqwest_client::runtime().enter();
    let attempt = async || {
        let body = response_body(client, url).await?;
        crate::http_body::read_limited(body, MANIFEST_BYTES)
            .await
            .map_err(transport)
            .context(network("목록을 읽지 못했습니다"))?
            .ok_or_else(|| invalid("목록 크기가 제한을 넘었습니다"))
    };
    cancelled.wait_for(async {
        let tries = retry_once("목록", RETRY_DELAY, || {}, attempt);
        tokio::time::timeout(MANIFEST_DEADLINE, tries)
            .await
            .context(network("서버에 연결하지 못했습니다"))?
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
            .map_err(transport)
            .context(network("HTTP 클라이언트를 초기화하지 못했습니다"))?;
    cancelled.wait_for(retry_once(
        "ZIP",
        RETRY_DELAY,
        || progress(0),
        async || verified_file(&client, expected, destination, &progress).await,
    ))
}

/// 받은 용량과 전체 용량은 따로 배치하고, 툴팁과 화면 읽기 도구에는 한 문장으로 전한다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateText {
    Message(String),
    Download { received: String, total: String },
}

impl From<&str> for UpdateText {
    fn from(text: &str) -> Self {
        Self::Message(text.to_owned())
    }
}

impl std::fmt::Display for UpdateText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Message(text) => f.write_str(text),
            Self::Download { received, total } => {
                write!(
                    f,
                    "{} {received}/{total} MB",
                    crate::copy::notice::DOWNLOADING
                )
            }
        }
    }
}

pub fn progress_text(received: u64, total: u64) -> UpdateText {
    const MIB: f64 = 1024.0 * 1024.0;
    let mb = |bytes: u64| exile_core::number::decimal(bytes as f64 / MIB, 1);
    UpdateText::Download {
        received: mb(received),
        total: mb(total),
    }
}

/// 0~1.
pub(crate) fn fraction(received: u64, total: u64) -> f32 {
    received.min(total) as f32 / total.max(1) as f32
}

fn redirect_target(current: &Url, location: &str) -> Option<Url> {
    let target = current.join(location).ok()?;
    (target.scheme() == "https").then_some(target)
}

async fn response_body(client: &ReqwestClient, url: &str) -> Result<AsyncBody> {
    const REDIRECT_LIMIT: usize = 5;
    let bad_url = || network("요청 주소가 올바르지 않습니다");
    let mut url = Url::parse(url).context(bad_url())?;
    let mut redirects = 0;
    loop {
        let request = Request::get(url.as_str())
            .follow_redirects(RedirectPolicy::NoFollow)
            .body(AsyncBody::empty())
            .context(bad_url())?;
        let response = client
            .send(request)
            .await
            .map_err(transport)
            .context(network("서버에 연결하지 못했습니다"))?;
        let status = response.status();
        if status.is_success() {
            return Ok(response.into_body());
        }
        if redirects == REDIRECT_LIMIT || !matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
            return Err(anyhow::Error::msg(status).context(network("서버가 오류로 응답했습니다")));
        }
        url = response
            .headers()
            .get(http_client::http::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|location| redirect_target(&url, location))
            .context(bad_url())?;
        redirects += 1;
    }
}

async fn verified_file(
    client: &ReqwestClient,
    expected: &Expected<'_>,
    destination: &Path,
    progress: impl Fn(u64),
) -> Result<()> {
    let size_mismatch = || invalid("ZIP 크기가 목록과 일치하지 않습니다");
    let mut body = response_body(client, expected.url)
        .await?
        .take(expected.size + 1);
    let mut file =
        File::create(destination).map_err(|error| disk("ZIP을 만들지 못했습니다", error))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 16 * 1024];
    let mut bytes = 0;
    loop {
        let count = body
            .read(&mut buffer)
            .await
            .map_err(transport)
            .context(network("ZIP을 받지 못했습니다"))?;
        if count == 0 {
            break;
        }
        let previous = bytes;
        bytes += count as u64;
        ensure!(bytes <= expected.size, size_mismatch());
        let chunk = &buffer[..count];
        hash.update(chunk);
        file.write_all(chunk)
            .map_err(|error| disk("ZIP을 저장하지 못했습니다", error))?;
        if previous >> 20 != bytes >> 20 || bytes == expected.size {
            progress(bytes);
        }
    }
    ensure!(bytes == expected.size, size_mismatch());
    let actual = exile_core::sha256_hex(hash.finalize());
    ensure!(
        actual.eq_ignore_ascii_case(expected.sha256),
        invalid("ZIP 해시가 일치하지 않습니다")
    );
    file.flush()
        .map_err(|error| disk("ZIP을 저장하지 못했습니다", error))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use futures::FutureExt as _;
    use rustls::{CertificateError, pki_types::ServerName};

    #[test]
    fn cancellation_requires_the_typed_error_even_with_context() {
        let cancelled = anyhow::Error::new(InstallError::Cancelled).context("install");
        assert!(is_cancelled(&cancelled));
        assert!(!is_cancelled(&anyhow::Error::msg(
            InstallError::Cancelled.to_string()
        )));
        assert!(!is_cancelled(&anyhow::Error::new(InstallError::Write)));
    }

    #[test]
    fn redirects_resolve_relative_urls_and_require_https_at_every_hop() {
        let start = Url::parse("https://example.org/releases/latest").unwrap();
        let relative = redirect_target(&start, "v2.0").unwrap();
        assert_eq!(relative.as_str(), "https://example.org/releases/v2.0");
        let cdn = redirect_target(&relative, "//cdn.example.org/app.zip?token=abc").unwrap();
        assert_eq!(cdn.as_str(), "https://cdn.example.org/app.zip?token=abc");
        for location in [
            "http://example.org/",
            "http://127.0.0.1/",
            "file:///a",
            "https://[",
        ] {
            assert_eq!(redirect_target(&cdn, location), None);
        }
    }

    #[test]
    fn progress_formats_received_and_total_independently() {
        assert_eq!(
            progress_text(0, 12 << 20).to_string(),
            "다운로드 중 0/12 MB"
        );
        assert_eq!(
            progress_text(6 << 20, 29 << 19).to_string(),
            "다운로드 중 6/14.5 MB"
        );
        assert_eq!(
            progress_text(5 << 19, 12 << 20).to_string(),
            "다운로드 중 2.5/12 MB"
        );
    }

    #[test]
    fn transport_failures_name_safe_causes_and_retry_only_temporary_ones() {
        const PRIVATE: &str = "private-host.example";
        let tls = |error| {
            let handshake = io::Error::new(io::ErrorKind::InvalidData, error);
            anyhow::Error::new(io::Error::other(handshake))
        };
        let certificate = |error| tls(rustls::Error::InvalidCertificate(error));
        let other = |text: String| anyhow::Error::new(io::Error::other(text));
        for (error, causes, tries) in [
            (
                certificate(CertificateError::Expired),
                "Other -> InvalidData -> certificate expired",
                1,
            ),
            (
                certificate(CertificateError::UnknownIssuer),
                "Other -> InvalidData -> certificate issuer unknown",
                1,
            ),
            (
                certificate(CertificateError::NotValidForNameContext {
                    expected: ServerName::try_from(PRIVATE).unwrap(),
                    presented: vec![PRIVATE.into()],
                }),
                "Other -> InvalidData -> certificate name mismatch",
                1,
            ),
            (
                certificate(CertificateError::Revoked),
                "Other -> InvalidData -> certificate rejected",
                1,
            ),
            (
                tls(rustls::Error::General(PRIVATE.into())),
                "Other -> InvalidData -> TLS error",
                2,
            ),
            (
                other("proxy authentication required".into()),
                "Other -> proxy authentication required",
                1,
            ),
            (
                other(format!("builder error for url (ftp://{PRIVATE}/)")),
                "Other -> builder error",
                1,
            ),
            (other(PRIVATE.into()), "Other -> unknown error", 2),
            (
                other(format!("{REDIRECT_ERROR} for url (https://{PRIVATE}/)")),
                "Other -> error following redirect",
                1,
            ),
        ] {
            let error = transport(error);
            assert_eq!(error.to_string(), causes);
            let _runtime = reqwest_client::runtime().enter();
            let error = Cell::new(Some(error));
            let count = Cell::new(0);
            let result = block_on(retry_once(
                "시험",
                Duration::ZERO,
                || {},
                async || {
                    count.set(count.get() + 1);
                    error.take().map_or(Ok(()), Err)
                },
            ));
            assert_eq!(count.get(), tries, "{causes}");
            assert_eq!(result.is_ok(), tries == 2, "{causes}");
        }
    }

    #[test]
    fn cancelling_during_the_retry_wait_stops_before_the_next_try() {
        let _runtime = reqwest_client::runtime().enter();
        let (control, cancelled) = UpdateControl::new();
        let tries = Cell::new(0);
        let mut download = pin!(retry_once(
            "시험",
            Duration::from_secs(5),
            || {},
            async || {
                tries.set(tries.get() + 1);
                Err::<(), _>(transport(io::Error::from(io::ErrorKind::ConnectionReset)))
            }
        ));
        // 스레드를 막는 대기라면 여기서 두 번째 시도까지 끝난다.
        assert!(download.as_mut().now_or_never().is_none());
        assert!(control.cancel());
        let error = cancelled.wait_for(download).unwrap_err();
        assert_eq!(error.downcast_ref(), Some(&InstallError::Cancelled));
        assert_eq!(tries.get(), 1);
    }
}
