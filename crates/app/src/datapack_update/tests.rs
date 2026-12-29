use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Read as _, Write as _},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::anyhow;
use exile_core::datapack::{DATAPACK_FORMAT, DataPack};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::*;

const OLD_PATCH: &str = "3.29.3.4";
const NEW_PATCH: &str = "3.29.3.5";
const ZIP_FILE: &str = "datapack-poe1-test.zip";
const CHUNK_BYTES: usize = 64 * 1024;
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
enum Reply {
    Body(Vec<u8>),
    CutFirst(Vec<u8>),
    Disconnect,
    Status(u16),
    Stall {
        head: Vec<u8>,
        total: usize,
        waiting: mpsc::Sender<()>,
    },
}

struct Server {
    base: String,
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start(routes: HashMap<String, Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}/");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (requests, stop) = (Arc::clone(&requests), Arc::clone(&stop));
            thread::spawn(move || {
                // 응답이 멈춘 연결만 살려 두면, 별도 요청 스레드나 대기 루프가 필요 없다.
                let mut stalled = Vec::new();
                for stream in listener.incoming() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    serve(stream.unwrap(), &routes, &requests, &stop, &mut stalled);
                }
            })
        };
        Self {
            base,
            addr,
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
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr); // accept를 깨운다.
        if let Some(thread) = self.thread.take() {
            let result = thread.join();
            if !thread::panicking() {
                result.unwrap();
            }
        }
    }
}

fn serve(
    mut stream: TcpStream,
    routes: &HashMap<String, Reply>,
    requests: &Mutex<Vec<String>>,
    stop: &AtomicBool,
    stalled: &mut Vec<TcpStream>,
) {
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
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(_) => return,
        }
    }
    let head = String::from_utf8_lossy(&head);
    let path = head
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .trim_start_matches('/')
        .to_owned();
    let first = {
        let mut seen = requests.lock().unwrap();
        let first = !seen.contains(&path);
        seen.push(path.clone());
        first
    };
    let ok = |length: usize| {
        format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")
    };
    let wrote_all = match routes.get(&path).cloned().unwrap_or(Reply::Status(404)) {
        Reply::Body(body) => write_chunked(&mut stream, ok(body.len()).as_bytes(), &body),
        Reply::CutFirst(body) => {
            let len = if first { body.len() / 2 } else { body.len() };
            write_chunked(&mut stream, ok(body.len()).as_bytes(), &body[..len])
        }
        Reply::Disconnect => return,
        Reply::Status(code) => write_chunked(
            &mut stream,
            format!("HTTP/1.1 {code} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .as_bytes(),
            &[],
        ),
        Reply::Stall {
            head,
            total,
            waiting,
        } => {
            if !head.is_empty() {
                stream.write_all(ok(total).as_bytes()).unwrap();
                stream.write_all(&head).unwrap();
                stream.flush().unwrap();
            }
            stalled.push(stream);
            let _ = waiting.send(());
            return;
        }
    };
    if wrote_all {
        finish_response(&mut stream, stop);
    }
}

