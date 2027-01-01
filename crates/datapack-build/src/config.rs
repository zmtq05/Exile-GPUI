use std::path::{Path, PathBuf};

use anyhow::Context;
use exile_core::game::Game;
use serde::Deserialize;

pub const BUILD_CONFIG_PATH: &str = "tools/datapack/build.toml";
const POE2_BUILD_CONFIG_PATH: &str = "tools/datapack/build-poe2.toml";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildConfig {
    #[serde(skip)]
    pub game: Game,
    #[serde(skip)]
    pub patch: String,
    pub tree_leagues: u32,
    #[serde(default)]
    pub tree_legacy_leagues: u32,
    #[serde(default)]
    pub exile_leveling_commit: String,
    pub client_strings: Vec<String>,
}

impl BuildConfig {
    pub fn staging_dir(&self, build_dir: &Path) -> PathBuf {
        build_dir.join("pack-staging").join(&self.patch)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Poe2BuildConfig {
    client_strings: Vec<String>,
}

pub fn load(repo: &Path, game: Game) -> anyhow::Result<BuildConfig> {
    let path = repo.join(match game {
        Game::Poe1 => BUILD_CONFIG_PATH,
        Game::Poe2 => POE2_BUILD_CONFIG_PATH,
    });
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("{}을 읽을 수 없습니다", path.display()))?;
    let invalid = || format!("{}을 해석할 수 없습니다", path.display());
    match game {
        Game::Poe1 => toml::from_str(&text).with_context(invalid),
        Game::Poe2 => {
            let config: Poe2BuildConfig = toml::from_str(&text).with_context(invalid)?;
            Ok(BuildConfig {
                game,
                patch: String::new(),
                tree_leagues: 0,
                tree_legacy_leagues: 0,
                exile_leveling_commit: String::new(),
                client_strings: config.client_strings,
            })
        }
    }
}
