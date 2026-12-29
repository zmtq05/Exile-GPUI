use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, ensure};
use exile_core::datapack::{Orbits, TreeChangeEntry, TreeChanges, TreeIndex, TreeIndexEntry};
use exile_core::http_identity::user_agent;
use exile_core::item_info::strip_markup;
use exile_core::patch::PatchVersion;
use exile_core::tree::data::TreeData;
use serde::Deserialize;
use serde_json::Value;

use crate::config::BuildConfig;
use crate::staging;

const BASE_URL: &str = "https://raw.githubusercontent.com/grindinggear/skilltree-export";
const TAGS_URL: &str = "https://api.github.com/repos/grindinggear/skilltree-export/tags";
const TAGS_PER_PAGE: usize = 100;
const MAX_BODY_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug)]
pub struct TreeReport {
    pub tags: Vec<String>,
    pub bytes: Vec<u64>,
}

pub fn run(build_dir: &Path, cfg: &BuildConfig) -> anyhow::Result<TreeReport> {
    let patch = PatchVersion::parse(&cfg.patch).context("잘못된 패치 번호")?;
    let staging = build_dir.join("pack-staging").join(&cfg.patch);
    // 공유 러너 IP는 비인증 GitHub API 한도에 자주 걸려서, 있으면 토큰으로 태그 목록만 요청한다.
    let token = std::env::var("GITHUB_TOKEN").ok();
    run_with(
        BASE_URL,
        TAGS_URL,
        token.as_deref(),
        &staging,
        patch.league(),
        cfg.tree_leagues,
        cfg.tree_legacy_leagues,
    )
}

