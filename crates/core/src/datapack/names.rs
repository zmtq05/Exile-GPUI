use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{
    AreaId, AscendancyId, ClassId, GemId, ItemClassId, MonsterId, NpcId, QuestId, TypedRef,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

/// `Id`에 `Hideout`이 들어 있으면 은신처다.
pub fn is_hideout(area: &AreaId) -> bool {
    area.as_str().contains("Hideout")
}