fn write_chunked(stream: &mut TcpStream, header: &[u8], body: &[u8]) -> bool {
    if let Err(error) = stream.write_all(header) {
        assert!(
            matches!(
                error.kind(),
                ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ),
            "시험 서버 헤더 전송 실패: {error}"
        );
        return false;
    }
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

fn finish_response(stream: &mut TcpStream, stop: &AtomicBool) {
    let _ = stream.shutdown(Shutdown::Write);
    let mut discard = [0; 1024];
    let deadline = Instant::now() + DRAIN_TIMEOUT;
    while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
        match stream.read(&mut discard) {
            Ok(0) => break,
            Ok(_) => {}
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(_) => break,
        }
    }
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

fn source(home: &Path, base: &str) -> PackSource {
    PackSource {
        home: home.to_owned(),
        game: Game::Poe1,
        client: client(),
        user_agent: "exile-gpui-test".into(),
        release_url: base.into(),
    }
}

fn with_job<T>(
    home: &Path,
    base: &str,
    report: impl Fn(&UpdateControl, UpdateState),
    run: impl FnOnce(&PackJob<'_>) -> T,
) -> T {
    let (control, cancelled) = UpdateControl::new();
    let source = source(home, base);
    run(&PackJob::new(&source, &control, cancelled, &|state| {
        report(&control, state)
    }))
}

fn run(home: &Path, server: &Server) -> Result<Option<UiNotice>> {
    with_job(home, &server.base, |_, _| {}, |job| job.first_install())
}

#[test]
fn first_install_restarts_a_cut_manifest_and_a_cut_zip_once() {
    let home = tempfile::tempdir().unwrap();
    let new = release(NEW_PATCH);
    let Reply::Body(list) = manifest(&new.entry) else {
        unreachable!()
    };
    let server = Server::start(routes(Reply::CutFirst(list), Reply::CutFirst(new.zip)));
    let starts = std::cell::Cell::new(0);
    with_job(
        home.path(),
        &server.base,
        |_, state| {
            if matches!(state, UpdateState::Downloading { received: 0, .. }) {
                starts.set(starts.get() + 1);
            }
        },
        |job| job.first_install(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
    assert_eq!(server.request_count("manifest.json"), 2);
    assert_eq!(server.request_count(ZIP_FILE), 2);
    assert_eq!(starts.get(), 2);
}

#[test]
fn download_logs_each_failure_once_without_private_details() {
    use crate::app_update::{AppSource, AppUpdateState};
    use exile_core::app_release::AppFolder;

    // 다른 시험이 쓰는 전역 로거를 건드리지 않는다.
    const CHILD: &str = "EXILE_TEST_DOWNLOAD_LOG";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{log}");
        assert!(!log.contains("private-"), "{log}");
        let lines: Vec<_> = log.lines().collect();
        assert_eq!(lines.len(), 7, "{log}");
        assert!(
            lines[0].contains("INFO") && lines[0].contains("404"),
            "{log}"
        );
        assert!(lines[1..].iter().all(|line| line.contains("WARN")), "{log}");
        assert!(
            lines[1].contains("503") && lines[2].contains("404"),
            "{log}"
        );
        assert!(lines[3].contains("UnexpectedEof"), "{log}");
        for line in &lines[4..6] {
            assert!(
                line.contains("서버에 연결하지 못했습니다") && line.contains("connection"),
                "{log}"
            );
        }
        assert!(lines[6].contains("header"), "{log}");
        return;
    }
    env_logger::Builder::new()
        .filter_module("exile_app", log::LevelFilter::Info)
        .init();
    let home = tempfile::tempdir().unwrap();
    for code in [404, 503] {
        let server = Server::start(HashMap::from([(
            "latest/download/app-manifest.json".into(),
            Reply::Status(code),
        )]));
        let app = AppSource {
            folder: AppFolder::new(home.path().join("private-app.exe")),
            version: "0.1.0",
            client: client(),
            user_agent: "exile-gpui-test".into(),
            releases_url: server.base.clone(),
        };
        let (control, cancelled) = UpdateControl::new();
        assert!(matches!(
            app.stage_update(&control, &cancelled, &|_| {}),
            AppUpdateState::CheckFailed(_)
        ));
    }
    let server = Server::start(HashMap::new());
    run(home.path(), &server).unwrap_err();
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::CutFirst(new.zip)));
    run(home.path(), &server).unwrap().unwrap();

    let base = "private-path?token=private-query";
    let zip = format!("{base}{ZIP_FILE}");
    let server = Server::start(HashMap::from([
        (format!("{base}manifest.json"), manifest(&new.entry)),
        (zip.clone(), Reply::Disconnect),
    ]));
    with_job(
        home.path(),
        &format!("{}{base}", server.base),
        |_, _| {},
        |job| job.first_install(),
    )
    .unwrap_err();
    assert_eq!(server.request_count(&zip), 2);

    let server = Server::start(routes(manifest(&new.entry), Reply::Status(500)));
    let mut source = source(home.path(), &server.base);
    source.user_agent = "private-name\n".into();
    let (control, cancelled) = UpdateControl::new();
    PackJob::new(&source, &control, cancelled, &|_| {})
        .first_install()
        .unwrap_err();
    assert!(!server.requested(ZIP_FILE));
}

fn live(home: &Path) -> PathBuf {
    home.join(datapack_dir_name(Game::Poe1))
}

fn staging_home(home: &Path, game: Game) -> PathBuf {
    home.join(format!("{}.staged", datapack_dir_name(game)))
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

fn spawn_update(source: PackSource) -> (UpdateWorker, UpdateProgress<UpdateState>) {
    UpdateWorker::spawn(
        "datapack-update",
        move |worker, cancelled, send| {
            send(PackJob::new(&source, worker, cancelled, send).stage_update())
        },
        |error, _| panic!("{error}"),
    )
}

fn background(home: &Path, base: &str) -> Vec<UpdateState> {
    let (_worker, progress) = spawn_update(source(home, base));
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
fn first_install_failures_name_the_game_and_one_recovery_step() {
    let manual = "릴리스 페이지에서 받은 ZIP을 ‘설정 폴더 열기’로 연 폴더에 그대로 풀어 datapack-poe2 폴더를 만드세요";
    assert_eq!(
        startup_failure(Game::Poe2, FailureKind::Network).0,
        format!("PoE2 데이터 팩을 내려받지 못했습니다. 인터넷 연결을 확인하거나 {manual}")
    );
    assert_eq!(
        startup_failure(Game::Poe2, FailureKind::Invalid).0,
        format!("PoE2 데이터 팩 파일이 올바르지 않습니다. 잠시 후 다시 시도하거나 {manual}")
    );
    let local = startup_failure(Game::Poe2, FailureKind::Local).0;
    assert!(
        local.starts_with("PoE2 데이터 팩을 설치하지 못했습니다."),
        "{local}"
    );
    assert!(
        local.contains("‘설정 폴더 열기’로 연 폴더의 쓰기 권한"),
        "{local}"
    );
    assert!(!local.contains("%APPDATA%"));
    assert!(
        local.contains("settings.toml에서 datapack_dir 값에"),
        "{local}"
    );
}

#[test]
fn update_errors_sort_into_failure_kinds() {
    use FailureKind::*;
    for (error, kind) in [
        (download::network("x").into(), Network),
        (anyhow!("unknown"), Network),
        (download::invalid("x"), Invalid),
        (anyhow::Error::new(ManifestError::Invalid), Invalid),
        (anyhow::Error::new(InstallError::Integrity), Invalid),
        (anyhow::Error::new(InstallError::Archive), Invalid),
        (local("x"), Local),
        (anyhow::Error::new(InstallError::Replace), Local),
        (anyhow::Error::new(InstallError::Write), Local),
    ] {
        assert_eq!(failure_kind(&error), kind, "{error}");
    }
}

#[test]
fn automatic_first_install_errors_omit_private_details() {
    let error =
        first_install_failure(Game::Poe2, anyhow!("private-url private-os-error")).to_string();
    assert!(error.contains("‘설정 폴더 열기’로 연 폴더에 그대로 풀어 datapack-poe2 폴더"));
    assert!(!error.contains("private-"));

    let error = first_install_failure(
        Game::Poe2,
        anyhow::Error::new(ManifestError::NeedsNewerApp).context("private-manifest-path"),
    )
    .to_string();
    assert_eq!(error, "앱을 최신 버전으로 업데이트하세요");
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
            "다운로드 중 3/12 MB",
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
        assert_eq!(state.text().to_string(), label);
    }
    let notice = |state: UpdateState| state.notice().map(|notice| (notice.text, notice.level));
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
    let new = release(NEW_PATCH);
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));

    let notice = run(home.path(), &server).unwrap().unwrap();

    assert_eq!(installed_patch(home.path()), NEW_PATCH);
    assert_eq!(
        notice.text,
        format!("데이터 팩 패치 {NEW_PATCH}를 설치했습니다")
    );
    assert_eq!(notice.level, NoticeLevel::Success);
    assert_eq!(applied_notice(NEW_PATCH).level, NoticeLevel::Success);
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn current_pack_skips_the_download() {
    let new = release(NEW_PATCH);
    let home = home_with(&new);
    let server = Server::start(routes(manifest(&new.entry), Reply::Status(500)));

    let states = background(home.path(), &server.base);

    assert_eq!(states, [UpdateState::Checking, UpdateState::UpToDate]);
    assert!(!server.requested(ZIP_FILE));
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
}

fn apply_staged(home: &Path, game: Game) -> Result<bool, UiNotice> {
    super::apply_staged(home, game)(&InstallCancellation::default())
}

fn stage_fixture(home: &Path, patch: &str) {
    let dir = staged(home);
    copy_dir(&fixture(), &dir);
    let guide = include_bytes!("../../../core/tests/fixtures/guide/valid/act-1.toml");
    fs::write(dir.join("guide/act-1.toml"), guide).unwrap();
    let path = dir.join("meta.json");
    let mut meta: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    meta["patch"] = json!(patch);
    meta["files"]["guide/act-1.toml"] = json!(format!("sha256:{}", sha256(guide)));
    fs::write(path, meta.to_string()).unwrap();
}

#[test]
fn staged_read_lock_allows_offline_retry_without_extracting_again() {
    use std::os::windows::fs::OpenOptionsExt as _;

    for file in ["meta.json", "game/gems.json", "guide/act-1.toml"] {
        let home = home_with(&release(OLD_PATCH));
        stage_fixture(home.path(), NEW_PATCH);
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(4) // FILE_SHARE_DELETE. 잠금 자체가 정리를 막으면 재시도 보호를 시험할 수 없다.
            .open(staged(home.path()).join(file))
            .unwrap();
        let pending = StagedPack::open(home.path(), Game::Poe1).unwrap().unwrap();
        assert!(
            matches!(pending.load(), Err(InstallError::Replace)),
            "{file}"
        );
        drop(pending);
        assert!(apply_staged(home.path(), Game::Poe1).is_err());
        drop(lock);
        assert_eq!(installed_patch(home.path()), OLD_PATCH);
        assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(true), "{file}");
        assert_eq!(installed_patch(home.path()), NEW_PATCH);
    }
}

#[test]
fn staged_guide_must_match_before_replacing_the_live_pack() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    copy_dir(&fixture(), &live(home));
    let act = staged(home).join("guide/act-1.toml");
    for damage in ["edited", "missing", "directory", "extra"] {
        stage_fixture(home, NEW_PATCH);
        if damage == "extra" {
            fs::write(staged(home).join("guide/act-99.toml"), "[").unwrap();
        } else if damage == "edited" {
            let text = fs::read_to_string(&act).unwrap();
            fs::write(&act, format!("{text}\n# edited\n")).unwrap();
        } else {
            fs::remove_file(&act).unwrap();
            if damage == "directory" {
                fs::create_dir(&act).unwrap();
            }
        }
        // 설정 저장도 재시작 때 쓸 수 있는 팩만 참조해야 한다.
        let pending = StagedPack::open(home, Game::Poe1).unwrap().unwrap();
        assert!(matches!(pending.load(), Err(InstallError::Integrity)));
        drop(pending);
        assert!(apply_staged(home, Game::Poe1).is_err());
        assert_eq!(installed_patch(home), OLD_PATCH);
        assert!(!staged(home).exists());
        let startup = managed(home, &offline_base()).unwrap().unwrap();
        assert!(startup.check_for_update);
    }
}

#[test]
fn invalid_staged_patch_cannot_replace_a_working_pack() {
    let home = home_with(&release(OLD_PATCH));
    stage_fixture(home.path(), "3.29.invalid");
    let result = apply_staged(home.path(), Game::Poe1);
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert!(result.is_err());
    assert!(!staged(home.path()).exists());
}

#[test]
fn staged_update_cannot_downgrade_a_recoverable_backup() {
    let home = home_with(&release(NEW_PATCH));
    let live = live(home.path());
    fs::rename(&live, live.with_extension("prev")).unwrap();
    stage_fixture(home.path(), OLD_PATCH);
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    assert_eq!(
        user_pack(home.path(), Game::Poe1, &InstallCancellation::default()).unwrap(),
        UserPack::Restored
    );
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
}

#[test]
fn only_a_loadable_current_pack_takes_priority_over_a_newer_backup() {
    let newest = "3.29.3.6";
    for damaged in [true, false] {
        let home = home_with(&release(OLD_PATCH));
        let current = live(home.path());
        if damaged {
            fs::remove_file(current.join("game/names.json")).unwrap();
        }
        stage_fixture(home.path(), newest);
        fs::rename(staged(home.path()), current.with_extension("prev")).unwrap();
        stage_fixture(home.path(), NEW_PATCH);

        assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(!damaged));
        if damaged {
            assert!(
                install::restore_loadable_backup(
                    home.path(),
                    Game::Poe1,
                    &InstallCancellation::default()
                )
                .unwrap()
            );
        }
        assert_eq!(
            installed_patch(home.path()),
            if damaged { newest } else { NEW_PATCH }
        );
    }
}

