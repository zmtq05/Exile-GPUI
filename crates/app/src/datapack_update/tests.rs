use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Read as _},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::anyhow;
use exile_core::datapack::{DATAPACK_FORMAT, DataPack};
use serde_json::{Value, json};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            FindWindowExW, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowTextW,
            GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE, WM_LBUTTONDOWN,
            WM_LBUTTONUP, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
        },
    },
    core::w,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::*;

const OLD_PATCH: &str = "3.29.3.4";
const NEW_PATCH: &str = "3.29.3.5";
const ZIP_FILE: &str = "datapack-poe1-test.zip";

fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[derive(Clone)]
enum Reply {
    Body(Vec<u8>),
    Status(u16),
    Hang,
    HeldManifest {
        partial_body: bool,
        waiting: mpsc::Sender<()>,
    },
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
                let mut handlers = Vec::new();
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let (routes, requests, stop) =
                                (routes.clone(), Arc::clone(&requests), Arc::clone(&stop));
                            handlers.push(thread::spawn(move || {
                                serve(stream, &routes, &requests, &stop)
                            }));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(5)),
                    }
                }
                for handler in handlers {
                    let _ = handler.join();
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
        self.request_count(path) > 0
    }

    fn request_count(&self, path: &str) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|seen| *seen == path)
            .count()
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
    stream
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match stream.read(&mut byte) {
            Ok(0) => return,
            Ok(_) => head.push(byte[0]),
            Err(err) => match err.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted => continue,
                _ => return,
            },
        }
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
        Reply::HeldManifest {
            partial_body,
            waiting,
        } => {
            if partial_body {
                stream.write_all(ok(2).as_bytes()).unwrap();
                stream.write_all(b"{").unwrap();
                stream.flush().unwrap();
            }
            let _ = waiting.send(());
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

fn run(home: &Path, server: &Server) -> Result<Option<UiNotice>, PublicStartupError> {
    first_install(home, Game::Poe1, &client(), "exile-gpui-test", &server.base)
}

fn live(home: &Path) -> PathBuf {
    home.join(datapack_dir_name(Game::Poe1))
}

fn staged(home: &Path) -> PathBuf {
    staging_home(home, Game::Poe1).join(datapack_dir_name(Game::Poe1))
}

fn installed_patch(home: &Path) -> String {
    DataPack::load(&live(home), Game::Poe1).unwrap().meta.patch
}

fn home_with(release: &Release) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(routes(
        manifest(&release.entry),
        Reply::Body(release.zip.clone()),
    ));
    run(home.path(), &server).unwrap().unwrap();
    home
}

fn background_update(home: &Path, base: &str) -> BackgroundUpdate {
    BackgroundUpdate {
        home: home.to_owned(),
        game: Game::Poe1,
        client: client(),
        user_agent: "exile-gpui-test".into(),
        release_url: base.into(),
    }
}

fn background(home: &Path, base: &str) -> Vec<UpdateState> {
    let (_worker, progress) = background_update(home, base).spawn(&());
    std::iter::from_fn(|| progress.states.recv_blocking().ok()).collect()
}

fn finished(states: &[UpdateState]) -> &UpdateState {
    let last = states.last().unwrap();
    assert!(!last.is_running(), "{states:?}");
    assert!(
        states[..states.len() - 1]
            .iter()
            .all(UpdateState::is_running),
        "{states:?}"
    );
    last
}

const NETWORK_ADVICE: &str = "PoE1 데이터 팩을 내려받지 못했습니다. 인터넷 연결을 확인하거나";
const INVALID_ADVICE: &str = "PoE1 데이터 팩 파일이 올바르지 않습니다. 잠시 후 다시 시도하거나";
const LOCAL_ADVICE: &str = "PoE1 데이터 팩을 설치하지 못했습니다.";
const KEPT_PACK: &str = "데이터 팩 갱신에 실패했습니다. 기존 팩을 사용합니다";

#[test]
fn progress_titles_name_the_game_and_the_phase() {
    assert_eq!(
        UpdatePhase::Downloading.title(Game::Poe1),
        "PoE1 데이터 팩 다운로드"
    );
    assert_eq!(
        UpdatePhase::Installing.title(Game::Poe2),
        "PoE2 데이터 팩 설치 중"
    );
}