pub(crate) fn index(tags: &[String]) -> anyhow::Result<TreeIndex> {
    let mut versions = BTreeMap::new();
    for tag in tags {
        let Some((league, _, _)) = tag_parts(tag) else {
            anyhow::bail!(
                "트리 태그는 x.y.z 형식 또는 소문자 접미사가 붙은 형식이어야 합니다: {tag}"
            );
        };
        let version = version_key(league);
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

fn tag_parts(tag: &str) -> Option<((u32, u32), &str, &str)> {
    let mut parts = tag.split('.');
    let (Some(major), Some(minor), Some(patch), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let revision = patch.trim_end_matches(|c: char| c.is_ascii_lowercase());
    let suffix = &patch[revision.len()..];
    if [major, minor, revision]
        .iter()
        .any(|part| part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    Some(((major.parse().ok()?, minor.parse().ok()?), revision, suffix))
}

fn decimal_order(part: &str) -> (usize, &str) {
    let digits = part.trim_start_matches('0');
    (digits.len(), digits)
}

fn version_key((major, minor): (u32, u32)) -> String {
    format!("{major}_{minor}")
}

pub(crate) fn version_order(version: &str) -> Option<(u32, u32)> {
    let (major, minor) = version.split_once('_')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

pub(crate) fn latest_version(index: &TreeIndex) -> Option<&str> {
    index
        .versions
        .keys()
        .max_by_key(|version| version_order(version))
        .map(String::as_str)
}

fn select_tags<'a>(
    available: impl IntoIterator<Item = &'a str>,
    ceiling: (u32, u32),
    tree_leagues: u32,
    legacy_leagues: u32,
) -> (Vec<String>, Vec<(String, &'a str)>) {
    if tree_leagues == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut latest = BTreeMap::new();
    for tag in available {
        let Some((league, revision, suffix)) = tag_parts(tag) else {
            continue;
        };
        if league > ceiling {
            continue;
        }
        let revision = (decimal_order(revision), suffix);
        let entry = latest.entry(league).or_insert((revision, tag));
        if revision > entry.0 {
            *entry = (revision, tag);
        }
    }
    let mut sorted = latest.into_iter().rev();
    let trees = sorted
        .by_ref()
        .take(tree_leagues as usize)
        .map(|(_, (_, tag))| tag.to_owned())
        .collect();
    let legacy = sorted
        .take(legacy_leagues as usize)
        .map(|(league, (_, tag))| (version_key(league), tag))
        .collect();
    (trees, legacy)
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

fn fetch(agent: &ureq::Agent, url: &str, token: Option<&str>) -> anyhow::Result<Vec<u8>> {
    let mut request = agent.get(url);
    if let Some(token) = token.filter(|value| !value.is_empty()) {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let mut response = request.call()?;
    ensure!(
        response.status().is_success(),
        "HTTP 상태: {}",
        response.status()
    );
    Ok(response
        .body_mut()
        .with_config()
        .limit(MAX_BODY_BYTES)
        .read_to_vec()?)
}

fn fetch_tree(agent: &ureq::Agent, base_url: &str, tag: &str) -> anyhow::Result<Vec<u8>> {
    fetch(agent, &format!("{base_url}/{tag}/data.json"), None)
}

#[derive(Deserialize)]
struct GitHubTag {
    name: String,
}

fn fetch_tags(
    agent: &ureq::Agent,
    tags_url: &str,
    token: Option<&str>,
) -> anyhow::Result<Vec<GitHubTag>> {
    let mut tags = Vec::new();
    for page in 1.. {
        let url = format!("{tags_url}?per_page={TAGS_PER_PAGE}&page={page}");
        let data = fetch(agent, &url, token)
            .with_context(|| format!("GGG 트리 태그 목록 요청 실패: {page}쪽"))?;
        let batch: Vec<GitHubTag> = serde_json::from_slice(&data)
            .with_context(|| format!("GGG 트리 태그 목록 검사 실패: {page}쪽"))?;
        let last = batch.len() < TAGS_PER_PAGE;
        tags.extend(batch);
        if last {
            break;
        }
    }
    Ok(tags)
}

struct ComparisonNode<'a> {
    raw: &'a Value,
    position: Option<(f64, f64)>,
    neighbors: BTreeSet<u32>,
}

impl ComparisonNode<'_> {
    fn differs(&self, other: &Self) -> bool {
        let a = self.raw;
        let b = other.raw;
        let empty = Value::Array(Vec::new());
        let zero = Value::from(0u32);
        self.position != other.position
            || self.neighbors != other.neighbors
            || ["orbit", "orbitIndex"]
                .into_iter()
                .any(|key| a.get(key).unwrap_or(&zero) != b.get(key).unwrap_or(&zero))
            || ["name", "ascendancyName"]
                .into_iter()
                .any(|key| a.get(key) != b.get(key))
            || ["isKeystone", "isNotable", "isMastery", "isJewelSocket"]
                .into_iter()
                .any(|key| {
                    a.get(key).unwrap_or(&Value::Bool(false))
                        != b.get(key).unwrap_or(&Value::Bool(false))
                })
            || ["stats", "masteryEffects"].into_iter().any(|key| {
                let left = a.get(key).unwrap_or(&empty);
                let right = b.get(key).unwrap_or(&empty);
                left != right && normalized_effects(left) != normalized_effects(right)
            })
            || a.get("classStartIndex").is_some() != b.get("classStartIndex").is_some()
    }
}

fn normalized_effects(value: &Value) -> Value {
    fn normalize_stat(stat: &mut Value) {
        if let Value::String(text) = stat {
            *text = strip_markup(text);
            text.make_ascii_lowercase();
        }
    }

    let mut value = value.clone();
    if let Value::Array(entries) = &mut value {
        for entry in entries {
            if let Value::Object(effect) = entry {
                effect.remove("reminderText");
                if let Some(Value::Array(stats)) = effect.get_mut("stats") {
                    stats.iter_mut().for_each(normalize_stat);
                }
            } else {
                normalize_stat(entry);
            }
        }
    }
    value
}

fn comparison_nodes(tree: &Value) -> anyhow::Result<BTreeMap<u32, ComparisonNode<'_>>> {
    let mut groups = BTreeMap::new();
    for (id, group) in tree["groups"].as_object().context("트리 그룹이 없습니다")? {
        let id: u32 = id.parse().context("잘못된 트리 그룹 번호")?;
        let x = group["x"].as_f64().context("잘못된 트리 그룹 x 좌표")?;
        let y = group["y"].as_f64().context("잘못된 트리 그룹 y 좌표")?;
        groups.insert(id, (x, y));
    }
    let mut nodes = BTreeMap::new();
    let mut adjacency: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for (id, raw) in tree["nodes"].as_object().context("트리 노드가 없습니다")? {
        if id == "root" {
            continue;
        }
        let id: u32 = id.parse().context("잘못된 트리 노드 번호")?;
        let position = raw
            .get("group")
            .filter(|group| !group.is_null())
            .map(|group| -> anyhow::Result<_> {
                let group = u32::try_from(group.as_u64().context("잘못된 트리 그룹 번호")?)?;
                groups
                    .get(&group)
                    .copied()
                    .with_context(|| format!("노드 {id}의 트리 그룹이 없습니다: {group}"))
            })
            .transpose()?;
        if let Some(ids) = raw.get("out") {
            for neighbor in ids.as_array().context("잘못된 트리 연결 목록")? {
                let neighbor = neighbor.as_str().context("잘못된 트리 연결 번호")?;
                let neighbor = neighbor.parse().context("잘못된 트리 연결 번호")?;
                adjacency.entry(id).or_default().insert(neighbor);
                adjacency.entry(neighbor).or_default().insert(id);
            }
        }
        nodes.insert(
            id,
            ComparisonNode {
                raw,
                position,
                neighbors: BTreeSet::new(),
            },
        );
    }
    for (id, neighbors) in adjacency {
        if let Some(node) = nodes.get_mut(&id) {
            node.neighbors = neighbors;
        }
    }
    Ok(nodes)
}

fn run_with(
    base_url: &str,
    tags_url: &str,
    tags_token: Option<&str>,
    staging: &Path,
    ceiling: (u32, u32),
    tree_leagues: u32,
    legacy_leagues: u32,
) -> anyhow::Result<TreeReport> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(user_agent(env!("CARGO_PKG_VERSION"))?)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let _lock = staging::Lock::acquire(staging)?;
    let available = if tree_leagues > 0 {
        fetch_tags(&agent, tags_url, tags_token)?
    } else {
        Vec::new()
    };
    let (tags, legacy) = select_tags(
        available.iter().map(|tag| tag.name.as_str()),
        ceiling,
        tree_leagues,
        legacy_leagues,
    );
    ensure!(
        tags.len() == tree_leagues as usize,
        "팩에 넣을 트리 리그가 부족합니다 (tree_leagues: 선택 {}개, 요청 {tree_leagues}개)",
        tags.len()
    );
    ensure!(
        legacy.len() == legacy_leagues as usize,
        "비교할 지난 트리 리그가 부족합니다 (tree_legacy_leagues: 선택 {}개, 요청 {legacy_leagues}개)",
        legacy.len()
    );
    let index = index(&tags)?;
    let target = latest_version(&index).filter(|_| !legacy.is_empty());
    let target_tag = target.map(|version| index.versions[version].tag.as_str());
    let (temporary, backup) =
        staging::generation_paths(staging, "tree", "", &staging::generation_id()?);
    let tree = staging.join("tree");
    fs::create_dir(&temporary)?;
    let result = (|| -> anyhow::Result<TreeReport> {
        let mut bytes = Vec::with_capacity(tags.len());
        let mut target_bytes = Vec::new();
        for tag in &tags {
            let data = fetch_tree(&agent, base_url, tag)
                .with_context(|| format!("트리 자료 요청 실패: {tag}"))?;
            TreeData::from_json(&data).with_context(|| format!("트리 자료 검사 실패: {tag}"))?;
            let dir = temporary.join(tag);
            fs::create_dir(&dir)?;
            fs::write(dir.join("data.json"), &data)?;
            bytes.push(data.len() as u64);
            if target_tag == Some(tag.as_str()) {
                target_bytes = data;
            }
        }
        if let Some(target) = target {
            let target_json: Value = serde_json::from_slice(&target_bytes)?;
            drop(target_bytes);
            let target_nodes = comparison_nodes(&target_json)
                .with_context(|| format!("비교 대상 트리 자료 검사 실패: {target}"))?;
            let mut versions = BTreeMap::new();
            for (version, tag) in legacy {
                let data = fetch_tree(&agent, base_url, tag)
                    .with_context(|| format!("지난 리그 트리 자료 요청 실패: {tag}"))?;
                let read_error = || format!("지난 리그 트리 자료 검사 실패: {tag}");
                let past: Value = serde_json::from_slice(&data).with_context(read_error)?;
                let past_nodes = comparison_nodes(&past).with_context(read_error)?;
                let changed = past_nodes
                    .into_iter()
                    .filter_map(|(id, past)| {
                        let target = target_nodes.get(&id)?;
                        past.differs(target).then_some(id)
                    })
                    .collect();
                versions.insert(
                    version,
                    TreeChangeEntry {
                        tag: tag.to_owned(),
                        changed,
                    },
                );
            }
            let changes = TreeChanges {
                target: target.to_owned(),
                versions,
            };
            fs::write(
                temporary.join("changes.json"),
                serde_json::to_vec_pretty(&changes)?,
            )?;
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
        Ok(TreeReport { tags, bytes })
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

    const PACK_TAGS: &str = r#"[{"name":"3.30.0"},{"name":"3.29.1"}]"#;

    fn run_fixture(url: &str, staging: &Staging, tree_leagues: u32) -> anyhow::Result<TreeReport> {
        run_with(
            url,
            &format!("{url}/tags"),
            None,
            &staging.0,
            (3, 30),
            tree_leagues,
            0,
        )
    }

    #[test]
    fn writes_bytes_index_and_orbits() {
        let staging = Staging::new();
        let tree = staging.0.join("tree");
        fs::create_dir(&tree).unwrap();
        fs::write(tree.join("old.json"), b"old generation").unwrap();
        let previous = TREE.replace("10", "200");
        let (report, requests) =
            with_server(&[(200, PACK_TAGS), (200, TREE), (200, &previous)], |url| {
                run_fixture(url, &staging, 2)
            });
        let report = report.unwrap();
        assert_eq!(report.tags, ["3.30.0", "3.29.1"]);
        assert_eq!(report.bytes, [TREE.len() as u64, previous.len() as u64]);
        assert_eq!(
            request_paths(&requests),
            [
                "/tags?per_page=100&page=1",
                "/3.30.0/data.json",
                "/3.29.1/data.json"
            ]
        );
        assert!(!tree.join("old.json").exists());
        assert!(!tree.join("changes.json").exists());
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
    fn selects_pack_and_legacy_exports_at_or_below_the_patch_league() {
        let available = [
            "3.25.3d",
            "3.27.0",
            "3.29.0f",
            "3.30.0a",
            "3.31.0",
            "3.28.0-rc1",
            "3.28.0G",
            "3.27.0g",
            "3.25.0",
            "3.25.2z",
            "3.25.3c",
            "3.24.0",
            "3.30.0",
        ];
        let (trees, legacy) = select_tags(available, (3, 30), 2, 2);
        assert_eq!(trees, ["3.30.0a", "3.29.0f"]);
        assert_eq!(
            legacy,
            [("3_27".into(), "3.27.0g"), ("3_25".into(), "3.25.3d")]
        );
    }

    #[test]
    fn fails_before_downloading_trees_if_either_league_count_is_short() {
        let tags = r#"[{"name":"3.31.0"},{"name":"3.30.0"},{"name":"3.29.1"}]"#;
        for (tree_leagues, legacy_leagues, expected) in [
            (3, 0, "tree_leagues: 선택 2개, 요청 3개"),
            (1, 2, "tree_legacy_leagues: 선택 1개, 요청 2개"),
        ] {
            let staging = Staging::new();
            let (result, requests) = with_server(&[(200, tags)], |url| {
                run_with(
                    url,
                    &format!("{url}/tags"),
                    None,
                    &staging.0,
                    (3, 30),
                    tree_leagues,
                    legacy_leagues,
                )
            });
            let error = result.unwrap_err().to_string();
            assert!(error.contains(expected), "{error}");
            assert_eq!(request_paths(&requests), ["/tags?per_page=100&page=1"]);
            assert!(!staging.0.join("tree").exists());
        }
    }

    #[test]
    fn downloads_selected_trees_and_compares_legacy_nodes_against_latest() {
        let staging = Staging::new();
        let past = r#"{
            "nodes": {
                "root": {},
                "10": {"group": 1},
                "11": {"out": ["10"], "in": ["12"]},
                "12": {"stats": ["+1 to Dexterity"]},
                "13": {"group": 2, "orbit": 1, "out": ["12"], "classStartIndex": 1},
                "14": {},
                "16": {}
            },
            "groups": {"1": {"x": 0, "y": 0}, "2": {"x": 10, "y": 20}},
            "constants": {"orbitRadii": [0, 20], "skillsPerOrbit": [1, 6]}
        }"#;
        let target = r#"{
            "nodes": {
                "root": {},
                "10": {"group": 3},
                "11": {"in": ["10"]},
                "12": {"stats": ["+2 to Dexterity"]},
                "13": {"group": 4, "orbit": 1, "in": ["12", "12"], "classStartIndex": 2,
                       "isNotable": false, "isJewelSocket": false, "stats": [], "masteryEffects": []},
                "15": {},
                "16": {"orbit": 0, "orbitIndex": 0}
            },
            "groups": {"3": {"x": 1, "y": 0}, "4": {"x": 10, "y": 20}},
            "constants": {"orbitRadii": [0, 20], "skillsPerOrbit": [1, 6]}
        }"#;
        let first_page = format!("[{}]", [r#"{"name":"3.28.0"}"#; TAGS_PER_PAGE].join(","));
        let second_page = r#"[{"name":"3.100.0a"},{"name":"3.29.1"},{"name":"3.28.0g"}]"#;
        let (report, requests) = with_server(
            &[
                (200, &first_page),
                (200, second_page),
                (200, target),
                (200, past),
                (200, past),
            ],
            |url| {
                run_with(
                    url,
                    &format!("{url}/tags"),
                    None,
                    &staging.0,
                    (3, 100),
                    2,
                    1,
                )
            },
        );
        report.unwrap();
        assert_eq!(
            request_paths(&requests),
            [
                "/tags?per_page=100&page=1",
                "/tags?per_page=100&page=2",
                "/3.100.0a/data.json",
                "/3.29.1/data.json",
                "/3.28.0g/data.json",
            ]
        );
        let tree = staging.0.join("tree");
        let index: TreeIndex =
            serde_json::from_slice(&fs::read(tree.join("index.json")).unwrap()).unwrap();
        assert_eq!(index.versions["3_100"].file, "3.100.0a/data.json");
        assert_eq!(index.versions["3_29"].file, "3.29.1/data.json");
        let changes: TreeChanges =
            serde_json::from_slice(&fs::read(tree.join("changes.json")).unwrap()).unwrap();
        assert_eq!(changes.target, "3_100");
        assert_eq!(changes.versions["3_28"].tag, "3.28.0g");
        assert_eq!(
            changes.versions["3_28"].changed,
            BTreeSet::from([10, 11, 12, 13])
        );
        assert!(!tree.join("3.28.0g").exists());
    }

    #[test]
    fn ignores_markup_and_ascii_case_in_node_stats() {
        let past = serde_json::json!({
            "groups": {"1": {"x": 6511.65, "y": 989.835}},
            "nodes": {
                "11850": {
                    "group": 1, "orbit": 2, "orbitIndex": 8, "out": ["56814", "17608"],
                    "stats": ["40% increased Blind duration"]
                },
                "48823": {"stats": ["Damaging Ailments deal damage 10% faster"]}
            }
        });
        let mut current = past.clone();
        let past = comparison_nodes(&past).unwrap();
        let changed =
            |id: u32, tree: &Value| past[&id].differs(&comparison_nodes(tree).unwrap()[&id]);

        current["nodes"]["48823"]["stats"][0] =
            "Damaging Ailments deal damage 10% [DamageFaster|Faster]".into();
        assert!(!changed(48823, &current));
        current["nodes"]["48823"]["stats"][0] =
            "Damaging Ailments deal damage 15% [DamageFaster|Faster]".into();
        assert!(changed(48823, &current));

        current["nodes"]["11850"]["stats"][0] = "40% increased [Blind] duration".into();
        assert!(!changed(11850, &current));
        current["nodes"]["11850"]["out"] = serde_json::json!(["56814"]);
        assert!(changed(11850, &current));
    }

    #[test]
    fn ignores_mastery_reminders_markup_and_ascii_case() {
        let tree = |id: u32, stat: &str| {
            serde_json::json!({
                "groups": {}, "nodes": {"38568": {"masteryEffects": [{"effect": id, "stats": [stat]}]}}
            })
        };
        let mut past = tree(43524, "40% increased Blind Effect");
        past["nodes"]["38568"]["masteryEffects"][0]["reminderText"] = serde_json::json!([
            "(Being Blinded causes 20% less Accuracy Rating and Evasion Rating, for 4 seconds)"
        ]);
        let past = comparison_nodes(&past).unwrap();
        let changed = |id, stat: &str| {
            past[&38568].differs(&comparison_nodes(&tree(id, stat)).unwrap()[&38568])
        };
        assert!(!changed(43524, "40% increased Blind Effect"));
        assert!(!changed(43524, "40% increased [Blind] Effect"));
        assert!(!changed(43524, "40% increased [Blind] effect"));
        assert!(changed(43524, "30% increased [Blind] Effect"));
        assert!(changed(43525, "40% increased [Blind] Effect"));
    }

    #[test]
    fn compares_out_edges_at_both_endpoints() {
        let past = serde_json::json!({"groups": {}, "nodes": {"12": {}, "13": {"out": ["12"]}}});
        let reversed =
            serde_json::json!({"groups": {}, "nodes": {"12": {"out": ["13"]}, "13": {}}});
        let in_only = serde_json::json!({"groups": {}, "nodes": {"12": {}, "13": {"in": ["12"]}}});
        let past = comparison_nodes(&past).unwrap();
        let reversed = comparison_nodes(&reversed).unwrap();
        let in_only = comparison_nodes(&in_only).unwrap();

        for id in [12, 13] {
            assert!(!past[&id].differs(&reversed[&id]), "node {id}");
            assert!(past[&id].differs(&in_only[&id]), "node {id}");
        }
    }

    #[test]
    fn sends_token_only_to_the_tag_list() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(200, PACK_TAGS), (200, TREE)], |url| {
            run_with(
                url,
                &format!("{url}/tags"),
                Some("fixture-token"),
                &staging.0,
                (3, 30),
                1,
                0,
            )
        });
        result.unwrap();
        let authorization: Vec<_> = requests
            .iter()
            .map(|request| {
                request.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("authorization")
                        .then(|| value.trim().to_owned())
                })
            })
            .collect();
        assert_eq!(
            authorization,
            [Some("Bearer fixture-token".to_owned()), None]
        );
    }

    #[test]
    fn sends_app_user_agent() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(200, PACK_TAGS), (200, TREE)], |url| {
            run_fixture(url, &staging, 1)
        });
        result.unwrap();
        for request in requests {
            let value = request.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("user-agent")
                    .then(|| value.trim())
            });
            assert_eq!(
                value,
                Some(concat!("Exile-GPUI/", env!("CARGO_PKG_VERSION")))
            );
        }
    }

    #[test]
    fn http_error_is_not_retried_and_leaves_no_index() {
        let staging = Staging::new();
        let (result, requests) =
            with_server(&[(404, "not found")], |url| run_fixture(url, &staging, 1));
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("404"), "{error}");
        assert_eq!(request_paths(&requests), ["/tags?per_page=100&page=1"]);
        assert!(!staging.0.join("tree/index.json").exists());
    }

    #[test]
    fn redirects_are_not_followed() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(302, ""), (200, TREE)], |url| {
            run_fixture(url, &staging, 1)
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("302"), "{error}");
        assert_eq!(request_paths(&requests), ["/tags?per_page=100&page=1"]);
        assert!(!staging.0.join("tree").exists());
    }

    #[test]
    fn invalid_json_fails_before_writing_index() {
        let staging = Staging::new();
        let (result, requests) =
            with_server(&[(200, PACK_TAGS), (200, TREE), (200, "{}")], |url| {
                run_fixture(url, &staging, 2)
            });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("트리 JSON이 올바르지 않습니다"), "{error}");
        assert_eq!(
            request_paths(&requests),
            [
                "/tags?per_page=100&page=1",
                "/3.30.0/data.json",
                "/3.29.1/data.json"
            ]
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
        let (result, _) = with_server(&[(200, PACK_TAGS), (200, TREE), (200, "{")], |url| {
            run_fixture(url, &staging, 2)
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
        let error = index(&["3.30".into()]).unwrap_err().to_string();
        assert!(error.contains("x.y.z"), "{error}");
    }

    #[test]
    fn duplicate_league_version_is_rejected() {
        let error = index(&["3.30.0".into(), "3.30.1b".into()])
            .unwrap_err()
            .to_string();
        assert!(error.contains("3_30"), "{error}");
    }

    include!("../tests/mutant_kills/tree_http.rs");
}
