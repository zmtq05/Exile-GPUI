//! Resolve English PoB names using pack data, never an inferred metadata ID.

use crate::datapack::DataPack;
use crate::ids::GemId;

/// Exact English names take precedence over the optional ` Support` suffix.
/// Duplicate names prefer obtainable gems, then level, then metadata ID.
pub fn resolve(name_spec: &str, pack: &DataPack) -> Option<GemId> {
    candidate(name_spec, pack, false)
        .or_else(|| candidate(name_spec, pack, true))
        .cloned()
}

fn candidate<'a>(name_spec: &str, pack: &'a DataPack, support_suffix: bool) -> Option<&'a GemId> {
    pack.names
        .gems
        .iter()
        .filter(|(id, name)| {
            !id.as_str().contains("Royale")
                && if support_suffix {
                    name.en.strip_suffix(" Support") == Some(name_spec)
                } else {
                    name.en == name_spec
                }
        })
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
