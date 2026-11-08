use std::fmt;

use serde::{Deserialize, Serialize};

macro_rules! string_id {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                Self(s.to_owned())
            }
        }
    )+};
}

string_id!(
    AreaId,
    QuestId,
    OfferId,
    NpcId,
    GemId,
    MonsterId,
    ClassId,
    AscendancyId,
    ItemClassId,
    StepId,
);

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TypedRef {
    Area(AreaId),
    Quest(QuestId),
    Npc(NpcId),
    Gem(GemId),
    Monster(MonsterId),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RefError {
    #[error("참조에 ':'가 없습니다")]
    MissingColon,
    #[error("알 수 없는 참조 종류: {0}")]
    UnknownKind(String),
    #[error("참조 Id가 비었습니다")]
    EmptyId,
}

impl TypedRef {
    /// 첫 `:`에서만 나눈다. 종류 확인이 Id 비어 있음 확인보다 먼저다.
    pub fn parse(s: &str) -> Result<TypedRef, RefError> {
        let (kind, id) = s.split_once(':').ok_or(RefError::MissingColon)?;
        let make: fn(String) -> TypedRef = match kind {
            "area" => |v| TypedRef::Area(AreaId(v)),
            "quest" => |v| TypedRef::Quest(QuestId(v)),
            "npc" => |v| TypedRef::Npc(NpcId(v)),
            "gem" => |v| TypedRef::Gem(GemId(v)),
            "monster" => |v| TypedRef::Monster(MonsterId(v)),
            other => return Err(RefError::UnknownKind(other.to_owned())),
        };
        if id.is_empty() {
            return Err(RefError::EmptyId);
        }
        Ok(make(id.to_owned()))
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Area(_) => "area",
            Self::Quest(_) => "quest",
            Self::Npc(_) => "npc",
            Self::Gem(_) => "gem",
            Self::Monster(_) => "monster",
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Area(v) => v.as_str(),
            Self::Quest(v) => v.as_str(),
            Self::Npc(v) => v.as_str(),
            Self::Gem(v) => v.as_str(),
            Self::Monster(v) => v.as_str(),
        }
    }
}

impl fmt::Display for TypedRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind(), self.id())
    }
}