#[test]
fn first_install_failures_name_the_game_and_one_recovery_step() {
    let manual = "릴리스 페이지에서 받은 ZIP을 %APPDATA%\\Exile-GPUI 폴더에 그대로 풀어 datapack-poe2 폴더를 만드세요";
    assert_eq!(
        startup_failure(Game::Poe2, UpdateFailureKind::Network).0,
        format!("PoE2 데이터 팩을 내려받지 못했습니다. 인터넷 연결을 확인하거나 {manual}")
    );
    assert_eq!(
        startup_failure(Game::Poe2, UpdateFailureKind::InvalidPack).0,
        format!("PoE2 데이터 팩 파일이 올바르지 않습니다. 잠시 후 다시 시도하거나 {manual}")
    );
    let local = startup_failure(Game::Poe2, UpdateFailureKind::LocalInstall).0;
    assert!(
        local.starts_with("PoE2 데이터 팩을 설치하지 못했습니다."),
        "{local}"
    );
    assert!(local.contains("쓰기 권한"), "{local}");
    assert!(local.contains("[paths] datapack_dir"), "{local}");
}

#[test]
fn update_errors_sort_into_failure_kinds() {
    use UpdateFailureKind::*;
    for (error, kind) in [
        (network("x"), Network),
        (anyhow!("unknown"), Network),
        (invalid("x"), InvalidPack),
        (anyhow::Error::new(ManifestError::Invalid), InvalidPack),
        (anyhow::Error::new(InstallError::Integrity), InvalidPack),
        (anyhow::Error::new(InstallError::Archive), InvalidPack),
        (local("x"), LocalInstall),
        (anyhow::Error::new(InstallError::Replace), LocalInstall),
        (anyhow::Error::new(InstallError::Write), LocalInstall),
    ] {
        assert_eq!(UpdateFailureKind::of(&error), kind, "{error}");
    }
}

#[test]
fn automatic_first_install_errors_omit_private_details() {
    let error = manifest_failure(Game::Poe2, &anyhow!("private-url private-os-error")).to_string();
    assert!(error.contains("%APPDATA%\\Exile-GPUI 폴더에 그대로 풀어 datapack-poe2 폴더"));
    assert!(!error.contains("private-"));

    let error = manifest_failure(
        Game::Poe2,
        &anyhow::Error::new(ManifestError::NeedsNewerApp).context("private-manifest-path"),
    )
    .to_string();
    assert_eq!(error, "프로그램을 최신 버전으로 업데이트하세요");
    assert!(!error.contains("private-"));
}

#[test]
fn background_states_read_as_settings_labels_and_notices() {
    let labels = [
        (UpdateState::Checking, "새 데이터 팩 확인 중"),
        (
            UpdateState::Downloading {
                received: 3 << 20,
                total: 12 << 20,
            },
            "다운로드 중 3.0/12.0 MB",
        ),
        (UpdateState::Installing, "설치 중"),
        (
            UpdateState::Ready {
                patch: NEW_PATCH.into(),
            },
            "패치 3.29.3.5 준비됨 | 재시작하면 적용됩니다",
        ),
        (
            UpdateState::Failed("데이터 팩 서버가 오류로 응답했습니다".into()),
            "갱신 실패: 데이터 팩 서버가 오류로 응답했습니다. 기존 팩을 사용합니다",
        ),
    ];
    for (state, label) in labels {
        assert_eq!(state.text(), label);
    }
    assert_eq!(
        UpdateState::Ready {
            patch: NEW_PATCH.into()
        }
        .notice()
        .unwrap()
        .actions,
        [NoticeAction::RestartDatapack, NoticeAction::DismissDatapack]
    );
    let notice = |state: UpdateState| state.notice().map(|notice| (notice.text, notice.level));
    assert_eq!(
        notice(UpdateState::Ready {
            patch: NEW_PATCH.into()
        }),
        Some((
            format!("데이터 팩 패치 {NEW_PATCH}를 받았습니다. 재시작하면 적용됩니다"),
            NoticeLevel::Info
        ))
    );
    assert_eq!(
        notice(UpdateState::Failed("x".into())),
        Some((KEPT_PACK.into(), NoticeLevel::Error))
    );
    for quiet in [
        UpdateState::UpToDate,
        UpdateState::Cancelled,
        UpdateState::CheckFailed("x".into()),
    ] {
        assert_eq!(notice(quiet), None);
    }
}

