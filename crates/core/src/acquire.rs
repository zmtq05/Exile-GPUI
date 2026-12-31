//! Deterministic, offline acquisition planning for the slot's selected skills.
//!
//! Source offers and display anchors are distinct: vendors have no OfferId.
//! A vendor line attaches to the first reward offer for its quest when present;
//! without any offer for that quest it is kept by quest (`lines_by_quest`) for
//! the guide step carrying that quest. A vendor with neither stays selected so
//! the guide layer can diagnose it.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    datapack::{Classes, DataPack},
    game::Game,
    ids::{GemId, NpcId, OfferId, QuestId},
    pob::Pob,
    state::{GemChoice, SlotState, validate_skill_selection},
};

const STARTER_GEMS: [(&str, [&str; 2]); 7] = [
    (
        "Metadata/Characters/Int/Int",
        [
            "Metadata/Items/Gems/SkillGemFireball",
            "Metadata/Items/Gems/SupportGemArcaneSurge",
        ],
    ),
    (
        "Metadata/Characters/DexInt/DexInt",
        [
            "Metadata/Items/Gems/SkillGemViperStrike",
            "Metadata/Items/Gems/SupportGemLesserPoison",
        ],
    ),
    (
        "Metadata/Characters/Dex/Dex",
        [
            "Metadata/Items/Gems/SkillGemBurningArrow",
            "Metadata/Items/Gems/SupportGemOnslaught",
        ],
    ),
    (
        "Metadata/Characters/StrDex/StrDex",
        [
            "Metadata/Items/Gems/SkillGemDoubleStrike",
            "Metadata/Items/Gems/SupportGemChanceToBleed",
        ],
    ),
    (
        "Metadata/Characters/Str/Str",
        [
            "Metadata/Items/Gems/SkillGemHeavyStrike",
            "Metadata/Items/Gems/SupportGemRuthless",
        ],
    ),
    (
        "Metadata/Characters/StrInt/StrInt",
        [
            "Metadata/Items/Gems/SkillGemHolyStrike",
            "Metadata/Items/Gems/SupportGemHallow",
        ],
    ),
    (
        "Metadata/Characters/StrDexInt/StrDexInt",
        [
            "Metadata/Items/Gems/SkillGemThrownWeapon",
            "Metadata/Items/Gems/SupportGemPrismaticBurst",
        ],
    ),
];
const EXCLUDED_SUPPORT_GEMS: [&str; 3] = [
    "Metadata/Items/Gems/SupportGemAdditionalLevel",
    "Metadata/Items/Gems/SupportGemAdditionalQuality",
    "Metadata/Items/Gems/SupportGemAdditionalXP",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Yes,
    No,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Quest,
    Vendor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub source: Source,
    pub act: u8,
    pub anchor: Option<OfferId>,
    pub quest: QuestId,
    pub npc: NpcId,
}

impl Candidate {
    fn is_skipped_siosa(&self, skips_library: bool) -> bool {
        skips_library && self.quest.as_str() == "a3q12"
    }

