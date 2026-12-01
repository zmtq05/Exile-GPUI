//! PoB 소켓 그룹에서 미가공 젬 종류에 맞는 게임 검색 목록을 만든다.

use crate::{
    datapack::{DataPack, GemColor, GemKind},
    ids::GemId,
    pob::SkillSet,
    regex::{RegexError, korean_gem_regex},
};

pub struct CutGem<'a> {
    pub name: &'a str,
    pub color: GemColor,
}

pub struct CutGroup<'a> {
    pub label: &'a str,
    pub gems: Vec<CutGem<'a>>,
    pub patterns: Vec<String>,
}

pub struct CutSet<'a> {
    pub groups: Vec<CutGroup<'a>>,
    pub all_patterns: Vec<String>,
}

pub(crate) fn matches_kind(id: &GemId, kind: GemKind, pack: &DataPack) -> bool {
    pack.gems.get(id).is_some_and(|gem| {
        // 종류가 없는 기존 팩에서는 스킬과 정신력을 함께 찾는다.
        gem.kind
            .map_or(gem.support == (kind == GemKind::Support), |stored| {
                stored == kind
            })
    })
}

pub fn for_set<'a>(
    set: &'a SkillSet,
    kind: GemKind,
    pack: &'a DataPack,
) -> Result<CutSet<'a>, RegexError> {
    let mut groups = Vec::new();
    let mut all_targets = Vec::new();
    for group in set.groups.iter().filter(|group| group.enabled) {
        let mut targets = group
            .gems
            .iter()
            .filter(|entry| entry.enabled)
            .filter_map(|entry| entry.gem.as_ref())
            .filter(|id| matches_kind(id, kind, pack))
            .peekable();
        if targets.peek().is_none() {
            continue;
        }
        let start = all_targets.len();
        all_targets.extend(targets.filter_map(|id| {
            let name = pack.names.gems.get(id)?.ko.as_str();
            (!name.is_empty()).then_some((id, name))
        }));
        let patterns = korean_gem_regex(all_targets[start..].iter().copied())?;
        let gems = group
            .gems
            .iter()
            .filter(|entry| entry.enabled)
            .map(|entry| {
                let id = entry.gem.as_ref();
                CutGem {
                    name: id
                        .and_then(|id| pack.names.gems.get(id))
                        .map(|name| name.ko.as_str())
                        .filter(|name| !name.is_empty())
                        .unwrap_or(entry.name_spec.as_str()),
                    color: id
                        .and_then(|id| pack.gems.get(id))
                        .map_or(GemColor::White, |gem| gem.color),
                }
            })
            .collect();
        groups.push(CutGroup {
            label: &group.label,
            gems,
            patterns,
        });
    }
    Ok(CutSet {
        groups,
        all_patterns: korean_gem_regex(all_targets)?,
    })
}
