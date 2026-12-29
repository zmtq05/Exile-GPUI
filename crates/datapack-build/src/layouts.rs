use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, bail, ensure};
use exile_core::game::Game;
use exile_core::http_identity::user_agent;
use exile_core::layouts::parse_file_name;

use crate::staging;

const RAW_BASE: &str = "https://raw.githubusercontent.com/Lailloken/Exile-UI/refs/heads";
const WORKERS: usize = 4;
const ATTEMPTS: u32 = 3;
const MAX_JSON_BYTES: u64 = 1 << 20;
const MAX_IMAGE_BYTES: u64 = 8 << 20;
pub(crate) const EXPLANATION: &str = "explanation.jpg";
pub(crate) const VERSION_FILE: &str = "version.json";
pub(crate) const LIST_FILE: &str = "file-list.json";
pub(crate) const ZONES: &str = "zones";

struct Source {
    branch: &'static str,
    folder: &'static str,
    version: &'static str,
    list: &'static str,
}

fn source(game: Game) -> Source {
    match game {
        Game::Poe1 => Source {
            branch: "layouts",
            folder: "zones",
            version: "version.json",
            list: "file-list.json",
        },
        Game::Poe2 => Source {
            branch: "layouts_2",
            folder: "zones 2",
            version: "version 2.json",
            list: "file-list 2.json",
        },
    }
}

pub fn cache_dir(build_dir: &Path) -> PathBuf {
    build_dir.join(exile_core::layouts::DIR)
}

pub(crate) fn lock_and_recover_cache(build_dir: &Path) -> anyhow::Result<staging::LockedCache> {
    staging::LockedCache::open(
        cache_dir(build_dir),
        &build_dir.join(".layouts-lock"),
        "지역 배치 그림",
        |path| Ok(path.try_exists()?),
    )
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub version: u64,
    pub total: usize,
    pub downloaded: usize,
}

/// 배치 그림을 받지 못했다(연결 실패·HTTP 오류 상태). 받은 자료의 검증 실패와 구분하는 오류 문맥이다.
#[derive(Debug)]
struct Unavailable(String);

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}을 받지 못했습니다", self.0)
    }
}

#[derive(Debug)]
pub enum Outcome {
    Synced(Report),
    /// 상류에 접속하지 못해 공개 팩의 그림을 다시 썼다.
    Reused {
        total: usize,
        cause: anyhow::Error,
    },
}

/// `published`는 공개 팩을 푼 폴더다. 상류에 접속하지 못할 때만 거기 있는 그림을 다시 쓴다.
pub fn run(build_dir: &Path, game: Game, published: Option<&Path>) -> anyhow::Result<Outcome> {
    run_or_reuse(RAW_BASE, game, build_dir, published)
}

fn run_or_reuse(
    base: &str,
    game: Game,
    build_dir: &Path,
    published: Option<&Path>,
) -> anyhow::Result<Outcome> {
    match (run_with(base, &source(game), build_dir), published) {
        (Ok(report), _) => Ok(Outcome::Synced(report)),
        (Err(cause), Some(published)) if cause.is::<Unavailable>() => Ok(Outcome::Reused {
            total: reuse(build_dir, game, published).with_context(|| format!("{cause:#}"))?,
            cause,
        }),
        (Err(error), _) => Err(error),
    }
}

