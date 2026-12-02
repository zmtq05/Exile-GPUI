use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::de::{self, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone, PartialEq)]
pub struct TreeData {
    pub nodes: BTreeMap<u32, Node>,
    pub groups: BTreeMap<u32, Group>,
    pub orbit_radii: Vec<f32>,
    pub skills_per_orbit: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: u32,
    pub group: Option<u32>,
    pub orbit: u32,
    pub orbit_index: u32,
    pub out: Vec<u32>,
    pub kind: NodeKind,
    pub mastery_effects: Vec<u32>,
    pub ascendancy: Option<String>,
    pub is_bloodline: bool,
    pub is_multiple_choice_option: bool,
    pub is_free_allocate: bool,
    pub is_ascendancy_start: bool,
    pub cluster_child: bool,
}

impl Node {
    /// PoB의 효과 ID를 트리 자료에 나열된 1부터 시작하는 순번으로 바꾼다.
    pub fn mastery_ordinal(&self, effect: u32) -> Option<usize> {
        if self.kind != NodeKind::Mastery {
            return None;
        }
        self.mastery_effects
            .iter()
            .position(|&id| id == effect)
            .map(|index| index + 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    ClassStart,
    Mastery,
    Keystone,
    Notable,
    Normal,
}

impl NodeKind {
    pub fn radius(self) -> f32 {
        match self {
            Self::ClassStart => 200.0,
            Self::Mastery | Self::Keystone => 100.0,
            Self::Notable => 60.0,
            Self::Normal => 40.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Group {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, thiserror::Error)]
pub enum TreeDataError {
    #[error("트리 자료를 읽을 수 없습니다: {} ({source})", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("트리 JSON이 올바르지 않습니다: {0}")]
    Json(#[from] serde_json::Error),
}

impl TreeData {
    pub fn from_json(bytes: &[u8]) -> Result<TreeData, TreeDataError> {
        let raw: TreeJson = serde_json::from_slice(bytes)?;
        Ok(TreeData {
            nodes: raw.nodes,
            groups: raw.groups,
            orbit_radii: raw.constants.orbit_radii,
            skills_per_orbit: raw.constants.skills_per_orbit,
        })
    }

    pub fn load(path: &Path) -> Result<TreeData, TreeDataError> {
        let bytes = fs::read(path).map_err(|source| TreeDataError::Io {
            path: path.to_owned(),
            source,
        })?;
        Self::from_json(&bytes)
    }
}

pub fn is_cluster(id: u32, data: &TreeData) -> bool {
    id >= 65536 || data.nodes.get(&id).is_some_and(|node| node.cluster_child)
}

#[derive(Deserialize)]
struct TreeJson {
    #[serde(deserialize_with = "read_nodes")]
    nodes: BTreeMap<u32, Node>,
    groups: BTreeMap<u32, Group>,
    constants: Constants,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Constants {
    orbit_radii: Vec<f32>,
    skills_per_orbit: Vec<u32>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NodeJson {
    group: Option<u32>,
    orbit: u32,
    orbit_index: u32,
    #[serde(deserialize_with = "read_out")]
    out: Vec<u32>,
    #[serde(deserialize_with = "present")]
    class_start_index: bool,
    is_mastery: bool,
    mastery_effects: Vec<MasteryEffectJson>,
    is_keystone: bool,
    is_notable: bool,
    ascendancy_name: Option<String>,
    is_bloodline: bool,
    is_multiple_choice_option: bool,
    is_free_allocate: bool,
    is_ascendancy_start: bool,
    expansion_jewel: Option<ExpansionJewel>,
}

impl NodeJson {
    fn into_node(self, id: u32) -> Node {
        let kind = if self.class_start_index {
            NodeKind::ClassStart
        } else if self.is_mastery {
            NodeKind::Mastery
        } else if self.is_keystone {
            NodeKind::Keystone
        } else if self.is_notable {
            NodeKind::Notable
        } else {
            NodeKind::Normal
        };
        Node {
            id,
            group: self.group,
            orbit: self.orbit,
            orbit_index: self.orbit_index,
            out: self.out,
            kind,
            mastery_effects: if kind == NodeKind::Mastery {
                self.mastery_effects
                    .into_iter()
                    .map(|effect| effect.effect)
                    .collect()
            } else {
                Vec::new()
            },
            ascendancy: self.ascendancy_name,
            is_bloodline: self.is_bloodline,
            is_multiple_choice_option: self.is_multiple_choice_option,
            is_free_allocate: self.is_free_allocate,
            is_ascendancy_start: self.is_ascendancy_start,
            cluster_child: self.expansion_jewel.is_some_and(|jewel| jewel.parent),
        }
    }
}

#[derive(Deserialize)]
struct MasteryEffectJson {
    effect: u32,
}

#[derive(Deserialize)]
struct ExpansionJewel {
    #[serde(default, deserialize_with = "present")]
    parent: bool,
}

fn present<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    IgnoredAny::deserialize(d).map(|_| true)
}

#[derive(Deserialize)]
#[serde(transparent)]
struct JsonText<'a>(#[serde(borrow)] Cow<'a, str>);

fn parse_id<E: de::Error>(text: &str) -> Result<u32, E> {
    text.parse()
        .map_err(|_| E::invalid_value(de::Unexpected::Str(text), &"숫자 노드 번호"))
}

fn read_nodes<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<u32, Node>, D::Error> {
    struct Nodes;
    impl<'de> Visitor<'de> for Nodes {
        type Value = BTreeMap<u32, Node>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("트리 노드 맵")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut nodes = BTreeMap::new();
            while let Some(JsonText(key)) = map.next_key()? {
                if key == "root" {
                    map.next_value::<IgnoredAny>()?;
                } else {
                    let id = parse_id(&key)?;
                    let node: NodeJson = map.next_value()?;
                    if nodes.insert(id, node.into_node(id)).is_some() {
                        return Err(de::Error::custom(format_args!("트리 노드 ID 중복: {id}")));
                    }
                }
            }
            Ok(nodes)
        }
    }
    d.deserialize_map(Nodes)
}

fn read_out<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u32>, D::Error> {
    struct Out;
    impl<'de> Visitor<'de> for Out {
        type Value = Vec<u32>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("문자열 노드 번호 배열")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(JsonText(id)) = seq.next_element()? {
                out.push(parse_id(&id)?);
            }
            Ok(out)
        }
    }
    d.deserialize_seq(Out)
}
