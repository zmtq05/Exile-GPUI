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
    gear::SavedGear,
    guide::Conditions,
    ids::{GemId, OfferId},
    pob::Pob,
    progress::Progress,
    timer::CampaignTimer,
};

pub const SLOT_FORMAT: u32 = 2;
pub const SLOT_COUNT: u8 = 9;
pub const SLOT_NUMBERS: std::ops::RangeInclusive<u8> = 1..=SLOT_COUNT;

impl SlotState {
    pub fn fresh_run(&self) -> Self {
        let Self {
            format_version: _,
            character_name: _,
            guide_name,
            last_level: _,
            last_league: _,
            conditions,
            pob,
            skill_set_selection,
            gem_cut_only_eligible,
            tree_selection,
            gem_choices,
            acquired: _,
            claimed_rewards: _,
            permanent_bonuses: _,
            gear: _,
            progress: _,
            area_hides_guide: _,
            tree_stage: _,
            campaign_timer: _,
        } = self;
        Self {
            guide_name: guide_name.clone(),
            conditions: *conditions,
            pob: pob.clone(),
            skill_set_selection: skill_set_selection.clone(),
            gem_cut_only_eligible: *gem_cut_only_eligible,
            tree_selection: tree_selection.clone(),
            gem_choices: gem_choices.clone(),
            ..Self::default()
        }
    }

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
            gem_choices,
            acquired,
            claimed_rewards,
            permanent_bonuses,
            gear,
            progress: _,
            area_hides_guide: _,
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
            && claimed_rewards == &default.claimed_rewards
            && permanent_bonuses == &default.permanent_bonuses
            && gear == &default.gear
            && tree_stage == &default.tree_stage
            && campaign_timer == &default.campaign_timer
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotState {
    #[serde(deserialize_with = "deserialize_slot_format")]
    pub format_version: u32,
    pub character_name: String,
    /// The name the user gave this guide; empty until renamed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub guide_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_level: Option<u32>,
    /// League version of the game when this slot's character last levelled, such as `3.27`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_league: Option<String>,
    pub conditions: Conditions,
    pub pob: Option<PobRaw>,
    pub skill_set_selection: Vec<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gem_cut_only_eligible: bool,
    #[serde(default)]
    pub tree_selection: Vec<bool>,
    pub gem_choices: BTreeMap<GemId, GemChoice>,
    pub acquired: Vec<GemId>,
    /// 가이드 진행으로 자동 획득한 젬과 그때 사용한 퀘스트 보상.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub claimed_rewards: BTreeMap<GemId, OfferId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub permanent_bonuses: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "SavedGear::is_empty")]
    pub gear: SavedGear,
    #[serde(default, deserialize_with = "null_as_no_position")]
    #[serde(skip_serializing_if = "Progress::is_empty")]
    pub progress: Progress,
    /// 마지막 지역이 맵이나 전직 시험이라 가이드를 숨겼는지. 지역 이름만으로는 알 수 없는 곳이 있어
    /// 판단을 저장한다.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub area_hides_guide: bool,
    pub tree_stage: u32,
    #[serde(default)]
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
            gem_choices: BTreeMap::new(),
            acquired: Vec::new(),
            claimed_rewards: BTreeMap::new(),
            permanent_bonuses: BTreeSet::new(),
            gear: SavedGear::new(),
            progress: Progress::default(),
            area_hides_guide: false,
            tree_stage: 0,
            campaign_timer: CampaignTimer::default(),
        }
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

/// 가이드 위치가 없는 슬롯은 `null`로 저장돼 있을 수 있다.
fn null_as_no_position<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Progress, D::Error> {
    Option::deserialize(deserializer).map(Option::unwrap_or_default)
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

/// `state_dir`는 `state` 하위 폴더가 아닌 사용자 데이터 루트다.
pub fn slot_path(state_dir: &Path, n: u8) -> Result<PathBuf, StoreError> {
    if !SLOT_NUMBERS.contains(&n) {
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
            s.claimed_rewards.insert("gem".into(), "offer".into());
        },
        |s| {
            s.permanent_bonuses.insert("bonus".into());
        },
        |s| {
            s.gear
                .insert(crate::gear::GearSlot::Helmet, "helmet".into());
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
