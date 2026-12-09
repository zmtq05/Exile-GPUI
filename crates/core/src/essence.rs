use crate::{datapack::DataPack, game::Game, item_text::ItemText};

const SPECIAL: [&str; 4] = [
    "Essence of Hysteria",
    "Essence of Insanity",
    "Essence of Horror",
    "Essence of Delirium",
];
const TIERS: [&str; 7] = [
    "Whispering",
    "Muttering",
    "Weeping",
    "Wailing",
    "Screaming",
    "Shrieking",
    "Deafening",
];

pub fn notes(item: &ItemText, pack: &DataPack) -> Vec<String> {
    if pack.meta.game != Game::Poe1 {
        return Vec::new();
    }
    let name = pack
        .base_by_ko(&item.name)
        .or_else(|| item.base.as_deref().and_then(|name| pack.base_by_ko(name)))
        .map_or(item.name.as_str(), |base| base.en.as_str());
    if name.eq_ignore_ascii_case("Remnant of Corruption") {
        return vec![
            "에센스에 갇힌 몬스터를 타락시키던 화폐입니다.".into(),
            "3.27부터는 바알 오브를 사용합니다.".into(),
        ];
    }
    if SPECIAL
        .iter()
        .any(|special| name.eq_ignore_ascii_case(special))
    {
        return vec!["에센스 몬스터 타락으로 얻는 특수 에센스입니다.".into()];
    }
    let english = name.to_ascii_lowercase();
    let Some((tier, family)) = english.split_once(" essence of ") else {
        return Vec::new();
    };
    let Some(index) = TIERS
        .iter()
        .position(|label| label.eq_ignore_ascii_case(tier))
    else {
        return Vec::new();
    };
    let mut notes = vec![format!("에센스 등급 {} · {}", index + 1, TIERS[index])];
    if matches!(family, "misery" | "envy" | "dread" | "scorn") {
        notes.push("몬스터 타락 시 특수 에센스로 변환 가능".into());
        for english in SPECIAL {
            let name = pack
                .items
                .bases
                .values()
                .find(|base| base.en.eq_ignore_ascii_case(english) && !base.ko.is_empty())
                .map_or(english, |base| base.ko.as_str());
            notes.push(name.into());
        }
    } else {
        notes.push("타락 시 등급 상승 또는 종류 변경 가능".into());
        notes.push("특수 에센스로는 변환되지 않습니다.".into());
    }
    notes
}
