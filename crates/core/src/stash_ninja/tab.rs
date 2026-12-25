//! 보관함 전용 탭과 시세 묶음. 새 탭이나 묶음을 더하면 아래 `match`가 두 게임의 값을 모두
//! 정할 때까지 컴파일되지 않는다.

use super::Gap;
use crate::game::Game;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{IgnoredAny, IntoDeserializer, MapAccess, Visitor, value},
};
use std::{collections::BTreeMap, fmt, marker::PhantomData};

/// 보관함 전용 탭. 배치 자료와 설정 파일은 소문자 이름(`currency1`)으로 적는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    Abyss,
    Blight,
    Breach,
    Currency1,
    Currency2,
    Currency3,
    Delirium,
    Delve,
    Essences,
    Expedition,
    Fragments,
    Idols,
    Ritual,
    Runes1,
    Runes2,
    SoulCores,
    Threads,
    Ultimatum,
}

impl fmt::Display for Tab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.serialize(f)
    }
}

/// 한 번에 받는 시세 묶음. 여러 탭이 한 묶음을 함께 쓴다. 시세 캐시 파일은 `uncut-gems`처럼 적는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroupId {
    Abyss,
    Blight,
    Currency,
    Delirium,
    Delve,
    Essences,
    Expedition,
    Fragments,
    Idols,
    Ritual,
    Runes,
    #[serde(rename = "soulcores")]
    SoulCores,
    UncutGems,
}

impl fmt::Display for GroupId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.serialize(f)
    }
}

/// 게임 하나에서 탭이 갖는 값.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TabSpec {
    /// 칸 = 높이 / 분모.
    pub(super) denom: i32,
    pub(super) gap: Gap,
    pub(super) group: GroupId,
    /// 상류 `Settings_stash2`의 "폴더 안" 묶음. 한 탭을 바꾸면 묶음 전체가 바뀐다.
    pub(super) folder: &'static [Tab],
}

impl Tab {
    /// 상류 `Init_stash`의 탭 표(PoE1 69~72행, PoE2 74행)와 시세 묶음. 그 게임에 없는 탭은 `None`이다.
    /// 상류에서 종류 표가 없는 PoE1 실 탭은 같은 폴더의 조각 묶음을 쓴다.
    pub(super) fn spec(self, game: Game) -> Option<TabSpec> {
        use Gap::{Pixels, Ratio};
        const POE1_CURRENCY: &[Tab] = &[Tab::Currency1, Tab::Currency2, Tab::Currency3];
        const POE1_FRAGMENTS: &[Tab] = &[Tab::Fragments, Tab::Threads];
        const POE2_RUNES: &[Tab] = &[Tab::Runes1, Tab::Runes2, Tab::SoulCores, Tab::Idols];
        let (denom, gap, group, folder): (_, _, _, &[Tab]) = match game {
            Game::Poe1 => match self {
                Tab::Blight => (24, Ratio(1, 60), GroupId::Blight, &[Tab::Blight]),
                Tab::Currency1 | Tab::Currency2 | Tab::Currency3 => {
                    (24, Ratio(1, 90), GroupId::Currency, POE1_CURRENCY)
                }
                Tab::Delirium => (20, Ratio(1, 72), GroupId::Delirium, &[Tab::Delirium]),
                Tab::Delve => (20, Ratio(1, 80), GroupId::Delve, &[Tab::Delve]),
                Tab::Essences => (24, Pixels(4), GroupId::Essences, &[Tab::Essences]),
                Tab::Fragments => (24, Ratio(1, 72), GroupId::Fragments, POE1_FRAGMENTS),
                Tab::Threads => (20, Ratio(1, 72), GroupId::Fragments, POE1_FRAGMENTS),
                Tab::Ultimatum => (20, Ratio(1, 90), GroupId::Currency, &[Tab::Ultimatum]),
                Tab::Abyss
                | Tab::Breach
                | Tab::Expedition
                | Tab::Idols
                | Tab::Ritual
                | Tab::Runes1
                | Tab::Runes2
                | Tab::SoulCores => return None,
            },
            Game::Poe2 => match self {
                Tab::Abyss => (20, Ratio(1, 90), GroupId::Abyss, &[Tab::Abyss]),
                Tab::Breach => (20, Ratio(1, 80), GroupId::Fragments, &[Tab::Breach]),
                Tab::Currency1 => (20, Ratio(1, 160), GroupId::Currency, &[Tab::Currency1]),
                Tab::Delirium => (20, Ratio(7, 480), GroupId::Delirium, &[Tab::Delirium]),
                Tab::Essences => (24, Ratio(1, 120), GroupId::Essences, &[Tab::Essences]),
                Tab::Expedition => (20, Ratio(1, 80), GroupId::Expedition, &[Tab::Expedition]),
                Tab::Fragments => (20, Ratio(1, 80), GroupId::Fragments, &[Tab::Fragments]),
                Tab::Idols => (20, Ratio(1, 80), GroupId::Idols, POE2_RUNES),
                Tab::Ritual => (20, Ratio(1, 160), GroupId::Ritual, &[Tab::Ritual]),
                Tab::Runes1 => (20, Ratio(1, 180), GroupId::Runes, POE2_RUNES),
                Tab::Runes2 => (20, Ratio(1, 80), GroupId::Runes, POE2_RUNES),
                Tab::SoulCores => (20, Ratio(1, 80), GroupId::SoulCores, POE2_RUNES),
                Tab::Blight
                | Tab::Currency2
                | Tab::Currency3
                | Tab::Delve
                | Tab::Threads
                | Tab::Ultimatum => return None,
            },
        };
        Some(TabSpec {
            denom,
            gap,
            group,
            folder,
        })
    }

