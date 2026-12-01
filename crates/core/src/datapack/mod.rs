//! 데이터 팩(`datapack/` 폴더) 타입과 읽기. `datapack-build`가 같은 타입으로 파일을 쓴다.
//! 선택적 `game/regex_ko.json`의 GemId 집합은 `DataPack::regex_ko`로 제공한다.

pub mod gems;
pub mod items;
pub mod load;
pub mod meta;
pub mod names;
pub mod rewards;
pub mod tree_index;
pub mod vendor;

pub use gems::{GemColor, GemEntry, GemKind, Gems};
pub use items::{BaseEntry, Items};
pub use load::{DataPack, LoadError};
pub use meta::{DATAPACK_FORMAT, GuideSource, Meta};
pub use names::{AreaEntry, AscendancyEntry, NameEntry, Names, QuestEntry, is_hideout};
pub use rewards::{Choice, Offer, QuestRewards};
pub use tree_index::{Orbits, TreeChangeEntry, TreeChanges, TreeIndex, TreeIndexEntry};
pub use vendor::{Classes, Unresolved, VendorReward, VendorRewards};
