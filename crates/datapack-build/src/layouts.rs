use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, bail, ensure};
use exile_core::game::Game;
use exile_core::http_identity::user_agent;
use exile_core::layouts::parse_file_name;

const RAW_BASE: &str = "https://raw.githubusercontent.com/Lailloken/Exile-UI/refs/heads";
const WORKERS: usize = 4;
const ATTEMPTS: u32 = 3;
const MAX_JSON_BYTES: u64 = 1 << 20;
const MAX_IMAGE_BYTES: u64 = 8 << 20;
/// 원본 파일 목록에 들어 있지만 앱이 쓰지 않는 설명 그림.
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

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub version: u64,
    pub total: usize,
    pub downloaded: usize,
}

pub fn run(build_dir: &Path, game: Game) -> anyhow::Result<Report> {
    run_with(RAW_BASE, &source(game), &cache_dir(build_dir))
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
            Err(error) => {
                last = Some(error);
                if attempt < ATTEMPTS {
                    std::thread::sleep(Duration::from_millis(500 * u64::from(attempt)));
                }
            }
        }
    }
    Err(last.expect("시도는 한 번 이상")).with_context(|| format!("{url}을 받지 못했습니다"))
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

fn sync_pictures(
    agent: &ureq::Agent,
    base: &str,
    source: &Source,
    zones: &Path,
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
                        let target = zones.join(name);
                        if fs::read(&target).is_ok_and(|bytes| decodes_as_jpeg(&bytes)) {
                            return Ok(());
                        }
                        let address = url(base, source, &format!("{}/{name}", source.folder));
                        let bytes = fetch_retrying(agent, &address, MAX_IMAGE_BYTES)?;
                        ensure!(
                            decodes_as_jpeg(&bytes),
                            "JPEG로 읽을 수 없는 응답: {address}"
                        );
                        let part = zones.join(format!(".{name}.part"));
                        fs::write(&part, &bytes)?;
                        fs::rename(&part, &target)?;
                        downloaded.fetch_add(1, Ordering::Relaxed);
                        Ok(())
                    })();
                    if let Err(error) = result {
                        failure.lock().expect("실패 기록").get_or_insert(error);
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

fn run_with(base: &str, source: &Source, cache: &Path) -> anyhow::Result<Report> {
    let agent = agent()?;
    let _lock = crate::staging::Lock::acquire(cache)?;
    let version_bytes = fetch_retrying(&agent, &url(base, source, source.version), MAX_JSON_BYTES)?;
    let version = parse_version(&version_bytes)?;
    let list_bytes = fetch_retrying(&agent, &url(base, source, source.list), MAX_JSON_BYTES)?;
    let names = read_list(&list_bytes)?;

    let zones = cache.join(ZONES);
    let cached = fs::read(cache.join(VERSION_FILE))
        .ok()
        .and_then(|bytes| parse_version(&bytes).ok());
    if cached != Some(version) {
        match fs::remove_dir_all(&zones) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("이전 그림 폴더를 지우지 못했습니다"),
        }
        match fs::remove_file(cache.join(LIST_FILE)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("이전 목록을 지우지 못했습니다"),
        }
        fs::write(cache.join(VERSION_FILE), &version_bytes)?;
    }
    fs::create_dir_all(&zones)?;

    let downloaded = sync_pictures(&agent, base, source, &zones, &names)?;

    let wanted: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    for entry in fs::read_dir(&zones)? {
        let entry = entry?;
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|n| wanted.contains(n))
        {
            fs::remove_file(entry.path())
                .with_context(|| format!("남은 파일 삭제 실패: {}", entry.path().display()))?;
        }
    }
    fs::write(cache.join(LIST_FILE), &list_bytes)?;
    Ok(Report {
        version,
        total: names.len(),
        downloaded,
    })
}