    /// 같은 폴더 묶음에 든 탭들.
    pub fn folder(self, game: Game) -> &'static [Tab] {
        self.spec(game).map_or(&[], |spec| spec.folder)
    }
}

impl GroupId {
    /// 상류 `Stash_PriceFetch`의 종류 표: 이 묶음이 poe.ninja에 묻는 종류들. 그 게임에 없는 묶음은 비어 있다.
    ///
    /// 상류 PoE1은 정수 탭의 시뮬라크룸을 fragments 묶음에서, 조각 탭의 현실 조각 같은 칸을
    /// currency 묶음에서 읽는다(`exceptions`). 여기서는 탭 묶음이 그 종류까지 함께 받는다.
    pub fn fetch_types(self, game: Game) -> &'static [&'static str] {
        match game {
            Game::Poe1 => match self {
                GroupId::Blight => &["Oil"],
                GroupId::Currency => &[
                    "Currency",
                    "Astrolabe",
                    "EnshroudingCrystal",
                    "Fragment",
                    "AllflameEmber",
                ],
                GroupId::Delirium => &["DeliriumOrb", "Fragment"],
                GroupId::Delve => &["Fossil", "Resonator"],
                GroupId::Essences => &["Essence"],
                GroupId::Fragments => &["Fragment", "Currency"],
                GroupId::Abyss
                | GroupId::Expedition
                | GroupId::Idols
                | GroupId::Ritual
                | GroupId::Runes
                | GroupId::SoulCores
                | GroupId::UncutGems => &[],
            },
            Game::Poe2 => match self {
                GroupId::Abyss => &["Fragments", "Abyss", "Ritual"],
                GroupId::Currency => &["Currency"],
                GroupId::Delirium => &["Delirium", "Fragments", "Ritual"],
                GroupId::Essences => &["Essences"],
                GroupId::Expedition => &["Expedition", "Verisium"],
                GroupId::Fragments => &["Fragments", "Breach", "Ritual"],
                GroupId::Idols => &["Idols"],
                GroupId::Ritual => &["Ritual"],
                GroupId::Runes => &["Runes"],
                GroupId::SoulCores => &["SoulCores"],
                // 창고 탭에는 없고 룬 닌자만 쓴다.
                GroupId::UncutGems => &["UncutGems"],
                GroupId::Blight | GroupId::Delve => &[],
            },
        }
    }
}

/// 저장 파일의 열쇠를 푼다. 이 버전이 모르는 열쇠 하나 때문에 파일 전체를 버리지 않게, 그 항목은
/// 값의 형식을 보지 않고 뺀다.
pub(super) fn known_keys<'de, D, K, V>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: Deserializer<'de>,
    K: Deserialize<'de> + Ord,
    V: Deserialize<'de>,
{
    struct KnownKeys<K, V>(PhantomData<(K, V)>);

    impl<'de, K: Deserialize<'de> + Ord, V: Deserialize<'de>> Visitor<'de> for KnownKeys<K, V> {
        type Value = BTreeMap<K, V>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut known = BTreeMap::new();
            while let Some(key) = map.next_key::<String>()? {
                let key: Result<K, value::Error> = K::deserialize(key.into_deserializer());
                if let Ok(key) = key {
                    known.insert(key, map.next_value()?);
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(known)
        }
    }

    deserializer.deserialize_map(KnownKeys(PhantomData))
}
