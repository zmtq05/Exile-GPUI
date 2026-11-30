//! `tools/datapack/build.toml`: 데이터 팩을 만들 때 고정하는 값.

use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use exile_core::http_identity::user_agent;
use serde::Deserialize;

pub const BUILD_CONFIG_PATH: &str = "tools/datapack/build.toml";
/// poe-tool-dev가 관리하는 PoE1 최신 패치 번호. GGG 공식 자료는 아니다.
const LATEST_PATCH_URL: &str =
    "https://raw.githubusercontent.com/poe-tool-dev/latest-patch-version/main/latest.txt";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildConfig {
    /// 명령줄이 정한다.
    #[serde(skip)]
    pub patch: String,
    pub tree_leagues: u32,
    #[serde(default)]
    pub tree_legacy_leagues: u32,
    pub exile_leveling_commit: String,
    pub client_strings: Vec<String>,
}

/// `repo` 아래 `tools/datapack/build.toml`을 읽는다.
pub fn load(repo: &Path) -> anyhow::Result<BuildConfig> {
    let path = repo.join(BUILD_CONFIG_PATH);
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("{}을 읽을 수 없습니다", path.display()))?;
    toml::from_str(&text).with_context(|| format!("{}을 해석할 수 없습니다", path.display()))
}

/// PoE1 최신 패치 번호를 받는다. 모양 검사는 호출한 쪽이 한다.
pub fn latest_patch() -> anyhow::Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(user_agent(env!("CARGO_PKG_VERSION"))?)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let text = agent
        .get(LATEST_PATCH_URL)
        .call()
        .and_then(|mut response| response.body_mut().with_config().limit(64).read_to_string())
        .with_context(|| format!("{LATEST_PATCH_URL}에서 최신 패치 번호를 받지 못했습니다"))?;
    Ok(text.trim().to_owned())
}
