use super::Versioned;
use crate::{
    cheatsheets::{RewardRank, RewardRanks, default_reward_ranks},
    map_info::{MapModOverrides, ModDanger, find_rule},
};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use std::path::{Path, PathBuf};

pub const DEFAULT_PRESET_ID: &str = "default";
pub const DEFAULT_PRESET_NAME: &str = "기본";
pub const MAX_PRESETS: usize = 9;
pub const MAX_PRESET_NAME_CHARS: usize = 24;
pub const MAP_MOD_PRESETS_FILE: &str = "map_mod_presets.json";
pub const BETRAYAL_PRESETS_FILE: &str = "betrayal_presets.json";

pub fn map_mod_presets_path(state_dir: &Path) -> PathBuf {
    state_dir.join(MAP_MOD_PRESETS_FILE)
}
pub fn betrayal_presets_path(state_dir: &Path) -> PathBuf {
    state_dir.join(BETRAYAL_PRESETS_FILE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PresetError {
    #[error("프리셋 이름을 입력하세요.")]
    EmptyName,
    #[error("프리셋 이름은 {MAX_PRESET_NAME_CHARS}자까지 입력할 수 있습니다.")]
    NameTooLong,
    #[error("프리셋은 최대 {MAX_PRESETS}개까지 만들 수 있습니다.")]
    Full,
    #[error("프리셋을 찾을 수 없습니다.")]
    NotFound,
    #[error("기본 프리셋은 삭제할 수 없습니다.")]
    CannotDeleteDefault,
    #[error("알 수 없는 지도 모드입니다.")]
    UnknownMapMod,
}

/// 프리셋 파일의 내용. 이전 버전이 읽지 못하는 값이 생기면 `FORMAT`을 올려, 그 버전이 파일을
/// 손상으로 보고 치우는 대신 읽기 전용으로 두게 한다.
pub trait PresetData {
    const FORMAT: u32;

    fn migrate(&mut self, _from: u32) {}
}

impl PresetData for MapModOverrides {
    const FORMAT: u32 = 2;

    fn migrate(&mut self, from: u32) {
        if from == 1 {
            // 분리된 위험 요소에는 기존의 치명 등급만 이어받는다.
            for (group, id) in [
                ("rare_monsters", "rare_volatile_cores"),
                ("area_hazards", "monster_grasping_vines"),
            ] {
                if self.get(group) == Some(&ModDanger::Critical) {
                    self.entry(id.into()).or_insert(ModDanger::Critical);
                }
            }
        }
    }
}

/// 2: 기피 순위(4)가 생겼다.
impl PresetData for Option<RewardRanks> {
    const FORMAT: u32 = 2;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetEntry<T> {
    pub id: String,
    pub name: String,
    pub data: T,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PresetBook<T> {
    pub format_version: u32,
    pub active: String,
    pub presets: Vec<PresetEntry<T>>,
}

impl<T: PresetData> Versioned for PresetBook<T> {
    const SUPPORTED_FORMAT: u32 = T::FORMAT;
}

impl<T: PresetData + Default> Default for PresetBook<T> {
    fn default() -> Self {
        Self {
            format_version: T::FORMAT,
            active: DEFAULT_PRESET_ID.into(),
            presets: vec![PresetEntry {
                id: DEFAULT_PRESET_ID.into(),
                name: DEFAULT_PRESET_NAME.into(),
                data: T::default(),
            }],
        }
    }
}

impl<'de, T: PresetData + Deserialize<'de>> Deserialize<'de> for PresetBook<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Stored<T> {
            format_version: u32,
            active: String,
            presets: Vec<PresetEntry<T>>,
        }
        let Stored {
            format_version,
            active,
            mut presets,
        } = Stored::<T>::deserialize(deserializer)?;
        if !(1..=T::FORMAT).contains(&format_version) {
            return Err(D::Error::custom("지원하지 않는 프리셋 형식입니다"));
        }
        if !(1..=MAX_PRESETS).contains(&presets.len()) {
            return Err(D::Error::custom("프리셋 개수가 잘못되었습니다"));
        }
        let mut ids = std::collections::BTreeSet::new();
        for entry in &mut presets {
            if !ids.insert(entry.id.as_str()) {
                return Err(D::Error::custom("프리셋 ID가 중복됩니다"));
            }
            entry.data.migrate(format_version);
        }
        if !ids.contains(DEFAULT_PRESET_ID) || !ids.contains(active.as_str()) {
            return Err(D::Error::custom("기본 또는 활성 프리셋이 없습니다"));
        }
        Ok(Self {
            format_version: T::FORMAT,
            active,
            presets,
        })
    }
}

fn checked_name(name: &str) -> Result<&str, PresetError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(PresetError::EmptyName);
    }
    if name.chars().count() > MAX_PRESET_NAME_CHARS {
        return Err(PresetError::NameTooLong);
    }
    Ok(name)
}