#[test]
fn first_install_downloads_verifies_and_installs() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));

    let notice = run(home.path(), &server).unwrap().unwrap();

    assert_eq!(installed_patch(home.path()), NEW_PATCH);
    assert_eq!(
        notice.text,
        format!("데이터 팩 패치 {NEW_PATCH}를 설치했습니다")
    );
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn current_pack_skips_the_download() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let home = home_with(&new);
    let server = Server::start(routes(manifest(&new.entry), Reply::Status(500)));

    let states = background(home.path(), &server.base);

    assert_eq!(states, [UpdateState::Checking, UpdateState::UpToDate]);
    assert!(!server.requested(ZIP_FILE));
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
}

#[test]
fn background_update_stages_the_pack_until_the_next_start() {
    let _serial = serial();
    let home = home_with(&release(OLD_PATCH));
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));

    let states = background(home.path(), &server.base);

    let total = new.zip.len() as u64;
    assert_eq!(
        states,
        [
            UpdateState::Checking,
            UpdateState::Downloading { received: 0, total },
            UpdateState::Downloading {
                received: total,
                total
            },
            UpdateState::Installing,
            UpdateState::Ready {
                patch: NEW_PATCH.into()
            },
        ]
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert_eq!(
        DataPack::load(&staged(home.path()), Game::Poe1)
            .unwrap()
            .meta
            .patch,
        NEW_PATCH
    );

    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(true));
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
    let previous = live(home.path()).with_extension("prev");
    assert!(previous.join("meta.json").is_file());
    assert!(!staging_home(home.path(), Game::Poe1).exists());
    let mut notices = Vec::new();
    crate::app::load_managed_pack(home.path(), Game::Poe1, &mut notices, || {
        unreachable!("받은 팩은 그대로 읽힙니다")
    })
    .unwrap()
    .unwrap();
    assert!(!previous.exists());
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
}

#[test]
fn interrupted_background_download_leaves_nothing_to_apply() {
    let home = tempfile::tempdir().unwrap();
    let staging = staging_home(home.path(), Game::Poe1);
    fs::create_dir_all(staging.join(".tmp-download")).unwrap();
    fs::write(staging.join(".tmp-download/pack.zip"), b"partial").unwrap();

    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    assert!(!staging.exists());
    assert!(!live(home.path()).exists());
}

#[test]
fn unreadable_staged_pack_leaves_live_and_backup_in_place() {
    let _serial = serial();
    let home = home_with(&release(OLD_PATCH));
    let previous = live(home.path()).with_extension("prev");
    copy_dir(&fixture(), &previous);
    let staged = staged(home.path());
    copy_dir(&fixture(), &staged);
    fs::remove_file(staged.join("game/names.json")).unwrap();

    assert!(apply_staged(home.path(), Game::Poe1).is_err());
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert!(DataPack::load(&previous, Game::Poe1).is_ok());
    assert!(!staged.exists());
}

#[test]
fn unreachable_server_keeps_the_pack_or_explains_manual_install() {
    let _serial = serial();
    let base = offline_base();
    let home = home_with(&release(OLD_PATCH));
    let states = background(home.path(), &base);
    assert!(
        matches!(finished(&states), UpdateState::CheckFailed(reason) if !reason.contains("127.0.0.1")),
        "{states:?}"
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);

    let empty = tempfile::tempdir().unwrap();
    let error = first_install(
        empty.path(),
        Game::Poe1,
        &client(),
        "exile-gpui-test",
        &base,
    )
    .unwrap_err()
    .to_string();
    assert!(error.starts_with(NETWORK_ADVICE), "{error}");
    assert!(error.contains("%APPDATA%\\Exile-GPUI 폴더"), "{error}");
    assert!(!error.contains("127.0.0.1"), "{error}");
    assert!(!live(empty.path()).exists());
}

