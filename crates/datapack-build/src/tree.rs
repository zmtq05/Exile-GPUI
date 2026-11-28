use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, ensure};
use exile_core::datapack::{Orbits, TreeIndex, TreeIndexEntry};
use exile_core::http_identity::user_agent;
use exile_core::tree::data::TreeData;

use crate::config::BuildConfig;
use crate::staging;

const BASE_URL: &str = "https://raw.githubusercontent.com/grindinggear/skilltree-export";
const MAX_BODY_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug)]
pub struct TreeReport {
    pub tags: Vec<String>,
    pub bytes: Vec<u64>,
}

pub fn run(build_dir: &Path, cfg: &BuildConfig) -> anyhow::Result<TreeReport> {
    let staging = build_dir.join("pack-staging").join(&cfg.patch);
    run_with(BASE_URL, &staging, &cfg.tree_tags)
}

pub(crate) fn index(tags: &[String]) -> anyhow::Result<TreeIndex> {
    let mut versions = BTreeMap::new();
    for tag in tags {
        let mut parts = tag.split('.');
        let (Some(major), Some(minor), Some(revision), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            anyhow::bail!("트리 태그는 x.y.z 형식이어야 합니다: {tag}");
        };
        ensure!(
            [major, minor, revision]
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())),
            "트리 태그는 x.y.z 형식이어야 합니다: {tag}"
        );
        let version = format!("{major}_{minor}");
        ensure!(
            !versions.contains_key(&version),
            "중복 트리 리그 버전: {version}"
        );
        versions.insert(
            version,
            TreeIndexEntry {
                tag: tag.clone(),
                file: format!("{tag}/data.json"),
            },
        );
    }
    Ok(TreeIndex { versions })
}

fn orbits() -> Orbits {
    // 설계 §2.7: GGG 3.29.1 README와 PoB PassiveTree.lua (3dbca44, MIT).
    let o16 = vec![
        0., 30., 45., 60., 90., 120., 135., 150., 180., 210., 225., 240., 270., 300., 315., 330.,
    ];
    let mut o40 = Vec::with_capacity(40);
    o40.extend((0..360).step_by(10).map(|degrees| degrees as f32));
    o40.extend([45., 135., 225., 315.]);
    o40.sort_unstable_by(f32::total_cmp);
    Orbits { o16, o40 }
}

fn fetch(agent: &ureq::Agent, base_url: &str, tag: &str) -> anyhow::Result<Vec<u8>> {
    let url = format!("{base_url}/{tag}/data.json");
    let mut response = agent.get(&url).call()?;
    ensure!(
        response.status().is_success(),
        "트리 HTTP 상태: {}",
        response.status()
    );
    Ok(response
        .body_mut()
        .with_config()
        .limit(MAX_BODY_BYTES)
        .read_to_vec()?)
}

fn run_with(base_url: &str, staging: &Path, tags: &[String]) -> anyhow::Result<TreeReport> {
    let index = index(tags)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(user_agent(env!("CARGO_PKG_VERSION"))?)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let _lock = staging::Lock::acquire(staging)?;
    let (temporary, backup) =
        staging::generation_paths(staging, "tree", "", &staging::generation_id()?);
    let tree = staging.join("tree");
    fs::create_dir(&temporary)?;
    let result = (|| -> anyhow::Result<TreeReport> {
        let mut bytes = Vec::with_capacity(tags.len());
        for tag in tags {
            let data = fetch(&agent, base_url, tag)
                .with_context(|| format!("트리 자료 요청 실패: {tag}"))?;
            TreeData::from_json(&data).with_context(|| format!("트리 자료 검사 실패: {tag}"))?;
            let dir = temporary.join(tag);
            fs::create_dir(&dir)?;
            fs::write(dir.join("data.json"), &data)?;
            bytes.push(data.len() as u64);
        }
        fs::write(
            temporary.join("index.json"),
            serde_json::to_vec_pretty(&index)?,
        )?;
        fs::write(
            temporary.join("orbits.json"),
            serde_json::to_vec_pretty(&orbits())?,
        )?;

        let previous = tree.is_dir().then_some(backup.as_path());
        staging::replace_dir(&temporary, &tree, previous, || Ok(()))?;
        if let Some(previous) = previous {
            remove_temporary(previous);
        }
        Ok(TreeReport {
            tags: tags.to_vec(),
            bytes,
        })
    })();
    if result.is_err() {
        remove_temporary(&temporary);
    }
    result
}

