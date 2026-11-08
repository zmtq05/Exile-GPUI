use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `tree/index.json`: `{ "3_29": { "tag": "3.29.1", "file": "data.json" } }` 모양.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TreeIndex {
    pub versions: BTreeMap<String, TreeIndexEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeIndexEntry {
    pub tag: String,
    pub file: String,
}

/// `tree/orbits.json`: 궤도 칸 수별 각도(도). 길이는 `load`가 확인한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Orbits {
    #[serde(rename = "16")]
    pub o16: Vec<f32>,
    #[serde(rename = "40")]
    pub o40: Vec<f32>,
}
