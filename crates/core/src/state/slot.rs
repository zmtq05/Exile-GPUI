use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{STATE_FORMAT, StoreError, Versioned};
use crate::{
    guide::Conditions,
    ids::{AreaId, GemId, StepId},
    progress::StepPos,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotState {
    pub format_version: u32,
    pub character_name: String,
    pub conditions: Conditions,
    pub pob: Option<PobRaw>,
    pub skill_set_selection: Vec<bool>,
    pub gem_choices: BTreeMap<GemId, GemChoice>,
    pub acquired: Vec<GemId>,
    pub progress: Option<SlotProgress>,
    pub tree_stage: u32,
}

impl Default for SlotState {
    fn default() -> Self {
        Self {
            format_version: STATE_FORMAT,
            character_name: String::new(),
            conditions: Conditions::default(),
            pob: None,
            skill_set_selection: Vec::new(),
            gem_choices: BTreeMap::new(),
            acquired: Vec::new(),
            progress: None,
            tree_stage: 0,
        }
    }
}

impl Versioned for SlotState {
    fn format_version(&self) -> u32 {
        self.format_version
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PobRaw {
    pub raw: String,
    pub imported_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GemChoice {
    pub act: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotProgress {
    pub max: StepPos,
    pub display: StepPos,
    pub last_area: Option<AreaId>,
}

impl Default for SlotProgress {
    fn default() -> Self {
        Self {
            max: StepPos {
                step: StepId(String::new()),
                act: 1,
            },
            display: StepPos {
                step: StepId(String::new()),
                act: 1,
            },
            last_area: None,
        }
    }
}

/// `state_dir`는 `state` 하위 폴더가 아닌 사용자 데이터 루트다.
pub fn slot_path(state_dir: &Path, n: u8) -> Result<PathBuf, StoreError> {
    if !(1..=9).contains(&n) {
        return Err(StoreError::SlotOutOfRange(n));
    }
    Ok(state_dir
        .join("state")
        .join("slots")
        .join(format!("{n}.json")))
}
