use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::game::Game;

/// 새로 쓰는 `meta.json`의 형식 번호이자, 읽을 수 있는 가장 최신 형식 번호.
pub const DATAPACK_FORMAT: u32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meta {
    pub format_version: u32,
    #[serde(default)]
    pub game: Game,
    pub patch: String,
    pub tool_version: String,
    pub extractor: String,
    pub schema_hash: String,
    pub index_hash: String,
    pub wiki_fetched_at: Option<String>,
    pub tree_tags: Vec<String>,
    #[serde(deserialize_with = "super::named_fields")]
    pub guide_source: GuideSource,
    #[serde(deserialize_with = "inventory")]
    pub files: BTreeMap<String, String>,
}

fn inventory<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    super::unique_map(d, std::convert::identity)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuideSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exile_leveling: Option<String>,
    pub repo: String,
}

pub(super) fn hash_matches(expected: &str, actual: &str) -> bool {
    expected
        .strip_prefix("sha256:")
        .is_some_and(|digits| digits.eq_ignore_ascii_case(actual))
}
