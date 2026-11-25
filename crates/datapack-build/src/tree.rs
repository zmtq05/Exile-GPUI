use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, ensure};
use exile_core::datapack::{Orbits, TreeIndex, TreeIndexEntry};
use exile_core::http_identity::user_agent;
use exile_core::tree::data::TreeData;

use crate::config::BuildConfig;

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
    let _lock = crate::staging::Lock::acquire(staging)?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let id = std::process::id();
    let temporary = staging.join(format!(".tree-{id}-{nonce}"));
    let backup = staging.join(format!(".tree-previous-{id}-{nonce}"));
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

        // Windows에서는 비어 있지 않은 디렉터리를 rename으로 덮을 수 없다.
        // pack과 공유하는 잠금 안에서 이전 세대를 백업하고, 설치 실패 시 복원한다.
        let backed_up = tree.is_dir();
        if backed_up {
            fs::rename(&tree, &backup).context("이전 트리 자료 백업 실패")?;
        }
        if let Err(error) = fs::rename(&temporary, &tree) {
            if backed_up {
                fs::rename(&backup, &tree).with_context(|| {
                    format!(
                        "트리 자료 설치 실패({error}) 후 복원 실패: {}",
                        backup.display()
                    )
                })?;
            }
            return Err(error).context("트리 자료 설치 실패");
        }
        if backed_up {
            remove_temporary(&backup);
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
