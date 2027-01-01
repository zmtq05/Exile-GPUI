use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::conditions::When;
use crate::ids::{AreaId, OfferId, QuestId, StepId};

pub const GUIDE_FORMAT: u32 = 3;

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
    #[serde(rename = "page", default)]
    pub pages: Vec<Page>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub area: AreaId,
    #[serde(rename = "step", default)]
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: StepId,
    #[serde(default)]
    pub when: When,
    pub text: String,
    #[serde(default)]
    pub refs: BTreeMap<String, String>,
    #[serde(default)]
    pub sub: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default)]
    pub optional: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended_level: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quest: Option<QuestId>,
    #[serde(default)]
    pub reward_offers: Vec<OfferId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<StepSource>,
}

/// 파일 이름만 받아 팩 안의 그림 경로로 바꾼다.
pub fn hint_pack_path(name: &str) -> Option<PathBuf> {
    if name.trim().is_empty()
        || matches!(name, "." | "..")
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return None;
    }
    Some(PathBuf::from(format!("hints/{name}.jpg")))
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
    AreaMove,
    Kill,
    Buy,
    QuestItem,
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

impl Icon {
    /// 가이드 아이콘과 추출 목록의 원본 이름. Logout은 Town과 그림을 공유한다.
    pub const SPRITES: [(Self, &'static str); 10] = [
        (Self::Quest, "quest"),
        (Self::QuestItem, "quest_item"),
        (Self::Waypoint, "waypoint"),
        (Self::Portal, "portal"),
        (Self::Town, "town"),
        (Self::AreaMove, "area_move"),
        (Self::Kill, "kill"),
        (Self::Trial, "trial"),
        (Self::Buy, "buy"),
        (Self::Crafting, "crafting"),
    ];

    /// 원본 화살표를 45도씩 돌려 만드는 순서.
    pub const DIRECTIONS: [Self; 8] = [
        Self::Dir0,
        Self::Dir1,
        Self::Dir2,
        Self::Dir3,
        Self::Dir4,
        Self::Dir5,
        Self::Dir6,
        Self::Dir7,
    ];

    pub fn assets() -> impl Iterator<Item = Self> {
        Self::SPRITES
            .into_iter()
            .map(|(icon, _)| icon)
            .chain(Self::DIRECTIONS)
    }

    pub fn pack_path(self) -> &'static str {
        match self {
            Self::Quest => "icons/quest.png",
            Self::QuestItem => "icons/quest_item.png",
            Self::Waypoint => "icons/waypoint.png",
            Self::Portal => "icons/portal.png",
            Self::Town | Self::Logout => "icons/town.png",
            Self::AreaMove => "icons/area_move.png",
            Self::Kill => "icons/kill.png",
            Self::Trial => "icons/trial.png",
            Self::Buy => "icons/buy.png",
            Self::Crafting => "icons/crafting.png",
            Self::Dir0 => "icons/dir_0.png",
            Self::Dir1 => "icons/dir_1.png",
            Self::Dir2 => "icons/dir_2.png",
            Self::Dir3 => "icons/dir_3.png",
            Self::Dir4 => "icons/dir_4.png",
            Self::Dir5 => "icons/dir_5.png",
            Self::Dir6 => "icons/dir_6.png",
            Self::Dir7 => "icons/dir_7.png",
        }
    }
}

/// 1부터 세는 줄과 열(열은 `char` 수 기준).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceLocation {
    pub line: u32,
    pub column: u32,
}

/// 경로 문자열(`section[0].page[1].area` 등)에서 값 시작 위치로 가는 표.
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
