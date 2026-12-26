//! Resolve gem names using pack data, never an inferred metadata ID.

use crate::datapack::DataPack;
use crate::game::Game;
use crate::ids::GemId;

/// PoE1 변성 젬은 기본 젬의 ID를 공유하지만 링크에는 원래 이름을 쓴다.
pub fn is_transfigured(game: Game, name_spec: &str, base: &str) -> bool {
    game == Game::Poe1
        && name_spec
            .strip_prefix(base)
            .is_some_and(|suffix| suffix.starts_with(" of "))
}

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