#[test]
fn incompatible_metadata_survives_a_pending_update() {
    for (game, format) in [
        (Game::Poe1, DATAPACK_FORMAT + 1),
        (Game::Poe2, DATAPACK_FORMAT),
    ] {
        let home = home_with(&release(OLD_PATCH));
        let meta = live(home.path()).join("meta.json");
        let mut fields: Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
        fields["game"] = json!(game);
        fields["format_version"] = json!(format);
        fields["future_field"] = json!(true);
        let bytes = fields.to_string().into_bytes();
        fs::write(&meta, &bytes).unwrap();
        stage_fixture(home.path(), NEW_PATCH);
        let result = apply_staged(home.path(), Game::Poe1);
        assert!(fs::read(meta).unwrap() == bytes, "{game:?} {format}");
        assert!(result.is_err());
    }
}

#[test]
fn generic_metadata_does_not_authorize_staged_cleanup_or_replacement() {
    for folder in ["datapack", "datapack.prev", ".tmp-copy/datapack"] {
        let home = tempfile::tempdir().unwrap();
        let other = staging_home(home.path(), Game::Poe1).join(folder);
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("meta.json"), b"{}").unwrap();
        fs::write(other.join("keep.txt"), b"keep").unwrap();
        let _ = apply_staged(home.path(), Game::Poe1);
        assert_eq!(
            fs::read(other.join("keep.txt")).unwrap(),
            b"keep",
            "{folder}"
        );
    }
}

#[test]
fn locked_installed_metadata_defers_checking_and_staging_the_release() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let home = home_with(&release(NEW_PATCH));
    let old = release(OLD_PATCH);
    let server = Server::start(routes(manifest(&old.entry), Reply::Body(old.zip)));
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(live(home.path()).join("meta.json"))
        .unwrap();
    let states = background(home.path(), &server.base);
    drop(lock);
    assert!(!server.requested(ZIP_FILE));
    assert!(matches!(finished(&states), UpdateState::Failed(_)));
    assert!(!staged(home.path()).exists());
}

#[test]
fn invalid_backup_patch_is_not_restored() {
    let home = tempfile::tempdir().unwrap();
    stage_fixture(home.path(), "bad");
    let live = live(home.path());
    fs::rename(staged(home.path()), live.with_extension("prev")).unwrap();
    assert_eq!(
        user_pack(home.path(), Game::Poe1, &InstallCancellation::default()).unwrap(),
        UserPack::Missing
    );
    assert!(!live.exists());
}

#[test]
fn older_release_neither_downloads_nor_replaces_a_newer_pack() {
    let home = home_with(&release("3.29.3.10"));
    let old = release("3.29.3.9");
    let downloaded = home_with(&old);
    let server = Server::start(routes(manifest(&old.entry), Reply::Body(old.zip)));

    copy_dir(&live(downloaded.path()), &staged(home.path()));
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    assert_eq!(installed_patch(home.path()), "3.29.3.10");
    assert!(!staging_home(home.path(), Game::Poe1).exists());

    let states = background(home.path(), &server.base);
    assert_eq!(finished(&states), &UpdateState::UpToDate);
    assert!(!server.requested(ZIP_FILE));
}

#[test]
fn same_patch_can_still_receive_corrected_files() {
    let new = release(NEW_PATCH);
    let home = home_with(&new);
    let path = live(home.path()).join("meta.json");
    let mut meta: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    meta["tool_version"] = json!("older");
    fs::write(&path, meta.to_string()).unwrap();
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    let states = background(home.path(), &server.base);
    assert!(matches!(finished(&states), UpdateState::Ready { .. }));
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(true));
    assert_ne!(
        DataPack::load(&live(home.path()), Game::Poe1)
            .unwrap()
            .meta
            .tool_version,
        "older"
    );
}

#[test]
fn background_update_stages_the_pack_until_the_next_start() {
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
    assert!(
        managed(home.path(), &offline_base())
            .unwrap()
            .unwrap()
            .notices
            .is_empty()
    );
    assert!(!previous.exists());
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
}

#[test]
fn ordinary_temporary_directories_are_not_update_workspaces() {
    let home = tempfile::tempdir().unwrap();
    let root = staging_home(home.path(), Game::Poe1);
    fs::create_dir_all(&root).unwrap();
    let foreign = tempfile::tempdir_in(&root).unwrap().keep();
    fs::write(foreign.join("pack.zip"), b"keep").unwrap();
    let copied = root.join(".tmp-user/datapack");
    copy_dir(&fixture(), &copied);

    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    assert_eq!(fs::read(foreign.join("pack.zip")).unwrap(), b"keep");
    assert!(DataPack::load(&copied, Game::Poe1).is_ok());
}

#[test]
fn interrupted_background_download_leaves_nothing_to_apply() {
    let home = tempfile::tempdir().unwrap();
    let staging = staging_home(home.path(), Game::Poe1);
    fs::create_dir_all(&staging).unwrap();
    let download = install::update_workspace(&staging).unwrap().keep();
    fs::write(download.join("pack.zip"), b"partial").unwrap();

    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    assert!(!staging.exists());
    assert!(!live(home.path()).exists());
}

#[test]
fn staged_cleanup_preserves_mixed_temporary_folders() {
    let home = tempfile::tempdir().unwrap();
    let root = staging_home(home.path(), Game::Poe1);
    fs::create_dir_all(&root).unwrap();
    let download = install::update_workspace(&root).unwrap().keep();
    let extract = install::update_workspace(&root).unwrap().keep();
    fs::create_dir_all(extract.join("datapack")).unwrap();
    fs::write(download.join("pack.zip"), b"partial").unwrap();
    for dir in [&download, &extract] {
        fs::write(dir.join("keep.txt"), b"keep").unwrap();
    }

    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    for dir in [&download, &extract] {
        assert_eq!(fs::read(dir.join("keep.txt")).unwrap(), b"keep");
    }
}

#[test]
fn staged_cleanup_keeps_unknown_files_inside_a_temporary_pack() {
    let home = tempfile::tempdir().unwrap();
    let root = staging_home(home.path(), Game::Poe1);
    fs::create_dir_all(&root).unwrap();
    let unrelated = install::update_workspace(&root)
        .unwrap()
        .keep()
        .join("datapack");
    fs::create_dir_all(&unrelated).unwrap();
    fs::write(unrelated.join("keep.txt"), b"keep").unwrap();
    let extracted = install::update_workspace(&root)
        .unwrap()
        .keep()
        .join("datapack");
    copy_dir(&fixture(), &extracted);

    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    assert_eq!(fs::read(unrelated.join("keep.txt")).unwrap(), b"keep");
    assert!(!extracted.exists());
}

#[test]
fn staged_pack_without_metadata_cannot_be_deleted_or_overwritten() {
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    for backup in [false, true] {
        let home = home_with(&release(OLD_PATCH));
        let mut dir = staged(home.path());
        if backup {
            dir.set_extension("prev");
        }
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("keep.txt"), b"keep").unwrap();

        let result = apply_staged(home.path(), Game::Poe1);
        assert_eq!(fs::read(dir.join("keep.txt")).unwrap(), b"keep");
        assert!(result.is_err());
        let states = background(home.path(), &server.base);
        assert!(!server.requested(ZIP_FILE));
        assert!(matches!(finished(&states), UpdateState::Failed(_)));
        assert_eq!(fs::read(dir.join("keep.txt")).unwrap(), b"keep");
        assert_eq!(installed_patch(home.path()), OLD_PATCH);
    }
}

#[test]
fn staged_cleanup_leaves_unrelated_files_and_directories_alone() {
    let home = tempfile::tempdir().unwrap();
    let root = staging_home(home.path(), Game::Poe1);
    fs::create_dir_all(root.join("other")).unwrap();
    let unrelated = ["keep.txt", "other/keep.txt"];
    for file in unrelated {
        fs::write(root.join(file), b"keep").unwrap();
    }
    copy_dir(&fixture(), &staged(home.path()));
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(true));
    assert!(DataPack::load(&live(home.path()), Game::Poe1).is_ok());
    for file in unrelated {
        assert_eq!(fs::read(root.join(file)).unwrap(), b"keep");
    }
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    assert!(root.join("other/keep.txt").is_file());
}

