use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::GemId;

pub type Gems = BTreeMap<GemId, GemEntry>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GemColor {
    Str,
    Dex,
    Int,
    #[default]
    White,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GemKind {
    Skill,
    Support,
    Spirit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GemEntry {
    pub support: bool,
    pub vaal: bool,
    pub required_level: u32,
    #[serde(default)]
    pub color: GemColor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<GemKind>,
}