    pub fn reward_offer(&self) -> Option<&OfferId> {
        match self.source {
            Source::Quest => self.anchor.as_ref(),
            Source::Vendor => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GemPlan {
    pub gem: GemId,
    pub candidates: Vec<Candidate>,
    pub selected: Option<Candidate>,
    pub availability: Availability,
    pub skipped: bool,
    pub acquired: bool,
}

impl GemPlan {
    fn is_pending(&self) -> bool {
        !self.skipped && !self.acquired
    }

    pub(crate) fn pending_vendor(&self) -> Option<&Candidate> {
        self.selected
            .as_ref()
            .filter(|candidate| self.is_pending() && candidate.source == Source::Vendor)
    }

    fn purchases(&self, act: u8, skips_library: bool) -> impl Iterator<Item = &Candidate> {
        let selected = self.pending_vendor();
        let carry = match selected {
            Some(candidate) if candidate.act < act => self.candidates.as_slice(),
            _ => &[],
        };
        selected
            .filter(move |candidate| candidate.act == act)
            .into_iter()
            .chain(carry.iter().filter(move |candidate| {
                candidate.source == Source::Vendor
                    && candidate.act == act
                    && !candidate.is_skipped_siosa(skips_library)
            }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcquireLine {
    pub gem: GemId,
    pub source: Source,
    pub npc: NpcId,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildPlan {
    /// 도서관을 건너뛰면 시오사에게 이월할 구매만 제외한다.
    pub skips_library: bool,
    pub gems: BTreeMap<GemId, GemPlan>,
    pub lines_by_offer: BTreeMap<OfferId, Vec<AcquireLine>>,
    /// Vendor lines whose quest has no reward offer in the pack; the guide layer
    /// shows them on the first visible step whose `quest` equals the key.
    pub lines_by_quest: BTreeMap<QuestId, Vec<AcquireLine>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AvailabilityCounts {
    pub yes: usize,
    pub no: usize,
    pub unknown: usize,
}

impl BuildPlan {
    pub fn availability_counts(&self) -> AvailabilityCounts {
        let mut counts = AvailabilityCounts::default();
        for gem in self.gems.values().filter(|gem| !gem.skipped) {
            match gem.availability {
                Availability::Yes => counts.yes += 1,
                Availability::No => counts.no += 1,
                Availability::Unknown => counts.unknown += 1,
            }
        }
        counts
    }

    pub(crate) fn purchase_candidates(&self, act: u8) -> impl Iterator<Item = &Candidate> {
        self.gems
            .values()
            .flat_map(move |gem| gem.purchases(act, self.skips_library))
    }

    /// Unique, lexically ordered gems to buy in this act, including eligible carryovers.
    /// Missing display anchors do not remove the selected purchase target.
    pub fn vendor_targets(&self, act: u8) -> Vec<GemId> {
        self.vendor_targets_at(act, false)
    }

    /// 도서관에 직접 왔다면 경로에서 건너뛴 시오사의 이월 구매도 보인다.
    pub fn vendor_targets_at(&self, act: u8, in_library: bool) -> Vec<GemId> {
        let skips_library = self.skips_library && !in_library;
        self.gems
            .iter()
            .filter(|(_, gem)| gem.purchases(act, skips_library).next().is_some())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Unique, lexically ordered gems still to buy from Lilly Roth in the hideout.
    /// She sells every gem any campaign vendor sells, to every class, so class
    /// limits, chosen acts and reward capacity do not apply; skipped and acquired
    /// gems stay out, and drop-only gems (no vendor row) are left out.
    pub fn lilly_targets(&self, pack: &DataPack) -> Vec<GemId> {
        let Some(vendor) = pack.vendor.as_ref().filter(|v| !v.rewards.is_empty()) else {
            return Vec::new();
        };
        let mut wanted = self
            .gems
            .iter()
            .filter(|(_, gem)| gem.is_pending())
            .map(|(id, _)| id)
            .peekable();
        if wanted.peek().is_none() {
            return Vec::new();
        }
        let sold = pack.indexes().vendor_gems.get_or_init(|| {
            // 직업과 막마다 같은 젬이 반복되므로 중복을 없앤 뒤 ID를 복사한다.
            let mut sold: Vec<_> = vendor.rewards.iter().map(|row| &row.gem).collect();
            sold.sort_unstable();
            sold.dedup();
            sold.into_iter().cloned().collect()
        });
        wanted.filter(|id| sold.contains(*id)).cloned().collect()
    }
}

#[derive(Default)]
struct GemSources {
    candidates: Vec<Candidate>,
    known: bool,
    incomplete: bool,
}

fn vendor_bucket(id: &GemId) -> usize {
    let name = id.as_str().as_bytes();
    let [.., previous, last] = name else {
        return usize::from(name.last().copied().unwrap_or_default());
    };
    usize::from(
        last.wrapping_add(previous.rotate_left(3))
            .wrapping_add(name.len() as u8),
    )
}

/// 바알 젬과 각성 보조 젬은 퀘스트 보상이나 상인에게 없어, 같은 이름의 일반 젬으로 계획한다.
fn campaign_gem<'a>(id: &'a GemId, pack: &'a DataPack) -> &'a GemId {
    pack.names
        .gems
        .get(id)
        .and_then(|name| {
            crate::pob::gems::vaal_base(&name.en).or_else(|| name.en.strip_prefix("Awakened "))
        })
        .and_then(|base| pack.indexes().en_exact.get(base))
        .unwrap_or(id)
}

/// 이전 버전에서 별도 젬으로 저장된 선택을 일반 젬에 합친다. 직접 고른 일반 젬 설정이 우선이다.
pub fn restore_gem_keys(slot: &mut SlotState, pack: &DataPack) {
    if pack.meta.game == Game::Poe1 {
        let ids = &pack.indexes().en_exact;
        for (vaal, base) in crate::pob::gems::VAAL_ALIASES {
            let (Some(vaal), Some(base)) = (ids.get(vaal), ids.get(base)) else {
                continue;
            };
            if let Some(choice) = slot.gem_choices.remove(vaal) {
                slot.gem_choices.entry(base.clone()).or_insert(choice);
            }
            for id in slot.acquired.iter_mut().filter(|id| *id == vaal) {
                id.clone_from(base);
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    slot.acquired = slot
        .acquired
        .iter()
        .filter(|id| seen.insert(crate::pob::gems::gem_key(id, pack)))
        .cloned()
        .collect();
}

/// Plan once per unique enabled gem, using the PoB's class, not UI conditions.
///
/// Invalid selection lengths stop PoB-dependent planning without changing the
/// slot. The caller must surface `state::validate_skill_selection`'s error;
/// this non-Result API neither repairs nor fabricates a selection.
///
/// Each reward offer grants one gem. GemId lexical order breaks conflicts;
/// the loser takes its next legal candidate, within its explicit act if any.
/// 수동 획득·건너뛰기는 보상을 소모하지 않고, 가이드에서 이미 받은 보상만 배정에서 제외한다.
/// Corresponding unresolved rows make availability Unknown, not unrelated rows.
pub fn plan(slot: &SlotState, pob: &Pob, pack: &DataPack) -> BuildPlan {
    let mut build = BuildPlan::default();
    if pack.meta.game != Game::Poe1
        || validate_skill_selection(&slot.skill_set_selection, pob).is_err()
    {
        return build;
    }

    let starters = STARTER_GEMS
        .iter()
        .find(|(class, _)| *class == pob.class.as_str())
        .map_or(&[][..], |(_, gems)| gems.as_slice());
    let mut sources: BTreeMap<&GemId, GemSources> = BTreeMap::new();
    for (set, &selected) in pob.skill_sets.iter().zip(&slot.skill_set_selection) {
        if !selected {
            continue;
        }
        for gem in set.enabled_gems() {
            if let Some(id) = gem.gem.as_ref().map(|id| campaign_gem(id, pack))
                && !starters.contains(&id.as_str())
                && !EXCLUDED_SUPPORT_GEMS.contains(&id.as_str())
            {
                sources.entry(id).or_default();
            }
        }
    }
    if sources.is_empty() {
        return build;
    }

    let mut anchors = BTreeMap::new();
    for (id, offer) in &pack.quest_rewards.offers {
        anchors.entry(&offer.quest).or_insert(id);
        let act = pack.names.quests.get(&offer.quest).map(|quest| quest.act);
        let npc = offer.npcs.iter().min();
        for choice in &offer.choices {
            let Some(gem) = sources.get_mut(&choice.gem) else {
                continue;
            };
            gem.known = true;
            if !choice.classes.is_empty() && !choice.classes.contains(&pob.class) {
                continue;
            }
            if let (Some(act), Some(npc)) = (act, npc) {
                gem.candidates.push(Candidate {
                    source: Source::Quest,
                    act,
                    anchor: Some(id.clone()),
                    quest: offer.quest.clone(),
                    npc: npc.clone(),
                });
            } else {
                gem.incomplete = true;
            }
        }
    }

    let mut unresolved_pages = BTreeSet::new();
    let mut unresolved_ids = BTreeSet::new();
    if let Some(vendor) = &pack.vendor {
        let mut wanted = [false; 256];
        for id in sources.keys() {
            wanted[vendor_bucket(id)] = true;
        }
        for reward in &vendor.rewards {
            if !wanted[vendor_bucket(&reward.gem)] {
                continue;
            }
            let Some(gem) = sources.get_mut(&reward.gem) else {
                continue;
            };
            gem.known = true;
            let allowed = match &reward.classes {
                Classes::All => true,
                Classes::List(classes) => classes.contains(&pob.class),
            };
            if allowed {
                gem.candidates.push(Candidate {
                    source: Source::Vendor,
                    act: reward.act,
                    anchor: anchors.get(&reward.quest).copied().cloned(),
                    quest: reward.quest.clone(),
                    npc: reward.npc.clone(),
                });
            }
        }
        for row in &vendor.unresolved {
            unresolved_pages.insert(row.wiki_page.as_str());
            unresolved_ids.extend(
                row.reason
                    .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '/' | '_' | '-'))
                    .filter(|token| token.starts_with("Metadata/Items/Gems/")),
            );
        }
    }

    let acquired: BTreeSet<_> = slot.acquired.iter().collect();
    let mut claimed: BTreeSet<_> = slot.claimed_rewards.values().cloned().collect();
    // 리그 시작 경로가 도서관에 들르지 않으면 시오사의 보상과 판매는 다른 획득처가 없을 때만 고른다.
    build.skips_library = slot.conditions.league_start && !slot.conditions.library;
    for (id, mut gem) in sources {
        gem.candidates.sort_unstable_by(|a, b| {
            (
                a.is_skipped_siosa(build.skips_library),
                a.act,
                a.source,
                a.reward_offer(),
                &a.npc,
                &a.quest,
            )
                .cmp(&(
                    b.is_skipped_siosa(build.skips_library),
                    b.act,
                    b.source,
                    b.reward_offer(),
                    &b.npc,
                    &b.quest,
                ))
        });
        gem.candidates.dedup();
        let choice = slot.gem_choices.get(id);
        let skipped = choice == Some(&GemChoice::Skip);
        let acquired = acquired.contains(id);
        let excluded = skipped || acquired;
        let selected = gem.candidates.iter().find(|candidate| {
            if let Some(GemChoice::Act(act)) = choice
                && candidate.act != *act
            {
                return false;
            }
            candidate.reward_offer().is_none_or(|offer| {
                if excluded {
                    !slot
                        .claimed_rewards
                        .iter()
                        .any(|(owner, spent)| owner != id && spent == offer)
                } else {
                    !claimed.contains(offer)
                }
            })
        });
        let unresolved = unresolved_ids.contains(id.as_str())
            || pack.names.gems.get(id).is_some_and(|name| {
                unresolved_pages.contains(name.en.as_str())
                    || name
                        .en
                        .strip_suffix(" Support")
                        .is_some_and(|page| unresolved_pages.contains(page))
            });
        let availability = if unresolved {
            Availability::Unknown
        } else if selected.is_some() {
            Availability::Yes
        } else if pack.vendor.is_none()
            || !gem.known
            || gem.incomplete
            || !gem.candidates.is_empty()
            || matches!(choice, Some(GemChoice::Act(_)))
        {
            Availability::Unknown
        } else {
            Availability::No
        };

        if !excluded && let Some(selected) = selected {
            if let Some(offer) = selected.reward_offer() {
                claimed.insert(offer.clone());
            }
            let line = AcquireLine {
                gem: id.clone(),
                source: selected.source,
                npc: selected.npc.clone(),
            };
            if let Some(anchor) = &selected.anchor {
                build
                    .lines_by_offer
                    .entry(anchor.clone())
                    .or_default()
                    .push(line);
            } else {
                build
                    .lines_by_quest
                    .entry(selected.quest.clone())
                    .or_default()
                    .push(line);
            }
        }
        let selected = selected.cloned();
        build.gems.insert(
            id.clone(),
            GemPlan {
                gem: id.clone(),
                candidates: gem.candidates,
                selected,
                availability,
                skipped,
                acquired,
            },
        );
    }
    build
}
