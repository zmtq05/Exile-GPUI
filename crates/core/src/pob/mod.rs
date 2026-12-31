//! Offline PoB decoding, XML interpretation, and pack-backed gem resolution.
//!
//! Network acquisition belongs to the caller. Skill sets and tree specs retain
//! document order; the active skill-set value is an ID, not a vector index.

pub mod decode;
pub mod gems;
pub mod link;
pub mod milestones;
pub mod notes;
pub mod xml;

use std::collections::{BTreeMap, BTreeSet};

use crate::datapack::DataPack;
use crate::game::Game;
use crate::guide::Bandit;
use crate::ids::{AscendancyId, ClassId, GemId};

const ACT_WORDS: [&str; 3] = ["acts", "act", "액트"];
const LEVEL_WORDS: [&str; 7] = ["levels", "level", "lvls", "lvl", "lv", "레벨", "렙"];

fn split_leading_digits(text: &str) -> Option<(&str, &str)> {
    let end = text.bytes().take_while(u8::is_ascii_digit).count();
    (end > 0).then(|| text.split_at(end))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pob {
    pub game: Game,
    pub class: ClassId,
    pub ascendancy: Option<AscendancyId>,
    pub bandit: Bandit,
    pub active_skill_set: Option<u32>,
    /// PoB's main skill group, from `mainSocketGroup`.
    pub main_group: Option<MainGroup>,
    pub skill_sets: Vec<SkillSet>,
    pub active_spec: Option<usize>,
    pub specs: Vec<TreeSpec>,
    pub warnings: Vec<PobWarning>,
}

/// Keep the displayed title and its PoB loadout IDs in sync when a title is replaced.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct LoadoutTitle {
    text: String,
    ids: Option<BTreeSet<Box<str>>>,
}

impl LoadoutTitle {
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl From<String> for LoadoutTitle {
    fn from(text: String) -> Self {
        let ids = milestones::parse_loadout_ids(&text);
        Self { text, ids }
    }
}

impl From<&str> for LoadoutTitle {
    fn from(text: &str) -> Self {
        Self::from(text.to_owned())
    }
}

impl std::ops::Deref for LoadoutTitle {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSet {
    pub id: u32,
    pub title: LoadoutTitle,
    pub groups: Vec<SkillGroup>,
}

impl SkillSet {
    fn index_by_id(sets: &[Self], id: u32) -> Option<usize> {
        sets.iter().position(|set| set.id == id)
    }

    pub(crate) fn enabled_groups(&self) -> impl Iterator<Item = &SkillGroup> {
        self.groups.iter().filter(|group| group.enabled)
    }

    pub(crate) fn enabled_gems(&self) -> impl Iterator<Item = &PobGem> {
        self.enabled_groups().flat_map(SkillGroup::enabled_gems)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillGroup {
    pub enabled: bool,
    pub label: String,
    pub slot: Option<String>,
    pub gems: Vec<PobGem>,
}

impl SkillGroup {
    pub(crate) fn enabled_gems(&self) -> impl Iterator<Item = &PobGem> {
        self.gems.iter().filter(|gem| gem.enabled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PobGem {
    pub level: Option<u32>,
    pub name_spec: String,
    pub xml_gem_id: Option<String>,
    pub gem: Option<GemId>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSpec {
    pub title: LoadoutTitle,
    pub tree_version: String,
    pub nodes: BTreeSet<u32>,
    pub mastery_effects: BTreeMap<u32, u32>,
    pub class_id: u32,
    pub ascendancy_id: u32,
    /// 이 트리로 넘어갈 레벨. 앞 트리보다 늦게 끝나지 않는 트리와 점수를 셀 수 없는 트리는 `None`이다.
    pub start_level: Option<u32>,
}

/// Where PoB's main skill sits: the group that `mainSocketGroup` names, and the group's
/// 1-based `mainActiveSkill`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainGroup {
    /// Index into [`Pob::skill_sets`].
    pub set: usize,
    /// Index into that set's kept groups.
    pub group: usize,
    /// 1-based position in PoB's list of the group's active skills.
    pub active_skill: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PobWarning {
    pub name_spec: String,
}

impl Pob {
    pub fn active_skill_set_index(&self) -> Option<usize> {
        SkillSet::index_by_id(&self.skill_sets, self.active_skill_set?)
    }

    /// The gem behind PoB's main skill, when PoB picked the group's first active skill.
    ///
    /// `mainActiveSkill` counts granted effects, not gems, and one gem can grant several (a Vaal
    /// gem, Frozen Legion with Frozen Sweep). The pack doesn't list effects, so a later pick, or
    /// a gem the pack doesn't know before the first active gem, gives `None`.
    pub fn main_skill<'a>(&'a self, pack: &DataPack) -> Option<&'a GemId> {
        let MainGroup {
            set,
            group,
            active_skill,
        } = self.main_group?;
        if active_skill != 1 {
            return None;
        }
        for gem in self.skill_sets.get(set)?.groups.get(group)?.enabled_gems() {
            let id = gem.gem.as_ref()?;
            if !pack.gems.get(id)?.support {
                return Some(id);
            }
        }
        None
    }
}

pub fn parse(raw: &str, pack: &DataPack) -> Result<Pob, PobError> {
    xml::parse_xml(&decode::decode(raw)?, pack)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkFailure {
    Timeout,
    Transport,
    Http(u16),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PobError {
    #[error("PoB 입력이 비어 있습니다")]
    Empty,
    #[error("pobb.in 링크가 아닙니다")]
    InvalidLink,
    #[error("링크에서 코드를 받지 못했습니다. 코드를 직접 붙여넣으세요")]
    Network(NetworkFailure),
    #[error("pobb.in 링크를 찾지 못했습니다")]
    NotFound,
    #[error("PoB 크기 제한 {limit}바이트를 초과했습니다")]
    TooLarge { limit: usize },
    #[error("PoB base64 코드의 바이트 위치 {offset}이 잘못되었습니다")]
    Base64 { offset: usize },
    #[error("PoB zlib 코드를 풀지 못했습니다")]
    Zlib,
    #[error("{}용 PoB입니다. 현재 설정된 게임은 {}입니다", .found.label(), .expected.label())]
    GameMismatch { expected: Game, found: Game },
    #[error("PoB XML을 해석하지 못했습니다 (줄 {line}, 열 {column})")]
    Xml {
        line: u32,
        column: u32,
        message: String,
    },
    #[error("옛 PoB 형식은 지원하지 않습니다. 현재 PoB Community에서 다시 내보내세요")]
    NoSkillSet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PobbinRef {
    pub user: Option<String>,
    pub id: String,
}
