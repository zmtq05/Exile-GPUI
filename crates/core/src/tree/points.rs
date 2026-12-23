//! 트리에 찍은 점수로 그 트리를 다 찍는 캐릭터 레벨을 구한다. 계산은 PoB의
//! `Build.lua` `EstimatePlayerProgress`를 따르며, 퀘스트 점수를 모두 받았다고 본다.

use std::collections::BTreeSet;

use super::data::{NodeKind, TreeData};

const MAX_LEVEL: u32 = 100;
/// 막마다 시작 레벨과 그때까지 받는 누적 퀘스트 점수.
const ACTS: [(u32, u32); 11] = [
    (1, 0),
    (12, 2),
    (22, 4),
    (32, 6),
    (40, 7),
    (44, 9),
    (50, 12),
    (54, 15),
    (60, 18),
    (64, 20),
    (67, 23),
];

/// 레벨이나 퀘스트로 얻는 점수를 쓰지 않는 노드: 직업 시작점과 전직·혈통 노드.
pub fn free_nodes(data: &TreeData) -> BTreeSet<u32> {
    data.nodes
        .values()
        .filter(|node| node.kind == NodeKind::ClassStart || node.ascendancy.is_some())
        .map(|node| node.id)
        .collect()
}

/// `points`를 모두 찍는 레벨. `bandit_points`는 2막 도적 보상이라 3막부터 센다.
pub fn finish_level(points: u32, bandit_points: u32) -> u32 {
    let mut finish = MAX_LEVEL;
    for (act, &(start, quests)) in ACTS.iter().enumerate() {
        let extra = if act >= 2 { bandit_points } else { 0 };
        finish = (points + 1)
            .saturating_sub(quests + extra)
            .clamp(start, MAX_LEVEL);
        if ACTS.get(act + 1).is_some_and(|&(next, _)| finish <= next) {
            break;
        }
    }
    finish
}
