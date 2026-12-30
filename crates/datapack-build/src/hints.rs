use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, ensure};
use exile_core::game::Game;
use exile_core::guide::schema::hint_pack_path;
use exile_core::http_identity::user_agent;
use sha2::{Digest, Sha256};

use crate::staging;

const RAW_BASE: &str = "https://raw.githubusercontent.com/Lailloken/Exile-UI/9685d0110fa518f7a38b09dee959810c57f9d43a/img/GUI/leveling%20tracker";
const MAX_IMAGE_BYTES: u64 = 8 << 20;

pub fn cache_dir(build_dir: &Path) -> PathBuf {
    build_dir.join("hints")
}

pub(crate) fn source_dir(repo: &Path, game: Game) -> PathBuf {
    repo.join("tools/datapack/hints").join(game.token())
}

pub(crate) fn lock_and_recover_cache(build_dir: &Path) -> anyhow::Result<staging::LockedCache> {
    staging::LockedCache::open(
        cache_dir(build_dir),
        &build_dir.join(".hints-lock"),
        "이미지 가이드",
        |path| Ok(staging::metadata_if_present(path)?.is_some()),
    )
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub total: usize,
    pub downloaded: usize,
}

/// `published`는 공개 팩을 푼 폴더다. 해시가 맞는 그림은 받지 않고 거기서 가져온다.
pub fn run(
    build_dir: &Path,
    repo: &Path,
    game: Game,
    published: Option<&Path>,
) -> anyhow::Result<Report> {
    run_with(RAW_BASE, build_dir, repo, game, published)
}

struct Entry<'a> {
    hash: &'a str,
    name: &'a str,
}

fn read_manifest(source: &Path) -> anyhow::Result<String> {
    let path = source.join("files.sha256");
    staging::check_file(&path)?;
    fs::read_to_string(&path).with_context(|| format!("{} 읽기 실패", path.display()))
}

fn safe_image_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".jpg") else {
        return false;
    };
    let first = stem.split('.').next().unwrap_or_default();
    let device = first.trim_end().to_ascii_uppercase();
    let numbered_device = device
        .strip_prefix("COM")
        .or_else(|| device.strip_prefix("LPT"))
        .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']) || matches!(n, "¹" | "²" | "³"));
    name == name.trim_start()
        && !name.contains("..")
        && hint_pack_path(stem).is_some()
        && !matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !numbered_device
}

fn parse_manifest(contents: &str) -> anyhow::Result<Vec<Entry<'_>>> {
    let mut entries = Vec::new();
    let mut names = HashSet::new();
    for (index, line) in contents.lines().enumerate() {
        let invalid = || format!("이미지 가이드 files.sha256의 {}행 형식 오류", index + 1);
        let (hash, name) = line.split_once("  ").with_context(invalid)?;
        ensure!(
            hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "{}",
            invalid()
        );
        ensure!(
            safe_image_name(name) && names.insert(name.to_lowercase()),
            "{}",
            invalid()
        );
        entries.push(Entry { hash, name });
    }
    ensure!(
        !entries.is_empty(),
        "이미지 가이드 files.sha256이 비었습니다"
    );
    Ok(entries)
}

fn encode_segment(segment: &str) -> String {
    let mut encoded = String::new();
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => {
                use std::fmt::Write as _;
                write!(encoded, "%{byte:02X}").expect("writing to String cannot fail");
            }
        }
    }
    encoded
}