#[test]
fn staged_cleanup_preserves_an_ordinary_file_instead_of_a_pack() {
    let home = tempfile::tempdir().unwrap();
    let pack = staged(home.path());
    fs::create_dir_all(pack.parent().unwrap()).unwrap();
    fs::write(&pack, b"not an installed folder").unwrap();
    let result = apply_staged(home.path(), Game::Poe1);
    assert_eq!(fs::read(&pack).unwrap(), b"not an installed folder");
    assert!(result.is_err());
}

#[cfg(windows)]
fn link_to_fixture(link: &Path, other: &Path) {
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command",
            "New-Item -ItemType Junction -Path $env:EXILE_TEST_LINK -Target $env:EXILE_TEST_LINK_TARGET -ErrorAction Stop | Out-Null"])
        .env("EXILE_TEST_LINK", link)
        .env("EXILE_TEST_LINK_TARGET", other)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(windows)]
#[test]
fn reading_through_a_junction_does_not_authorize_deleting_the_local_backup() {
    let home = home_with(&release(OLD_PATCH));
    let other = home_with(&release(NEW_PATCH));
    let dir = live(home.path());
    let previous = dir.with_extension("prev");
    fs::rename(&dir, &previous).unwrap();
    link_to_fixture(&dir, &live(other.path()));

    let pack = managed(home.path(), &offline_base()).unwrap().unwrap().pack;
    assert_eq!(pack.meta.patch, NEW_PATCH);
    assert_eq!(
        DataPack::load(&previous, Game::Poe1).unwrap().meta.patch,
        OLD_PATCH
    );
    assert_eq!(installed_patch(other.path()), NEW_PATCH);
}

#[cfg(windows)]
#[test]
fn staged_root_is_pinned_until_the_reader_is_done() {
    let home = tempfile::tempdir().unwrap();
    let root = staging_home(home.path(), Game::Poe1);
    let moved = home.path().join("moved");
    stage_fixture(home.path(), NEW_PATCH);
    {
        let pending = StagedPack::open(home.path(), Game::Poe1).unwrap().unwrap();
        assert_eq!(
            fs::rename(&root, &moved).unwrap_err().raw_os_error(),
            Some(32)
        );
        assert!(pending.load().unwrap().is_some());
    }
    fs::rename(&root, &moved).unwrap();
}

#[cfg(windows)]
#[test]
fn a_missing_staging_root_is_rechecked_before_each_open() {
    let home = tempfile::tempdir().unwrap();
    let other = home_with(&release(NEW_PATCH));
    assert!(StagedPack::open(home.path(), Game::Poe1).unwrap().is_none());
    link_to_fixture(&staging_home(home.path(), Game::Poe1), other.path());
    assert!(StagedPack::open(home.path(), Game::Poe1).is_err());
    assert_eq!(installed_patch(other.path()), NEW_PATCH);
}

#[test]
fn staged_cleanup_rechecks_directories_created_after_validation() {
    let home = tempfile::tempdir().unwrap();
    let pending = StagedPack::prepare(home.path(), Game::Poe1).unwrap();
    pending.checked_root().unwrap();
    let dir = staged(home.path());
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("keep.txt"), b"keep").unwrap();
    let _ = pending.cleanup();
    assert_eq!(fs::read(dir.join("keep.txt")).unwrap(), b"keep");
}

#[cfg(windows)]
#[test]
fn staged_activation_does_not_move_a_pack_through_a_junction() {
    let home = home_with(&release(OLD_PATCH));
    let other = home_with(&release(NEW_PATCH));
    link_to_fixture(&staging_home(home.path(), Game::Poe1), other.path());
    let result = apply_staged(home.path(), Game::Poe1);
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert_eq!(installed_patch(other.path()), NEW_PATCH);
    assert!(result.is_err());
}

#[cfg(windows)]
#[test]
fn staged_download_does_not_replace_a_pack_through_a_junction() {
    let home = home_with(&release(OLD_PATCH));
    let other = home_with(&release(OLD_PATCH));
    link_to_fixture(&staging_home(home.path(), Game::Poe1), other.path());
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    let states = background(home.path(), &server.base);
    assert_eq!(installed_patch(other.path()), OLD_PATCH);
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert!(!server.requested(ZIP_FILE));
    assert!(matches!(finished(&states), UpdateState::Failed(_)));
}

#[cfg(windows)]
#[test]
fn downloading_does_not_follow_a_staging_root_replaced_after_preflight() {
    let home = home_with(&release(OLD_PATCH));
    let other = home_with(&release(OLD_PATCH));
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    let root = staging_home(home.path(), Game::Poe1);
    let moved = home.path().join("moved");
    let state = with_job(
        home.path(),
        &server.base,
        |_, state| {
            if matches!(state, UpdateState::Downloading { received: 0, .. })
                && fs::rename(&root, &moved).is_ok()
            {
                link_to_fixture(&root, other.path());
            }
        },
        |job| job.stage_update(),
    );
    assert_eq!(installed_patch(other.path()), OLD_PATCH);
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    if moved.exists() {
        assert!(matches!(state, UpdateState::Failed(_)));
    } else {
        assert!(matches!(state, UpdateState::Ready { .. }));
        assert_eq!(installed_patch(&root), NEW_PATCH);
        fs::rename(&root, &moved).unwrap();
    }
}

#[test]
fn staged_update_preserves_files_at_managed_directory_paths() {
    for blocked_live in [true, false] {
        let home = tempfile::tempdir().unwrap();
        let live = live(home.path());
        let previous = live.with_extension("prev");
        let file = if blocked_live { &live } else { &previous };
        fs::write(file, b"not a pack").unwrap();
        if !blocked_live {
            copy_dir(&fixture(), &live);
        }
        copy_dir(&fixture(), &staged(home.path()));

        assert!(apply_staged(home.path(), Game::Poe1).is_err(), "{file:?}");
        assert_eq!(fs::read(file).unwrap(), b"not a pack");
        if blocked_live {
            assert!(!previous.exists());
        } else {
            assert!(DataPack::load(&live, Game::Poe1).is_ok());
        }
    }
}

#[test]
fn blocked_swap_keeps_a_verified_update_for_offline_retry() {
    let home = tempfile::tempdir().unwrap();
    let live = live(home.path());
    fs::write(&live, b"keep").unwrap();
    copy_dir(&fixture(), &staged(home.path()));

    assert!(apply_staged(home.path(), Game::Poe1).is_err());
    assert_eq!(fs::read(&live).unwrap(), b"keep");
    assert!(DataPack::load(&staged(home.path()), Game::Poe1).is_ok());

    fs::rename(&live, home.path().join("keep.txt")).unwrap();
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(true));
    assert!(DataPack::load(&live, Game::Poe1).is_ok());
    assert!(!staging_home(home.path(), Game::Poe1).exists());
}

#[test]
fn loaded_pack_preserves_an_unrelated_previous_folder() {
    for with_meta in [false, true] {
        let home = home_with(&release(OLD_PATCH));
        let previous = live(home.path()).with_extension("prev");
        fs::create_dir(&previous).unwrap();
        if with_meta {
            fs::write(previous.join("meta.json"), b"{}").unwrap();
        }
        fs::write(previous.join("keep.txt"), b"keep").unwrap();

        assert!(
            managed(home.path(), &offline_base())
                .unwrap()
                .unwrap()
                .notices
                .is_empty()
        );
        assert_eq!(
            fs::read(previous.join("keep.txt")).unwrap(),
            b"keep",
            "with_meta={with_meta}"
        );
    }
}

#[test]
fn backup_restore_and_staged_activation_leave_an_unrelated_live_folder_alone() {
    for restore in [true, false] {
        let home = tempfile::tempdir().unwrap();
        let live = live(home.path());
        fs::create_dir(&live).unwrap();
        fs::write(live.join("keep.txt"), b"keep").unwrap();
        let refused = if restore {
            copy_dir(&fixture(), &live.with_extension("prev"));
            install::restore_loadable_backup(
                home.path(),
                Game::Poe1,
                &InstallCancellation::default(),
            )
            .is_err()
        } else {
            copy_dir(&fixture(), &staged(home.path()));
            apply_staged(home.path(), Game::Poe1).is_err()
        };
        assert_eq!(fs::read(live.join("keep.txt")).unwrap(), b"keep");
        assert!(refused);
        assert_eq!(live.with_extension("prev").exists(), restore);
    }
}