/// 공개 팩에는 버전 파일이 없으므로 캐시에도 남기지 않는다. 그래서 다음에 접속하면 전부 새로 받는다.
fn reuse(build_dir: &Path, game: Game, published: &Path) -> anyhow::Result<usize> {
    let meta = published.join("meta.json");
    let bytes = fs::read(&meta).with_context(|| format!("{} 읽기 실패", meta.display()))?;
    let meta: exile_core::datapack::Meta =
        serde_json::from_slice(&bytes).with_context(|| format!("{} 해석 실패", meta.display()))?;
    ensure!(
        meta.game == game,
        "공개 팩이 다른 게임({})의 팩입니다: {}",
        meta.game.token(),
        published.display()
    );
    let pictures = published.join(exile_core::layouts::DIR);
    lock_and_recover_cache(build_dir)?.refresh(|temporary| {
        let zones = temporary.join(ZONES);
        fs::create_dir(&zones)?;
        let mut list = std::collections::BTreeMap::new();
        for entry in fs::read_dir(&pictures).with_context(|| {
            format!("공개 팩의 지역 배치 그림 읽기 실패: {}", pictures.display())
        })? {
            let path = entry?.path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .with_context(|| {
                    format!("지역 배치 그림 이름이 UTF-8이 아닙니다: {}", path.display())
                })?;
            staging::check_file(&path)?;
            let bytes = fs::read(&path).with_context(|| format!("{} 읽기 실패", path.display()))?;
            ensure!(
                decodes_as_jpeg(&bytes),
                "공개 팩의 그림을 JPEG로 읽을 수 없습니다: {}",
                path.display()
            );
            fs::write(zones.join(name), &bytes)
                .with_context(|| format!("지역 배치 그림 쓰기 실패: {name}"))?;
            list.insert(name.to_owned(), 1);
        }
        let list = serde_json::to_vec(&list)?;
        let names = read_list(&list)?;
        fs::write(temporary.join(LIST_FILE), &list)?;
        Ok(names.len())
    })
}

fn agent() -> anyhow::Result<ureq::Agent> {
    Ok(ureq::Agent::config_builder()
        .user_agent(user_agent(env!("CARGO_PKG_VERSION"))?)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into())
}

fn url(base: &str, source: &Source, file: &str) -> String {
    format!("{base}/{}/{}", source.branch, file.replace(' ', "%20"))
}

fn fetch(agent: &ureq::Agent, url: &str, limit: u64) -> anyhow::Result<Vec<u8>> {
    let mut response = agent.get(url).call()?;
    Ok(response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()?)
}

fn fetch_retrying(agent: &ureq::Agent, url: &str, limit: u64) -> anyhow::Result<Vec<u8>> {
    let mut last = None;
    for attempt in 1..=ATTEMPTS {
        match fetch(agent, url, limit) {
            Ok(bytes) => return Ok(bytes),
            // 너무 큰 응답은 접속 실패가 아니라 잘못된 자료다.
            Err(error)
                if matches!(error.downcast_ref(), Some(ureq::Error::BodyExceedsLimit(_))) =>
            {
                return Err(error.context(format!("응답이 너무 큽니다: {url}")));
            }
            Err(error) => {
                last = Some(error);
                if attempt < ATTEMPTS {
                    std::thread::sleep(Duration::from_millis(500 * u64::from(attempt)));
                }
            }
        }
    }
    Err(last.expect("시도는 한 번 이상")).with_context(|| Unavailable(url.to_owned()))
}

#[derive(serde::Deserialize)]
struct Version {
    version: u64,
}

fn parse_version(bytes: &[u8]) -> anyhow::Result<u64> {
    Ok(serde_json::from_slice::<Version>(bytes)
        .context("version 파일을 읽을 수 없습니다")?
        .version)
}

pub(crate) fn read_list(bytes: &[u8]) -> anyhow::Result<Vec<String>> {
    let list: std::collections::BTreeMap<String, serde_json::Value> =
        serde_json::from_slice(bytes).context("file-list를 읽을 수 없습니다")?;
    ensure!(!list.is_empty(), "file-list가 비었습니다");
    for name in list.keys() {
        ensure!(
            name == EXPLANATION || parse_file_name(name).is_some(),
            "file-list의 알 수 없는 파일 이름: {name}"
        );
    }
    Ok(list.into_keys().collect())
}

fn decodes_as_jpeg(bytes: &[u8]) -> bool {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).is_ok()
}