fn download(agent: &ureq::Agent, url: &str) -> anyhow::Result<Vec<u8>> {
    let result = (|| -> anyhow::Result<Vec<u8>> {
        let mut response = agent.get(url).call()?;
        Ok(response
            .body_mut()
            .with_config()
            .limit(MAX_IMAGE_BYTES)
            .read_to_vec()?)
    })();
    result.with_context(|| format!("이미지 가이드를 받지 못했습니다: {url}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(2 * digest.len());
    for byte in digest {
        write!(hex, "{byte:02x}").expect("writing to String");
    }
    hex
}

fn read_picture(path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
    if !staging::metadata_if_present(path)?.is_some_and(|meta| meta.is_file()) {
        return Ok(None);
    }
    fs::read(path)
        .map(Some)
        .with_context(|| format!("이미지 가이드 읽기 실패: {}", path.display()))
}

fn run_with(
    base: &str,
    build_dir: &Path,
    repo: &Path,
    game: Game,
    published: Option<&Path>,
) -> anyhow::Result<Report> {
    let manifest = read_manifest(&source_dir(repo, game))?;
    let entries = parse_manifest(&manifest)?;
    let folder = encode_segment(match game {
        Game::Poe1 => "hints",
        Game::Poe2 => "hints 2",
    });
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(user_agent(env!("CARGO_PKG_VERSION"))?)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();

    let locked = lock_and_recover_cache(build_dir)?;
    let cache = locked.path();
    locked.refresh(|temporary| {
        let mut downloaded = 0;
        for Entry { hash, name } in &entries {
            let verified = |dir: &Path| -> anyhow::Result<Option<Vec<u8>>> {
                Ok(read_picture(&dir.join(name))?.filter(|bytes| sha256_hex(bytes) == *hash))
            };
            let mut found = verified(cache)?;
            if let (None, Some(published)) = (&found, published) {
                found = verified(&published.join("hints"))?;
            }
            let bytes = match found {
                Some(bytes) => bytes,
                None => {
                    let url = format!("{base}/{folder}/{}", encode_segment(name));
                    let bytes = download(&agent, &url)?;
                    ensure!(
                        sha256_hex(&bytes) == *hash,
                        "이미지 가이드 SHA-256 불일치: {url}"
                    );
                    downloaded += 1;
                    bytes
                }
            };
            let path = temporary.join(name);
            fs::File::create_new(&path)
                .and_then(|mut file| file.write_all(&bytes))
                .with_context(|| format!("이미지 가이드 쓰기 실패: {}", path.display()))?;
        }

        Ok(Report {
            total: entries.len(),
            downloaded,
        })
    })
}

pub(crate) fn read_cache(cache: &Path, source: &Path) -> anyhow::Result<Option<Vec<String>>> {
    if staging::metadata_if_present(cache)?.is_none() {
        return Ok(None);
    }
    let manifest = read_manifest(source)?;
    let entries = parse_manifest(&manifest)?;
    let mut names = Vec::with_capacity(entries.len());
    for Entry { hash, name } in entries {
        let path = cache.join(name);
        ensure!(
            read_picture(&path)?.is_some_and(|bytes| sha256_hex(&bytes) == hash),
            "이미지 가이드 캐시가 불완전합니다: {}. `datapack-build hints`를 다시 실행하세요",
            path.display()
        );
        names.push(name.to_owned());
    }
    Ok(Some(names))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    use super::*;

    const NAME: &str = "chemist's_힌트.jpg";
    const REQUEST: &str = "GET /hints%202/chemist%27s_%ED%9E%8C%ED%8A%B8.jpg HTTP/1.1";
    const EXPECTED: &[u8] = b"expected image bytes";

    fn write_manifest(repo: &Path, bytes: &[u8]) -> PathBuf {
        let source = source_dir(repo, Game::Poe2);
        fs::create_dir_all(&source).unwrap();
        fs::write(
            source.join("files.sha256"),
            format!("{}  {NAME}\n", sha256_hex(bytes)),
        )
        .unwrap();
        source
    }

    fn serve(body: &'static [u8]) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let timeout = Duration::from_secs(5);
            let deadline = std::time::Instant::now() + timeout;
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(std::time::Instant::now() < deadline, "힌트 요청이 없습니다");
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(timeout)).unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim_end(), REQUEST);
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(body).unwrap();
        });
        (base, server)
    }

    #[test]
    fn downloads_and_reuses_the_verified_cache_after_recovery() {
        let repo = tempfile::tempdir().unwrap();
        let build = repo.path().join("build");
        let source = write_manifest(repo.path(), EXPECTED);
        let cache = cache_dir(&build);
        let (base, server) = serve(EXPECTED);

        let report = run_with(&base, &build, repo.path(), Game::Poe2, None).unwrap();
        server.join().unwrap();
        assert_eq!(report.total, 1);
        assert_eq!(report.downloaded, 1);
        assert_eq!(fs::read(cache.join(NAME)).unwrap(), EXPECTED);
        assert_eq!(read_cache(&cache, &source).unwrap().unwrap(), [NAME]);

        fs::rename(&cache, cache.with_extension("prev")).unwrap();
        let report = run_with(&base, &build, repo.path(), Game::Poe2, None).unwrap();
        assert_eq!(report.downloaded, 0);
        assert_eq!(fs::read(cache.join(NAME)).unwrap(), EXPECTED);
        assert!(!cache.with_extension("prev").exists());
    }

    #[test]
    fn takes_pictures_from_the_published_pack_only_when_the_hash_matches() {
        let repo = tempfile::tempdir().unwrap();
        let source = write_manifest(repo.path(), EXPECTED);
        let published = repo.path().join("published");
        let picture = published.join("hints").join(NAME);
        fs::create_dir_all(picture.parent().unwrap()).unwrap();

        fs::write(&picture, EXPECTED).unwrap();
        let build = repo.path().join("offline");
        let unreachable = "http://127.0.0.1:0";
        let report = run_with(
            unreachable,
            &build,
            repo.path(),
            Game::Poe2,
            Some(&published),
        )
        .unwrap();
        assert_eq!(report.downloaded, 0);
        assert_eq!(
            read_cache(&cache_dir(&build), &source).unwrap().unwrap(),
            [NAME]
        );

        fs::write(&picture, b"older image bytes").unwrap();
        let build = repo.path().join("changed");
        let (base, server) = serve(EXPECTED);
        let report = run_with(&base, &build, repo.path(), Game::Poe2, Some(&published)).unwrap();
        assert_eq!(report.downloaded, 1);
        server.join().unwrap();
        assert_eq!(fs::read(cache_dir(&build).join(NAME)).unwrap(), EXPECTED);
    }

    #[test]
    fn rejects_wrong_hash_without_replacing_the_previous_cache() {
        let repo = tempfile::tempdir().unwrap();
        let build = repo.path().join("build");
        let source = write_manifest(repo.path(), EXPECTED);
        let cache = cache_dir(&build);
        let (base, server) = serve(b"wrong image bytes");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join(NAME), b"previous image bytes").unwrap();

        let backup = cache.with_extension("prev");
        fs::create_dir(&backup).unwrap();
        fs::write(backup.join(NAME), b"older").unwrap();
        let error = run_with(&base, &build, repo.path(), Game::Poe2, None).unwrap_err();
        assert_eq!(fs::read(backup.join(NAME)).unwrap(), b"older");
        assert_eq!(fs::read_dir(&build).unwrap().count(), 3);
        server.join().unwrap();
        assert!(format!("{error:#}").contains("SHA-256 불일치"), "{error:#}");
        assert_eq!(fs::read(cache.join(NAME)).unwrap(), b"previous image bytes");
        assert!(read_cache(&cache, &source).is_err());
    }

    #[test]
    fn rejects_malformed_checksums_and_unsafe_names() {
        let valid = "a".repeat(64);
        for line in [
            format!("{}  image.jpg", "A".repeat(64)),
            format!("{}  image.jpg", "a".repeat(63)),
            format!("{valid} image.jpg"),
            format!("{valid}   image.jpg"),
            format!("{valid}  ../image.jpg"),
            format!("{valid}  sub/image.jpg"),
            format!("{valid}  sub\\image.jpg"),
            format!("{valid}  a..b.jpg"),
            format!("{valid}  c:image.jpg"),
            format!("{valid}  con.jpg"),
            format!("{valid}  LPT1.alt.jpg"),
            format!("{valid}  image.png"),
            format!("{valid}  image.jpg\n{valid}  Image.jpg"),
        ] {
            assert!(parse_manifest(&line).is_err(), "{line}");
        }
    }
}
