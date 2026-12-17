use std::{
    collections::{BTreeMap, BTreeSet},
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
    timer::CampaignTimer,
};

pub const SLOT_FORMAT: u32 = 2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeSelectionOrigin(bool);

impl SlotState {
    /// Progress is compared with the current guide's starting position at runtime.
    pub fn is_default_content(&self) -> bool {
        let Self {
            format_version: _,
            character_name,
            guide_name,
            last_level,
            last_league,
            conditions,
            pob,
            skill_set_selection,
            gem_cut_only_eligible,
            tree_selection,
            tree_selection_origin: _,
            gem_choices,
            acquired,
            permanent_bonuses,
            progress: _,
            tree_stage,
            campaign_timer,
        } = self;
        let default = Self::default();
        character_name == &default.character_name
            && guide_name == &default.guide_name
            && last_level == &default.last_level
            && last_league == &default.last_league
            && conditions == &default.conditions
            && pob == &default.pob
            && skill_set_selection == &default.skill_set_selection
            && gem_cut_only_eligible == &default.gem_cut_only_eligible
            && tree_selection == &default.tree_selection
            && gem_choices == &default.gem_choices
            && acquired == &default.acquired
            && permanent_bonuses == &default.permanent_bonuses
            && tree_stage == &default.tree_stage
            && campaign_timer == &default.campaign_timer
    }

    /// True while the file had no `tree_selection` and its PoB is still unparsed.
    pub fn tree_selection_missing(&self) -> bool {
        self.tree_selection_origin.0
    }

    /// Fills a field-less legacy slot with every tree checked. An explicit selection,
    /// even an invalid one, is never replaced.
    pub fn fill_missing_tree_selection(&mut self, pob: &Pob) {
        if self.tree_selection_origin.0 {
            self.tree_selection = initial_tree_selection(pob);
            self.tree_selection_origin = TreeSelectionOrigin::default();
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SlotState {
    pub format_version: u32,
    pub character_name: String,
    /// The name the user gave this guide; empty until renamed.
    pub guide_name: String,
    pub last_level: Option<u32>,
    /// League version of the game when this slot's character last levelled, such as `3.27`.
    pub last_league: Option<String>,
    pub conditions: Conditions,
    pub pob: Option<PobRaw>,
    pub skill_set_selection: Vec<bool>,
    pub gem_cut_only_eligible: bool,
    pub tree_selection: Vec<bool>,
    /// Remembers that a legacy file had no `tree_selection`. Opaque: only reading a file can
    /// set it, and only [`SlotState::fill_missing_tree_selection`] clears it.
    pub tree_selection_origin: TreeSelectionOrigin,
    pub gem_choices: BTreeMap<GemId, GemChoice>,
    pub acquired: Vec<GemId>,
    pub permanent_bonuses: BTreeSet<String>,
    pub progress: Option<SlotProgress>,
    pub tree_stage: u32,
    pub campaign_timer: CampaignTimer,
}

impl Default for SlotState {
    fn default() -> Self {
        Self {
            format_version: SLOT_FORMAT,
            character_name: String::new(),
            guide_name: String::new(),
            last_level: None,
            last_league: None,
            conditions: Conditions::default(),
            pob: None,
            skill_set_selection: Vec::new(),
            gem_cut_only_eligible: false,
            tree_selection: Vec::new(),
            tree_selection_origin: TreeSelectionOrigin::default(),
            gem_choices: BTreeMap::new(),
            acquired: Vec::new(),
            permanent_bonuses: BTreeSet::new(),
            progress: None,
            tree_stage: 0,
            campaign_timer: CampaignTimer::default(),
        }
    }
}

#[derive(Deserialize)]
struct StoredSlot {
    #[serde(deserialize_with = "deserialize_slot_format")]
    format_version: u32,
    character_name: String,
    #[serde(default)]
    guide_name: String,
    #[serde(default)]
    last_level: Option<u32>,
    #[serde(default)]
    last_league: Option<String>,
    conditions: Conditions,
    pob: Option<PobRaw>,
    skill_set_selection: Vec<bool>,
    #[serde(default)]
    gem_cut_only_eligible: bool,
    #[serde(default, deserialize_with = "read_tree_selection")]
    tree_selection: Option<Vec<bool>>,
    gem_choices: BTreeMap<GemId, GemChoice>,
    acquired: Vec<GemId>,
    #[serde(default)]
    permanent_bonuses: BTreeSet<String>,
    progress: Option<SlotProgress>,
    tree_stage: u32,
    #[serde(default)]
    campaign_timer: CampaignTimer,
}

fn read_tree_selection<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<bool>>, D::Error> {
    Vec::deserialize(d).map(Some)
}

impl<'de> Deserialize<'de> for SlotState {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = StoredSlot::deserialize(d)?;
        Ok(Self {
            format_version: s.format_version,
            character_name: s.character_name,
            guide_name: s.guide_name,
            last_level: s.last_level,
            last_league: s.last_league,
            conditions: s.conditions,
            pob: s.pob,
            skill_set_selection: s.skill_set_selection,
            gem_cut_only_eligible: s.gem_cut_only_eligible,
            tree_selection_origin: TreeSelectionOrigin(s.tree_selection.is_none()),
            tree_selection: s.tree_selection.unwrap_or_default(),
            gem_choices: s.gem_choices,
            acquired: s.acquired,
            permanent_bonuses: s.permanent_bonuses,
            progress: s.progress,
            tree_stage: s.tree_stage,
            campaign_timer: s.campaign_timer,
        })
    }
}

impl Serialize for SlotState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut slot = serializer.serialize_struct(
            "SlotState",
            10 + usize::from(!self.tree_selection_origin.0)
                + usize::from(!self.guide_name.is_empty())
                + usize::from(self.last_level.is_some())
                + usize::from(self.last_league.is_some())
                + usize::from(self.gem_cut_only_eligible)
                + usize::from(!self.permanent_bonuses.is_empty()),
        )?;
        slot.serialize_field("format_version", &self.format_version)?;
        slot.serialize_field("character_name", &self.character_name)?;
        if !self.guide_name.is_empty() {
            slot.serialize_field("guide_name", &self.guide_name)?;
        }
        if let Some(level) = self.last_level {
            slot.serialize_field("last_level", &level)?;
        }
        if let Some(league) = &self.last_league {
            slot.serialize_field("last_league", league)?;
        }
        slot.serialize_field("conditions", &self.conditions)?;
        slot.serialize_field("pob", &self.pob)?;
        slot.serialize_field("skill_set_selection", &self.skill_set_selection)?;
        if self.gem_cut_only_eligible {
            slot.serialize_field("gem_cut_only_eligible", &self.gem_cut_only_eligible)?;
        }
        if !self.tree_selection_origin.0 {
            slot.serialize_field("tree_selection", &self.tree_selection)?;
        }
        slot.serialize_field("gem_choices", &self.gem_choices)?;
        slot.serialize_field("acquired", &self.acquired)?;
        slot.serialize_field("progress", &self.progress)?;
        slot.serialize_field("tree_stage", &self.tree_stage)?;
        slot.serialize_field("campaign_timer", &self.campaign_timer)?;
        if !self.permanent_bonuses.is_empty() {
            slot.serialize_field("permanent_bonuses", &self.permanent_bonuses)?;
        }
        slot.end()
    }
}