#[test]
fn silent_manifest_server_falls_back_within_the_deadline() {
    let _serial = serial();
    let home = home_with(&release(OLD_PATCH));
    let server = Server::start(routes(Reply::Hang, Reply::Status(500)));

    let started = Instant::now();
    let states = background(home.path(), &server.base);

    assert!(matches!(finished(&states), UpdateState::CheckFailed(_)));
    assert!(started.elapsed() < MANIFEST_DEADLINE + Duration::from_secs(3));
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
}

#[test]
fn broken_downloads_keep_the_old_pack_and_fail_first_install() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let mut corrupt = new.zip.clone();
    *corrupt.last_mut().unwrap() ^= 0xff;
    for (manifest, zip, advice) in [
        (manifest(&new.entry), Reply::Status(404), NETWORK_ADVICE),
        (manifest(&new.entry), Reply::Body(corrupt), INVALID_ADVICE),
        (
            manifest(&new.entry),
            Reply::Body(new.zip[..10].to_vec()),
            INVALID_ADVICE,
        ),
        (
            Reply::Body(b"not a manifest".to_vec()),
            Reply::Status(500),
            INVALID_ADVICE,
        ),
    ] {
        let server = Server::start(routes(manifest, zip));

        let home = home_with(&release(OLD_PATCH));
        let states = background(home.path(), &server.base);
        let last = finished(&states);
        if server.requested(ZIP_FILE) {
            assert!(matches!(last, UpdateState::Failed(_)), "{states:?}");
            assert_eq!(last.notice().unwrap().text, KEPT_PACK);
        } else {
            assert!(matches!(last, UpdateState::CheckFailed(_)), "{states:?}");
            assert!(last.notice().is_none());
        }
        assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
        assert_eq!(installed_patch(home.path()), OLD_PATCH);
        assert!(!live(home.path()).with_extension("prev").exists());

        let empty = tempfile::tempdir().unwrap();
        let error = run(empty.path(), &server).unwrap_err().to_string();
        assert!(error.starts_with(advice), "{error}");
        assert!(!live(empty.path()).exists());
    }
}

#[test]
fn local_install_failures_keep_the_pack_or_point_at_the_folder() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let _serial = serial();
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));

    let home = home_with(&release(OLD_PATCH));
    fs::write(staging_home(home.path(), Game::Poe1), b"").unwrap();
    let states = background(home.path(), &server.base);
    assert!(
        matches!(finished(&states), UpdateState::Failed(_)),
        "{states:?}"
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    fs::remove_file(staging_home(home.path(), Game::Poe1)).unwrap();

    // An open file inside the live pack stops the swap at the next start.
    let states = background(home.path(), &server.base);
    assert_eq!(
        finished(&states),
        &UpdateState::Ready {
            patch: NEW_PATCH.into()
        }
    );
    let previous = live(home.path()).with_extension("prev");
    copy_dir(&fixture(), &previous);
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(live(home.path()).join("meta.json"))
        .unwrap();
    let notice = apply_staged(home.path(), Game::Poe1).unwrap_err();
    drop(lock);
    assert_eq!(
        notice.text,
        "받아 둔 데이터 팩을 적용하지 못했습니다. 기존 팩을 사용합니다"
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert!(DataPack::load(&previous, Game::Poe1).is_ok());
    assert!(!staging_home(home.path(), Game::Poe1).exists());

    let parent = tempfile::tempdir().unwrap();
    let blocked = parent.path().join("Exile-GPUI");
    fs::write(&blocked, b"").unwrap();
    let error = run(&blocked, &server).unwrap_err().to_string();
    assert!(error.starts_with(LOCAL_ADVICE), "{error}");
}

#[test]
fn manifest_for_a_newer_app_keeps_the_pack_or_asks_for_an_update() {
    let _serial = serial();
    let mut entry = release(NEW_PATCH).entry;
    entry["format_version"] = json!(DATAPACK_FORMAT + 1);
    let server = Server::start(routes(manifest(&entry), Reply::Status(500)));

    let home = home_with(&release(OLD_PATCH));
    let states = background(home.path(), &server.base);
    assert_eq!(finished(&states), &UpdateState::NeedsNewerApp);
    assert_eq!(
        finished(&states).notice().unwrap().text,
        "새 데이터 팩은 더 최신 프로그램이 필요합니다"
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);

    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        run(empty.path(), &server).unwrap_err().to_string(),
        "프로그램을 최신 버전으로 업데이트하세요"
    );
}

