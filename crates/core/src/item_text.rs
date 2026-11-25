use crate::datapack::DataPack;
use crate::ids::{GemId, ItemClassId};
use crate::pob::gems;

pub const GEM_CLASSES: [&str; 2] = ["Active Skill Gem", "Support Skill Gem"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemText {
    pub class: ItemClassId,
    pub rarity: String,
    pub name: String,
    pub gem: Option<GemId>,
}

/// 한국어 아이템 글의 첫 덩어리만 해석한다.
pub fn parse(clip: &str, pack: &DataPack) -> Option<ItemText> {
    let strings = &pack.names.client_strings;
    let class_label = &strings.get("ItemDisplayStringClass")?.ko;
    let rarity_label = &strings.get("ItemDisplayStringRarity")?.ko;
    let mut header = clip.lines().take_while(|&line| line != "--------");
    let class_name = header
        .clone()
        .find_map(|line| label_value(line, class_label))?;
    let rarity = header
        .by_ref()
        .find_map(|line| label_value(line, rarity_label))?;
    let name = header.next()?;
    let (class, _) = pack
        .names
        .item_classes
        .iter()
        .find(|(_, entry)| entry.ko == class_name)?;
    let gem = if GEM_CLASSES.contains(&class.as_str()) {
        gems::candidate(pack, |entry| entry.ko == name).cloned()
    } else {
        None
    };
    Some(ItemText {
        class: class.clone(),
        rarity: rarity.to_owned(),
        name: name.to_owned(),
        gem,
    })
}

fn label_value<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    line.strip_prefix(label)?.strip_prefix(": ")
}