impl Versioned for SlotState {
    const SUPPORTED_FORMAT: u32 = SLOT_FORMAT;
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
            Self::Act(act) if *act > 0 => choice.serialize_field("act", act)?,
            Self::Act(_) => {
                return Err(serde::ser::Error::custom(
                    "젬 선택 막은 1 이상이어야 합니다",
                ));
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
                formatter.write_str("exactly one of {\"act\":1..=255} or {\"skip\":true}")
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
                            if act == 0 {
                                return Err(de::Error::custom("젬 선택 막은 1 이상이어야 합니다"));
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

fn deserialize_slot_format<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    match u32::deserialize(deserializer)? {
        1 | SLOT_FORMAT => Ok(SLOT_FORMAT),
        _ => Err(serde::de::Error::custom("지원하지 않는 슬롯 형식입니다")),
    }
}

/// Initial choices are document positions, independent of the PoB editor's active tab.
pub fn initial_skill_selection(pob: &Pob) -> Vec<bool> {
    vec![true; pob.skill_sets.len()]
}

pub fn initial_tree_selection(pob: &Pob) -> Vec<bool> {
    vec![true; pob.specs.len()]
}

pub fn validate_tree_selection(selection: &[bool], pob: &Pob) -> Result<(), String> {
    if selection.len() != pob.specs.len() {
        return Err(format!(
            "저장된 트리 선택 수({})와 PoB 트리 수({})가 다릅니다",
            selection.len(),
            pob.specs.len()
        ));
    }
    Ok(())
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

#[test]
fn default_content_checks_each_tracked_field() {
    let blank = SlotState {
        format_version: 0,
        tree_selection_origin: TreeSelectionOrigin(true),
        ..Default::default()
    };
    assert!(blank.is_default_content());
    let changes: &[fn(&mut SlotState)] = &[
        |s| s.character_name = "hero".into(),
        |s| s.guide_name = "guide".into(),
        |s| s.last_level = Some(1),
        |s| s.last_league = Some("league".into()),
        |s| s.conditions.library = !s.conditions.library,
        |s| {
            s.pob = Some(PobRaw {
                raw: "build".into(),
                imported_at: String::new(),
            })
        },
        |s| s.skill_set_selection.push(false),
        |s| s.gem_cut_only_eligible = true,
        |s| s.tree_selection.push(false),
        |s| {
            s.gem_choices.insert("gem".into(), GemChoice::Skip);
        },
        |s| s.acquired.push("gem".into()),
        |s| {
            s.permanent_bonuses.insert("bonus".into());
        },
        |s| s.tree_stage = 1,
        |s| {
            s.campaign_timer.start(|| "start".into());
        },
    ];
    for change in changes {
        let mut state = SlotState::default();
        change(&mut state);
        assert!(!state.is_default_content(), "{state:?}");
    }
}
