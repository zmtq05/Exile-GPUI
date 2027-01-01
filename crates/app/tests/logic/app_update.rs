//! 로컬 서버의 릴리스를 받아 실제 exe를 실행해 보고, 실행 중인 exe와 바꾼다.

use std::{
    fs::{self, File},
    io::{BufRead as _, BufReader, Cursor, ErrorKind, Read as _, Write as _},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

use exile_app::{
    app_update::{AppSource, AppUpdateState},
    download::UpdateControl,
};
use exile_core::app_release::AppFolder;
use reqwest_client::ReqwestClient;
use sha2::{Digest as _, Sha256};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const NEW: &str = env!("CARGO_PKG_VERSION");
const MANIFEST: &str = "/latest/download/app-manifest.json";
// Windows에서 수십 MiB를 send 한 번에 넘기면 afd.sys가 비페이징 풀을 통째로 잡아
// WSAENOBUFS로 실패할 수 있으므로 64 KiB씩 나눠 송신 버퍼 역압을 받는다.
const CHUNK_BYTES: usize = 64 * 1024;
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// 약속한 길이보다 짧은 본문은 연결을 연 채로 멈춘 다운로드가 된다.
struct Release {
    manifest: Option<String>,
    redirect: Option<&'static str>,
    zip: Vec<u8>,
    promised: usize,
}

impl Release {
    fn new(version: &str, zip: Vec<u8>) -> Self {
        let sha256: String = Sha256::digest(&zip)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self {
            redirect: None,
            manifest: Some(format!(
                r#"{{"manifest_version":1,"version":"{version}","file":"app.zip","size":{},"sha256":"{sha256}"}}"#,
                zip.len()
            )),
            promised: zip.len(),
            zip,
        }
    }
}

struct Server {
    addr: SocketAddr,
    paths: Arc<Mutex<Vec<String>>>,
    zip_sent: mpsc::Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start(release: Release) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let paths = Arc::new(Mutex::new(Vec::new()));
        let (sent, zip_sent) = mpsc::channel();
        let seen = Arc::clone(&paths);
        let thread = thread::spawn(move || {
            let mut open = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let request = {
                    let mut lines = BufReader::new(&mut stream).lines();
                    let request = lines.next().unwrap().unwrap();
                    if request == "stop" {
                        break;
                    }
                    while !lines.next().unwrap().unwrap().is_empty() {}
                    request
                };
                let path = request.split(' ').nth(1).unwrap().to_owned();
                seen.lock().unwrap().push(path.clone());
                if path == MANIFEST
                    && let Some(location) = release.redirect
                {
                    write!(
                        stream,
                        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                    finish_response(&mut stream);
                    continue;
                }
                let (status, length, body) = match &release.manifest {
                    Some(manifest) if path == MANIFEST => {
                        (200, manifest.len(), manifest.as_bytes())
                    }
                    Some(_) => (200, release.promised, &release.zip[..]),
                    None => (404, 0, &[][..]),
                };
                let header = format!(
                    "HTTP/1.1 {status} Test\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let wrote_all = write_chunked(&mut stream, header.as_bytes(), body);
                if path != MANIFEST {
                    let _ = sent.send(());
                }
                if body.len() < length {
                    open.push(stream);
                } else if wrote_all {
                    finish_response(&mut stream);
                }
            }
        });
        Self {
            addr,
            paths,
            zip_sent,
            thread: Some(thread),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = TcpStream::connect(self.addr).and_then(|mut stream| stream.write_all(b"stop\n"));
        if let Some(thread) = self.thread.take() {
            let result = thread.join();
            if !thread::panicking() {
                result.unwrap();
            }
        }
    }
}

fn write_chunked(stream: &mut TcpStream, header: &[u8], body: &[u8]) -> bool {
    stream.write_all(header).unwrap();
    for chunk in body.chunks(CHUNK_BYTES) {
        if let Err(error) = stream.write_all(chunk) {
            assert!(
                matches!(
                    error.kind(),
                    ErrorKind::BrokenPipe
                        | ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                ),
                "시험 서버 본문 전송 실패: {error}"
            );
            return false;
        }
    }
    true
}

fn finish_response(stream: &mut TcpStream) {
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(DRAIN_TIMEOUT));
    let mut discard = [0; 1024];
    loop {
        match stream.read(&mut discard) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

struct Install {
    dir: tempfile::TempDir,
    exe: PathBuf,
}

impl Install {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("exile-gpui.exe");
        fs::write(&exe, "old").unwrap();
        Self { dir, exe }
    }

    fn source(&self, server: &Server) -> AppSource {
        AppSource {
            folder: AppFolder::new(self.exe.clone()),
            version: "0.0.1",
            client: Arc::new(ReqwestClient::proxy_and_user_agent(None, "exile-gpui-test").unwrap()),
            user_agent: "exile-gpui-test".into(),
            releases_url: format!("http://{}/", server.addr),
        }
    }

    fn update(&self, server: &Server) -> AppUpdateState {
        let (control, cancelled) = UpdateControl::new();
        self.source(server)
            .stage_update(&control, &cancelled, &|_| {})
    }

    #[track_caller]
    fn assert_untouched(&self) {
        let names: Vec<_> = fs::read_dir(self.dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["exile-gpui.exe"]);
        assert_eq!(fs::read(&self.exe).unwrap(), b"old");
    }
}

fn package(exe: &[u8]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, bytes) in [
        ("exile-gpui.exe", exe),
        ("LICENSE-MIT", b"new"),
        ("LICENSE-APACHE", b"new"),
        ("THIRD_PARTY_NOTICES.md", b"new"),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn new_exe() -> Vec<u8> {
    let mut bytes = Vec::new();
    File::open(env!("CARGO_BIN_EXE_exile-gpui"))
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

fn version_of(exe: &Path) -> String {
    let output = Command::new(exe).arg("--version").output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn stage_for_running_swap(
    app: &Install,
    server: &Server,
    folder: &AppFolder,
    zip: &[u8],
) -> &'static str {
    if exile_core::patch::PatchVersion::parse(NEW).is_ok() {
        assert_eq!(
            app.update(server),
            AppUpdateState::Ready {
                version: NEW.into()
            }
        );
        assert_eq!(
            server.paths.lock().unwrap()[..],
            [MANIFEST.to_owned(), format!("/download/v{NEW}/app.zip")]
        );
        return NEW;
    }
    assert_eq!(
        app.update(server),
        AppUpdateState::CheckFailed("앱 릴리스 정보 형식이 올바르지 않습니다".into())
    );
    assert_eq!(server.paths.lock().unwrap()[..], [MANIFEST]);
    let update = folder.begin().unwrap();
    fs::write(update.zip(), zip).unwrap();
    update.unpack().unwrap();
    update.finish("99.0.0").unwrap();
    "99.0.0"
}

#[test]
fn verified_release_replaces_a_running_exe() {
    // 복사본은 부모가 표준 입력을 닫을 때까지 실행 중인 구버전 역할을 한다.
    let test_exe = std::env::current_exe().unwrap();
    if test_exe.ends_with("exile-gpui.exe") {
        std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink()).unwrap();
        return;
    }
    let app = Install::new();
    fs::copy(test_exe, &app.exe).unwrap();
    let mut running = Command::new(&app.exe)
        .args(["--exact", thread::current().name().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();

    let zip = package(&new_exe());
    let server = Server::start(Release::new(NEW, zip.clone()));
    let folder = app.source(&server).folder;
    let staged_version = stage_for_running_swap(&app, &server, &folder, &zip);

    let swap = folder.apply_staged("0.0.1").unwrap().unwrap();
    assert!(running.try_wait().unwrap().is_none());
    assert_eq!(version_of(swap.exe()), format!("exile-gpui {NEW}"));
    swap.finish().unwrap();
    assert!(folder.apply_staged(staged_version).unwrap().is_none());

    drop(running.stdin.take());
    assert!(running.wait().unwrap().success());
    folder.discard_previous().unwrap();
    assert!(!folder.was_updated());
}

#[test]
fn exe_that_reports_another_version_is_discarded() {
    let app = Install::new();
    let server = Server::start(Release::new("99.0.0", package(&new_exe())));
    assert_eq!(
        app.update(&server),
        AppUpdateState::Failed("받은 앱의 버전이 릴리스와 다릅니다".into())
    );
    app.assert_untouched();
}

#[test]
fn package_that_cannot_run_is_discarded() {
    let app = Install::new();
    let server = Server::start(Release::new("0.2.0", package(b"not an exe")));
    assert_eq!(
        app.update(&server),
        AppUpdateState::Failed("받은 앱을 실행하지 못했습니다".into())
    );
    app.assert_untouched();
}

#[test]
fn damaged_download_is_discarded() {
    let app = Install::new();
    let mut release = Release::new("0.2.0", package(b"new"));
    release.zip[0] ^= 1;
    let server = Server::start(release);
    assert_eq!(
        app.update(&server),
        AppUpdateState::Failed("ZIP 해시가 일치하지 않습니다".into())
    );
    app.assert_untouched();
}

#[test]
fn same_or_older_release_is_not_downloaded() {
    for version in ["0.0.1", "0.0.0"] {
        let app = Install::new();
        let server = Server::start(Release::new(version, Vec::from("zip")));
        assert_eq!(app.update(&server), AppUpdateState::UpToDate);
        assert_eq!(server.paths.lock().unwrap()[..], [MANIFEST]);
        app.assert_untouched();
    }
}

#[test]
fn insecure_redirect_is_rejected_before_sending_another_request() {
    let app = Install::new();
    let mut release = Release::new("0.2.0", Vec::from("zip"));
    release.redirect = Some("/insecure");
    let server = Server::start(release);
    assert!(matches!(
        app.update(&server),
        AppUpdateState::CheckFailed(_)
    ));
    assert_eq!(server.paths.lock().unwrap()[..], [MANIFEST]);
    app.assert_untouched();
}

#[test]
fn missing_release_only_fails_the_check() {
    let app = Install::new();
    let mut release = Release::new("0.2.0", Vec::from("zip"));
    release.manifest = None;
    let server = Server::start(release);
    assert!(matches!(
        app.update(&server),
        AppUpdateState::CheckFailed(_)
    ));
    app.assert_untouched();
}

#[test]
fn cancelling_at_verification_discards_the_download_and_keeps_the_current_app() {
    let app = Install::new();
    let server = Server::start(Release::new("0.2.0", package(b"not an exe")));
    let (control, cancelled) = UpdateControl::new();
    let source = app.source(&server);
    let state = source.stage_update(&control, &cancelled, &|state| {
        if state == AppUpdateState::Verifying {
            assert!(control.cancel());
        }
    });
    assert_eq!(state, AppUpdateState::Cancelled);
    app.assert_untouched();
}

#[test]
fn cancelling_a_stalled_download_leaves_nothing_behind() {
    let app = Install::new();
    let mut release = Release::new("0.2.0", package(b"new"));
    release.zip.truncate(100);
    let server = Server::start(release);
    let (control, cancelled) = UpdateControl::new();
    let source = app.source(&server);
    let state = thread::scope(|scope| {
        let update = scope.spawn(|| source.stage_update(&control, &cancelled, &|_| {}));
        server.zip_sent.recv().unwrap();
        assert!(control.cancel());
        update.join().unwrap()
    });
    assert_eq!(state, AppUpdateState::Cancelled);
    app.assert_untouched();
}
