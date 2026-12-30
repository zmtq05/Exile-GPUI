use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::names::NameEntry;
use crate::ids::ItemClassId;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Items {
    #[serde(deserialize_with = "super::named_table")]
    pub bases: BTreeMap<String, BaseEntry>,
    #[serde(deserialize_with = "super::named_rows")]
    pub uniques: Vec<NameEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaseEntry {
    pub en: String,
    pub ko: String,
    pub class: ItemClassId,
    pub armour: bool,
    pub evasion: bool,
    pub energy_shield: bool,
}
