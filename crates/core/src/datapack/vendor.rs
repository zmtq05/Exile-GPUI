use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::{ClassId, GemId, NpcId, QuestId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VendorRewards {
    pub source: String,
    pub license: String,
    pub fetched_at: String,
    pub rewards: Vec<VendorReward>,
    pub unresolved: Vec<Unresolved>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VendorReward {
    pub gem: GemId,
    pub quest: QuestId,
    pub npc: NpcId,
    pub act: u8,
    pub classes: Classes,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unresolved {
    pub wiki_page: String,
    pub reason: String,
}

/// JSON `"all"` 또는 비지 않은 `Id` 배열.
#[derive(Debug, Clone, PartialEq)]
pub enum Classes {
    All,
    List(Vec<ClassId>),
}

impl Serialize for Classes {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::All => s.serialize_str("all"),
            Self::List(v) => v.serialize(s),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Raw {
    Word(String),
    List(Vec<ClassId>),
}

impl<'de> Deserialize<'de> for Classes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Raw::deserialize(d)
            .map_err(|_| D::Error::custom("classes는 \"all\" 또는 클래스 Id 배열이어야 합니다"))?
        {
            Raw::Word(w) if w == "all" => Ok(Self::All),
            Raw::Word(w) => Err(D::Error::custom(format!(
                "classes 문자열은 \"all\"만 쓸 수 있습니다: {w}"
            ))),
            Raw::List(v) if v.is_empty() => {
                Err(D::Error::custom("classes 배열은 비어 있을 수 없습니다"))
            }
            Raw::List(v) => Ok(Self::List(v)),
        }
    }
}