#[test]
fn aborted_manifest_check_skips_the_request_and_reports_cancellation() {
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(routes(Reply::Status(500), Reply::Status(500)));
    let (abort, registration) = AbortHandle::new_pair();

    let state = background_update(home.path(), &server.base).run(
        &InstallCancellation::default(),
        registration,
        |state| {
            assert_eq!(state, UpdateState::Checking);
            abort.abort();
        },
    );

    assert_eq!(state, UpdateState::Cancelled);
    assert_eq!(server.request_count("manifest.json"), 0);
}

fn held_manifest(partial_body: bool) -> (Server, mpsc::Receiver<()>) {
    let (waiting, ready) = mpsc::channel();
    let manifest = Reply::HeldManifest {
        partial_body,
        waiting,
    };
    (Server::start(routes(manifest, Reply::Status(500))), ready)
}

#[test]
fn held_manifest_requests_end_with_cancellation_not_a_network_error() {
    for send_partial_body in [false, true] {
        let (server, ready) = held_manifest(send_partial_body);
        let base = server.base.clone();
        let (control, registration) = UpdateControl::new();
        let request = thread::spawn(move || {
            fetch_manifest(
                client(),
                Game::Poe1,
                &base,
                Abortable::new(pending::<()>(), registration),
            )
        });
        ready.recv_timeout(Duration::from_secs(10)).unwrap();

        control.cancel();
        let error = request.join().unwrap().unwrap_err();
        assert_eq!(
            error.downcast_ref(),
            Some(&InstallError::Cancelled),
            "{error}"
        );
    }
}

#[test]
fn cancelling_a_pending_manifest_keeps_the_installed_pack() {
    let home = tempfile::tempdir().unwrap();
    copy_dir(&fixture(), &live(home.path()));
    let patch = installed_patch(home.path());

    for send_partial_body in [false, true] {
        let (server, ready) = held_manifest(send_partial_body);
        let (_worker, progress) = background_update(home.path(), &server.base).spawn(&());
        assert_eq!(
            progress.states.recv_blocking().unwrap(),
            UpdateState::Checking
        );

        ready.recv_timeout(Duration::from_secs(10)).unwrap();
        progress.control.cancel();
        assert_eq!(
            progress.states.recv_blocking().unwrap(),
            UpdateState::Cancelled
        );
        assert!(progress.states.recv_blocking().is_err());
        assert_eq!(server.request_count(ZIP_FILE), 0);
        assert!(!staging_home(home.path(), Game::Poe1).exists());
        assert_eq!(installed_patch(home.path()), patch);
    }
}

#[test]
fn cancelling_a_background_download_keeps_the_pack() {
    let _serial = serial();
    let home = home_with(&release(OLD_PATCH));
    let new = release(NEW_PATCH);
    let server = Server::start(routes(
        manifest(&new.entry),
        Reply::Stall {
            head: new.zip[..new.zip.len() / 2].to_vec(),
            total: new.zip.len(),
        },
    ));

    let (_worker, progress) = background_update(home.path(), &server.base).spawn(&());
    let mut seen = Vec::new();
    while let Ok(state) = progress.states.recv_blocking() {
        if matches!(state, UpdateState::Downloading { received: 0, .. }) {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !server.requested(ZIP_FILE) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            progress.control.cancel();
        }
        seen.push(state);
    }

    assert_eq!(finished(&seen), &UpdateState::Cancelled);
    assert!(server.requested(ZIP_FILE));
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
}

#[derive(Clone, Copy)]
enum Dismiss {
    CloseButton,
    CancelButton,
}

