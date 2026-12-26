use std::{collections::HashSet, sync::Arc};

use crate::{
    datapack::{DataPack, GemKind},
    game::Game,
    gem_cut::matches_kind,
    ids::GemId,
    pob::{Pob, gems},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Cut(GemId),
    Uncut(GemKind),
}

/// 대상 젬이 든 묶음이 하나 이상 있는 스킬 세트.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSet {
    /// 원본 PoB `skill_sets` 위치. 이름이 같은 세트도 구분한다.
    pub set_index: usize,
    pub set_title: Arc<str>,
    pub groups: Vec<LinkGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkGroup {
    pub label: String,
    pub gems: Vec<LinkGem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkGem {
    pub gem: Option<GemId>,
    pub name_spec: String,
    pub target: bool,
}

/// 모든 스킬 세트에서 대상 젬이 든 활성 묶음을 세트별로 문서 순서대로 돌려준다.
/// 미가공 젬은 종류가 같은 모든 젬을 강조한다. 같은 세트 안의 같은 묶음은 한 번만 둔다.
pub fn links_for(pob: &Pob, target: &LinkTarget, pack: &DataPack) -> Vec<LinkSet> {
    let matches = |id: &GemId| match target {
        LinkTarget::Cut(gem) => {
            gems::gem_key(gem, pack) == gems::gem_key(id, pack)
                || (pack.meta.game == Game::Poe1
                    && pack.gems.get(id).is_some_and(|entry| entry.vaal)
                    && pack.gems.get(gem).is_some_and(|entry| !entry.vaal)
                    && pack
                        .names
                        .gems
                        .get(id)
                        .zip(pack.names.gems.get(gem))
                        .is_some_and(|(vaal, base)| {
                            gems::vaal_base(&vaal.en) == Some(base.en.as_str())
                        }))
        }
        LinkTarget::Uncut(kind) => matches_kind(id, *kind, pack),
    };
    let mut sets = Vec::new();
    for (set_index, set) in pob.skill_sets.iter().enumerate() {
        let mut seen = HashSet::new();
        let mut groups = Vec::new();
        for group in set.groups.iter().filter(|group| group.enabled) {
            let enabled = group.gems.iter().filter(|entry| entry.enabled);
            if !enabled
                .clone()
                .any(|entry| entry.gem.as_ref().is_some_and(&matches))
            {
                continue;
            }
            let ids = enabled
                .clone()
                .map(|entry| {
                    let id = entry.gem.as_ref();
                    let name = entry.name_spec.as_str();
                    let variant = id
                        .and_then(|id| pack.names.gems.get(id))
                        .is_some_and(|base| gems::is_transfigured(pack.meta.game, name, &base.en));
                    (
                        id.map(|id| gems::gem_key(id, pack)),
                        (id.is_none() || variant).then_some(name),
                    )
                })
                .collect::<Vec<_>>();
            if !seen.insert((group.label.as_str(), ids)) {
                continue;
            }
            groups.push(LinkGroup {
                label: group.label.clone(),
                gems: enabled
                    .map(|entry| LinkGem {
                        gem: entry.gem.clone(),
                        name_spec: entry.name_spec.clone(),
                        target: entry.gem.as_ref().is_some_and(&matches),
                    })
                    .collect(),
            });
        }
        if !groups.is_empty() {
            sets.push(LinkSet {
                set_index,
                set_title: Arc::from(set.title.as_str()),
                groups,
            });
        }
    }
    sets
}
