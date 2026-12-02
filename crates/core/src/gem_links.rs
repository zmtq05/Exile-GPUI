use std::{collections::HashSet, sync::Arc};

use crate::{
    datapack::{DataPack, GemKind},
    gem_cut::matches_kind,
    ids::GemId,
    pob::Pob,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Cut(GemId),
    Uncut(GemKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkGroup {
    pub set_title: Arc<str>,
    pub label: String,
    pub gems: Vec<LinkGem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkGem {
    pub gem: Option<GemId>,
    pub name_spec: String,
    pub target: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinksError {
    SelectionMismatch { expected: usize, actual: usize },
    NoneSelected,
}

/// 선택한 스킬 세트에서 대상 젬이 든 활성 묶음을 문서 순서대로 돌려준다.
/// 미가공 젬은 종류가 같은 모든 젬을 강조한다.
pub fn links_for(
    pob: &Pob,
    skill_set_selection: &[bool],
    target: &LinkTarget,
    pack: &DataPack,
) -> Result<Vec<LinkGroup>, LinksError> {
    let expected = pob.skill_sets.len();
    let actual = skill_set_selection.len();
    if expected != actual {
        return Err(LinksError::SelectionMismatch { expected, actual });
    }
    if !skill_set_selection.contains(&true) {
        return Err(LinksError::NoneSelected);
    }

    let matches = |id: &GemId| match target {
        LinkTarget::Cut(gem) => gem == id,
        LinkTarget::Uncut(kind) => matches_kind(id, *kind, pack),
    };
    let mut links = Vec::new();
    let mut seen = HashSet::new();
    for (set, &selected) in pob.skill_sets.iter().zip(skill_set_selection) {
        if !selected {
            continue;
        }
        let mut title = None;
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
                .map(|entry| entry.gem.as_ref().ok_or(entry.name_spec.as_str()))
                .collect::<Vec<_>>();
            if seen.insert((group.label.as_str(), ids)) {
                links.push(LinkGroup {
                    set_title: Arc::clone(
                        title.get_or_insert_with(|| Arc::from(set.title.as_str())),
                    ),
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
        }
    }
    Ok(links)
}