pub(crate) fn read_cache(cache: &Path) -> anyhow::Result<Option<(Vec<String>, PathBuf)>> {
    let list = match fs::read(cache.join(LIST_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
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
    use std::net::TcpListener;
    use std::sync::Arc;

    use super::*;

    fn jpeg() -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .encode(&[200; 12], 2, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        bytes
    }

    fn serve(files: BTreeMap<String, Vec<u8>>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let files = Arc::new(files);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (files, log) = (Arc::clone(&files), Arc::clone(&log));
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut request = String::new();
                    reader.read_line(&mut request).unwrap();
                    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                    log.lock().unwrap().push(path.clone());
                    let mut stream = stream;
                    let (status, body) = match files.get(&path) {
                        Some(body) => ("200 OK", body.as_slice()),
                        None => ("404 Not Found", &b"missing"[..]),
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(body);
                });
            }
        });
        (base, seen)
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

    const NAMES: [&str; 3] = ["1_1_2 1.jpg", "1_1_2 x.jpg", "explanation.jpg"];

    #[test]
    fn downloads_once_per_version_and_mirrors_the_list() {
        let (base, seen) = serve(branch(3, &NAMES, &jpeg()));
        let cache = tempfile::tempdir().unwrap();
        let source = source(Game::Poe1);

        let first = run_with(&base, &source, cache.path()).unwrap();
        assert_eq!(
            first,
            Report {
                version: 3,
                total: 3,
                downloaded: 3
            }
        );
        for name in NAMES {
            assert!(cache.path().join("zones").join(name).is_file(), "{name}");
        }
        assert!(
            seen.lock()
                .unwrap()
                .contains(&"/layouts/zones/1_1_2%201.jpg".to_owned())
        );
        let (names, _) = read_cache(cache.path()).unwrap().unwrap();
        assert_eq!(names, NAMES);

        let requests = seen.lock().unwrap().len();
        let second = run_with(&base, &source, cache.path()).unwrap();
        assert_eq!(second.downloaded, 0);
        assert_eq!(seen.lock().unwrap().len(), requests + 2);
    }

    #[test]
    fn a_new_version_replaces_cached_pictures_and_drops_stale_ones() {
        let (base, _) = serve(branch(4, &NAMES, &jpeg()));
        let cache = tempfile::tempdir().unwrap();
        let zones = cache.path().join("zones");
        fs::create_dir(&zones).unwrap();
        fs::write(cache.path().join(VERSION_FILE), r#"{"version": 3}"#).unwrap();
        fs::write(zones.join("1_1_2 1.jpg"), b"old").unwrap();
        fs::write(zones.join("9_9_9 1.jpg"), b"old").unwrap();

        let report = run_with(&base, &source(Game::Poe1), cache.path()).unwrap();
        assert_eq!(report.downloaded, 3);
        assert!(decodes_as_jpeg(
            &fs::read(zones.join("1_1_2 1.jpg")).unwrap()
        ));
        assert!(!zones.join("9_9_9 1.jpg").exists());
    }

    #[test]
    fn a_non_jpeg_body_fails_without_leaving_a_picture_or_a_list() {
        let (base, _) = serve(branch(1, &["1_1_2 1.jpg"], b"<html>nope</html>"));
        let cache = tempfile::tempdir().unwrap();
        let error = run_with(&base, &source(Game::Poe1), cache.path()).unwrap_err();
        assert!(format!("{error:#}").contains("JPEG"), "{error:#}");
        assert!(!cache.path().join("zones/1_1_2 1.jpg").exists());
        assert!(read_cache(cache.path()).unwrap().is_none());
    }

    #[test]
    fn a_broken_cached_picture_is_downloaded_again_but_good_ones_are_not() {
        let (base, seen) = serve(branch(5, &NAMES, &jpeg()));
        let cache = tempfile::tempdir().unwrap();
        let source = source(Game::Poe1);
        run_with(&base, &source, cache.path()).unwrap();
        let zones = cache.path().join("zones");
        fs::write(zones.join("1_1_2 x.jpg"), &jpeg()[..20]).unwrap();
        let before = seen.lock().unwrap().len();

        let report = run_with(&base, &source, cache.path()).unwrap();
        assert_eq!(report.downloaded, 1);
        assert!(decodes_as_jpeg(
            &fs::read(zones.join("1_1_2 x.jpg")).unwrap()
        ));
        assert_eq!(seen.lock().unwrap().len(), before + 3);
    }

    #[test]
    fn a_truncated_jpeg_body_is_rejected_even_with_a_valid_header() {
        let truncated = jpeg()[..20].to_vec();
        assert!(truncated.starts_with(&[0xFF, 0xD8, 0xFF]));
        let (base, _) = serve(branch(1, &["1_1_2 1.jpg"], &truncated));
        let cache = tempfile::tempdir().unwrap();
        let error = run_with(&base, &source(Game::Poe1), cache.path()).unwrap_err();
        assert!(format!("{error:#}").contains("JPEG"), "{error:#}");
        assert!(!cache.path().join("zones/1_1_2 1.jpg").exists());
    }

    #[test]
    fn list_names_must_follow_the_picture_naming_rule() {
        assert!(read_list(br#"{"../x 1.jpg": 1}"#).is_err());
        assert!(read_list(br#"{"explanation.jpg": 1, "g1_1 1_2.jpg": 1}"#).is_ok());
        assert!(read_list(b"{}").is_err());
    }
}