fn own_progress_window() -> Option<HWND> {
    let mut after = None;
    loop {
        // SAFETY: Lookup by class name reads no caller memory beyond the static strings.
        let window =
            unsafe { FindWindowExW(None, after, w!("ExileGpuiStartupProgress"), None) }.ok()?;
        let mut process = 0;
        // SAFETY: `process` outlives the call.
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        if process == std::process::id() {
            return Some(window);
        }
        after = Some(window);
    }
}

fn wait_for_progress_window() -> HWND {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        // SAFETY: Visibility can be queried for a window owned by another thread.
        if let Some(window) =
            own_progress_window().filter(|&window| unsafe { IsWindowVisible(window).as_bool() })
        {
            return window;
        }
        assert!(Instant::now() < deadline, "진행 창이 열리지 않았습니다");
        thread::sleep(Duration::from_millis(20));
    }
}

fn window_title(window: HWND) -> String {
    let mut title = [0; 64];
    // SAFETY: The buffer outlives the call and its length bounds the write.
    let length = unsafe { GetWindowTextW(window, &mut title) };
    String::from_utf16_lossy(&title[..length as usize])
}

fn press_cancel(window: HWND) {
    // SAFETY: The window belongs to another thread of this process; posting is asynchronous.
    unsafe {
        let button: HWND = FindWindowExW(Some(window), None, w!("BUTTON"), None).unwrap();
        let inside = LPARAM((5 << 16) | 5);
        PostMessageW(Some(button), WM_LBUTTONDOWN, WPARAM(1), inside).unwrap();
        PostMessageW(Some(button), WM_LBUTTONUP, WPARAM(0), inside).unwrap();
    }
}

