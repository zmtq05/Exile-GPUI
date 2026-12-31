use std::collections::{BTreeMap, BTreeSet};

use crate::pob::TreeSpec;

use super::data::{Node, NodeKind, TreeData, is_cluster};
use super::{ASCENDANCY_COUNT, ascendancy_index};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TreeDiff {
    pub keep: BTreeSet<u32>,
    pub add: BTreeSet<u32>,
    pub remove: BTreeSet<u32>,
    pub mastery_ordinals: BTreeMap<u32, usize>,
    pub missing: usize,
}

impl TreeDiff {
    pub fn all(&self) -> BTreeSet<u32> {
        let mut all = self.keep.clone();
        all.extend(&self.add);
        all.extend(&self.remove);
        all
    }
}

/// 본 화면의 차이. 자료에 없는 비클러스터 번호는 두 스펙에서 한 번씩만 센다.
pub fn diff(prev: Option<&TreeSpec>, cur: &TreeSpec, data: &TreeData) -> TreeDiff {
    compare(prev, cur, data, View::Main)
}

/// 각 전직 단계의 첫 스펙을 바로 앞 단계와 비교한다.
pub fn ascendancy_views<'a>(
    specs: impl IntoIterator<Item = &'a TreeSpec>,
    data: &TreeData,
) -> [Option<TreeDiff>; ASCENDANCY_COUNT] {
    let mut first_by_lab = [None; ASCENDANCY_COUNT];
    for spec in specs {
        if let Ok(number) = u8::try_from(lab(spec, data))
            && let Some(index) = ascendancy_index(number)
        {
            first_by_lab[index].get_or_insert(spec);
        }
    }
    std::array::from_fn(|index| {
        let cur = first_by_lab[index]?;
        let prev = index.checked_sub(1).and_then(|prev| first_by_lab[prev]);
        Some(compare(prev, cur, data, View::Ascendancy))
    })
}

/// 전직 시작점은 세되 시작점이 아닌 무료 선택지는 점수에 넣지 않는다.
pub fn lab(spec: &TreeSpec, data: &TreeData) -> u32 {
    let points = spec
        .nodes
        .iter()
        .filter_map(|id| data.nodes.get(id))
        .filter(|node| {
            is_ascendancy(node)
                && (node.is_ascendancy_start
                    || !(node.is_multiple_choice_option || node.is_free_allocate))
        })
        .count();
    (points / 2) as u32
}

fn is_ascendancy(node: &Node) -> bool {
    node.ascendancy.is_some() && !node.is_bloodline
}

#[derive(Clone, Copy)]
enum View {
    Main,
    Ascendancy,
}

impl View {
    fn node<'a>(self, id: u32, data: &'a TreeData, missing: &mut usize) -> Option<&'a Node> {
        if is_cluster(id, data) {
            return None;
        }
        match data.nodes.get(&id) {
            Some(node) if matches!(self, Self::Main) && node.ascendancy.is_none() => Some(node),
            Some(node) if matches!(self, Self::Ascendancy) && is_ascendancy(node) => Some(node),
            None if matches!(self, Self::Main) => {
                *missing += 1;
                None
            }
            _ => None,
        }
    }
}

fn compare(prev: Option<&TreeSpec>, cur: &TreeSpec, data: &TreeData, view: View) -> TreeDiff {
    let mut result = TreeDiff::default();
    for &id in &cur.nodes {
        let Some(node) = view.node(id, data, &mut result.missing) else {
            continue;
        };
        let mastery = node.kind == NodeKind::Mastery;
        let effect = if mastery {
            cur.mastery_effects.get(&id)
        } else {
            None
        };
        if let Some(ordinal) = effect.and_then(|&effect| node.mastery_ordinal(effect)) {
            result.mastery_ordinals.insert(id, ordinal);
        }
        let unchanged = prev.is_some_and(|prev| {
            prev.nodes.contains(&id) && (!mastery || prev.mastery_effects.get(&id) == effect)
        });
        if unchanged {
            result.keep.insert(id);
        } else {
            result.add.insert(id);
        }
    }
    if let Some(prev) = prev {
        for &id in prev.nodes.difference(&cur.nodes) {
            let Some(node) = view.node(id, data, &mut result.missing) else {
                continue;
            };
            result.remove.insert(id);
            if node.kind == NodeKind::Mastery
                && let Some(&effect) = prev.mastery_effects.get(&id)
                && let Some(ordinal) = node.mastery_ordinal(effect)
            {
                result.mastery_ordinals.insert(id, ordinal);
            }
        }
    }
    result
}
