use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::GemId;

pub type Gems = BTreeMap<GemId, GemEntry>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GemEntry {
    pub support: bool,
    pub vaal: bool,
    pub required_level: u32,
}