#[test]
fn restoring_a_backup_preserves_a_file_at_the_live_path() {
    let home = tempfile::tempdir().unwrap();
    let live = live(home.path());
    let previous = live.with_extension("prev");
    fs::write(&live, b"not a pack").unwrap();
    copy_dir(&fixture(), &previous);

    assert_eq!(
        install::restore_loadable_backup(home.path(), Game::Poe1, &InstallCancellation::default()),
        Err(InstallError::Replace)
    );
    assert_eq!(fs::read(live).unwrap(), b"not a pack");
    assert!(DataPack::load(&previous, Game::Poe1).is_ok());
}

#[test]
fn damaged_staged_files_cannot_block_every_later_update() {
    for (file, bytes) in [
        ("game/names.json", b"\xff".as_slice()),
        ("meta.json", b"\xff"),
        ("meta.json", b"{"),
    ] {
        let home = home_with(&release(OLD_PATCH));
        stage_fixture(home.path(), NEW_PATCH);
        fs::write(staged(home.path()).join(file), bytes).unwrap();
        assert!(apply_staged(home.path(), Game::Poe1).is_err());
        assert!(!staged(home.path()).exists(), "{file} {bytes:?}");
        assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
        assert_eq!(installed_patch(home.path()), OLD_PATCH);
    }
}

#[test]
fn corrupt_text_in_a_backup_allows_the_single_repair_download() {
    let home = damaged_old_pack_with_backup();
    let backup = live(home.path()).with_extension("prev");
    fs::write(backup.join("game/gems.json"), b"\xff").unwrap();
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    assert_eq!(
        managed(home.path(), &server.base)
            .unwrap()
            .unwrap()
            .notices
            .len(),
        1
    );
    assert_eq!(server.request_count(ZIP_FILE), 1);
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
}

#[test]
fn unreadable_staged_pack_leaves_live_and_backup_in_place() {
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
    let base = offline_base();
    let home = home_with(&release(OLD_PATCH));
    let states = background(home.path(), &base);
    assert!(
        matches!(finished(&states), UpdateState::CheckFailed(reason) if !reason.contains("127.0.0.1")),
        "{states:?}"
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);

    let empty = tempfile::tempdir().unwrap();
    let error = with_job(empty.path(), &base, |_, _| {}, |job| job.first_install())
        .unwrap_err()
        .to_string();
    assert!(error.starts_with(NETWORK_ADVICE), "{error}");
    assert!(
        error.contains("‘설정 폴더 열기’로 연 폴더에 그대로 풀어 datapack 폴더"),
        "{error}"
    );
    assert!(!error.contains("%APPDATA%"));
    assert!(!error.contains(empty.path().to_string_lossy().as_ref()));
    assert!(!error.contains("127.0.0.1"), "{error}");
    assert!(!live(empty.path()).exists());
}

#[test]
fn manifest_timeout_covers_headers_and_an_incomplete_body() {
    for partial in [false, true] {
        let home = home_with(&release(OLD_PATCH));
        let (server, ready) = held_manifest(partial);
        let source = source(home.path(), &server.base);
        let (done, result) = mpsc::channel();
        let worker = thread::spawn(move || {
            let (control, cancelled) = UpdateControl::new();
            let state = PackJob::new(&source, &control, cancelled, &|_| {}).stage_update();
            let _ = done.send(state);
        });
        ready.recv_timeout(Duration::from_secs(10)).unwrap();
        let state = result.recv_timeout(download::MANIFEST_DEADLINE + Duration::from_secs(3));
        assert_eq!(server.request_count("manifest.json"), 1);
        drop(server);
        worker.join().unwrap();
        assert!(
            matches!(state, Ok(UpdateState::CheckFailed(_))),
            "{state:?}"
        );
        assert_eq!(installed_patch(home.path()), OLD_PATCH);
    }
}

#[test]
fn broken_downloads_keep_the_old_pack_and_fail_first_install() {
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
            assert_eq!(server.request_count(ZIP_FILE), 1);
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
        if server.requested(ZIP_FILE) {
            assert_eq!(server.request_count(ZIP_FILE), 2);
        }
        assert!(!live(empty.path()).exists());
    }
}

#[test]
fn local_install_failures_keep_the_pack_or_point_at_the_folder() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));

    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("private-user").join("pack.zip");
    let (_control, cancelled) = UpdateControl::new();
    let error = download::file(
        "test",
        &Expected {
            url: &format!("{}{ZIP_FILE}", server.base),
            size: new.zip.len() as u64,
            sha256: &sha256(&new.zip),
        },
        &destination,
        &cancelled,
        |_| {},
    )
    .unwrap_err();
    assert_eq!(server.request_count(ZIP_FILE), 1);
    assert_eq!(error.to_string(), "ZIP을 만들지 못했습니다");
    assert!(format!("{error:#}").contains("NotFound"), "{error:#}");
    assert!(!format!("{error:#}").contains("private-user"));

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
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(true));
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
    assert!(!staging_home(home.path(), Game::Poe1).exists());

    let parent = tempfile::tempdir().unwrap();
    let blocked = parent.path().join("Exile-GPUI");
    fs::write(&blocked, b"").unwrap();
    let error = run(&blocked, &server).unwrap_err().to_string();
    assert!(error.starts_with(LOCAL_ADVICE), "{error}");
}

#[test]
fn manifest_for_a_newer_app_keeps_the_pack_or_asks_for_an_update() {
    let mut entry = release(NEW_PATCH).entry;
    entry["format_version"] = json!(DATAPACK_FORMAT + 1);
    let server = Server::start(routes(manifest(&entry), Reply::Status(500)));

    let home = home_with(&release(OLD_PATCH));
    let states = background(home.path(), &server.base);
    assert_eq!(finished(&states), &UpdateState::NeedsNewerApp);
    assert_eq!(
        finished(&states).notice().unwrap().text,
        "새 데이터 팩을 사용하려면 앱을 업데이트하세요"
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);

    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        run(empty.path(), &server).unwrap_err().to_string(),
        "앱을 최신 버전으로 업데이트하세요"
    );
}

#[test]
fn repair_that_needs_a_newer_app_says_so() {
    let new = release(NEW_PATCH);
    let mut entry = new.entry.clone();
    entry["format_version"] = json!(DATAPACK_FORMAT + 1);
    let server = Server::start(routes(manifest(&entry), Reply::Status(500)));
    let (home, names) = home_missing_names(&new);

    let error = managed(home.path(), &server.base).unwrap_err();

    assert_eq!(error.to_string(), "앱을 최신 버전으로 업데이트하세요");
    assert_eq!(error.downcast_ref(), Some(&ManifestError::NeedsNewerApp));
    assert!(!server.requested(ZIP_FILE));
    assert!(!names.exists());
}

#[test]
fn aborted_manifest_check_skips_the_request_and_reports_cancellation() {
    let home = tempfile::tempdir().unwrap();
    let server = Server::start(routes(Reply::Status(500), Reply::Status(500)));

    let state = with_job(
        home.path(),
        &server.base,
        |control, state| {
            assert_eq!(state, UpdateState::Checking);
            control.cancel();
        },
        |job| job.stage_update(),
    );

    assert_eq!(state, UpdateState::Cancelled);
    assert_eq!(server.request_count("manifest.json"), 0);
}

fn held_manifest(partial_body: bool) -> (Server, mpsc::Receiver<()>) {
    let (waiting, ready) = mpsc::channel();
    let manifest = Reply::Stall {
        head: if partial_body { vec![b'{'] } else { vec![] },
        total: 2,
        waiting,
    };
    (Server::start(routes(manifest, Reply::Status(500))), ready)
}

