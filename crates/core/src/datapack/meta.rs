use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 새로 쓰는 `meta.json`의 형식 번호이자, 읽을 수 있는 가장 최신 형식 번호.
pub const DATAPACK_FORMAT: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meta {
    pub format_version: u32,
    pub patch: String,
    pub tool_version: String,
    pub extractor: String,
    pub schema_hash: String,
    pub index_hash: String,
    pub wiki_fetched_at: Option<String>,
    pub tree_tags: Vec<String>,
    pub guide_source: GuideSource,
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuideSource {
    pub exile_leveling: String,
    pub repo: String,
}
