//! Resolve gem names using pack data, never an inferred metadata ID.

use crate::datapack::DataPack;
use crate::game::Game;
use crate::ids::GemId;

pub(crate) const VAAL_ALIASES: [(&str, &str); 4] = [
    ("Vaal Domination", "Dominating Blow"),
    ("Vaal Impurity of Fire", "Purity of Fire"),
    ("Vaal Impurity of Ice", "Purity of Ice"),
    ("Vaal Impurity of Lightning", "Purity of Lightning"),
];

/// 획득 계획과 젬 링크에서 바알 젬에 대응하는 일반 젬 이름.
pub(crate) fn vaal_base(name: &str) -> Option<&str> {
    VAAL_ALIASES
        .into_iter()
        .find_map(|(vaal, base)| (name == vaal).then_some(base))
        .or_else(|| name.strip_prefix("Vaal "))
}

#[derive(PartialEq, Eq, Hash)]
pub enum GemKey<'a> {
    Id(&'a GemId),
    ElementalPenetration,
}

/// 통합 전 이름을 쓰는 구버전 팩과 다른 동명 젬은 원래 ID로 구분한다.
pub fn gem_key<'a>(id: &'a GemId, pack: &DataPack) -> GemKey<'a> {
    if pack.meta.game == Game::Poe2
        && matches!(
            id.as_str(),
            "Metadata/Items/Gems/SupportGemColdPenetration"
                | "Metadata/Items/Gems/SupportGemFirePenetration"
                | "Metadata/Items/Gems/SupportGemLightningPenetration"
                | "Metadata/Items/Gems/SupportGemElementalPenetration"
        )
        && pack
            .names
            .gems
            .get(id)
            .is_some_and(|name| name.en == "Elemental Penetration")
    {
        GemKey::ElementalPenetration
    } else {
        GemKey::Id(id)
    }
}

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
