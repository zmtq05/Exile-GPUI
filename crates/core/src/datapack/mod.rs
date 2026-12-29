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

pub use gems::{GemColor, GemEntry, GemKind, Gems};
pub use items::{BaseEntry, Items};
pub use load::{DataPack, FREE_NODES_FILE, LoadError};
pub use meta::{DATAPACK_FORMAT, GuideSource, Meta};
pub use names::{AreaEntry, AscendancyEntry, NameEntry, Names, QuestEntry, is_hideout};
pub use rewards::{Choice, Offer, QuestRewards};
pub use tree_index::{Orbits, TreeChangeEntry, TreeChanges, TreeIndex, TreeIndexEntry};
pub use vendor::{Classes, Unresolved, VendorReward, VendorRewards};

// Serde also accepts positional arrays for structs. Pack metadata needs named
// fields, including the nested objects. Keep the normal duplicate-field checks.
#[derive(Debug, serde::Deserialize)]
#[serde(transparent, bound(deserialize = "T: serde::Deserialize<'de>"))]
struct JsonObject<T>(#[serde(deserialize_with = "named_fields")] T);

fn named_fields<'de, T: serde::Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<T, D::Error> {
    use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
    use std::marker::PhantomData;

    struct Object<T>(PhantomData<T>);

    impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for Object<T> {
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
