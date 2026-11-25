//! Resolve English PoB names using pack data, never an inferred metadata ID.

use crate::datapack::{DataPack, NameEntry};
use crate::ids::GemId;

/// Exact English names take precedence over the optional ` Support` suffix.
/// Duplicate names prefer obtainable gems, then level, then metadata ID.
pub fn resolve(name_spec: &str, pack: &DataPack) -> Option<GemId> {
    candidate(pack, |name| name.en == name_spec)
        .or_else(|| {
            candidate(pack, |name| {
                name.en.strip_suffix(" Support") == Some(name_spec)
            })
        })
        .cloned()
}

/// 언어에 관계없이 같은 순서로 이름 일치 후보를 고른다.
pub(crate) fn candidate(pack: &DataPack, matches: impl Fn(&NameEntry) -> bool) -> Option<&GemId> {
    pack.names
        .gems
        .iter()
        .filter(|(id, name)| matches(name) && !id.as_str().contains("Royale"))
        .filter_map(|(id, _)| {
            let entry = pack.gems.get(id)?;
            let obtainable =
                pack.quest_rewards
                    .offers
                    .values()
                    .any(|offer| offer.choices.iter().any(|choice| choice.gem == *id))
                    || pack.vendor.as_ref().is_some_and(|vendor| {
                        vendor.rewards.iter().any(|reward| reward.gem == *id)
                    });
            Some((!obtainable, entry.required_level, id))
        })
        .min()
        .map(|(_, _, id)| id)
}