#[test]
fn held_manifest_requests_end_with_cancellation_not_a_network_error() {
    for send_partial_body in [false, true] {
        let (server, ready) = held_manifest(send_partial_body);
        let base = server.base.clone();
        let (control, cancelled) = UpdateControl::new();
        let request = thread::spawn(move || {
            download::manifest(&client(), &format!("{base}manifest.json"), &cancelled)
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
        let (_worker, progress) = spawn_update(source(home.path(), &server.base));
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
    let home = home_with(&release(OLD_PATCH));
    let new = release(NEW_PATCH);
    let (waiting, ready) = mpsc::channel();
    let server = Server::start(routes(
        manifest(&new.entry),
        Reply::Stall {
            waiting,
            head: new.zip[..new.zip.len() / 2].to_vec(),
            total: new.zip.len(),
        },
    ));

    let (_worker, progress) = spawn_update(source(home.path(), &server.base));
    let mut seen = Vec::new();
    while let Ok(state) = progress.states.recv_blocking() {
        if matches!(state, UpdateState::Downloading { received: 0, .. }) {
            ready.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(progress.control.cancel());
        }
        seen.push(state);
    }

    assert_eq!(finished(&seen), &UpdateState::Cancelled);
    assert!(server.requested(ZIP_FILE));
    assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(false));
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
}

/// 첫 다운로드 알림에서 요청 전 취소를 확정한다.
fn cancel_download(control: &UpdateControl, state: UpdateState) {
    if matches!(state, UpdateState::Downloading { .. }) {
        assert!(control.cancel());
    }
}

#[test]
fn cancelling_the_download_ends_first_install_without_an_error_and_keeps_the_pack() {
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));

    let empty = tempfile::tempdir().unwrap();
    let home = home_with(&release(OLD_PATCH));
    for home in [empty.path(), home.path()] {
        let cancelled = with_job(home, &server.base, cancel_download, |job| {
            job.first_install()
        });
        assert!(cancelled.unwrap().is_none());
    }

    assert!(!server.requested(ZIP_FILE));
    assert!(!live(empty.path()).exists());
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn closing_after_commit_stops_startup_without_undoing_the_install() {
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    let home = tempfile::tempdir().unwrap();
    let source = source(home.path(), &server.base);
    let (control, cancelled) = UpdateControl::new();
    let job = PackJob::new(&source, &control, cancelled, &|_| {});
    assert!(job.first_install().unwrap().is_some());
    assert!(!control.cancel(), "이미 교체한 팩은 취소할 수 없다");
    assert!(
        job.stop_requested(),
        "창을 닫았는데 다음 작업을 시작할 수 있다"
    );
    assert!(!job.control.cancel.is_cancelled());
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
}

#[test]
fn cancelling_in_the_install_phase_leaves_the_folder_empty() {
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));
    let home = tempfile::tempdir().unwrap();

    let cancelled = with_job(
        home.path(),
        &server.base,
        |control, state| {
            if state == UpdateState::Installing {
                assert!(control.cancel());
            }
        },
        |job| job.first_install(),
    );

    assert!(cancelled.unwrap().is_none());
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

fn managed(home: &Path, base: &str) -> Result<Option<crate::pack_loader::PreparedPack>> {
    with_job(
        home,
        base,
        |_, _| {},
        |job| job.load_managed(super::apply_staged(home, Game::Poe1), |_| true),
    )
}

fn offline_base() -> String {
    // 방금 놓은 임시 포트는 나란히 도는 다른 시험의 서버가 받을 수 있다. 1번은 임시 포트로 나오지 않는다.
    "http://127.0.0.1:1/".into()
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

#[test]
fn damaged_pack_with_a_current_meta_is_reinstalled_once_at_startup() {
    let new = release(NEW_PATCH);
    let (home, names) = home_missing_names(&new);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip.clone())));
    assert!(!server.requested(ZIP_FILE));

    let result = managed(home.path(), &server.base).unwrap().unwrap();
    assert!(!result.check_for_update);
    let pack = result.pack;
    let notices = result.notices;
    assert_eq!(server.request_count(ZIP_FILE), 1);
    assert_eq!(server.request_count("manifest.json"), 1);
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
fn retry_explains_the_backup_conflict_without_downloading() {
    let home = tempfile::tempdir().unwrap();
    let current = live(home.path());
    copy_dir(&fixture(), &current);
    let names = current.join("game/names.json");
    fs::remove_file(&names).unwrap();
    let meta = current.join("meta.json");
    let original = fs::read(&meta).unwrap();
    let residue = current.with_extension("prev").join("tree");
    fs::create_dir_all(&residue).unwrap();
    let keep = residue.join("keep.txt");
    fs::write(&keep, b"keep").unwrap();
    let server = Server::start(HashMap::new());

    for _ in 0..2 {
        let error = managed(home.path(), &server.base).unwrap_err();
        let text = &error.downcast_ref::<PublicStartupError>().unwrap().0;
        assert!(text.contains("datapack 폴더"), "{text}");
        assert!(text.contains("datapack.prev"), "{text}");
        assert!(text.contains("프로그램을 닫"), "{text}");
        assert!(text.contains("이름을 바꾼 뒤"), "{text}");
        assert!(!text.contains("받습니다"), "{text}");
        assert_eq!(server.request_count("manifest.json"), 0);
        assert_eq!(fs::read(&keep).unwrap(), b"keep");
        assert_eq!(fs::read(&meta).unwrap(), original);
        assert!(!names.exists());
    }

    fs::write(
        current.with_extension("prev").join("meta.json"),
        r#"{"format_version":9999}"#,
    )
    .unwrap();
    let error = managed(home.path(), &server.base).unwrap_err();
    let text = &error.downcast_ref::<PublicStartupError>().unwrap().0;
    assert!(text.contains("최신 앱"), "{text}");
    assert_eq!(error.downcast_ref(), Some(&ManifestError::NeedsNewerApp));
    assert!(!server.requested("manifest.json"));
}

#[test]
fn offline_repair_keeps_the_error_and_cancelled_repair_ends_startup_quietly() {
    let new = release(NEW_PATCH);
    let (home, names) = home_missing_names(&new);
    let offline = offline_base();
    let error = managed(home.path(), &offline).unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("names.json"), "{text}");
    assert!(!text.contains("127.0.0.1"), "{text}");

    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    let outcome = with_job(home.path(), &server.base, cancel_download, |job| {
        job.load_managed(|_| Ok(false), |_| true)
    });
    assert!(outcome.unwrap().is_none());
    assert!(!server.requested(ZIP_FILE));

    assert!(!names.exists());
    assert!(live(home.path()).join("meta.json").is_file());
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn loadable_backup_replaces_a_damaged_pack_without_the_network() {
    let (home, _) = home_missing_names(&release(NEW_PATCH));
    let previous = live(home.path()).with_extension("prev");
    copy_dir(&fixture(), &previous);
    let offline = offline_base();

    assert_eq!(
        user_pack(home.path(), Game::Poe1, &InstallCancellation::default()).unwrap(),
        UserPack::Present
    );
    assert!(previous.is_dir());

    let outcome = managed(home.path(), &offline).unwrap().unwrap();
    assert!(outcome.check_for_update);
    assert_eq!(
        outcome.notices[0].text,
        "손상된 데이터 팩 대신 이전 데이터 팩을 복원했습니다"
    );
    assert_eq!(outcome.notices[0].level, NoticeLevel::Success);
    assert!(DataPack::load(&live(home.path()), Game::Poe1).is_ok());
    assert!(!previous.exists());
    let leftovers = fs::read_dir(home.path()).unwrap().count();
    assert_eq!(leftovers, 1, "손상된 팩 임시 폴더가 남았습니다");

    let (home, names) = home_missing_names(&release(NEW_PATCH));
    let previous = live(home.path()).with_extension("prev");
    fs::create_dir(&previous).unwrap();
    assert!(managed(home.path(), &offline).is_err());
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

        let pack = managed(home.path(), &server.base).unwrap().unwrap().pack;
        assert_eq!(pack.meta.patch, OLD_PATCH);
        assert_eq!(server.request_count(ZIP_FILE), 1);
        assert!(!previous.exists());
    }
}