/// 여러 요청이 함께 실패하면 접속 실패보다 잘못된 자료를 남긴다. 접속 실패만 공개 팩으로 넘어간다.
fn keep_failure(kept: &mut Option<anyhow::Error>, error: anyhow::Error) {
    if kept.as_ref().is_none_or(|kept| kept.is::<Unavailable>()) {
        *kept = Some(error);
    }
}

fn sync_pictures(
    agent: &ureq::Agent,
    base: &str,
    source: &Source,
    zones: &Path,
    cached_zones: Option<&Path>,
    names: &[String],
) -> anyhow::Result<usize> {
    let next = AtomicUsize::new(0);
    let downloaded = AtomicUsize::new(0);
    let failure: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..WORKERS.min(names.len()) {
            scope.spawn(|| {
                loop {
                    if failure.lock().expect("실패 기록").is_some() {
                        break;
                    }
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(name) = names.get(index) else {
                        break;
                    };
                    let result = (|| {
                        let cached = cached_zones
                            .and_then(|dir| fs::read(dir.join(name)).ok())
                            .filter(|bytes| decodes_as_jpeg(bytes));
                        let bytes = match cached {
                            Some(bytes) => bytes,
                            None => {
                                let address =
                                    url(base, source, &format!("{}/{name}", source.folder));
                                let bytes = fetch_retrying(agent, &address, MAX_IMAGE_BYTES)?;
                                ensure!(
                                    decodes_as_jpeg(&bytes),
                                    "JPEG로 읽을 수 없는 응답: {address}"
                                );
                                downloaded.fetch_add(1, Ordering::Relaxed);
                                bytes
                            }
                        };
                        let target = zones.join(name);
                        fs::File::create_new(&target)
                            .and_then(|mut file| file.write_all(&bytes))
                            .with_context(|| {
                                format!("지역 배치 그림 쓰기 실패: {}", target.display())
                            })?;
                        Ok(())
                    })();
                    if let Err(error) = result {
                        keep_failure(&mut failure.lock().expect("실패 기록"), error);
                        break;
                    }
                    if (index + 1).is_multiple_of(100) {
                        println!("지역 배치 그림 {}/{}장 확인", index + 1, names.len());
                    }
                }
            });
        }
    });
    match failure.into_inner().expect("실패 기록") {
        Some(error) => Err(error),
        None => Ok(downloaded.into_inner()),
    }
}

fn run_with(base: &str, source: &Source, build_dir: &Path) -> anyhow::Result<Report> {
    let agent = agent()?;
    let locked = lock_and_recover_cache(build_dir)?;
    let cache = locked.path();
    let version_url = url(base, source, source.version);
    let version_bytes = fetch_retrying(&agent, &version_url, MAX_JSON_BYTES)?;
    let version = parse_version(&version_bytes)?;
    let list_bytes = fetch_retrying(&agent, &url(base, source, source.list), MAX_JSON_BYTES)?;
    let names = read_list(&list_bytes)?;

    let cached = fs::read(cache.join(VERSION_FILE))
        .ok()
        .and_then(|bytes| parse_version(&bytes).ok());
    let cached_zones = cache.join(ZONES);
    locked.refresh(|temporary| {
        let zones = temporary.join(ZONES);
        fs::create_dir(&zones)?;
        let downloaded = sync_pictures(
            &agent,
            base,
            source,
            &zones,
            (cached == Some(version)).then_some(cached_zones.as_path()),
            &names,
        )?;
        let latest = parse_version(&fetch_retrying(&agent, &version_url, MAX_JSON_BYTES)?)?;
        ensure!(
            latest == version,
            "지역 배치 그림을 받는 동안 버전이 바뀌었습니다 ({version} → {latest})"
        );
        fs::write(temporary.join(VERSION_FILE), &version_bytes)?;
        fs::write(temporary.join(LIST_FILE), &list_bytes)?;

        Ok(Report {
            version,
            total: names.len(),
            downloaded,
        })
    })
}

