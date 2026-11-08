use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{STATE_FORMAT, Versioned};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuideCopies {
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

impl Versioned for GuideCopies {
    fn format_version(&self) -> u32 {
        self.format_version
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GuideCopy {
    pub base_hash: String,
    pub pack_patch: String,
}
