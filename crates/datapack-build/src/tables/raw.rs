use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::thread;

use anyhow::{Context, bail, ensure};
use exile_core::datapack::GemColor;
use serde::Deserialize;
use serde::de::DeserializeOwned;

pub trait Row: DeserializeOwned {
    fn index(&self) -> usize;
    fn id(&self) -> Option<&str>;
}

macro_rules! rows {
    ($($name:ident { $($(#[$attr:meta])* $field:ident : $ty:ty),* $(,)? } id = $id:tt;)+) => {$(
        #[derive(Debug, Deserialize)]
        pub struct $name {
            #[serde(rename = "_index")]
            pub index: usize,
            $($(#[$attr])* pub $field: $ty,)*
        }
        impl Row for $name {
            fn index(&self) -> usize { self.index }
            fn id(&self) -> Option<&str> { rows!(@id self $id) }
        }
    )+};
    (@id $s:ident yes) => { Some(&$s.Id) };
    (@id $s:ident no) => { None };
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "u32")]
pub struct GemColorCode(pub GemColor);

impl TryFrom<u32> for GemColorCode {
    type Error = String;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        let color = match value {
            1 => GemColor::Str,
            2 => GemColor::Dex,
            3 => GemColor::Int,
            4 => GemColor::White,
            _ => return Err(format!("SkillGems.GemColour 값 {value}를 알 수 없습니다")),
        };
        Ok(Self(color))
    }
}

rows! {
    Ascendancy { Id: String, Name: String, Character: usize } id = yes;
    ArmourTypes { BaseItemTypesKey: usize, ArmourMin: i32, EvasionMin: i32, EnergyShieldMin: i32 } id = no;
    BaseItemTypes { Id: String, Name: String, DropLevel: u32, ItemClassesKey: usize } id = yes;
    Poe2BaseItemTypes { Id: String, Name: String, ItemClass: usize } id = yes;
    Poe2ArmourTypes { BaseItemType: usize, Armour: i32, Evasion: i32, EnergyShield: i32 } id = no;
    Characters { Id: String, Name: String } id = yes;
    ClientStrings { Id: String, Text: String } id = yes;
    ItemClasses { Id: String, Name: String } id = yes;
    MonsterVarieties { Id: String, Name: String } id = yes;
    NPCTalk {
        NPCKey: usize,
        #[serde(deserialize_with = "Option::deserialize")]
        QuestRewardOffersKey: Option<usize>,
    } id = no;
    NPCs { Id: String, Name: String } id = yes;
    BlightCraftingItems { NameShort: String } id = no;
    BlightCraftingRecipes {
        Id: String,
        #[serde(alias = "BlightCraftingItemsKeys")]
        BlightCraftingItems: Vec<usize>,
        #[serde(alias = "BlightCraftingResultsKey")]
        BlightCraftingResult: usize,
    } id = yes;
    Expedition2Runes { Id: String } id = yes;
    Expedition2Recipes { Runes: Vec<usize>, Reward: Option<usize>, RewardCount: u32 } id = no;
    BlightCraftingResults {
        Id: String,
        #[serde(deserialize_with = "Option::deserialize")]
        PassiveSkill: Option<usize>,
        #[serde(deserialize_with = "Option::deserialize")]
        Mod: Option<usize>,
    } id = yes;
    Mods {
        Id: String,
        StatsKey1: Option<usize>,
        StatsKey2: Option<usize>,
        StatsKey3: Option<usize>,
        StatsKey4: Option<usize>,
        Stat1Min: i32,
        Stat2Min: i32,
        Stat3Min: i32,
        Stat4Min: i32,
    } id = yes;
    PassiveSkills {
        Id: String,
        Name: String,
        IsNotable: bool,
        Stats: Vec<usize>,
        Stat1Value: i32,
        Stat2Value: i32,
        Stat3Value: i32,
        Stat4Value: i32,
        Stat5Value: i32,
        // PoE1 표에는 다섯 번째까지만 있다.
        #[serde(default)]
        Stat6Value: i32,
        #[serde(default)]
        Stat7Value: i32,
    } id = yes;
    Quest { Id: String, Act: i32, Name: String } id = yes;
    QuestRewardOffers { Id: String, QuestKey: usize } id = yes;
    QuestRewards { RewardOffer: usize, Characters: Vec<usize>, Reward: usize } id = no;
    SkillGems {
        BaseItemTypesKey: usize,
        IsSupport: bool,
        IsVaalVariant: bool,
        GemColour: GemColorCode,
    } id = no;
    Poe2SkillGems {
        BaseItemType: usize,
        IsVaalVariant: bool,
        GemType: u32,
        GemColour: GemColorCode,
        MinLevelReq: u32,
        Tier: Option<i32>,
        IsSpiritGem: Option<bool>,
    } id = no;
    Poe2WorldAreas {
        Id: String,
        Name: String,
        Act: i32,
        IsTown: bool,
        AreaLevel: Option<u32>,
    } id = yes;
    WorldAreas {
        Id: String,
        Name: String,
        Act: i32,
        IsTown: bool,
        AreaLevel: u32,
        Bosses_MonsterVarietiesKeys: Vec<usize>,
    } id = yes;
    Stats { Id: String } id = yes;
    Words { Wordlist: u32, Text: String, Text2: String } id = no;
}

pub(super) struct Pair<T> {
    pub(super) en: Vec<T>,
    pub(super) ko: Vec<T>,
}

impl<T: Row + Send> Pair<T> {
    pub(super) fn load(raw_dir: &Path, table: &str) -> anyhow::Result<Self> {
        let (en, ko) = load_languages::<T>(raw_dir, table)?;
        if en.len() != ko.len() {
            bail!(
                "{table}: 영어 {}행, 한국어 {}행으로 행 수가 다릅니다",
                en.len(),
                ko.len()
            );
        }
        for (e, k) in en.iter().zip(&ko) {
            if e.id() != k.id() {
                bail!(
                    "{table} 행 {}: 영어 Id {:?}와 한국어 Id {:?}가 다릅니다",
                    e.index(),
                    e.id(),
                    k.id()
                );
            }
        }
        Ok(Self { en, ko })
    }

    pub(super) fn rows(&self) -> impl Iterator<Item = (&T, &T)> {
        self.en.iter().zip(&self.ko)
    }
}

pub(super) fn load_words(raw_dir: &Path) -> anyhow::Result<Pair<Words>> {
    let words = Pair::<Words>::load(raw_dir, "Words")?;
    for (e, k) in words
        .rows()
        .filter(|(e, k)| e.Wordlist == 6 || k.Wordlist == 6)
    {
        ensure!(
            e.Wordlist == k.Wordlist,
            "Words 행 {}: 영어 Wordlist {}와 한국어 Wordlist {}가 다릅니다",
            e.index,
            e.Wordlist,
            k.Wordlist
        );
        ensure!(
            e.Text == k.Text,
            "Words 행 {}: 영어 Text {:?}와 한국어 원문 Text {:?}가 다릅니다",
            e.index,
            e.Text,
            k.Text
        );
    }
    Ok(words)
}

pub(super) fn load_rows<T: Row>(raw_dir: &Path, lang: &str, table: &str) -> anyhow::Result<Vec<T>> {
    let path = raw_dir
        .join("tables")
        .join(lang)
        .join(format!("{table}.json"));
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("{}을 읽을 수 없습니다", path.display()))?;
    let rows: Vec<T> = serde_json::from_str(&text)
        .with_context(|| format!("{}을 해석할 수 없습니다", path.display()))?;
    for (pos, row) in rows.iter().enumerate() {
        if row.index() != pos {
            bail!(
                "{}: {pos}번째 행의 _index가 {}입니다",
                path.display(),
                row.index()
            );
        }
    }
    Ok(rows)
}

fn load_languages<T: Row + Send>(raw_dir: &Path, table: &str) -> anyhow::Result<(Vec<T>, Vec<T>)> {
    thread::scope(|scope| {
        let korean = scope.spawn(|| load_rows::<T>(raw_dir, "Korean", table));
        let english = load_rows::<T>(raw_dir, "English", table);
        let korean = korean.join().unwrap();
        Ok((english?, korean?))
    })
}

pub(super) struct BaseRows {
    pub(super) en: Vec<BaseItemTypes>,
    pub(super) ko: Vec<String>,
}

impl BaseRows {
    fn load(raw_dir: &Path) -> anyhow::Result<Self> {
        let (en, localized) = load_languages::<BaseItemTypes>(raw_dir, "BaseItemTypes")?;
        let mut names = HashMap::with_capacity(localized.len());
        for row in localized {
            match names.entry(row.Id) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(row.Name);
                }
                std::collections::hash_map::Entry::Occupied(entry) => {
                    bail!("BaseItemTypes: 한국어 Id {}가 두 번 나옵니다", entry.key());
                }
            }
        }
        let ko = en
            .iter()
            .map(|row| {
                names.remove(&row.Id).with_context(|| {
                    format!("BaseItemTypes: 한국어 Id {}를 조인할 수 없습니다", row.Id)
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        if !names.is_empty() {
            bail!(
                "BaseItemTypes: 영어 행에 없는 한국어 Id가 {}개입니다",
                names.len()
            );
        }
        Ok(Self { en, ko })
    }
}

pub(super) struct Tables {
    pub(super) armour_types: Vec<ArmourTypes>,
    pub(super) ascendancy: Pair<Ascendancy>,
    pub(super) base_item_types: BaseRows,
    pub(super) characters: Pair<Characters>,
    pub(super) client_strings: Pair<ClientStrings>,
    pub(super) item_classes: Pair<ItemClasses>,
    pub(super) monster_varieties: Pair<MonsterVarieties>,
    pub(super) npc_talk: Pair<NPCTalk>,
    pub(super) npcs: Pair<NPCs>,
    pub(super) quest: Pair<Quest>,
    pub(super) quest_reward_offers: Pair<QuestRewardOffers>,
    pub(super) quest_rewards: Pair<QuestRewards>,
    pub(super) skill_gems: Pair<SkillGems>,
    pub(super) world_areas: Pair<WorldAreas>,
    pub(super) words: Pair<Words>,
}

impl Tables {
    pub(super) fn load(raw_dir: &Path) -> anyhow::Result<Self> {
        Ok(Self {
            armour_types: load_rows(raw_dir, "English", "ArmourTypes")?,
            ascendancy: Pair::load(raw_dir, "Ascendancy")?,
            base_item_types: BaseRows::load(raw_dir)?,
            characters: Pair::load(raw_dir, "Characters")?,
            client_strings: Pair::load(raw_dir, "ClientStrings")?,
            item_classes: Pair::load(raw_dir, "ItemClasses")?,
            monster_varieties: Pair::load(raw_dir, "MonsterVarieties")?,
            npc_talk: Pair::load(raw_dir, "NPCTalk")?,
            npcs: Pair::load(raw_dir, "NPCs")?,
            quest: Pair::load(raw_dir, "Quest")?,
            quest_reward_offers: Pair::load(raw_dir, "QuestRewardOffers")?,
            quest_rewards: Pair::load(raw_dir, "QuestRewards")?,
            skill_gems: Pair::load(raw_dir, "SkillGems")?,
            world_areas: Pair::load(raw_dir, "WorldAreas")?,
            words: load_words(raw_dir)?,
        })
    }
}

pub(super) fn validate_quest_rows(t: &Tables) -> anyhow::Result<()> {
    let mut offer_ids = BTreeSet::new();
    for offer in &t.quest_reward_offers.en {
        ensure!(
            offer_ids.insert(offer.Id.as_str()),
            "QuestRewardOffers: 중복 Id {}",
            offer.Id
        );
    }
    let offers = t.quest_reward_offers.en.len();
    let bases = t.base_item_types.en.len();
    for (language, rewards, talks) in [
        ("English", &t.quest_rewards.en, &t.npc_talk.en),
        ("Korean", &t.quest_rewards.ko, &t.npc_talk.ko),
    ] {
        for reward in rewards {
            ensure!(
                reward.Reward < bases,
                "QuestRewards {language} 행 {}: Reward에 없는 BaseItemTypes 행 {}",
                reward.index,
                reward.Reward
            );
            ensure!(
                reward.RewardOffer < offers,
                "QuestRewards {language} 행 {}: 없는 QuestRewardOffers 행 {}",
                reward.index,
                reward.RewardOffer
            );
        }
        for talk in talks {
            if let Some(offer) = talk.QuestRewardOffersKey {
                ensure!(
                    offer < offers,
                    "NPCTalk {language} 행 {}: 없는 QuestRewardOffers 행 {offer}",
                    talk.index
                );
            }
        }
    }
    Ok(())
}