fn remove_temporary(path: &Path) {
    if let Err(error) = fs::remove_dir_all(path) {
        eprintln!("임시 트리 폴더 제거 실패: {}: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, BufRead, BufReader, ErrorKind, Write};
    use std::net::{Shutdown, TcpListener};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;

    const TREE: &str = "{\n  \"nodes\": {\"10\": {}}, \"groups\": {},\n  \"constants\": {\"orbitRadii\": [0], \"skillsPerOrbit\": [1]}\n}\n";
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Staging(PathBuf);

    impl Staging {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "exile-tree-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Staging {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn with_server<T>(
        responses: &[(u16, &str)],
        client: impl FnOnce(&str) -> anyhow::Result<T>,
    ) -> (anyhow::Result<T>, Vec<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (finished, done) = mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let worker = scope.spawn(move || {
                let mut requests = Vec::new();
                loop {
                    let mut stream = match listener.accept() {
                        Ok((stream, _)) => stream,
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            match done.recv_timeout(Duration::from_millis(1)) {
                                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                                _ => return requests,
                            }
                        }
                        Err(error) => panic!("{error}"),
                    };
                    let timeout = Some(Duration::from_secs(5));
                    // Windows에서는 accept한 소켓이 리스너의 논블로킹 모드를 상속한다.
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(timeout).unwrap();
                    stream.set_write_timeout(timeout).unwrap();
                    let mut reader = BufReader::new(&mut stream);
                    let mut request = String::new();
                    loop {
                        let start = request.len();
                        assert_ne!(reader.read_line(&mut request).unwrap(), 0);
                        if &request[start..] == "\r\n" {
                            break;
                        }
                    }
                    let (code, body) = responses.get(requests.len()).copied().unwrap_or((500, ""));
                    requests.push(request);
                    let response = format!(
                        "HTTP/1.1 {code} Fixture\r\nConnection: close\r\nContent-Length: {}\r\nLocation: /redirected\r\n\r\n{body}",
                        body.len()
                    );
                    let stream = reader.get_mut();
                    stream.write_all(response.as_bytes()).unwrap();
                    stream.shutdown(Shutdown::Write).unwrap();
                    // Windows에서 응답 직후 닫으면 연결이 재설정될 수 있다.
                    // 읽기 시간 제한 안에서 상대 EOF까지 비운 뒤 소켓을 닫는다.
                    io::copy(&mut reader, &mut io::sink()).expect("트리 시험 서버에서 상대 EOF 읽기");
                }
            });
            let result = client(&url);
            drop(finished);
            (result, worker.join().unwrap())
        })
    }

    fn request_paths(requests: &[String]) -> Vec<&str> {
        requests
            .iter()
            .map(|req| req.split_whitespace().nth(1).unwrap())
            .collect()
    }

    #[test]
    fn writes_bytes_index_and_orbits() {
        let staging = Staging::new();
        let tree = staging.0.join("tree");
        fs::create_dir(&tree).unwrap();
        fs::write(tree.join("old.json"), b"old generation").unwrap();
        let tags = ["3.30.0".into(), "3.29.1".into()];
        let previous = TREE.replace("10", "200");
        let (report, requests) = with_server(&[(200, TREE), (200, &previous)], |url| {
            run_with(url, &staging.0, &tags)
        });
        let report = report.unwrap();
        assert_eq!(report.tags, tags);
        assert_eq!(report.bytes, [TREE.len() as u64, previous.len() as u64]);
        assert_eq!(
            request_paths(&requests),
            ["/3.30.0/data.json", "/3.29.1/data.json"]
        );
        assert!(!tree.join("old.json").exists());
        assert_eq!(
            fs::read(tree.join("3.30.0/data.json")).unwrap(),
            TREE.as_bytes()
        );
        assert_eq!(
            fs::read(tree.join("3.29.1/data.json")).unwrap(),
            previous.as_bytes()
        );
        let index: serde_json::Value =
            serde_json::from_slice(&fs::read(tree.join("index.json")).unwrap()).unwrap();
        assert_eq!(
            index,
            serde_json::json!({
                "3_30": {"tag": "3.30.0", "file": "3.30.0/data.json"},
                "3_29": {"tag": "3.29.1", "file": "3.29.1/data.json"}
            })
        );
        let orbits: exile_core::datapack::Orbits =
            serde_json::from_slice(&fs::read(tree.join("orbits.json")).unwrap()).unwrap();
        assert_eq!(
            orbits.o16,
            [
                0., 30., 45., 60., 90., 120., 135., 150., 180., 210., 225., 240., 270., 300., 315.,
                330.
            ]
        );
        assert_eq!(
            orbits.o40,
            [
                0., 10., 20., 30., 40., 45., 50., 60., 70., 80., 90., 100., 110., 120., 130., 135.,
                140., 150., 160., 170., 180., 190., 200., 210., 220., 225., 230., 240., 250., 260.,
                270., 280., 290., 300., 310., 315., 320., 330., 340., 350.
            ]
        );
    }

    #[test]
    fn sends_app_user_agent() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(200, TREE)], |url| {
            run_with(url, &staging.0, &["3.30.0".into()])
        });
        result.unwrap();
        let value = requests[0].lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("user-agent")
                .then(|| value.trim())
        });
        assert_eq!(
            value,
            Some(concat!("Exile-GPUI/", env!("CARGO_PKG_VERSION")))
        );
    }

    #[test]
    fn http_error_is_not_retried_and_leaves_no_index() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(404, "not found")], |url| {
            run_with(url, &staging.0, &["3.30.0".into()])
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("404"), "{error}");
        assert_eq!(request_paths(&requests), ["/3.30.0/data.json"]);
        assert!(!staging.0.join("tree/index.json").exists());
    }

    #[test]
    fn redirects_are_not_followed() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(302, ""), (200, TREE)], |url| {
            run_with(url, &staging.0, &["3.30.0".into()])
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("302"), "{error}");
        assert_eq!(request_paths(&requests), ["/3.30.0/data.json"]);
        assert!(!staging.0.join("tree").exists());
    }

    #[test]
    fn invalid_json_fails_before_writing_index() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(200, TREE), (200, "{}")], |url| {
            run_with(url, &staging.0, &["3.30.0".into(), "3.29.1".into()])
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("트리 JSON이 올바르지 않습니다"), "{error}");
        assert_eq!(
            request_paths(&requests),
            ["/3.30.0/data.json", "/3.29.1/data.json"]
        );
        assert!(!staging.0.join("tree").exists());
        assert_eq!(fs::read_dir(&staging.0).unwrap().count(), 1);
        assert!(staging.0.join(".assets-pack.lock").is_file());
    }

    #[test]
    fn invalid_second_tree_preserves_previous_generation() {
        let staging = Staging::new();
        let tree = staging.0.join("tree");
        fs::create_dir_all(tree.join("3.30.0")).unwrap();
        fs::write(tree.join("index.json"), b"previous index").unwrap();
        fs::write(tree.join("3.30.0/data.json"), b"previous data").unwrap();
        let (result, _) = with_server(&[(200, TREE), (200, "{")], |url| {
            run_with(url, &staging.0, &["3.30.0".into(), "3.29.1".into()])
        });
        assert!(result.is_err());
        assert_eq!(
            fs::read(tree.join("index.json")).unwrap(),
            b"previous index"
        );
        assert_eq!(
            fs::read(tree.join("3.30.0/data.json")).unwrap(),
            b"previous data"
        );
        assert_eq!(fs::read_dir(&staging.0).unwrap().count(), 2);
        assert!(staging.0.join(".assets-pack.lock").is_file());
    }

    #[test]
    fn tag_must_be_x_y_z() {
        let staging = Staging::new();
        let (result, requests) =
            with_server(&[], |url| run_with(url, &staging.0, &["3.30".into()]));
        let error = result.unwrap_err().to_string();
        assert!(error.contains("x.y.z"), "{error}");
        assert!(requests.is_empty());
    }

    #[test]
    fn duplicate_league_version_is_rejected() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[], |url| {
            run_with(url, &staging.0, &["3.30.0".into(), "3.30.1".into()])
        });
        let error = result.unwrap_err().to_string();
        assert!(error.contains("3_30"), "{error}");
        assert!(requests.is_empty());
    }
}
