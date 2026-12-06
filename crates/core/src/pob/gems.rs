//! Resolve gem names using pack data, never an inferred metadata ID.

use crate::datapack::{DataPack, NameEntry};
use crate::ids::GemId;

/// Exact English names take precedence over the optional ` Support` suffix.
/// Duplicate names prefer obtainable gems, then level, then metadata ID.
pub fn resolve(name_spec: &str, pack: &DataPack) -> Option<GemId> {
    if pack.gem_index_valid() {
        let index = &pack.gem_index;
        indexed_candidate(pack, index.en_exact.get(name_spec))
            .or_else(|| indexed_candidate(pack, index.en_support.get(name_spec)))
    } else {
        live_candidate(pack, |name| {
            if name.en == name_spec {
                Some(false)
            } else {
                (name.en.strip_suffix(" Support") == Some(name_spec)).then_some(true)
            }
        })
    }
    .cloned()
}

pub(crate) fn resolve_korean(name: &str, pack: &DataPack) -> Option<GemId> {
    if pack.gem_index_valid() {
        indexed_candidate(pack, pack.gem_index.ko_exact.get(name))
    } else {
        live_candidate(pack, |entry| (entry.ko == name).then_some(false))
    }
    .cloned()
}

fn indexed_candidate<'a>(pack: &DataPack, candidates: Option<&'a Vec<GemId>>) -> Option<&'a GemId> {
    candidates?
        .iter()
        .filter_map(|id| {
            let entry = pack.gems.get(id)?;
            Some((
                !pack.gem_index.obtainable.contains(id),
                entry.required_level,
                id,
            ))
        })
        .min()
        .map(|(_, _, id)| id)
}

fn live_candidate(pack: &DataPack, matches: impl Fn(&NameEntry) -> Option<bool>) -> Option<&GemId> {
    pack.names
        .gems
        .iter()
        .filter_map(|(id, name)| {
            let suffix_match = matches(name)?;
            if id.as_str().contains("Royale") {
                return None;
            }
            let entry = pack.gems.get(id)?;
            let obtainable =
                pack.quest_rewards
                    .offers
                    .values()
                    .any(|offer| offer.choices.iter().any(|choice| choice.gem == *id))
                    || pack.vendor.as_ref().is_some_and(|vendor| {
                        vendor.rewards.iter().any(|reward| reward.gem == *id)
                    });
            Some((suffix_match, !obtainable, entry.required_level, id))
        })
        .min()
        .map(|(_, _, _, id)| id)
}