fn dismiss_progress(how: Dismiss, finished: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        let window = wait_for_progress_window();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(window_title(window), "PoE1 데이터 팩 다운로드");
        // SAFETY: Reading the foreground window has no preconditions.
        assert_ne!(
            unsafe { GetForegroundWindow() },
            window,
            "진행 창이 전경을 가져갔습니다"
        );
        match how {
            // SAFETY: The window belongs to another thread of this process; posting is asynchronous.
            Dismiss::CloseButton => unsafe {
                PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
            },
            Dismiss::CancelButton => press_cancel(window),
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

fn dismissed<T>(how: Dismiss, run: impl FnOnce() -> T) -> T {
    let finished = Arc::new(AtomicBool::new(false));
    let dismiss = dismiss_progress(how, Arc::clone(&finished));
    let result = run();
    finished.store(true, Ordering::Relaxed);
    dismiss.join().unwrap();
    result
}

fn run_dismissed(
    home: &Path,
    server: &Server,
    how: Dismiss,
) -> Result<Option<UiNotice>, PublicStartupError> {
    dismissed(how, || run(home, server))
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
        assert!(run_dismissed(home.path(), &server, how).unwrap().is_none());
        assert_eq!(installed_patch(home.path()), OLD_PATCH);
        assert!(!live(home.path()).with_extension("prev").exists());
    }
}

#[test]
fn install_phase_retitles_the_download_window_and_keeps_cancel() {
    let _serial = serial();
    let received = AtomicU64::new(0);
    let downloaded = AtomicBool::new(false);
    let done = AtomicBool::new(false);
    let cancel = InstallCancellation::default();
    thread::scope(|scope| {
        scope.spawn(|| {
            let _done = SignalDone(&done);
            let window = wait_for_progress_window();
            assert_eq!(window_title(window), "PoE1 데이터 팩 다운로드");
            // SAFETY: Reading the style of a window owned by another thread has no preconditions.
            let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
            assert_eq!(
                style & (WS_EX_APPWINDOW.0 | WS_EX_TOOLWINDOW.0),
                WS_EX_APPWINDOW.0,
                "진행 창이 작업 표시줄에 나타나지 않습니다"
            );
            downloaded.store(true, Ordering::Relaxed);
            let deadline = Instant::now() + Duration::from_secs(10);
            while window_title(window) != "PoE1 데이터 팩 설치 중" {
                assert!(
                    Instant::now() < deadline,
                    "진행 창 제목이 바뀌지 않았습니다"
                );
                thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(own_progress_window(), Some(window));
            press_cancel(window);
            while !cancel.is_cancelled() {
                assert!(
                    Instant::now() < deadline,
                    "설치 단계에서 취소가 반영되지 않았습니다"
                );
                thread::sleep(Duration::from_millis(20));
            }
        });
        show_progress(Game::Poe1, &received, 100, &downloaded, &done, &cancel);
    });
    assert!(cancel.is_cancelled());
}

fn repair_run(home: &Path, base: &str) -> RepairOutcome {
    repair(
        home,
        Game::Poe1,
        &client(),
        "exile-gpui-test",
        base,
        &mut false,
    )
}

fn offline_base() -> String {
    // A port that was just released refuses connections.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}/", listener.local_addr().unwrap())
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to.join(entry.file_name()));
        } else {
            fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

fn home_missing_names(release: &Release) -> (tempfile::TempDir, PathBuf) {
    let home = home_with(release);
    let names = live(home.path()).join("game/names.json");
    fs::remove_file(&names).unwrap();
    (home, names)
}

fn load_after_repair(home: &Path, base: &str) -> anyhow::Result<Option<(DataPack, &'static str)>> {
    let mut notices = Vec::new();
    crate::app::load_managed_pack(home, Game::Poe1, &mut notices, || repair_run(home, base))
}

#[test]
fn damaged_pack_with_a_current_meta_is_reinstalled_once_at_startup() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let (home, names) = home_missing_names(&new);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));
    assert!(!server.requested(ZIP_FILE));

    let mut notices = Vec::new();
    let mut calls = 0;
    let (pack, _) = crate::app::load_managed_pack(home.path(), Game::Poe1, &mut notices, || {
        calls += 1;
        repair_run(home.path(), &server.base)
    })
    .unwrap()
    .unwrap();

    assert_eq!(calls, 1);
    assert_eq!(pack.meta.patch, NEW_PATCH);
    assert!(names.is_file());
    assert!(server.requested(ZIP_FILE));
    assert_eq!(
        notices
            .into_iter()
            .map(|notice| notice.text)
            .collect::<Vec<_>>(),
        [format!(
            "손상된 데이터 팩을 패치 {NEW_PATCH}로 다시 설치했습니다"
        )]
    );
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn offline_repair_keeps_the_error_and_cancelled_repair_ends_startup_quietly() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let (home, names) = home_missing_names(&new);
    let offline = offline_base();
    let error = load_after_repair(home.path(), &offline).unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("names.json"), "{text}");
    assert!(!text.contains("127.0.0.1"), "{text}");

    let stalled = Reply::Stall {
        head: new.zip[..new.zip.len() / 2].to_vec(),
        total: new.zip.len(),
    };
    for how in [Dismiss::CloseButton, Dismiss::CancelButton] {
        let server = Server::start(routes(manifest(&new.entry), stalled.clone()));
        let loaded = dismissed(how, || load_after_repair(home.path(), &server.base));
        assert!(loaded.unwrap().is_none());
        assert!(server.requested(ZIP_FILE));
    }

    assert!(!names.exists());
    assert!(live(home.path()).join("meta.json").is_file());
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn loadable_backup_replaces_a_damaged_pack_without_the_network() {
    let _serial = serial();
    let (home, _) = home_missing_names(&release(NEW_PATCH));
    let previous = live(home.path()).with_extension("prev");
    copy_dir(&fixture(), &previous);
    let offline = offline_base();

    assert!(has_user_pack(home.path(), Game::Poe1));
    assert!(previous.is_dir());

    let outcome = repair_run(home.path(), &offline);
    assert!(matches!(
        outcome,
        RepairOutcome::Repaired(ref notice)
            if notice.text == "손상된 데이터 팩 대신 이전 데이터 팩을 복원했습니다"
    ));
    assert!(DataPack::load(&live(home.path()), Game::Poe1).is_ok());
    assert!(!previous.exists());
    let leftovers = fs::read_dir(home.path()).unwrap().count();
    assert_eq!(leftovers, 1, "손상된 팩 임시 폴더가 남았습니다");

    let (home, names) = home_missing_names(&release(NEW_PATCH));
    let previous = live(home.path()).with_extension("prev");
    fs::create_dir(&previous).unwrap();
    assert!(matches!(
        repair_run(home.path(), &offline),
        RepairOutcome::Failed
    ));
    assert!(!names.exists());
    assert!(previous.is_dir());
}

