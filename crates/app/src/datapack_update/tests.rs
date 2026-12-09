//! Drives `ensure` against a loopback release server, including the native progress window.

use std::{
    collections::HashMap,
    fs,
    io::Read as _,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use exile_core::datapack::{DATAPACK_FORMAT, DataPack};
use serde_json::{Value, json};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            FindWindowExW, FindWindowW, GetForegroundWindow, PostMessageW, WM_CLOSE,
            WM_LBUTTONDOWN, WM_LBUTTONUP,
        },
    },
    core::w,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::*;

const OLD_PATCH: &str = "3.29.3.4";
const NEW_PATCH: &str = "3.29.3.5";
const ZIP_FILE: &str = "datapack-poe1-test.zip";

/// The progress window registers one class per process, so window-owning tests run one at a time.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[derive(Clone)]
enum Reply {
    Body(Vec<u8>),
    Status(u16),
    /// Accept the request and never answer.
    Hang,
    /// Announce `total` bytes, send `head`, then hold the connection open.
    Stall {
        head: Vec<u8>,
        total: usize,
    },
}

struct Server {
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start(routes: HashMap<String, Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (requests, stop) = (Arc::clone(&requests), Arc::clone(&stop));
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let (routes, requests, stop) =
                                (routes.clone(), Arc::clone(&requests), Arc::clone(&stop));
                            thread::spawn(move || serve(stream, &routes, &requests, &stop));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            base,
            requests,
            stop,
            thread: Some(thread),
        }
    }

    fn requested(&self, path: &str) -> bool {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .any(|seen| seen == path)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(
    mut stream: TcpStream,
    routes: &HashMap<String, Reply>,
    requests: &Mutex<Vec<String>>,
    stop: &AtomicBool,
) {
    stream.set_nonblocking(false).unwrap();
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            return;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head);
    let path = head
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .trim_start_matches('/')
        .to_owned();
    requests.lock().unwrap().push(path.clone());
    let hold = || {
        while !stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(20));
        }
    };
    let ok = |length: usize| {
        format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")
    };
    let _ = match routes.get(&path).cloned().unwrap_or(Reply::Status(404)) {
        Reply::Body(body) => stream
            .write_all(ok(body.len()).as_bytes())
            .and_then(|()| stream.write_all(&body)),
        Reply::Status(code) => stream.write_all(
            format!("HTTP/1.1 {code} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        ),
        Reply::Hang => {
            hold();
            Ok(())
        }
        Reply::Stall { head, total } => {
            let sent = stream
                .write_all(ok(total).as_bytes())
                .and_then(|()| stream.write_all(&head))
                .and_then(|()| stream.flush());
            hold();
            sent
        }
    };
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini")
}

fn fixture_files(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_str().unwrap());
        if entry.file_type().unwrap().is_dir() {
            fixture_files(&entry.path(), &format!("{name}/"), out);
        } else if name != "meta.json" {
            out.push((name, entry.path()));
        }
    }
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A release ZIP built from the core fixture, with its manifest entry.
struct Release {
    zip: Vec<u8>,
    entry: Value,
}

fn release(patch: &str) -> Release {
    let mut meta: Value =
        serde_json::from_slice(&fs::read(fixture().join("meta.json")).unwrap()).unwrap();
    meta["patch"] = json!(patch);
    let mut files = Vec::new();
    fixture_files(&fixture(), "", &mut files);
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut hashes = serde_json::Map::new();
    for (name, path) in &files {
        let bytes = fs::read(path).unwrap();
        hashes.insert(name.clone(), json!(format!("sha256:{}", sha256(&bytes))));
        zip.start_file(format!("datapack/{name}"), options).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    meta["files"] = Value::Object(hashes);
    let meta_bytes = serde_json::to_vec_pretty(&meta).unwrap();
    zip.start_file("datapack/meta.json", options).unwrap();
    zip.write_all(&meta_bytes).unwrap();
    let zip = zip.finish().unwrap().into_inner();
    let entry = json!({
        "game": "poe1",
        "format_version": meta["format_version"],
        "patch": patch,
        "file": ZIP_FILE,
        "size": zip.len(),
        "sha256": sha256(&zip),
        "meta_sha256": sha256(&meta_bytes),
    });
    Release { zip, entry }
}

fn manifest(entry: &Value) -> Reply {
    Reply::Body(serde_json::to_vec(&json!({ "manifest_version": 1, "packs": [entry] })).unwrap())
}

fn routes(manifest: Reply, zip: Reply) -> HashMap<String, Reply> {
    HashMap::from([("manifest.json".into(), manifest), (ZIP_FILE.into(), zip)])
}

fn client() -> Arc<ReqwestClient> {
    Arc::new(ReqwestClient::proxy_and_user_agent(None, "exile-gpui-test").unwrap())
}

fn run(home: &Path, server: &Server) -> Result<Option<Vec<UiNotice>>, PublicStartupError> {
    ensure(home, Game::Poe1, &client(), "exile-gpui-test", &server.base)
}

fn live(home: &Path) -> PathBuf {
    home.join(datapack_dir_name(Game::Poe1))
}

fn installed_patch(home: &Path) -> String {
    DataPack::load(&live(home), Game::Poe1).unwrap().meta.patch
}

/// Installs `release` through the real update path so later tests start from a valid pack.
fn home_with(release: &Release) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(routes(
        manifest(&release.entry),
        Reply::Body(release.zip.clone()),
    ));
    run(home.path(), &server).unwrap().unwrap();
    home
}

