use crate::{
    datapack::{DataPack, GemColor, GemEntry, GemKind},
    ids::GemId,
    pob::{PobGem, SkillSet, gems::gem_key},
    regex::{RegexError, korean_gem_regex},
};

pub struct CutGem<'a> {
    pub name: &'a str,
    pub id: Option<&'a GemId>,
    pub acquired: bool,
    pub cuttable: bool,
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
    pub has_candidates_of_kind: bool,
}

pub(crate) fn matches_kind(id: &GemId, kind: GemKind, pack: &DataPack) -> bool {
    pack.gems.get(id).is_some_and(|gem| kind_matches(gem, kind))
}

fn kind_matches(gem: &GemEntry, kind: GemKind) -> bool {
    gem.kind
        .map_or(gem.support == (kind == GemKind::Support), |stored| {
            stored == kind
        })
}

fn display_name<'a>(entry: &'a PobGem, pack: &'a DataPack) -> &'a str {
    entry
        .gem
        .as_ref()
        .and_then(|id| pack.names.gems.get(id))
        .map(|name| name.ko.as_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&entry.name_spec)
}

pub fn for_set<'a>(
    set: &'a SkillSet,
    kind: GemKind,
    pack: &'a DataPack,
    acquired: &[GemId],
    uncut_level: Option<u32>,
    only_eligible: bool,
) -> Result<CutSet<'a>, RegexError> {
    let levels: &[u32] = match kind {
        GemKind::Skill | GemKind::Spirit => &[
            1, 3, 6, 10, 14, 18, 22, 26, 31, 36, 41, 46, 52, 58, 64, 66, 72, 78, 84, 90,
        ],
        GemKind::Support => &[1, 16, 33, 45, 55],
    };
    let max_required = match uncut_level {
        None => Some(u32::MAX),
        Some(level) => level
            .checked_sub(1)
            .and_then(|index| levels.get(index as usize).copied()),
    };
    let reaches_level = |id: &GemId, gem: &GemEntry| {
        max_required.is_some_and(|max| match pack.gem_tiers.get(id) {
            Some(&tier) => tier > 0 && uncut_level.is_none_or(|level| tier <= level),
            None => gem.required_level <= max,
        })
    };
    let acquired: std::collections::HashSet<_> =
        acquired.iter().map(|id| gem_key(id, pack)).collect();
    let mut groups = Vec::new();
    let mut all_targets = Vec::new();
    let mut has_candidates_of_kind = false;
    for group in set.groups.iter().filter(|group| group.enabled) {
        let enabled = group.gems.iter().filter(|entry| entry.enabled);
        let mut targets = enabled
            .clone()
            .filter_map(|entry| entry.gem.as_ref())
            .filter(|id| {
                let Some(gem) = pack.gems.get(id) else {
                    return false;
                };
                let matches = kind_matches(gem, kind);
                has_candidates_of_kind |= matches;
                matches
                    && (!only_eligible
                        || (reaches_level(id, gem) && !acquired.contains(&gem_key(id, pack))))
            })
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
        let label = if kind == GemKind::Support && group.label.trim().is_empty() {
            enabled
                .clone()
                .find_map(|entry| {
                    let gem = pack.gems.get(entry.gem.as_ref()?)?;
                    (kind_matches(gem, GemKind::Skill) || kind_matches(gem, GemKind::Spirit))
                        .then(|| display_name(entry, pack))
                        .filter(|name| !name.trim().is_empty())
                })
                .unwrap_or("보조 젬")
        } else {
            &group.label
        };
        let metadata = |entry: &'a PobGem| entry.gem.as_ref().and_then(|id| pack.gems.get(id));
        let cuttable = |entry: &PobGem, gem: &GemEntry| {
            kind_matches(gem, kind) && entry.gem.as_ref().is_some_and(|id| reaches_level(id, gem))
        };
        let is_acquired = |entry: &PobGem| {
            entry
                .gem
                .as_ref()
                .is_some_and(|id| acquired.contains(&gem_key(id, pack)))
        };
        let make_row = |entry: &'a PobGem, gem: Option<&GemEntry>, acquired, cuttable| CutGem {
            id: entry.gem.as_ref(),
            acquired,
            cuttable,
            name: display_name(entry, pack),
            color: gem.map_or(GemColor::White, |gem| gem.color),
        };
        let gems = if only_eligible {
            enabled
                .filter_map(|entry| {
                    let gem = metadata(entry).filter(|gem| cuttable(entry, gem))?;
                    (!is_acquired(entry)).then(|| make_row(entry, Some(gem), false, true))
                })
                .collect()
        } else {
            enabled
                .map(|entry| {
                    let gem = metadata(entry);
                    make_row(
                        entry,
                        gem,
                        is_acquired(entry),
                        gem.is_some_and(|g| cuttable(entry, g)),
                    )
                })
                .collect()
        };
        groups.push(CutGroup {
            label,
            gems,
            patterns,
        });
    }
    Ok(CutSet {
        groups,
        all_patterns: korean_gem_regex(all_targets)?,
        has_candidates_of_kind,
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct AttributeDemand {
    pub gem_count: usize,
    pub max_required_level: u32,
    pub max_target_gem_level: Option<u32>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct AttributeSummary {
    pub strength: AttributeDemand,
    pub dexterity: AttributeDemand,
    pub intelligence: AttributeDemand,
}

impl AttributeSummary {
    /// Flag one color when it accounts for at least two thirds of three or more colored gems.
    pub fn concentrated(&self) -> Option<GemColor> {
        let total =
            self.strength.gem_count + self.dexterity.gem_count + self.intelligence.gem_count;
        if total < 3 {
            return None;
        }
        [
            (GemColor::Str, &self.strength),
            (GemColor::Dex, &self.dexterity),
            (GemColor::Int, &self.intelligence),
        ]
        .into_iter()
        .find_map(|(color, demand)| (demand.gem_count * 3 >= total * 2).then_some(color))
    }
}

pub fn attribute_summary<'a>(
    sets: impl IntoIterator<Item = &'a SkillSet>,
    pack: &DataPack,
) -> AttributeSummary {
    let mut summary = AttributeSummary::default();
    let gems = sets
        .into_iter()
        .flat_map(|set| &set.groups)
        .filter(|group| group.enabled)
        .flat_map(|group| &group.gems)
        .filter(|gem| gem.enabled)
        .filter_map(|gem| Some((pack.gems.get(gem.gem.as_ref()?)?, gem.level)));
    for (gem, target_level) in gems {
        let demand = match gem.color {
            GemColor::Str => &mut summary.strength,
            GemColor::Dex => &mut summary.dexterity,
            GemColor::Int => &mut summary.intelligence,
            GemColor::White => continue,
        };
        demand.gem_count += 1;
        demand.max_required_level = demand.max_required_level.max(gem.required_level);
        demand.max_target_gem_level = demand.max_target_gem_level.max(target_level);
    }
    summary
}