#[test]
fn live_folder_without_meta_uses_the_backup_offline() {
    let home = damaged_old_pack_with_backup();
    fs::remove_file(live(home.path()).join("meta.json")).unwrap();

    assert_eq!(
        user_pack(home.path(), Game::Poe1, &InstallCancellation::default()).unwrap(),
        UserPack::Restored
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert!(!live(home.path()).with_extension("prev").exists());
}

#[test]
fn locked_backup_blocks_displacement_until_the_directory_can_be_renamed() {
    use std::os::windows::fs::OpenOptionsExt as _;

    for file in ["meta.json", "game/names.json"] {
        let home = home_with(&release(OLD_PATCH));
        let current = live(home.path());
        let previous = current.with_extension("prev");
        copy_dir(&current, &previous);
        fs::write(current.join("marker"), b"working").unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(4) // FILE_SHARE_DELETE
            .open(previous.join(file))
            .unwrap();
        stage_fixture(home.path(), NEW_PATCH);
        // Windows는 하위 파일을 열어 둔 동안 상위 폴더 이름 변경을 거부한다.
        assert!(apply_staged(home.path(), Game::Poe1).is_err(), "{file}");
        assert_eq!(installed_patch(home.path()), OLD_PATCH);
        assert_eq!(fs::read(current.join("marker")).unwrap(), b"working");
        assert!(staged(home.path()).join("meta.json").is_file());
        drop(lock);
        fs::write(previous.join(file), [0xff]).unwrap();
        assert_eq!(apply_staged(home.path(), Game::Poe1), Ok(true), "{file}");
        assert_eq!(fs::read(previous.join("marker")).unwrap(), b"working");
        assert_eq!(installed_patch(home.path()), NEW_PATCH);
    }
}

#[test]
fn unreadable_backup_is_kept_until_it_can_be_restored() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let home = damaged_old_pack_with_backup();
    let previous = live(home.path()).with_extension("prev");
    let offline = offline_base();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(previous.join("meta.json"))
        .unwrap();
    assert_eq!(
        install::restore_loadable_backup(home.path(), Game::Poe1, &InstallCancellation::default()),
        Err(InstallError::Replace)
    );
    assert!(managed(home.path(), &offline).is_err());
    drop(lock);
    assert!(previous.join("game/names.json").is_file());

    assert_eq!(
        managed(home.path(), &offline)
            .unwrap()
            .unwrap()
            .notices
            .len(),
        1
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
}

#[test]
fn repair_respects_and_consumes_the_startup_download_budget() {
    let new = release(NEW_PATCH);
    let (home, _) = home_missing_names(&new);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    stage_fixture(home.path(), NEW_PATCH);
    let stage = apply_staged(home.path(), Game::Poe1);
    assert_eq!(stage, Ok(true));
    fs::remove_file(live(home.path()).join("game/names.json")).unwrap();
    let spent = with_job(
        home.path(),
        &server.base,
        |_, _| {},
        |job| job.load_managed(|_| stage, |_| true),
    );
    assert!(spent.is_err());
    assert!(!server.requested("manifest.json"));

    let result = managed(home.path(), &server.base).unwrap().unwrap();
    assert!(!result.check_for_update);
    assert_eq!(result.notices.len(), 1);
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
    assert_eq!(server.request_count(ZIP_FILE), 1);
}

#[test]
fn accepted_cancel_preserves_staged_and_backup_packs() {
    for activate in [true, false] {
        let home = home_with(&release(OLD_PATCH));
        let current = live(home.path());
        let previous = current.with_extension("prev");
        if activate {
            stage_fixture(home.path(), NEW_PATCH);
        } else {
            fs::rename(&current, &previous).unwrap();
        }
        let source = source(home.path(), &offline_base());
        let (control, cancelled) = UpdateControl::new();
        let job = PackJob::new(&source, &control, cancelled, &|_| {
            panic!("unexpected download")
        });
        assert!(control.cancel());
        let result = job.load_managed(super::apply_staged(home.path(), Game::Poe1), |_| true);
        if activate {
            assert_eq!(installed_patch(home.path()), OLD_PATCH);
            assert!(staged(home.path()).join("meta.json").exists());
        } else {
            assert!(!current.exists());
            assert!(previous.join("meta.json").exists());
        }
        assert!(result.unwrap().is_none());
    }
}

#[test]
fn missing_staged_metadata_before_reload_reports_only_the_restore() {
    let home = home_with(&release(OLD_PATCH));
    stage_fixture(home.path(), NEW_PATCH);
    let stage = apply_staged(home.path(), Game::Poe1);
    assert_eq!(stage, Ok(true));
    fs::remove_file(live(home.path()).join("meta.json")).unwrap();
    let result = with_job(
        home.path(),
        &offline_base(),
        |_, _| panic!("unexpected download"),
        |job| job.load_managed(|_| stage, |_| true),
    )
    .unwrap()
    .unwrap();
    assert_eq!(result.pack.meta.patch, OLD_PATCH);
    assert_eq!(result.notices.len(), 1);
    assert!(
        result.notices[0].text.contains("복원"),
        "{}",
        result.notices[0].text
    );
}

#[test]
fn applied_stage_damaged_before_reload_restores_backup_without_success_notice() {
    let home = home_with(&release(OLD_PATCH));
    stage_fixture(home.path(), NEW_PATCH);
    let stage = apply_staged(home.path(), Game::Poe1);
    assert_eq!(stage, Ok(true));
    fs::remove_file(live(home.path()).join("game/names.json")).unwrap();
    let server = Server::start(routes(Reply::Status(500), Reply::Status(500)));
    let result = with_job(
        home.path(),
        &server.base,
        |_, _| {},
        |job| job.load_managed(|_| stage, |_| true),
    )
    .unwrap()
    .unwrap();
    assert!(!result.check_for_update);
    assert_eq!(result.notices.len(), 1);
    assert!(result.notices[0].text.contains("복원"));
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
    assert!(!server.requested("manifest.json"));
}

#[test]
fn rejected_stage_still_allows_a_single_live_repair() {
    let new = release(NEW_PATCH);
    let (home, _) = home_missing_names(&new);
    stage_fixture(home.path(), NEW_PATCH);
    fs::write(staged(home.path()).join("meta.json"), b"{").unwrap();
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    let result = managed(home.path(), &server.base).unwrap().unwrap();
    assert!(!result.check_for_update);
    assert_eq!(result.notices.len(), 2);
    assert!(result.notices[0].text.contains("적용하지 못했습니다"));
    assert!(result.notices[1].text.contains("다시 설치"));
    assert_eq!(installed_patch(home.path()), NEW_PATCH);
    assert_eq!(server.request_count(ZIP_FILE), 1);
}

#[test]
fn backup_alone_is_restored_before_the_update_check() {
    let home = tempfile::tempdir().unwrap();
    let previous = live(home.path()).with_extension("prev");
    copy_dir(&fixture(), &previous);

    assert_eq!(
        user_pack(home.path(), Game::Poe1, &InstallCancellation::default()).unwrap(),
        UserPack::Restored
    );
    assert!(!previous.exists());
    assert!(DataPack::load(&live(home.path()), Game::Poe1).is_ok());

    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        user_pack(empty.path(), Game::Poe1, &InstallCancellation::default()).unwrap(),
        UserPack::Missing
    );
}

#[test]
fn loaded_managed_pack_drops_a_leftover_backup() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let home = tempfile::tempdir().unwrap();
    let live = home.path().join(datapack_dir_name(Game::Poe1));
    let previous = live.with_extension("prev");
    copy_dir(&fixture, &live);
    copy_dir(&fixture, &previous);
    let result = managed(home.path(), &offline_base()).unwrap().unwrap();
    assert!(result.notices.is_empty());
    assert!(!previous.exists());
}

#[cfg(windows)]
fn block_directory_listing(path: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt as _;

    // 이동은 허용하되 재귀 삭제에 필요한 폴더 목록 읽기는 막는다.
    fs::OpenOptions::new()
        .read(true)
        .share_mode(4) // FILE_SHARE_DELETE
        .custom_flags(0x0200_0000) // FILE_FLAG_BACKUP_SEMANTICS
        .open(path)
        .unwrap()
}

#[cfg(windows)]
#[test]
fn interrupted_staged_cleanup_allows_the_next_update() {
    let new = release(NEW_PATCH);
    let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
    for backup in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        copy_dir(&fixture(), &live(home));
        stage_fixture(home, "3.29.3.3");
        let mut obsolete = staged(home);
        if backup {
            obsolete.set_extension("prev");
            fs::rename(staged(home), &obsolete).unwrap();
        }
        let pending = StagedPack::open(home, Game::Poe1).unwrap().unwrap();
        assert!(!pending.activate(&InstallCancellation::default()).unwrap());
        let lock = block_directory_listing(&obsolete);
        assert!(pending.cleanup().is_err());
        drop(lock);
        assert!(!obsolete.exists());

        let startup = managed(home, &server.base).unwrap().unwrap();
        assert!(startup.check_for_update);
        let states = background(home, &server.base);
        assert!(matches!(finished(&states), UpdateState::Ready { .. }));
    }
}

