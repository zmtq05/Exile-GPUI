//! Resolve gem names using pack data, never an inferred metadata ID.

use crate::datapack::DataPack;
use crate::ids::GemId;

/// Exact English names take precedence over the optional ` Support` suffix.
/// Duplicate names prefer obtainable gems, then gems not granted by unique items, then level,
/// then metadata ID.
pub fn resolve(name_spec: &str, pack: &DataPack) -> Option<GemId> {
    let index = pack.indexes();
    index
        .en_exact
        .get(name_spec)
        .or_else(|| index.en_support.get(name_spec))
        .cloned()
}

pub(crate) fn resolve_korean(name: &str, support: Option<bool>, pack: &DataPack) -> Option<GemId> {
    pack.indexes()
        .ko_exact
        .get(name)?
        .iter()
        .find(|id| support.is_none_or(|support| pack.gems[*id].support == support))
        .cloned()
}