fn texts(notices: &[UiNotice]) -> Vec<&str> {
    notices.iter().map(|notice| notice.text.as_str()).collect()
}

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

#[test]
fn first_install_downloads_verifies_and_installs() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));

    let notices = run(home.path(), &server).unwrap().unwrap();

    assert_eq!(installed_patch(home.path()), NEW_PATCH);
    assert_eq!(
        texts(&notices),
        [format!("데이터 팩을 패치 {NEW_PATCH}로 갱신했습니다")]
    );
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn current_pack_skips_the_download() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let home = home_with(&new);
    let server = Server::start(routes(manifest(&new.entry), Reply::Status(500)));

    let notices = run(home.path(), &server).unwrap().unwrap();

    assert!(notices.is_empty());
    assert!(!server.requested(ZIP_FILE));
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
}

#[test]
fn update_replaces_the_older_pack_and_announces_it() {
    let _serial = serial();
    let home = home_with(&release(OLD_PATCH));
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));

    let notices = run(home.path(), &server).unwrap().unwrap();

    assert_eq!(installed_patch(home.path()), NEW_PATCH);
    assert_eq!(
        texts(&notices),
        [format!("데이터 팩을 패치 {NEW_PATCH}로 갱신했습니다")]
    );
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn unreachable_server_keeps_the_pack_or_explains_manual_install() {
    let _serial = serial();
    // A port that was just released refuses connections.
    let base = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}/", listener.local_addr().unwrap())
    };
    let home = home_with(&release(OLD_PATCH));
    let notices = ensure(home.path(), Game::Poe1, &client(), "exile-gpui-test", &base)
        .unwrap()
        .unwrap();
    assert!(notices.is_empty());
    assert_eq!(installed_patch(home.path()), OLD_PATCH);

    let empty = tempfile::tempdir().unwrap();
    let error = ensure(
        empty.path(),
        Game::Poe1,
        &client(),
        "exile-gpui-test",
        &base,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("%APPDATA%\\Exile-GPUI\\datapack"), "{error}");
    assert!(!error.contains("127.0.0.1"), "{error}");
    assert!(!live(empty.path()).exists());
}

#[test]
fn silent_manifest_server_falls_back_within_the_deadline() {
    let _serial = serial();
    let home = home_with(&release(OLD_PATCH));
    let server = Server::start(routes(Reply::Hang, Reply::Status(500)));

    let started = Instant::now();
    let notices = run(home.path(), &server).unwrap().unwrap();

    assert!(notices.is_empty());
    assert!(started.elapsed() < MANIFEST_DEADLINE + Duration::from_secs(3));
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
}

#[test]
fn broken_downloads_keep_the_old_pack_and_fail_first_install() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let mut corrupt = new.zip.clone();
    *corrupt.last_mut().unwrap() ^= 0xff;
    for zip in [
        Reply::Status(404),
        Reply::Body(corrupt),
        Reply::Body(new.zip[..10].to_vec()),
    ] {
        let server = Server::start(routes(manifest(&new.entry), zip));

        let home = home_with(&release(OLD_PATCH));
        let notices = run(home.path(), &server).unwrap().unwrap();
        assert_eq!(
            texts(&notices),
            ["데이터 팩 갱신에 실패했습니다. 기존 팩을 사용합니다"]
        );
        assert_eq!(installed_patch(home.path()), OLD_PATCH);
        assert!(!live(home.path()).with_extension("prev").exists());

        let empty = tempfile::tempdir().unwrap();
        assert!(run(empty.path(), &server).is_err());
        assert!(!live(empty.path()).exists());
    }
}