fn damaged_old_pack_with_backup() -> tempfile::TempDir {
    let home = home_with(&release(OLD_PATCH));
    let live = live(home.path());
    copy_dir(&live, &live.with_extension("prev"));
    fs::remove_file(live.join("game/names.json")).unwrap();
    home
}

#[test]
fn failed_update_download_keeps_the_backup_for_a_local_restore() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    for zip in [Reply::Status(404), Reply::Body(new.zip[..10].to_vec())] {
        let home = damaged_old_pack_with_backup();
        let previous = live(home.path()).with_extension("prev");
        let server = Server::start(routes(manifest(&new.entry), zip));

        assert!(matches!(
            finished(&background(home.path(), &server.base)),
            UpdateState::Failed(_)
        ));
        assert!(previous.is_dir());

        let mut notices = Vec::new();
        let (pack, _) =
            crate::app::load_managed_pack(home.path(), Game::Poe1, &mut notices, || {
                repair(
                    home.path(),
                    Game::Poe1,
                    &client(),
                    "exile-gpui-test",
                    &server.base,
                    &mut true,
                )
            })
            .unwrap()
            .unwrap();

        assert_eq!(pack.meta.patch, OLD_PATCH);
        assert_eq!(server.request_count(ZIP_FILE), 1);
        assert!(!previous.exists());
    }
}

#[test]
fn live_folder_without_meta_uses_the_backup_offline() {
    let _serial = serial();
    let home = damaged_old_pack_with_backup();
    fs::remove_file(live(home.path()).join("meta.json")).unwrap();

    assert!(has_user_pack(home.path(), Game::Poe1));
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn unreadable_backup_is_kept_until_it_can_be_restored() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let _serial = serial();
    let home = damaged_old_pack_with_backup();
    let previous = live(home.path()).with_extension("prev");
    let offline = offline_base();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(previous.join("meta.json"))
        .unwrap();
    assert_eq!(
        restore_loadable_backup(home.path(), Game::Poe1),
        Err(InstallError::Replace)
    );
    assert!(matches!(
        repair_run(home.path(), &offline),
        RepairOutcome::Failed
    ));
    drop(lock);
    assert!(previous.join("game/names.json").is_file());

    assert!(matches!(
        repair_run(home.path(), &offline),
        RepairOutcome::Repaired(_)
    ));
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
}

#[test]
fn repair_respects_and_consumes_the_startup_download_budget() {
    let _serial = serial();
    let new = release(NEW_PATCH);
    let (home, _) = home_missing_names(&new);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    let mut downloaded = true;
    let repair_once = |downloaded: &mut bool| {
        repair(
            home.path(),
            Game::Poe1,
            &client(),
            "exile-gpui-test",
            &server.base,
            downloaded,
        )
    };
    assert!(matches!(
        repair_once(&mut downloaded),
        RepairOutcome::Failed
    ));
    assert!(!server.requested("manifest.json"));

    downloaded = false;
    assert!(matches!(
        repair_once(&mut downloaded),
        RepairOutcome::Repaired(_)
    ));
    assert!(downloaded);
    assert_eq!(server.request_count(ZIP_FILE), 1);
}

#[test]
fn backup_alone_is_restored_before_the_update_check() {
    let home = tempfile::tempdir().unwrap();
    let previous = live(home.path()).with_extension("prev");
    copy_dir(&fixture(), &previous);

    assert!(has_user_pack(home.path(), Game::Poe1));
    assert!(!previous.exists());
    assert!(DataPack::load(&live(home.path()), Game::Poe1).is_ok());

    let empty = tempfile::tempdir().unwrap();
    assert!(!has_user_pack(empty.path(), Game::Poe1));
}
