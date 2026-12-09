use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{
    AreaId, AscendancyId, ClassId, GemId, ItemClassId, MonsterId, NpcId, QuestId, TypedRef,
};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Names {
    #[serde(rename = "WorldAreas")]
    pub areas: BTreeMap<AreaId, AreaEntry>,
    #[serde(rename = "Quest")]
    pub quests: BTreeMap<QuestId, QuestEntry>,
    #[serde(rename = "NPCs")]
    pub npcs: BTreeMap<NpcId, NameEntry>,
    #[serde(rename = "BaseItemTypes")]
    pub gems: BTreeMap<GemId, NameEntry>,
    #[serde(rename = "ItemClasses")]
    pub item_classes: BTreeMap<ItemClassId, NameEntry>,
    #[serde(rename = "Characters")]
    pub characters: BTreeMap<ClassId, NameEntry>,
    #[serde(rename = "Ascendancy")]
    pub ascendancies: BTreeMap<AscendancyId, AscendancyEntry>,
    #[serde(rename = "MonsterVarieties")]
    pub monsters: BTreeMap<MonsterId, NameEntry>,
    #[serde(rename = "ClientStrings")]
    pub client_strings: BTreeMap<String, NameEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaEntry {
    pub en: String,
    pub ko: String,
    pub act: u8,
    pub is_town: bool,
    /// `WorldAreas.AreaLevel`. 0이거나 예전 팩이면 없다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestEntry {
    pub en: String,
    pub ko: String,
    pub act: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AscendancyEntry {
    pub en: String,
    pub ko: String,
    pub character: ClassId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameEntry {
    pub en: String,
    pub ko: String,
}

impl Names {
    /// 가이드 참조 대상의 `(종류, Id, 영어, 한국어)`를 종류·Id 순으로 순회한다.
    pub fn guide_names(&self) -> impl Iterator<Item = (&str, &str, &str, &str)> {
        self.areas
            .iter()
            .map(|(id, entry)| ("area", id.as_str(), entry.en.as_str(), entry.ko.as_str()))
            .chain(
                self.gems
                    .iter()
                    .map(|(id, entry)| ("gem", id.as_str(), entry.en.as_str(), entry.ko.as_str())),
            )
            .chain(
                self.monsters.iter().map(|(id, entry)| {
                    ("monster", id.as_str(), entry.en.as_str(), entry.ko.as_str())
                }),
            )
            .chain(
                self.npcs
                    .iter()
                    .map(|(id, entry)| ("npc", id.as_str(), entry.en.as_str(), entry.ko.as_str())),
            )
            .chain(
                self.quests.iter().map(|(id, entry)| {
                    ("quest", id.as_str(), entry.en.as_str(), entry.ko.as_str())
                }),
            )
    }

    pub fn ko(&self, r: &TypedRef) -> Option<&str> {
        self.pair(r).map(|(_, ko)| ko)
    }

    pub fn en(&self, r: &TypedRef) -> Option<&str> {
        self.pair(r).map(|(en, _)| en)
    }

    pub fn contains(&self, r: &TypedRef) -> bool {
        self.pair(r).is_some()
    }

    fn pair(&self, r: &TypedRef) -> Option<(&str, &str)> {
        match r {
            TypedRef::Area(id) => self.areas.get(id).map(|e| (&*e.en, &*e.ko)),
            TypedRef::Quest(id) => self.quests.get(id).map(|e| (&*e.en, &*e.ko)),
            TypedRef::Npc(id) => self.npcs.get(id).map(|e| (&*e.en, &*e.ko)),
            TypedRef::Gem(id) => self.gems.get(id).map(|e| (&*e.en, &*e.ko)),
            TypedRef::Monster(id) => self.monsters.get(id).map(|e| (&*e.en, &*e.ko)),
        }
    }
}

pub fn is_hideout(area: &AreaId) -> bool {
    area.as_str().contains("Hideout")
}