impl<T> PresetBook<T> {
    pub fn active_id(&self) -> &str {
        &self.active
    }
    fn index(&self, id: &str) -> Result<usize, PresetError> {
        self.presets
            .iter()
            .position(|p| p.id == id)
            .ok_or(PresetError::NotFound)
    }
    pub fn active(&self) -> &PresetEntry<T> {
        &self.presets[self.index(&self.active).expect("활성 프리셋")]
    }
    pub fn active_mut(&mut self) -> &mut PresetEntry<T> {
        let i = self.index(&self.active).expect("활성 프리셋");
        &mut self.presets[i]
    }
    pub fn presets(&self) -> &[PresetEntry<T>] {
        &self.presets
    }
    pub fn can_add(&self) -> bool {
        self.presets.len() < MAX_PRESETS
    }
    pub fn select(&mut self, id: &str) -> Result<bool, PresetError> {
        self.index(id)?;
        if self.active == id {
            return Ok(false);
        }
        id.clone_into(&mut self.active);
        Ok(true)
    }
    pub fn add(&mut self, name: &str, data: T) -> Result<String, PresetError> {
        let name = checked_name(name)?;
        if !self.can_add() {
            return Err(PresetError::Full);
        }
        let id = (1..)
            .map(|n| format!("p{n}"))
            .find(|id| self.index(id).is_err())
            .unwrap();
        self.presets.push(PresetEntry {
            id: id.clone(),
            name: name.into(),
            data,
        });
        self.active.clone_from(&id);
        Ok(id)
    }
    /// 원본이 활성 프리셋일 때만 복사본을 활성으로 바꾼다.
    pub fn duplicate(&mut self, source_id: &str, name: &str) -> Result<String, PresetError>
    where
        T: Clone,
    {
        let source = &self.presets[self.index(source_id)?];
        let previous = (source_id != self.active).then(|| self.active.clone());
        let id = self.add(name, source.data.clone())?;
        if let Some(previous) = previous {
            self.active = previous;
        }
        Ok(id)
    }
    pub fn rename(&mut self, id: &str, name: &str) -> Result<bool, PresetError> {
        let name = checked_name(name)?;
        let i = self.index(id)?;
        let current = &mut self.presets[i].name;
        if current == name {
            return Ok(false);
        }
        name.clone_into(current);
        Ok(true)
    }
    pub fn delete(&mut self, id: &str) -> Result<(), PresetError> {
        if id == DEFAULT_PRESET_ID {
            return Err(PresetError::CannotDeleteDefault);
        }
        let i = self.index(id)?;
        self.presets.remove(i);
        if self.active == id {
            self.active = DEFAULT_PRESET_ID.into()
        }
        Ok(())
    }
    pub fn can_reset(&self, id: &str) -> bool
    where
        T: Default + PartialEq,
    {
        self.index(id)
            .is_ok_and(|i| self.presets[i].data != T::default())
    }
    pub fn reset(&mut self, id: &str) -> Result<bool, PresetError>
    where
        T: Default + PartialEq,
    {
        let i = self.index(id)?;
        let data = &mut self.presets[i].data;
        let default = T::default();
        if *data == default {
            return Ok(false);
        }
        *data = default;
        Ok(true)
    }
}

pub type MapModPresets = PresetBook<MapModOverrides>;
pub type BetrayalPresets = PresetBook<Option<RewardRanks>>;

impl MapModPresets {
    pub fn set_active_danger(
        &mut self,
        id: &str,
        danger: Option<ModDanger>,
    ) -> Result<bool, PresetError> {
        let rule = find_rule(id).ok_or(PresetError::UnknownMapMod)?;
        let data = &mut self.active_mut().data;
        Ok(match danger {
            Some(value) if value != rule.default_danger => {
                data.insert(id.into(), value) != Some(value)
            }
            Some(_) | None => data.remove(id).is_some(),
        })
    }
}

impl BetrayalPresets {
    pub fn set_active_rank(&mut self, key: String, rank: Option<RewardRank>) -> bool {
        let data = &mut self.active_mut().data;

        let ranks = match data {
            Some(ranks) => ranks,
            None => {
                let defaults = default_reward_ranks();
                if defaults.get(&key).copied() == rank {
                    return false;
                }
                data.insert(defaults)
            }
        };
        match rank {
            Some(value) => ranks.insert(key, value) != Some(value),
            None => ranks.remove(&key).is_some(),
        }
    }
}
