//! `tools/datapack/build.toml`: 데이터 팩을 만들 때 고정하는 값.

use std::path::Path;

use anyhow::Context;
use serde::Deserialize;

pub const BUILD_CONFIG_PATH: &str = "tools/datapack/build.toml";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildConfig {
    pub patch: String,
    pub tree_tags: Vec<String>,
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
