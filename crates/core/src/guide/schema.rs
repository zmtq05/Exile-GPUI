use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::conditions::When;
use crate::ids::{AreaId, OfferId, QuestId, StepId};

pub const GUIDE_FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuideFile {
    pub meta: GuideMeta,
    #[serde(rename = "section")]
    pub sections: Vec<Section>,
    #[serde(skip)]
    pub path: PathBuf,
    #[serde(skip)]
    pub locations: SourceMap,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuideMeta {
    pub format_version: u32,
    pub act: u8,
    pub datapack_min: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub id: String,
    #[serde(rename = "step", default)]
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: StepId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_area: Option<AreaId>,
    #[serde(default)]
    pub passing: bool,
    #[serde(default)]
    pub when: When,
    pub text: String,
    #[serde(default)]
    pub refs: BTreeMap<String, String>,
    #[serde(default)]
    pub sub: Vec<String>,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub icons: Vec<Icon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended_level: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quest: Option<QuestId>,
    #[serde(default)]
    pub reward_offers: Vec<OfferId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<StepSource>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepSource {
    pub repo: String,
    pub commit: String,
    pub file: String,
    pub line: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    Waypoint,
    Portal,
    Town,
    Quest,
    Logout,
    Trial,
    Crafting,
    #[serde(rename = "dir_0")]
    Dir0,
    #[serde(rename = "dir_1")]
    Dir1,
    #[serde(rename = "dir_2")]
    Dir2,
    #[serde(rename = "dir_3")]
    Dir3,
    #[serde(rename = "dir_4")]
    Dir4,
    #[serde(rename = "dir_5")]
    Dir5,
    #[serde(rename = "dir_6")]
    Dir6,
    #[serde(rename = "dir_7")]
    Dir7,
}

/// 1부터 세는 줄과 열(열은 `char` 수 기준).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceLocation {
    pub line: u32,
    pub column: u32,
}

/// 경로 문자열(`section[0].step[1].target_area` 등)에서 값 시작 위치로 가는 표.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceMap(BTreeMap<String, SourceLocation>);

impl SourceMap {
    pub fn get(&self, path: &str) -> Option<SourceLocation> {
        self.0.get(path).copied()
    }

    pub(crate) fn insert(&mut self, path: String, location: SourceLocation) {
        self.0.insert(path, location);
    }
}
