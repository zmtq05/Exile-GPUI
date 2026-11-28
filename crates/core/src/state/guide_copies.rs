use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{STATE_FORMAT, Versioned};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuideCopies {
    #[serde(deserialize_with = "super::deserialize_state_format")]
    pub format_version: u32,
    pub files: BTreeMap<String, GuideCopy>,
}

impl Default for GuideCopies {
    fn default() -> Self {
        Self {
            format_version: STATE_FORMAT,
            files: BTreeMap::new(),
        }
    }
}

impl Versioned for GuideCopies {}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuideCopy {
    pub base_hash: String,
    pub pack_patch: String,
}