pub(crate) fn read_cache(cache: &Path) -> anyhow::Result<Option<(Vec<String>, PathBuf)>> {
    let list = match fs::read(cache.join(LIST_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if !cache.try_exists()? {
                return Ok(None);
            }
            return Err(error).context(
                "지역 배치 그림 캐시가 불완전합니다. `datapack-build layouts`를 다시 실행하세요",
            );
        }
        Err(error) => return Err(error).context("지역 배치 그림 목록을 읽지 못했습니다"),
    };
    let names = read_list(&list)?;
    let zones = cache.join(ZONES);
    for name in &names {
        if !zones.join(name).is_file() {
            bail!(
                "지역 배치 그림 캐시가 불완전합니다: {}. `datapack-build layouts`를 다시 실행하세요",
                zones.join(name).display()
            );
        }
    }
    Ok(Some((names, zones)))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Instant;

    use super::*;

    fn jpeg() -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .encode(&[200; 12], 2, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        bytes
    }

    struct Request {
        path: String,
        received: Instant,
    }

    struct TestServer {
        base: String,
        seen: Arc<Mutex<Vec<Request>>>,
        addr: SocketAddr,
        stop: Arc<AtomicBool>,
        worker: Option<thread::JoinHandle<()>>,
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            let _ = TcpStream::connect(self.addr);
            if let Some(worker) = self.worker.take()
                && let Err(error) = worker.join()
                && !thread::panicking()
            {
                std::panic::resume_unwind(error);
            }
        }
    }

    fn serve(files: BTreeMap<String, Vec<u8>>) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            thread::scope(|scope| {
                for stream in listener.incoming() {
                    if stopping.load(Ordering::Acquire) {
                        break;
                    }
                    let stream = stream.unwrap();
                    let (files, log) = (&files, &log);
                    scope.spawn(move || respond(stream, files, log));
                }
            });
        });
        TestServer {
            base: format!("http://{addr}"),
            seen,
            addr,
            stop,
            worker: Some(worker),
        }
    }

    fn respond(
        mut stream: TcpStream,
        files: &BTreeMap<String, Vec<u8>>,
        log: &Mutex<Vec<Request>>,
    ) {
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut request = String::new();
        if !matches!(BufReader::new(&stream).read_line(&mut request), Ok(n) if n > 0) {
            return;
        }
        let path = request.split(' ').nth(1).unwrap_or_default();
        let mut seen = log.lock().unwrap();
        let body = files
            .get("initial-version")
            .filter(|_| seen.is_empty() && path == "/layouts/version.json")
            .or_else(|| files.get(path));
        seen.push(Request {
            path: path.to_owned(),
            received: Instant::now(),
        });
        drop(seen);

        let (status, body) = match body {
            Some(body) => ("200 OK", body.as_slice()),
            None => ("404 Not Found", &b"missing"[..]),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(body);
    }

    fn branch(version: u64, names: &[&str], image: &[u8]) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::new();
        files.insert(
            "/layouts/version.json".to_owned(),
            format!("{{\"version\": {version}}}").into_bytes(),
        );
        let list: BTreeMap<_, _> = names.iter().map(|name| (*name, 1)).collect();
        files.insert(
            "/layouts/file-list.json".to_owned(),
            serde_json::to_vec(&list).unwrap(),
        );
        for name in names {
            files.insert(
                format!("/layouts/zones/{}", name.replace(' ', "%20")),
                image.to_vec(),
            );
        }
        files
    }

    fn updated_branch(names: &[&str]) -> BTreeMap<String, Vec<u8>> {
        let mut updated = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut updated)
            .encode(&[90; 12], 2, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        branch(2, names, &updated)
    }

    const NAMES: [&str; 3] = ["1_1_2 1.jpg", "1_1_2 x.jpg", "explanation.jpg"];

    #[test]
    fn downloads_once_per_version_and_mirrors_the_list() {
        let server = serve(branch(3, &NAMES, &jpeg()));
        let build = tempfile::tempdir().unwrap();
        let cache = cache_dir(build.path());
        let source = source(Game::Poe1);

        let first = run_with(&server.base, &source, build.path()).unwrap();
        assert_eq!(
            first,
            Report {
                version: 3,
                total: 3,
                downloaded: 3
            }
        );
        for name in NAMES {
            assert!(cache.join("zones").join(name).is_file(), "{name}");
        }
        assert!(
            server
                .seen
                .lock()
                .unwrap()
                .iter()
                .any(|request| request.path == "/layouts/zones/1_1_2%201.jpg")
        );
        let (names, _) = read_cache(&cache).unwrap().unwrap();
        assert_eq!(names, NAMES);

        let requests = server.seen.lock().unwrap().len();
        let second = run_with(&server.base, &source, build.path()).unwrap();
        assert_eq!(second.downloaded, 0);
        assert_eq!(server.seen.lock().unwrap().len(), requests + 3);
    }

    fn published_pack(root: &Path, names: &[&str]) -> PathBuf {
        let published = root.join("published");
        let pictures = published.join(exile_core::layouts::DIR);
        fs::create_dir_all(&pictures).unwrap();
        for name in names {
            fs::write(pictures.join(name), jpeg()).unwrap();
        }
        let meta = include_str!("../../core/tests/fixtures/datapack-mini/meta.json");
        fs::write(published.join("meta.json"), meta).unwrap();
        published
    }

    #[test]
    fn the_published_pictures_are_packed_when_upstream_is_unavailable() {
        // 버전과 목록은 받지만 그림 하나를 받지 못한다.
        let mut files = branch(7, &NAMES, &jpeg());
        files.remove("/layouts/zones/1_1_2%20x.jpg");
        let server = serve(files);
        let root = tempfile::tempdir().unwrap();
        let build = root.path().join("build");
        let published = published_pack(root.path(), &NAMES[..2]);

        let error = run_or_reuse(&server.base, Game::Poe1, &build, None).unwrap_err();
        assert!(format!("{error:#}").contains("404"), "{error:#}");
        assert!(!cache_dir(&build).exists());

        let outcome = run_or_reuse(&server.base, Game::Poe1, &build, Some(&published)).unwrap();
        assert!(
            matches!(&outcome, Outcome::Reused { total: 2, cause } if format!("{cause:#}").contains("404")),
            "{outcome:?}"
        );
        let (names, zones) = read_cache(&cache_dir(&build)).unwrap().unwrap();
        assert_eq!(names, NAMES[..2]);
        assert_eq!(fs::read(zones.join(NAMES[1])).unwrap(), jpeg());

        // 다시 쓴 그림은 버전을 모르므로, 접속이 돌아오면 전부 새로 받는다.
        let server = serve(branch(7, &NAMES, &jpeg()));
        let outcome = run_or_reuse(&server.base, Game::Poe1, &build, Some(&published)).unwrap();
        assert!(
            matches!(&outcome, Outcome::Synced(report) if report.downloaded == 3),
            "{outcome:?}"
        );
    }

    #[test]
    fn the_published_pictures_do_not_hide_invalid_upstream_data() {
        let server = serve(branch(1, &["1_1_2 1.jpg"], b"<html>nope</html>"));
        let root = tempfile::tempdir().unwrap();
        let build = root.path().join("build");
        let published = published_pack(root.path(), &NAMES[..2]);
        let error = run_or_reuse(&server.base, Game::Poe1, &build, Some(&published)).unwrap_err();
        assert!(format!("{error:#}").contains("JPEG"), "{error:#}");
        assert!(!cache_dir(&build).exists());
    }

    #[test]
    fn an_oversized_response_is_invalid_data_not_an_unavailable_upstream() {
        let mut files = branch(1, &NAMES, &jpeg());
        let limit = usize::try_from(MAX_JSON_BYTES).unwrap();
        files.insert("/layouts/version.json".to_owned(), vec![b' '; limit + 1]);
        let server = serve(files);
        let root = tempfile::tempdir().unwrap();
        let build = root.path().join("build");
        let published = published_pack(root.path(), &NAMES[..2]);
        run_or_reuse(&server.base, Game::Poe1, &build, Some(&published)).unwrap_err();
        assert!(!cache_dir(&build).exists());
    }

    #[test]
    fn invalid_data_outranks_an_unavailable_upstream_in_either_order() {
        let unavailable = || anyhow::anyhow!("503").context(Unavailable("a.jpg".to_owned()));
        let invalid = || anyhow::anyhow!("JPEG로 읽을 수 없는 응답");
        for errors in [[unavailable(), invalid()], [invalid(), unavailable()]] {
            let mut kept = None;
            for error in errors {
                keep_failure(&mut kept, error);
            }
            assert!(!kept.unwrap().is::<Unavailable>());
        }
    }

    #[test]
    fn a_wrong_published_pack_leaves_the_previous_cache_alone() {
        let server = serve(BTreeMap::new());
        let root = tempfile::tempdir().unwrap();
        let build = root.path().join("build");
        let cache = cache_dir(&build);
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join(VERSION_FILE), r#"{"version": 3}"#).unwrap();
        let published = published_pack(root.path(), &NAMES[..2]);
        let reuse = |game| run_or_reuse(&server.base, game, &build, Some(&published));

        let error = reuse(Game::Poe2).unwrap_err();
        assert!(format!("{error:#}").contains("다른 게임"), "{error:#}");
        assert!(cache.join(VERSION_FILE).is_file());

        let picture = published.join(exile_core::layouts::DIR).join(NAMES[0]);
        fs::write(picture, &jpeg()[..20]).unwrap();
        let error = reuse(Game::Poe1).unwrap_err();
        assert!(format!("{error:#}").contains("JPEG"), "{error:#}");
        assert!(cache.join(VERSION_FILE).is_file());
    }

    #[test]
    fn a_new_version_replaces_cached_pictures_and_drops_stale_ones() {
        let server = serve(branch(4, &NAMES, &jpeg()));
        let build = tempfile::tempdir().unwrap();
        let cache = cache_dir(build.path());
        let zones = cache.join("zones");
        fs::create_dir_all(&zones).unwrap();
        fs::write(cache.join(VERSION_FILE), r#"{"version": 3}"#).unwrap();
        fs::write(zones.join("1_1_2 1.jpg"), b"old").unwrap();
        fs::write(zones.join("9_9_9 1.jpg"), b"old").unwrap();

        let report = run_with(&server.base, &source(Game::Poe1), build.path()).unwrap();
        assert_eq!(report.downloaded, 3);
        assert!(decodes_as_jpeg(
            &fs::read(zones.join("1_1_2 1.jpg")).unwrap()
        ));
        assert!(!zones.join("9_9_9 1.jpg").exists());
    }

    #[test]
    fn a_non_jpeg_body_fails_without_leaving_a_picture_or_a_list() {
        let server = serve(branch(1, &["1_1_2 1.jpg"], b"<html>nope</html>"));
        let build = tempfile::tempdir().unwrap();
        let error = run_with(&server.base, &source(Game::Poe1), build.path()).unwrap_err();
        assert!(format!("{error:#}").contains("JPEG"), "{error:#}");
        assert!(!cache_dir(build.path()).exists());
        assert!(read_cache(&cache_dir(build.path())).unwrap().is_none());
    }

    #[test]
    fn an_upstream_version_change_preserves_the_previous_generation() {
        let build = tempfile::tempdir().unwrap();
        let cache = cache_dir(build.path());
        let clue = "1_1_2 1.jpg";
        let child = "1_1_2 1_1.jpg";
        let original = jpeg();
        let v1 = branch(1, &[clue], &original);
        let server = serve(v1.clone());
        run_with(&server.base, &source(Game::Poe1), build.path()).unwrap();

        let mut v2 = updated_branch(&[clue, child]);
        // 첫 버전 응답 직후에 목록과 그림이 바뀌는 경우다.
        v2.insert(
            "initial-version".into(),
            v1["/layouts/version.json"].clone(),
        );
        let server = serve(v2);
        let published = published_pack(build.path(), &[clue]);
        let error =
            run_or_reuse(&server.base, Game::Poe1, build.path(), Some(&published)).unwrap_err();
        assert!(
            format!("{error:#}").contains("버전이 바뀌었습니다"),
            "{error:#}"
        );
        assert_eq!(
            server
                .seen
                .lock()
                .unwrap()
                .iter()
                .map(|request| request.path.as_str())
                .collect::<Vec<_>>(),
            [
                "/layouts/version.json",
                "/layouts/file-list.json",
                "/layouts/zones/1_1_2%201_1.jpg",
                "/layouts/version.json",
            ]
        );

        for file in [VERSION_FILE, LIST_FILE] {
            assert_eq!(
                &fs::read(cache.join(file)).unwrap(),
                &v1[&format!("/layouts/{file}")]
            );
        }
        let zones = cache.join(ZONES);
        assert_eq!(fs::read(zones.join(clue)).unwrap(), original);
        assert!(!zones.join(child).try_exists().unwrap());
    }

    #[test]
    fn a_rejected_new_generation_keeps_the_previous_generation_packable() {
        let root = tempfile::tempdir().unwrap();
        let build = root.path().join("build");
        let cache = cache_dir(&build);
        let source = source(Game::Poe1);
        let image = jpeg();
        let v1 = branch(1, &NAMES, &image);
        let server = serve(v1.clone());
        run_with(&server.base, &source, &build).unwrap();

        let mut v2 = updated_branch(&["1_1_2 1.jpg", "1_1_2 2.jpg"]);
        v2.insert(
            "/layouts/zones/1_1_2%202.jpg".into(),
            b"not a JPEG".to_vec(),
        );
        let server = serve(v2);
        let error = run_with(&server.base, &source, &build).unwrap_err();
        assert!(format!("{error:#}").contains("JPEG"), "{error:#}");
        for file in [VERSION_FILE, LIST_FILE] {
            assert_eq!(
                &fs::read(cache.join(file)).unwrap(),
                &v1[&format!("/layouts/{file}")]
            );
        }
        for name in NAMES {
            assert_eq!(fs::read(cache.join(ZONES).join(name)).unwrap(), image);
        }
        assert!(!cache.join(ZONES).join("1_1_2 2.jpg").exists());

        let notice = exile_core::layouts::NOTICE;
        let notices = root.path().join("tools/datapack/layouts/poe1");
        fs::create_dir_all(&notices).unwrap();
        fs::write(notices.join(notice), "Synthetic notice").unwrap();
        let output = root.path().join("pack");
        fs::create_dir(&output).unwrap();
        crate::pack::copy_layouts(root.path(), &build, &output, Game::Poe1).unwrap();
        for name in &NAMES[..2] {
            assert_eq!(fs::read(output.join("layouts").join(name)).unwrap(), image);
        }
        assert!(output.join(notice).is_file());
    }

    #[test]
    fn packing_restores_the_previous_generation_after_interrupted_publication() {
        let root = tempfile::tempdir().unwrap();
        let build = root.path().join("build");
        let cache = cache_dir(&build);
        let backup = cache.with_extension("prev");
        let zones = backup.join(ZONES);
        let name = NAMES[0];
        let v1_image = jpeg();
        fs::create_dir_all(&zones).unwrap();
        fs::write(backup.join(VERSION_FILE), br#"{"version":1}"#).unwrap();
        fs::write(backup.join(LIST_FILE), format!(r#"{{"{name}":1}}"#)).unwrap();
        fs::write(zones.join(name), &v1_image).unwrap();
        assert!(!cache.exists());

        let notices = root.path().join("tools/datapack/layouts/poe1");
        fs::create_dir_all(&notices).unwrap();
        fs::write(
            notices.join(exile_core::layouts::NOTICE),
            "Synthetic notice",
        )
        .unwrap();
        let output = root.path().join("pack");
        fs::create_dir(&output).unwrap();
        crate::pack::copy_layouts(root.path(), &build, &output, Game::Poe1).unwrap();

        assert_eq!(
            fs::read(output.join("layouts").join(name)).unwrap(),
            v1_image
        );
        assert_eq!(fs::read(cache.join(ZONES).join(name)).unwrap(), v1_image);
        assert!(!backup.exists());
    }

    #[test]
    fn packing_fails_while_the_layout_publisher_holds_the_lock() {
        let root = tempfile::tempdir().unwrap();
        let build = root.path().join("build");
        let output = root.path().join("pack");
        fs::create_dir(&output).unwrap();
        let publisher = lock_and_recover_cache(&build).unwrap();
        let error =
            crate::pack::copy_layouts(root.path(), &build, &output, Game::Poe1).unwrap_err();
        assert!(
            format!("{error:#}").contains("배치 그림 캐시 잠금"),
            "{error:#}"
        );
        drop(publisher);

        crate::pack::copy_layouts(root.path(), &build, &output, Game::Poe1).unwrap();
        assert!(!output.join("layouts").exists());
    }

    #[test]
    fn packing_rejects_an_existing_cache_without_a_list() {
        let root = tempfile::tempdir().unwrap();
        let build = root.path().join("build");
        let cache = cache_dir(&build);
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join(VERSION_FILE), br#"{"version":1}"#).unwrap();
        let output = root.path().join("pack");
        fs::create_dir(&output).unwrap();
        let error =
            crate::pack::copy_layouts(root.path(), &build, &output, Game::Poe1).unwrap_err();
        assert!(format!("{error:#}").contains("불완전"), "{error:#}");
    }

    #[test]
    fn a_broken_cached_picture_is_downloaded_again_but_good_ones_are_not() {
        let server = serve(branch(5, &NAMES, &jpeg()));
        let build = tempfile::tempdir().unwrap();
        let source = source(Game::Poe1);
        run_with(&server.base, &source, build.path()).unwrap();
        let zones = cache_dir(build.path()).join("zones");
        fs::write(zones.join("1_1_2 x.jpg"), &jpeg()[..20]).unwrap();
        let before = server.seen.lock().unwrap().len();

        let report = run_with(&server.base, &source, build.path()).unwrap();
        assert_eq!(report.downloaded, 1);
        assert!(decodes_as_jpeg(
            &fs::read(zones.join("1_1_2 x.jpg")).unwrap()
        ));
        assert_eq!(server.seen.lock().unwrap().len(), before + 4);
    }

    #[test]
    fn a_truncated_jpeg_body_is_rejected_even_with_a_valid_header() {
        let truncated = jpeg()[..20].to_vec();
        assert!(truncated.starts_with(&[0xFF, 0xD8, 0xFF]));
        let server = serve(branch(1, &["1_1_2 1.jpg"], &truncated));
        let build = tempfile::tempdir().unwrap();
        let error = run_with(&server.base, &source(Game::Poe1), build.path()).unwrap_err();
        assert!(format!("{error:#}").contains("JPEG"), "{error:#}");
        assert!(!cache_dir(build.path()).exists());
    }

    #[test]
    fn list_names_must_follow_the_picture_naming_rule() {
        assert!(read_list(br#"{"../x 1.jpg": 1}"#).is_err());
        assert!(read_list(br#"{"explanation.jpg": 1, "g1_1 1_2.jpg": 1}"#).is_ok());
        assert!(read_list(b"{}").is_err());
    }

    include!("../tests/mutant_kills/layouts_http.rs");
}
