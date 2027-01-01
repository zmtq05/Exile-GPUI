pub mod gems;
pub mod install;
pub mod items;
pub mod load;
pub mod manifest;
pub mod meta;
pub mod names;
pub mod rewards;
pub mod tree_index;
pub mod vendor;

/// 아이콘 종류 이름에 대응하는 데이터 팩 안의 경로.
pub fn icon_path(kind: &str) -> String {
    format!("icons/{kind}.png")
}

pub mod table_files {
    pub const NAMES: &str = "game/names.json";
    pub const GEMS: &str = "game/gems.json";
    pub const ITEMS: &str = "game/items.json";
    pub const PASSIVES: &str = "game/passives.json";
    pub const QUEST_REWARDS: &str = "game/quest_rewards.json";
    pub const REGEX_KO: &str = "game/regex_ko.json";
    pub const GEM_TIERS: &str = "game/gem_tiers.json";
    pub const VENDOR_JSON: &str = "vendor/vendor_rewards.ko.json";
}

pub use gems::{GemColor, GemEntry, GemKind, Gems};
pub use items::{BaseEntry, Items};
pub use load::{DataPack, FREE_NODES_FILE, LoadError};
pub use meta::{DATAPACK_FORMAT, GuideSource, Meta};
pub use names::{AreaEntry, AscendancyEntry, NameEntry, Names, QuestEntry, is_hideout};
pub use rewards::{Choice, Offer, QuestRewards};
pub use tree_index::{Orbits, TreeChangeEntry, TreeChanges, TreeIndex, TreeIndexEntry};
pub use vendor::{Classes, Unresolved, VendorReward, VendorRewards};

use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;
use std::marker::PhantomData;

// Serde also accepts positional arrays for structs.
#[derive(Debug, Deserialize)]
#[serde(transparent, bound(deserialize = "T: serde::Deserialize<'de>"))]
struct JsonObject<T>(#[serde(deserialize_with = "named_fields")] T);

pub(crate) fn parse_object<'de, T: Deserialize<'de>>(text: &'de str) -> serde_json::Result<T> {
    serde_json::from_str::<JsonObject<T>>(text).map(|object| object.0)
}

pub(crate) fn named_rows<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    let records = Vec::<JsonObject<T>>::deserialize(d)?;
    Ok(records.into_iter().map(|object| object.0).collect())
}

fn named_fields<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<T, D::Error> {
    use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};

    struct Object<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a JSON object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(Object(PhantomData))
}

fn named_table<'de, K: Ord + Deserialize<'de>, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<K, T>, D::Error> {
    unique_map(d, |JsonObject(record)| record)
}

// serde_json::Value discards duplicate keys.
fn unique_map<'de, K: Ord + Deserialize<'de>, T: Deserialize<'de>, V, D: Deserializer<'de>>(
    d: D,
    extract: fn(T) -> V,
) -> Result<BTreeMap<K, V>, D::Error> {
    use serde::de::{Error, MapAccess, Visitor};

    struct Table<K, T, V>(fn(T) -> V, PhantomData<K>);

    impl<'de, K: Ord + Deserialize<'de>, T: Deserialize<'de>, V> Visitor<'de> for Table<K, T, V> {
        type Value = BTreeMap<K, V>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a JSON object with unique keys")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((key, value)) = map.next_entry()? {
                if entries.insert(key, (self.0)(value)).is_some() {
                    return Err(A::Error::custom("duplicate entry in data pack"));
                }
            }
            Ok(entries)
        }
    }
    d.deserialize_map(Table(extract, PhantomData))
}
