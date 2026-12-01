//! PoB 소켓 그룹에서 미가공 젬 종류에 맞는 게임 검색 목록을 만든다.

use crate::{
    datapack::{DataPack, GemColor, GemKind},
    pob::{PobGem, SkillSet},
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

pub fn for_set<'a>(
    set: &'a SkillSet,
    kind: GemKind,
    pack: &'a DataPack,
) -> Result<CutSet<'a>, RegexError> {
    let matches_kind = |entry: &PobGem| {
        entry.enabled
            && entry
                .gem
                .as_ref()
                .and_then(|id| pack.gems.get(id))
                .is_some_and(|gem| {
                    // 종류가 없는 기존 팩에서는 스킬과 정신력을 함께 찾는다.
                    gem.kind
                        .map_or(gem.support == (kind == GemKind::Support), |stored| {
                            stored == kind
                        })
                })
    };
    let mut groups = Vec::new();
    let mut all_targets = Vec::new();
    for group in set.groups.iter().filter(|group| group.enabled) {
        if kind != GemKind::Support && !group.gems.first().is_some_and(matches_kind) {
            continue;
        }
        let targets = group
            .gems
            .iter()
            .filter(|entry| matches_kind(entry))
            .filter_map(|entry| {
                let id = entry.gem.as_ref()?;
                let name = pack.names.gems.get(id)?.ko.as_str();
                (!name.is_empty()).then_some((id, name))
            });
        let start = all_targets.len();
        all_targets.extend(targets);
        if start == all_targets.len() {
            continue;
        }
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
                        .map_or(entry.name_spec.as_str(), |name| name.ko.as_str()),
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