#[cfg(windows)]
#[test]
fn interrupted_backup_cleanup_allows_staging_and_repair() {
    for damaged in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let current = live(home);
        copy_dir(&fixture(), &current);
        let previous = current.with_extension("prev");
        fs::create_dir_all(previous.join("tree")).unwrap();
        fs::copy(current.join("meta.json"), previous.join("meta.json")).unwrap();

        let lock = block_directory_listing(&previous);
        assert_eq!(
            install::discard_backup(home, Game::Poe1),
            Err(InstallError::Replace)
        );
        drop(lock);

        // 정리하던 위치에서 메타데이터까지 지우고 tree만 남긴 채 중단한다.
        let meta = fs::read_dir(home)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|dir| dir != &current)
            .flat_map(|dir| [dir.join("meta.json"), dir.join("backup/meta.json")])
            .find(|file| file.is_file())
            .unwrap();
        fs::remove_file(meta).unwrap();

        let new = release(NEW_PATCH);
        let server = Server::start(routes(manifest(&new.entry), Reply::Body(new.zip)));
        if damaged {
            fs::remove_file(current.join("game/names.json")).unwrap();
            let result = managed(home, &server.base).unwrap().unwrap();
            assert_eq!(result.pack.meta.patch, NEW_PATCH);
        } else {
            let states = background(home, &server.base);
            assert!(matches!(finished(&states), UpdateState::Ready { .. }));
        }
        assert_eq!(server.request_count(ZIP_FILE), 1);
    }
}

#[cfg(windows)]
#[test]
fn failed_backup_move_keeps_the_pack_available_for_offline_recovery() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let home = tempfile::tempdir().unwrap();
    let current = live(home.path());
    let previous = current.with_extension("prev");
    copy_dir(&fixture(), &current);
    copy_dir(&current, &previous);
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(3) // FILE_SHARE_READ | FILE_SHARE_WRITE
        .custom_flags(0x0200_0000) // FILE_FLAG_BACKUP_SEMANTICS
        .open(&previous)
        .unwrap();
    assert_eq!(
        install::discard_backup(home.path(), Game::Poe1),
        Err(InstallError::Replace)
    );
    drop(lock);

    fs::remove_file(current.join("game/names.json")).unwrap();
    assert!(
        install::restore_loadable_backup(home.path(), Game::Poe1, &InstallCancellation::default())
            .unwrap()
    );
    assert_eq!(installed_patch(home.path()), OLD_PATCH);
}

#[cfg(windows)]
#[test]
fn closing_during_a_locked_pack_retry_keeps_the_backup_even_if_the_lock_clears() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let home = tempfile::tempdir().unwrap();
    let current = live(home.path());
    let previous = current.with_extension("prev");
    copy_dir(&fixture(), &current);
    copy_dir(&fixture(), &previous);
    let mut lock = Some(
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(current.join("game/names.json"))
            .unwrap(),
    );
    let source = source(home.path(), &offline_base());
    let (control, cancelled) = UpdateControl::new();
    let job = PackJob::new(&source, &control, cancelled, &|_| unreachable!());
    let ready = job
        .load_managed(
            |_| Ok(false),
            |delay| {
                assert!(control.cancel());
                drop(lock.take());
                job.wait_for_retry(delay)
            },
        )
        .unwrap();

    assert!(ready.is_none());
    DataPack::load(&current, Game::Poe1).unwrap();
    DataPack::load(&previous, Game::Poe1).unwrap();
}

#[cfg(windows)]
#[test]
fn locked_managed_pack_is_reported_as_blocked_and_never_repaired() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let home = tempfile::tempdir().unwrap();
    let live = home.path().join(datapack_dir_name(Game::Poe1));
    let previous = live.with_extension("prev");
    copy_dir(&fixture, &live);
    copy_dir(&fixture, &previous);
    let names = live.join("game/names.json");
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&names)
        .unwrap();
    let server = Server::start(routes(Reply::Status(500), Reply::Status(500)));
    let error = managed(home.path(), &server.base).unwrap_err();
    let text = format!("{error:#}");
    assert!(!server.requested("manifest.json"));
    assert!(text.contains("백신이나 다른 프로그램"), "{text}");
    assert!(previous.is_dir());

    let mut lock = Some(lock);
    let mut waits = 0;
    crate::pack_loader::load_when_unblocked(&live, Game::Poe1, |_| {
        waits += 1;
        drop(lock.take());
        true
    })
    .unwrap()
    .unwrap();
    assert_eq!(waits, 1);

    fs::write(&names, [0xff]).unwrap();
    let result = managed(home.path(), &server.base).unwrap().unwrap();
    assert_eq!(result.notices.len(), 1);
    assert!(result.check_for_update);
    assert!(!previous.exists());
    assert!(!server.requested("manifest.json"));
}

#[cfg(any(windows, unix))]
#[test]
fn inaccessible_guide_metadata_never_triggers_managed_repair() {
    use exile_core::datapack::LoadError;

    let home = tempfile::tempdir().unwrap();
    let current = live(home.path());
    let previous = current.with_extension("prev");
    copy_dir(&fixture(), &current);

    // 일반 잠금은 폴더 정보 조회를 허용할 수 있어 순환 링크로 조회 실패를 유도한다.
    let guide = current.join("guide");
    let link = home.path().join("link");
    #[cfg(windows)]
    link_to_fixture(&link, &guide);
    #[cfg(unix)]
    std::os::unix::fs::symlink("guide", &link).unwrap();
    fs::rename(&guide, home.path().join("original")).unwrap();
    fs::rename(link, &guide).unwrap();
    let kind = fs::metadata(&guide).unwrap_err().kind();
    assert_ne!(kind, ErrorKind::NotFound);
    let error = DataPack::load(&current, Game::Poe1).unwrap_err();
    assert!(error.read_blocked());
    assert!(matches!(
        error,
        LoadError::Io { file, kind: actual, .. } if file == guide && actual == kind
    ));

    let server = Server::start(routes(Reply::Status(500), Reply::Status(500)));
    for backup in [false, true] {
        if backup {
            copy_dir(&fixture(), &previous);
        }
        let mut waits = 0;
        let error = with_job(
            home.path(),
            &server.base,
            |_, _| {},
            |job| {
                job.load_managed(
                    |_| Ok(false),
                    |_| {
                        waits += 1;
                        true
                    },
                )
            },
        )
        .unwrap_err();
        assert_eq!(waits, 3);
        let text = format!("{error:#}");
        assert!(text.contains("guide"), "{text}");
        assert!(text.contains("백신이나 다른 프로그램"), "{text}");
        assert!(!server.requested("manifest.json"));
        assert_eq!(fs::metadata(&guide).unwrap_err().kind(), kind);
        assert_eq!(previous.try_exists().unwrap(), backup);
        if backup {
            DataPack::load(&previous, Game::Poe1).unwrap();
        }
    }
}

#[test]
fn only_a_damaged_managed_pack_is_repaired_once() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("private-home");
    let live = home.join(datapack_dir_name(Game::Poe1));
    copy_dir(&fixture, &live);
    let names = live.join("game/names.json");
    fs::remove_file(&names).unwrap();
    copy_dir(&fixture, &live.with_extension("prev"));
    let server = Server::start(routes(Reply::Status(500), Reply::Status(500)));
    let result = managed(&home, &server.base).unwrap().unwrap();
    assert_eq!(result.pack_source, "사용자 폴더");
    assert_eq!(result.notices.len(), 1);
    assert!(!server.requested("manifest.json"));
    fs::remove_file(&names).unwrap();
    let error = managed(&home, &server.base).unwrap_err();
    let text = format!("{error:#}");
    assert_eq!(server.request_count("manifest.json"), 1);
    assert!(text.contains("names.json"), "{text}");
    assert!(!text.contains("private-"), "{text}");

    let cancelled = with_job(
        &home,
        &server.base,
        |control, _| {
            control.cancel();
        },
        |job| job.load_managed(|_| Ok(false), |_| true),
    )
    .unwrap();
    assert!(cancelled.is_none());
    assert_eq!(result.notices.len(), 1);
    let requests = server.request_count("manifest.json");

    fs::write(
        live.join("meta.json"),
        format!(r#"{{"format_version":{}}}"#, DATAPACK_FORMAT + 1),
    )
    .unwrap();
    let error = managed(&home, &server.base).unwrap_err();
    assert_eq!(server.request_count("manifest.json"), requests);
    assert!(format!("{error:#}").contains("앱을 최신 버전으로 업데이트하세요"));
}
