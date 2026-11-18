use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, MapAccess, Visitor},
    ser::SerializeStruct,
};

use super::{StoreError, Versioned};
use crate::{
    guide::Conditions,
    ids::{AreaId, GemId, StepId},
    pob::Pob,
    progress::StepPos,
};

pub const SLOT_FORMAT: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotState {
    #[serde(deserialize_with = "deserialize_slot_format")]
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
            format_version: SLOT_FORMAT,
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
    const SUPPORTED_FORMAT: u32 = SLOT_FORMAT;

    fn format_version(&self) -> u32 {
        self.format_version
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PobRaw {
    pub raw: String,
    pub imported_at: String,
}

/// Absence from `gem_choices` means automatic selection, not `Skip`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GemChoice {
    Act(u8),
    Skip,
}

impl Serialize for GemChoice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut choice = serializer.serialize_struct("GemChoice", 1)?;
        match self {
            Self::Act(act) if (1..=10).contains(act) => choice.serialize_field("act", act)?,
            Self::Act(_) => {
                return Err(serde::ser::Error::custom("젬 선택 막은 1~10이어야 합니다"));
            }
            Self::Skip => choice.serialize_field("skip", &true)?,
        }
        choice.end()
    }
}

impl<'de> Deserialize<'de> for GemChoice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(field_identifier, rename_all = "lowercase")]
        enum Field {
            Act,
            Skip,
        }

        struct ChoiceVisitor;

        impl<'de> Visitor<'de> for ChoiceVisitor {
            type Value = GemChoice;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("exactly one of {\"act\":1..10} or {\"skip\":true}")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut choice = None;
                while let Some(field) = map.next_key::<Field>()? {
                    if choice.is_some() {
                        return Err(de::Error::custom(
                            "젬 선택에는 act 또는 skip 하나만 허용됩니다",
                        ));
                    }
                    choice = Some(match field {
                        Field::Act => {
                            let act = map.next_value::<u8>()?;
                            if !(1..=10).contains(&act) {
                                return Err(de::Error::custom("젬 선택 막은 1~10이어야 합니다"));
                            }
                            GemChoice::Act(act)
                        }
                        Field::Skip => {
                            if !map.next_value::<bool>()? {
                                return Err(de::Error::custom("skip은 true여야 합니다"));
                            }
                            GemChoice::Skip
                        }
                    });
                }
                choice.ok_or_else(|| de::Error::custom("명시적 젬 선택이 비어 있습니다"))
            }
        }

        deserializer.deserialize_map(ChoiceVisitor)
    }
}

/// V1 changes only the in-memory version; reading never writes the source file.
fn deserialize_slot_format<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    match u32::deserialize(deserializer)? {
        1 | SLOT_FORMAT => Ok(SLOT_FORMAT),
        _ => Err(serde::de::Error::custom("지원하지 않는 슬롯 형식입니다")),
    }
}

/// Select the active set's document position, falling back to the first set.
///
/// Import callers must warn when `pob.active_skill_set_index().is_none()`.
/// That is an import warning, not an unknown-gem `PobWarning`.
pub fn initial_skill_selection(pob: &Pob) -> Vec<bool> {
    let mut selection = vec![false; pob.skill_sets.len()];
    if let Some(selected) = selection.get_mut(pob.active_skill_set_index().unwrap_or(0)) {
        *selected = true;
    }
    selection
}

/// Validate before PoB-dependent planning. On error, report it and stop only
/// that planning; retain the saved selection and raw PoB. All-false is valid.
pub fn validate_skill_selection(selection: &[bool], pob: &Pob) -> Result<(), String> {
    if selection.len() != pob.skill_sets.len() {
        return Err(format!(
            "저장된 스킬 세트 선택 수({})와 PoB 스킬 세트 수({})가 다릅니다",
            selection.len(),
            pob.skill_sets.len()
        ));
    }
    Ok(())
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
