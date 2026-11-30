use std::collections::{BTreeMap, BTreeSet};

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

/// `tree/changes.json`: 데이터 팩에 트리 자료가 없는 지난 리그 버전을 `target` 자료로 대신
/// 그릴 때 쓴다. 버전마다 `target`과 비교해 위치·연결·효과가 바뀐 노드 번호를 담는다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeChanges {
    /// 대신 그릴 버전(예: `3_30`). `tree/index.json`에 있어야 한다.
    pub target: String,
    /// `3_28` 같은 지난 리그 버전 → 비교 결과. `tree/index.json`에 있는 버전은 넣지 않는다.
    pub versions: BTreeMap<String, TreeChangeEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeChangeEntry {
    /// 비교한 GGG 태그(예: `3.28.0`).
    pub tag: String,
    /// 두 버전에 모두 있지만 위치·연결·효과가 다른 노드. `target`에 없는 노드는 넣지 않는다.
    pub changed: BTreeSet<u32>,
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