#[test]
fn manifest_for_a_newer_app_keeps_the_pack_or_asks_for_an_update() {
    let _serial = serial();
    let mut entry = release(NEW_PATCH).entry;
    entry["format_version"] = json!(DATAPACK_FORMAT + 1);
    let server = Server::start(routes(manifest(&entry), Reply::Status(500)));

    let home = home_with(&release(OLD_PATCH));
    let notices = run(home.path(), &server).unwrap().unwrap();
    assert_eq!(
        texts(&notices),
        ["새 데이터 팩은 더 최신 프로그램이 필요합니다"]
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);

    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        run(empty.path(), &server).unwrap_err().to_string(),
        "프로그램을 최신 버전으로 업데이트하세요"
    );
}

#[derive(Clone, Copy)]
enum Dismiss {
    CloseButton,
    CancelButton,
}

/// Waits for the progress window, checks it never took the foreground, then dismisses it.
/// If the dismissal is ignored, the window is closed anyway so the test fails instead of hanging.
fn dismiss_progress(how: Dismiss, finished: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let window = loop {
            // SAFETY: Lookup by class name reads no caller memory beyond the static strings.
            if let Ok(window) = unsafe { FindWindowW(w!("ExileGpuiStartupProgress"), None) } {
                break window;
            }
            assert!(Instant::now() < deadline, "진행 창이 열리지 않았습니다");
            thread::sleep(Duration::from_millis(20));
        };
        // Let the window show and process a few timer ticks before checking focus.
        thread::sleep(Duration::from_millis(300));
        // SAFETY: Reading the foreground window has no preconditions.
        assert_ne!(
            unsafe { GetForegroundWindow() },
            window,
            "진행 창이 전경을 가져갔습니다"
        );
        // SAFETY: The window belongs to another thread of this process; posting is asynchronous.
        unsafe {
            match how {
                Dismiss::CloseButton => {
                    PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
                }
                Dismiss::CancelButton => {
                    let button: HWND =
                        FindWindowExW(Some(window), None, w!("BUTTON"), None).unwrap();
                    let inside = LPARAM((5 << 16) | 5);
                    PostMessageW(Some(button), WM_LBUTTONDOWN, WPARAM(1), inside).unwrap();
                    PostMessageW(Some(button), WM_LBUTTONUP, WPARAM(0), inside).unwrap();
                }
            }
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while !finished.load(Ordering::Relaxed) {
            if Instant::now() >= deadline {
                // SAFETY: As above; the window may already be gone, so the result is ignored.
                let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                panic!("진행 창이 취소 입력에 반응하지 않았습니다");
            }
            thread::sleep(Duration::from_millis(20));
        }
    })
}

fn run_dismissed(
    home: &Path,
    server: &Server,
    how: Dismiss,
) -> Result<Option<Vec<UiNotice>>, PublicStartupError> {
    let finished = Arc::new(AtomicBool::new(false));
    let dismiss = dismiss_progress(how, Arc::clone(&finished));
    let result = run(home, server);
    finished.store(true, Ordering::Relaxed);
    dismiss.join().unwrap();
    result
}

#[test]
fn cancelling_the_download_window_exits_first_install_or_keeps_the_pack() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let stalled = Reply::Stall {
        head: new.zip[..new.zip.len() / 2].to_vec(),
        total: new.zip.len(),
    };
    for how in [Dismiss::CloseButton, Dismiss::CancelButton] {
        let server = Server::start(routes(manifest(&new.entry), stalled.clone()));

        let empty = tempfile::tempdir().unwrap();
        assert!(run_dismissed(empty.path(), &server, how).unwrap().is_none());
        assert!(!live(empty.path()).exists());

        let home = home_with(&release(OLD_PATCH));
        let notices = run_dismissed(home.path(), &server, how).unwrap().unwrap();
        assert!(notices.is_empty());
        assert_eq!(installed_patch(home.path()), OLD_PATCH);
        assert!(!live(home.path()).with_extension("prev").exists());
    }
}
