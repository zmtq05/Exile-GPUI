use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `tree/index.json`: `{ "3_29": { "tag": "3.29.1", "file": "3.29.1/data.json" } }` 모양.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TreeIndex {
    pub versions: BTreeMap<String, TreeIndexEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeIndexEntry {
    pub tag: String,
    /// `tree/` 기준의 상대 파일 경로.
    pub file: String,
}

impl TreeIndexEntry {
    pub(crate) fn has_relative_file(&self) -> bool {
        let file = &self.file;
        // 드라이브 접두사와 두 종류의 경로 구분자를 운영체제에 관계없이 검사한다.
        !file.is_empty()
            && !file.starts_with(['/', '\\'])
            && !file.contains([':', '\0'])
            && !file.split(['/', '\\']).any(|part| part == "..")
    }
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
