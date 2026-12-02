use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::Path;

use anyhow::{Context, bail, ensure};
use exile_core::datapack::{
    AreaEntry, AscendancyEntry, BaseEntry, Choice, GemEntry, GemKind, Gems, Items, NameEntry,
    Names, Offer, QuestEntry, QuestRewards,
};
use exile_core::game::Game;
use exile_core::ids::{
    AreaId, AscendancyId, ClassId, GemId, ItemClassId, MonsterId, NpcId, OfferId, QuestId,
};
use serde::Serialize;

use crate::config::BuildConfig;
use crate::exceptions::Exceptions;

const CONFIRM_GEM_KO: &str = "화염구";
const CONFIRM_CLIENT_STRING_KO: &str = "아이템 종류";
const CONFIRM_AREA_KO: &str = "라이온아이 초소";
const CONFIRM_POE2_AREA_KO: &str = "클리어펠 야영지";

const GEM_ITEM_CLASSES: [&str; 2] = ["Active Skill Gem", "Support Skill Gem"];
const POE2_UNCUT_CLASSES: [&str; 3] = [
    "UncutSkillGemStackable",
    "UncutSupportGemStackable",
    "UncutReservationGemStackable",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActAreas {
    pub areas: usize,
    /// Id 오름차순.
    pub towns: Vec<AreaId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TablesReport {
    pub rows: BTreeMap<String, usize>,
    pub areas_by_act: BTreeMap<u8, ActAreas>,
    pub gem_types: BTreeMap<u32, usize>,
    pub duplicate_gem_names: Vec<(String, Vec<GemId>)>,
    /// 한국어 이름이 비어 원본 이름을 쓴 행(`표 Id: 원본 이름`).
    pub english_fallback: Vec<String>,
    pub item_name_warnings: Vec<String>,
}

impl fmt::Display for TablesReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "표별 행 수:")?;
        for (table, n) in &self.rows {
            writeln!(f, "  {table}: {n}")?;
        }
        writeln!(f, "막별 지역 수:")?;
        for (act, summary) in &self.areas_by_act {
            let towns = if summary.towns.is_empty() {
                "마을 없음".to_owned()
            } else {
                let ids: Vec<&str> = summary.towns.iter().map(AreaId::as_str).collect();
                format!("마을: {}", ids.join(", "))
            };
            writeln!(f, "  {act}막: {}곳 ({towns})", summary.areas)?;
        }
        if !self.gem_types.is_empty() {
            writeln!(f, "SkillGems GemType별 행 수:")?;
            for (gem_type, count) in &self.gem_types {
                writeln!(f, "  {gem_type}: {count}")?;
            }
        }
        writeln!(
            f,
            "한국어 이름이 같은 젬 {}쌍(실패 아님, 설계 §9.1 순서로 고름):",
            self.duplicate_gem_names.len()
        )?;
        for (name, ids) in &self.duplicate_gem_names {
            let ids: Vec<&str> = ids.iter().map(GemId::as_str).collect();
            writeln!(f, "  {name}: {}", ids.join(", "))?;
        }
        for warning in &self.item_name_warnings {
            writeln!(f, "  경고: {warning}")?;
        }
        writeln!(
            f,
            "한국어 이름이 없어 원본 이름을 쓴 행 {}개:",
            self.english_fallback.len()
        )?;
        for row in &self.english_fallback {
            writeln!(f, "  {row}")?;
        }
        Ok(())
    }
}

#[allow(non_snake_case)]
mod raw {
    use exile_core::datapack::GemColor;
    use serde::Deserialize;
    use serde::de::DeserializeOwned;

    pub trait Row: DeserializeOwned {
        fn index(&self) -> usize;
        fn id(&self) -> Option<&str>;
    }

    macro_rules! rows {
        ($($name:ident { $($field:ident : $ty:ty),* $(,)? } id = $id:tt;)+) => {$(
            #[derive(Debug, Deserialize)]
            pub struct $name {
                #[serde(rename = "_index")]
                pub index: usize,
                $(pub $field: $ty,)*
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
        Characters { Id: String, Name: String } id = yes;
        ClientStrings { Id: String, Text: String } id = yes;
        ItemClasses { Id: String, Name: String } id = yes;
        MonsterVarieties { Id: String, Name: String } id = yes;
        NPCTalk { NPCKey: usize, QuestRewardOffersKey: Option<usize> } id = no;
        NPCs { Id: String, Name: String } id = yes;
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
            IsSpiritGem: Option<bool>,
        } id = no;
        Poe2WorldAreas { Id: String, Name: String, Act: i32, IsTown: bool } id = yes;
        WorldAreas {
            Id: String,
            Name: String,
            Act: i32,
            IsTown: bool,
            Bosses_MonsterVarietiesKeys: Vec<usize>,
        } id = yes;
        Words { Wordlist: u32, Text: String, Text2: String } id = no;
    }
}

use raw::Row;

struct Pair<T> {
    en: Vec<T>,
    ko: Vec<T>,
}

impl<T: Row> Pair<T> {
    fn load(raw_dir: &Path, table: &str) -> anyhow::Result<Self> {
        let en = load_rows::<T>(raw_dir, "English", table)?;
        let ko = load_rows::<T>(raw_dir, "Korean", table)?;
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

    fn rows(&self) -> impl Iterator<Item = (&T, &T)> {
        self.en.iter().zip(&self.ko)
    }
}

fn load_rows<T: Row>(raw_dir: &Path, lang: &str, table: &str) -> anyhow::Result<Vec<T>> {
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

struct BaseRows {
    en: Vec<raw::BaseItemTypes>,
    ko: Vec<String>,
}

impl BaseRows {
    fn load(raw_dir: &Path) -> anyhow::Result<Self> {
        let en = load_rows::<raw::BaseItemTypes>(raw_dir, "English", "BaseItemTypes")?;
        let localized = load_rows::<raw::BaseItemTypes>(raw_dir, "Korean", "BaseItemTypes")?;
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

struct Tables {
    armour_types: Vec<raw::ArmourTypes>,
    ascendancy: Pair<raw::Ascendancy>,
    base_item_types: BaseRows,
    characters: Pair<raw::Characters>,
    client_strings: Pair<raw::ClientStrings>,
    item_classes: Pair<raw::ItemClasses>,
    monster_varieties: Pair<raw::MonsterVarieties>,
    npc_talk: Pair<raw::NPCTalk>,
    npcs: Pair<raw::NPCs>,
    quest: Pair<raw::Quest>,
    quest_reward_offers: Pair<raw::QuestRewardOffers>,
    quest_rewards: Pair<raw::QuestRewards>,
    skill_gems: Pair<raw::SkillGems>,
    world_areas: Pair<raw::WorldAreas>,
    words: Pair<raw::Words>,
}

impl Tables {
    fn load(raw_dir: &Path) -> anyhow::Result<Self> {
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
            words: Pair::load(raw_dir, "Words")?,
        })
    }
}

#[derive(Default)]
struct Ctx {
    errs: Vec<String>,
    english_fallback: Vec<String>,
}

impl Ctx {
    fn err(&mut self, msg: String) {
        self.errs.push(msg);
    }

    fn ko(&mut self, table: &str, id: &str, ko: &str, en: &str) -> String {
        if !ko.trim().is_empty() {
            return ko.to_owned();
        }
        if !en.trim().is_empty() {
            self.english_fallback.push(format!("{table} {id}: {en}"));
        }
        en.to_owned()
    }

    fn insert<K: Ord + fmt::Display, V>(
        &mut self,
        table: &str,
        map: &mut BTreeMap<K, V>,
        key: K,
        value: V,
    ) {
        match map.entry(key) {
            Entry::Vacant(v) => {
                v.insert(value);
            }
            Entry::Occupied(o) => self.err(format!("{table}: Id {}가 두 번 나옵니다", o.key())),
        }
    }
}

struct NameGroup<'a, T> {
    en: &'a str,
    first: T,
    conflicting_english: BTreeSet<&'a str>,
}

fn unambiguous_names<'a, T>(
    table: &str,
    rows: impl Iterator<Item = (&'a str, &'a str, T)>,
    warnings: &mut Vec<String>,
) -> impl Iterator<Item = (&'a str, &'a str, T)> {
    let mut names = BTreeMap::new();
    for (ko, en, row) in rows.filter(|(ko, _, _)| !ko.trim().is_empty()) {
        match names.entry(ko) {
            Entry::Vacant(entry) => {
                entry.insert(NameGroup {
                    en,
                    first: row,
                    conflicting_english: BTreeSet::new(),
                });
            }
            Entry::Occupied(mut entry) => {
                let group = entry.get_mut();
                if group.en != en {
                    group.conflicting_english.insert(en);
                }
            }
        }
    }
    names.retain(|ko, group| {
        if group.conflicting_english.is_empty() {
            return true;
        }
        group.conflicting_english.insert(group.en);
        warnings.push(format!(
            "{table}: 한국어 이름 {ko:?} 제외 (영어 이름: {})",
            group
                .conflicting_english
                .iter()
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        ));
        false
    });
    names
        .into_iter()
        .map(|(ko, group)| (ko, group.en, group.first))
}

fn build_items(t: &Tables, ctx: &mut Ctx, warnings: &mut Vec<String>) -> Items {
    let mut defence = vec![[false; 3]; t.base_item_types.en.len()];
    for row in &t.armour_types {
        if let Some(flags) = defence.get_mut(row.BaseItemTypesKey) {
            *flags = [
                row.ArmourMin > 0,
                row.EvasionMin > 0,
                row.EnergyShieldMin > 0,
            ];
        } else {
            ctx.err(format!(
                "ArmourTypes 행 {}: 없는 BaseItemTypes 행 {}",
                row.index, row.BaseItemTypesKey
            ));
        }
    }
    let base_rows = t
        .base_item_types
        .en
        .iter()
        .zip(&t.base_item_types.ko)
        .filter(|(e, _)| !e.Id.contains("Royale"))
        .map(|(e, ko)| (ko.as_str(), e.Name.as_str(), e));
    let bases = unambiguous_names("BaseItemTypes", base_rows, warnings)
        .filter_map(|(ko, en, row)| {
            let Some(class) = t.item_classes.en.get(row.ItemClassesKey) else {
                ctx.err(format!(
                    "BaseItemTypes {}: 없는 ItemClasses 행 {}",
                    row.Id, row.ItemClassesKey
                ));
                return None;
            };
            let [armour, evasion, energy_shield] = defence[row.index];
            Some((
                row.Id.clone(),
                BaseEntry {
                    en: en.to_owned(),
                    ko: ko.to_owned(),
                    class: ItemClassId::from(class.Id.as_str()),
                    armour,
                    evasion,
                    energy_shield,
                },
            ))
        })
        .collect();
    let unique_rows = t
        .words
        .rows()
        .filter(|(e, k)| e.Wordlist == 6 && k.Wordlist == 6)
        .map(|(e, k)| (k.Text2.as_str(), e.Text.as_str(), ()));
    let uniques = unambiguous_names("Words", unique_rows, warnings)
        .map(|(ko, en, ())| NameEntry {
            en: en.to_owned(),
            ko: ko.to_owned(),
        })
        .collect();
    Items { bases, uniques }
}

fn is_campaign_area(id: &str) -> bool {
    let b = id.as_bytes();
    if !matches!(b.first(), Some(b'1' | b'2')) || b.get(1) != Some(&b'_') {
        return false;
    }
    let rest = &id[2..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && rest[digits..].starts_with('_')
}

fn act(table: &str, id: &str, value: i32, ctx: &mut Ctx) -> u8 {
    u8::try_from(value).unwrap_or_else(|_| {
        ctx.err(format!("{table} {id}: Act {value}를 읽을 수 없습니다"));
        0
    })
}

fn areas_by_act(names: &Names) -> BTreeMap<u8, ActAreas> {
    let mut by_act = BTreeMap::<u8, ActAreas>::new();
    for (id, area) in &names.areas {
        let summary = by_act.entry(area.act).or_default();
        summary.areas += 1;
        if area.is_town {
            summary.towns.push(id.clone());
        }
    }
    by_act
}

#[derive(Default)]
struct Classes {
    all: bool,
    set: BTreeSet<ClassId>,
}

impl Classes {
    fn merge(&mut self, other: Classes) {
        self.all |= other.all;
        self.set.extend(other.set);
    }

    fn into_vec(self) -> Vec<ClassId> {
        if self.all {
            Vec::new()
        } else {
            self.set.into_iter().collect()
        }
    }
}

struct Pending {
    quest: QuestId,
    npcs: Vec<NpcId>,
    choices: BTreeMap<GemId, Classes>,
}

pub fn run_poe2(raw_dir: &Path, cfg: &BuildConfig, out_dir: &Path) -> anyhow::Result<TablesReport> {
    check_extract_meta(raw_dir, cfg)?;
    let areas = Pair::<raw::Poe2WorldAreas>::load(raw_dir, "WorldAreas")?;
    let bases = Pair::<raw::Poe2BaseItemTypes>::load(raw_dir, "BaseItemTypes")?;
    let classes = Pair::<raw::ItemClasses>::load(raw_dir, "ItemClasses")?;
    let characters = Pair::<raw::Characters>::load(raw_dir, "Characters")?;
    let ascendancy = Pair::<raw::Ascendancy>::load(raw_dir, "Ascendancy")?;
    let skills = load_rows::<raw::Poe2SkillGems>(raw_dir, "English", "SkillGems")?;
    let strings = Pair::<raw::ClientStrings>::load(raw_dir, "ClientStrings")?;
    let mut names = Names::default();
    let mut ctx = Ctx::default();
    for (e, k) in areas.rows() {
        let entry = AreaEntry {
            en: e.Name.clone(),
            ko: ctx.ko("WorldAreas", &e.Id, &k.Name, &e.Name),
            act: act("WorldAreas", &e.Id, e.Act, &mut ctx),
            is_town: e.IsTown,
        };
        ctx.insert(
            "WorldAreas",
            &mut names.areas,
            AreaId::from(e.Id.as_str()),
            entry,
        );
    }
    for (e, k) in classes.rows().filter(|(_, k)| !k.Name.trim().is_empty()) {
        ctx.insert(
            "ItemClasses",
            &mut names.item_classes,
            ItemClassId::from(e.Id.as_str()),
            NameEntry {
                en: e.Name.clone(),
                ko: k.Name.clone(),
            },
        );
    }
    let mut gem_types = BTreeMap::new();
    let mut gems = Gems::new();
    for g in skills {
        *gem_types.entry(g.GemType).or_default() += 1;
        let base = bases.en.get(g.BaseItemType).with_context(|| {
            format!(
                "SkillGems 행 {}: 없는 BaseItemTypes 행 {}",
                g.index, g.BaseItemType
            )
        })?;
        let id = GemId::from(base.Id.as_str());
        let entry = NameEntry {
            en: base.Name.clone(),
            ko: ctx.ko(
                "BaseItemTypes",
                &base.Id,
                &bases.ko[base.index].Name,
                &base.Name,
            ),
        };
        ctx.insert("BaseItemTypes", &mut names.gems, id.clone(), entry);
        let support = g.GemType == 1;
        let kind = if support {
            Some(GemKind::Support)
        } else {
            g.IsSpiritGem.map(|spirit| {
                if spirit {
                    GemKind::Spirit
                } else {
                    GemKind::Skill
                }
            })
        };
        gems.insert(
            id,
            GemEntry {
                support,
                vaal: g.IsVaalVariant,
                required_level: g.MinLevelReq,
                color: g.GemColour.0,
                kind,
            },
        );
    }
    let mut items = Items::default();
    for (e, k) in bases.rows() {
        let class = classes.en.get(e.ItemClass).with_context(|| {
            format!(
                "BaseItemTypes {}: 없는 ItemClasses 행 {}",
                e.Id, e.ItemClass
            )
        })?;
        if POE2_UNCUT_CLASSES.contains(&class.Id.as_str()) {
            let ko = ctx.ko("BaseItemTypes", &e.Id, &k.Name, &e.Name);
            ctx.insert(
                "BaseItemTypes",
                &mut items.bases,
                e.Id.clone(),
                BaseEntry {
                    en: e.Name.clone(),
                    ko,
                    class: ItemClassId::from(class.Id.as_str()),
                    armour: false,
                    evasion: false,
                    energy_shield: false,
                },
            );
        }
    }
    for id in POE2_UNCUT_CLASSES {
        if !items.bases.values().any(|base| base.class.as_str() == id) {
            ctx.err(format!(
                "ItemClasses {id}: 미가공 젬 베이스가 없습니다(젬 세공·링크 판정에 필요)"
            ));
        }
    }
    add_class_names(&characters, &ascendancy, &mut names, &mut ctx);
    add_client_strings(&strings, cfg, &mut names, &mut ctx);
    check_korean(&names, CONFIRM_POE2_AREA_KO, &mut ctx)?;
    let rows = BTreeMap::from([
        ("WorldAreas".into(), names.areas.len()),
        ("BaseItemTypes".into(), names.gems.len()),
        ("ItemClasses".into(), names.item_classes.len()),
        ("Characters".into(), names.characters.len()),
        ("Ascendancy".into(), names.ascendancies.len()),
        ("ClientStrings".into(), names.client_strings.len()),
        ("items.bases".into(), items.bases.len()),
    ]);
    write_json(&out_dir.join("game/names.json"), &names)?;
    write_json(&out_dir.join("game/gems.json"), &gems)?;
    write_json(&out_dir.join("game/items.json"), &items)?;
    Ok(TablesReport {
        rows,
        areas_by_act: areas_by_act(&names),
        gem_types,
        duplicate_gem_names: duplicate_gem_names(&names),
        english_fallback: ctx.english_fallback,
        item_name_warnings: Vec::new(),
    })
}

pub fn run(
    raw_dir: &Path,
    cfg: &BuildConfig,
    ex: &Exceptions,
    out_dir: &Path,
) -> anyhow::Result<TablesReport> {
    check_extract_meta(raw_dir, cfg)?;
    let t = Tables::load(raw_dir)?;
    validate_quest_rows(&t)?;
    let mut ctx = Ctx::default();

    let mut names = Names {
        areas: BTreeMap::new(),
        quests: BTreeMap::new(),
        npcs: BTreeMap::new(),
        gems: BTreeMap::new(),
        item_classes: BTreeMap::new(),
        characters: BTreeMap::new(),
        ascendancies: BTreeMap::new(),
        monsters: BTreeMap::new(),
        client_strings: BTreeMap::new(),
    };
    let mut gems = Gems::new();
    let mut area_bosses: BTreeMap<AreaId, Vec<MonsterId>> = BTreeMap::new();

    let mut boss_indexes: BTreeSet<usize> = BTreeSet::new();
    for (e, k) in t.world_areas.rows().filter(|(e, _)| {
        is_campaign_area(&e.Id) || ex.extra_area.iter().any(|r| r.area.as_str() == e.Id)
    }) {
        let ko = ctx.ko("WorldAreas", &e.Id, &k.Name, &e.Name);
        let act = act("WorldAreas", &e.Id, e.Act, &mut ctx);
        let entry = AreaEntry {
            en: e.Name.clone(),
            ko,
            act,
            is_town: e.IsTown,
        };
        ctx.insert(
            "WorldAreas",
            &mut names.areas,
            AreaId::from(e.Id.as_str()),
            entry,
        );
        let mut bosses = Vec::new();
        for &m in &e.Bosses_MonsterVarietiesKeys {
            match t.monster_varieties.en.get(m) {
                Some(mv) => {
                    boss_indexes.insert(m);
                    bosses.push(MonsterId::from(mv.Id.as_str()));
                }
                None => ctx.err(format!("WorldAreas {}: 없는 몬스터 행 {m}", e.Id)),
            }
        }
        area_bosses.insert(AreaId::from(e.Id.as_str()), bosses);
    }

    for extra in &ex.extra_monster {
        match t
            .monster_varieties
            .en
            .iter()
            .find(|m| m.Id == extra.monster.as_str())
        {
            Some(m) => {
                boss_indexes.insert(m.index);
            }
            None => ctx.err(format!(
                "extra_monster {}: 원본 표에 없습니다",
                extra.monster
            )),
        }
    }
    for &i in &boss_indexes {
        let (e, k) = (&t.monster_varieties.en[i], &t.monster_varieties.ko[i]);
        let ko = ctx.ko("MonsterVarieties", &e.Id, &k.Name, &e.Name);
        let entry = NameEntry {
            en: e.Name.clone(),
            ko,
        };
        ctx.insert(
            "MonsterVarieties",
            &mut names.monsters,
            MonsterId::from(e.Id.as_str()),
            entry,
        );
    }

    for (e, k) in t.quest.rows().filter(|(e, _)| (1..=10).contains(&e.Act)) {
        let ko = ctx.ko("Quest", &e.Id, &k.Name, &e.Name);
        let act = act("Quest", &e.Id, e.Act, &mut ctx);
        let entry = QuestEntry {
            en: e.Name.clone(),
            ko,
            act,
        };
        ctx.insert(
            "Quest",
            &mut names.quests,
            QuestId::from(e.Id.as_str()),
            entry,
        );
    }

    for (e, k) in t.npcs.rows() {
        let ko = ctx.ko("NPCs", &e.Id, &k.Name, &e.Name);
        let entry = NameEntry {
            en: e.Name.clone(),
            ko,
        };
        ctx.insert("NPCs", &mut names.npcs, NpcId::from(e.Id.as_str()), entry);
    }

    let mut gem_by_base: HashMap<usize, GemId> = HashMap::new();
    for g in &t.skill_gems.en {
        let Some(base) = t.base_item_types.en.get(g.BaseItemTypesKey) else {
            ctx.err(format!(
                "SkillGems 행 {}: 없는 BaseItemTypes 행 {}",
                g.index, g.BaseItemTypesKey
            ));
            continue;
        };
        if base.Id.contains("Royale") {
            continue;
        }
        let ko = ctx.ko(
            "BaseItemTypes",
            &base.Id,
            &t.base_item_types.ko[base.index],
            &base.Name,
        );
        let id = GemId::from(base.Id.as_str());
        let entry = NameEntry {
            en: base.Name.clone(),
            ko,
        };
        ctx.insert("BaseItemTypes", &mut names.gems, id.clone(), entry);
        let gem = GemEntry {
            support: g.IsSupport,
            vaal: g.IsVaalVariant,
            required_level: base.DropLevel,
            color: g.GemColour.0,
            kind: None,
        };
        gems.insert(id.clone(), gem);
        gem_by_base.insert(base.index, id);
    }

    for (e, k) in t
        .item_classes
        .rows()
        .filter(|(_, k)| !k.Name.trim().is_empty())
    {
        let entry = NameEntry {
            en: e.Name.clone(),
            ko: k.Name.clone(),
        };
        ctx.insert(
            "ItemClasses",
            &mut names.item_classes,
            ItemClassId::from(e.Id.as_str()),
            entry,
        );
    }

    add_class_names(&t.characters, &t.ascendancy, &mut names, &mut ctx);

    add_client_strings(&t.client_strings, cfg, &mut names, &mut ctx);

    let mut offer_meta: Vec<(OfferId, QuestId)> = Vec::new();
    for o in &t.quest_reward_offers.en {
        match t.quest.en.get(o.QuestKey) {
            Some(q) => {
                offer_meta.push((OfferId::from(o.Id.as_str()), QuestId::from(q.Id.as_str())))
            }
            None => {
                ctx.err(format!(
                    "QuestRewardOffers {}: 없는 Quest 행 {}",
                    o.Id, o.QuestKey
                ));
                offer_meta.push((OfferId::from(o.Id.as_str()), QuestId::from("")));
            }
        }
    }
    let mut offer_npcs: HashMap<usize, BTreeSet<NpcId>> = HashMap::new();
    for talk in &t.npc_talk.en {
        let Some(offer) = talk.QuestRewardOffersKey else {
            continue;
        };
        match t.npcs.en.get(talk.NPCKey) {
            Some(npc) => {
                offer_npcs
                    .entry(offer)
                    .or_default()
                    .insert(NpcId::from(npc.Id.as_str()));
            }
            None => ctx.err(format!(
                "NPCTalk 행 {}: 없는 NPCs 행 {}",
                talk.index, talk.NPCKey
            )),
        }
    }
    let npcs_of = |offer: usize| -> Vec<NpcId> {
        offer_npcs
            .get(&offer)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default()
    };

    let mut pending: BTreeMap<OfferId, Pending> = BTreeMap::new();
    for r in &t.quest_rewards.en {
        let Some(gem) = gem_by_base.get(&r.Reward) else {
            continue;
        };
        let (offer_id, quest) = &offer_meta[r.RewardOffer];
        let mut classes = Classes {
            all: r.Characters.is_empty(),
            set: BTreeSet::new(),
        };
        for &c in &r.Characters {
            match t.characters.en.get(c) {
                Some(ch) => {
                    classes.set.insert(ClassId::from(ch.Id.as_str()));
                }
                None => ctx.err(format!(
                    "QuestRewards 행 {}: 없는 Characters 행 {c}",
                    r.index
                )),
            }
        }
        pending
            .entry(offer_id.clone())
            .or_insert_with(|| Pending {
                quest: quest.clone(),
                npcs: npcs_of(r.RewardOffer),
                choices: BTreeMap::new(),
            })
            .choices
            .entry(gem.clone())
            .or_default()
            .merge(classes);
    }

    for rule in &ex.quest_rule {
        if rule.skip == Some(true) {
            pending.retain(|_, p| {
                if p.quest != rule.quest {
                    return true;
                }
                if rule.gems.is_empty() {
                    return false;
                }
                p.choices.retain(|gem, _| !rule.gems.contains(gem));
                !p.choices.is_empty()
            });
            continue;
        }
        let in_quest: Vec<OfferId> = pending
            .iter()
            .filter(|(_, p)| p.quest == rule.quest)
            .map(|(id, _)| id.clone())
            .collect();
        let Some(target) = &rule.target_offer else {
            continue;
        };
        let Some(target_index) = offer_meta.iter().position(|(id, _)| id == target) else {
            ctx.err(format!(
                "quest_rule {}: 원본 QuestRewardOffers에 {target}가 없습니다",
                rule.quest
            ));
            continue;
        };
        if offer_meta[target_index].1 != rule.quest {
            ctx.err(format!(
                "quest_rule {}: {target}는 퀘스트 {}의 묶음입니다",
                rule.quest, offer_meta[target_index].1
            ));
            continue;
        }
        let mut moved: Vec<(GemId, Classes)> = Vec::new();
        for id in in_quest.iter().filter(|id| *id != target) {
            let Some(p) = pending.get_mut(id) else {
                continue;
            };
            let picked: Vec<GemId> = p
                .choices
                .keys()
                .filter(|g| rule.gems.is_empty() || rule.gems.contains(g))
                .cloned()
                .collect();
            for g in picked {
                if let Some(c) = p.choices.remove(&g) {
                    moved.push((g, c));
                }
            }
            if p.choices.is_empty() {
                pending.remove(id);
            }
        }
        if moved.is_empty() {
            continue;
        }
        let dest = pending.entry(target.clone()).or_insert_with(|| Pending {
            quest: rule.quest.clone(),
            npcs: npcs_of(target_index),
            choices: BTreeMap::new(),
        });
        for (g, c) in moved {
            dest.choices.entry(g).or_default().merge(c);
        }
    }

    let mut offers: BTreeMap<OfferId, Offer> = BTreeMap::new();
    for (id, p) in pending {
        if !names.quests.contains_key(&p.quest) {
            ctx.err(format!(
                "보상 묶음 {id}: 퀘스트 {}가 이름 사전에 없습니다",
                p.quest
            ));
        }
        offers.insert(
            id,
            Offer {
                quest: p.quest,
                npcs: p.npcs,
                choices: p
                    .choices
                    .into_iter()
                    .map(|(gem, classes)| Choice {
                        gem,
                        classes: classes.into_vec(),
                    })
                    .collect(),
            },
        );
    }
    let rewards = QuestRewards { offers };
    let mut item_name_warnings = Vec::new();
    let items = build_items(&t, &mut ctx, &mut item_name_warnings);

    for err in ex.validate(&names) {
        ctx.err(format!("exceptions.toml: {err}"));
    }
    unique_en(
        "Characters",
        names
            .characters
            .iter()
            .map(|(id, e)| (id.as_str(), e.en.as_str())),
        &mut ctx,
    );
    unique_en(
        "Ascendancy",
        names
            .ascendancies
            .iter()
            .map(|(id, e)| (id.as_str(), e.en.as_str())),
        &mut ctx,
    );
    for class in GEM_ITEM_CLASSES {
        match names.item_classes.get(&ItemClassId::from(class)) {
            None => ctx.err(format!(
                "ItemClasses {class}: 한국어 이름이 있는 행이 없습니다"
            )),
            Some(entry) => {
                let same: Vec<&str> = names
                    .item_classes
                    .iter()
                    .filter(|(_, e)| e.ko == entry.ko)
                    .map(|(id, _)| id.as_str())
                    .collect();
                if same.len() > 1 {
                    ctx.err(format!(
                        "ItemClasses {class}: 한국어 이름 {:?}이 {}에도 쓰입니다",
                        entry.ko,
                        same.join(", ")
                    ));
                }
            }
        }
    }
    check_korean(&names, CONFIRM_AREA_KO, &mut ctx)?;
    let duplicate_gem_names = duplicate_gem_names(&names);

    let rows = BTreeMap::from([
        ("WorldAreas".to_owned(), names.areas.len()),
        ("Quest".to_owned(), names.quests.len()),
        ("NPCs".to_owned(), names.npcs.len()),
        ("BaseItemTypes".to_owned(), names.gems.len()),
        ("ItemClasses".to_owned(), names.item_classes.len()),
        ("Characters".to_owned(), names.characters.len()),
        ("Ascendancy".to_owned(), names.ascendancies.len()),
        ("MonsterVarieties".to_owned(), names.monsters.len()),
        ("ClientStrings".to_owned(), names.client_strings.len()),
        ("QuestRewards".to_owned(), rewards.offers.len()),
        ("items.bases".to_owned(), items.bases.len()),
        ("items.uniques".to_owned(), items.uniques.len()),
    ]);

    write_json(&out_dir.join("game/names.json"), &names)?;
    write_json(&out_dir.join("game/quest_rewards.json"), &rewards)?;
    write_json(&out_dir.join("game/gems.json"), &gems)?;
    write_json(&out_dir.join("game/items.json"), &items)?;
    let regex_ko: BTreeSet<&GemId> = ex
        .korean_search_gem
        .iter()
        .map(|entry| &entry.gem)
        .collect();
    write_json(&out_dir.join("game/regex_ko.json"), &regex_ko)?;
    write_json(&out_dir.join("build-cache/area_bosses.json"), &area_bosses)?;

    Ok(TablesReport {
        rows,
        areas_by_act: areas_by_act(&names),
        gem_types: BTreeMap::new(),
        duplicate_gem_names,
        english_fallback: ctx.english_fallback,
        item_name_warnings,
    })
}

fn validate_quest_rows(t: &Tables) -> anyhow::Result<()> {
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

fn add_class_names(
    characters: &Pair<raw::Characters>,
    ascendancy: &Pair<raw::Ascendancy>,
    names: &mut Names,
    ctx: &mut Ctx,
) {
    for (e, k) in characters.rows() {
        let ko = ctx.ko("Characters", &e.Id, &k.Name, &e.Name);
        let entry = NameEntry {
            en: e.Name.clone(),
            ko,
        };
        ctx.insert(
            "Characters",
            &mut names.characters,
            ClassId::from(e.Id.as_str()),
            entry,
        );
    }
    for (e, k) in ascendancy.rows() {
        let ko = ctx.ko("Ascendancy", &e.Id, &k.Name, &e.Name);
        let Some(character) = characters.en.get(e.Character) else {
            ctx.err(format!(
                "Ascendancy {}: 없는 Characters 행 {}",
                e.Id, e.Character
            ));
            continue;
        };
        let entry = AscendancyEntry {
            en: e.Name.clone(),
            ko,
            character: ClassId::from(character.Id.as_str()),
        };
        ctx.insert(
            "Ascendancy",
            &mut names.ascendancies,
            AscendancyId::from(e.Id.as_str()),
            entry,
        );
    }
}

fn add_client_strings(
    strings: &Pair<raw::ClientStrings>,
    cfg: &BuildConfig,
    names: &mut Names,
    ctx: &mut Ctx,
) {
    for wanted in &cfg.client_strings {
        match strings.rows().find(|(e, _)| &e.Id == wanted) {
            Some((e, k)) => {
                let ko = ctx.ko("ClientStrings", &e.Id, &k.Text, &e.Text);
                let entry = NameEntry {
                    en: e.Text.clone(),
                    ko,
                };
                ctx.insert(
                    "ClientStrings",
                    &mut names.client_strings,
                    e.Id.clone(),
                    entry,
                );
            }
            None => ctx.err(format!("ClientStrings {wanted}: 원본 표에 없습니다")),
        }
    }
}

fn check_korean(names: &Names, area_ko: &str, ctx: &mut Ctx) -> anyhow::Result<()> {
    for (table, expected, found) in [
        (
            "젬 이름",
            CONFIRM_GEM_KO,
            names.gems.values().any(|e| e.ko == CONFIRM_GEM_KO),
        ),
        (
            "ClientStrings",
            CONFIRM_CLIENT_STRING_KO,
            names
                .client_strings
                .values()
                .any(|e| e.ko == CONFIRM_CLIENT_STRING_KO),
        ),
        (
            "지역 이름",
            area_ko,
            names.areas.values().any(|e| e.ko == area_ko),
        ),
    ] {
        if !found {
            ctx.err(format!(
                "확인용 값 {expected:?}이 한국어 {table}에 없습니다"
            ));
        }
    }
    if !ctx.errs.is_empty() {
        bail!(
            "tables 실패({}건):\n  - {}",
            ctx.errs.len(),
            ctx.errs.join("\n  - ")
        );
    }
    Ok(())
}

fn duplicate_gem_names(names: &Names) -> Vec<(String, Vec<GemId>)> {
    let mut by_ko: BTreeMap<&str, Vec<GemId>> = BTreeMap::new();
    for (id, e) in &names.gems {
        by_ko.entry(&e.ko).or_default().push(id.clone());
    }
    by_ko
        .into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|(name, ids)| (name.to_owned(), ids))
        .collect()
}

fn unique_en<'a>(table: &str, rows: impl Iterator<Item = (&'a str, &'a str)>, ctx: &mut Ctx) {
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for (id, en) in rows {
        if let Some(first) = seen.insert(en, id) {
            ctx.err(format!(
                "{table}: 영어 이름 {en:?}이 {first}와 {id}에 중복입니다"
            ));
        }
    }
}

fn check_extract_meta(raw_dir: &Path, cfg: &BuildConfig) -> anyhow::Result<()> {
    let path = raw_dir.join("extract-meta.json");
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("{}을 읽을 수 없습니다", path.display()))?;
    let meta: serde_json::Value = serde_json::from_str(&text)
        .with_context(|| format!("{}을 해석할 수 없습니다", path.display()))?;
    let game: Game = meta
        .get("game")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    anyhow::ensure!(
        game == cfg.game,
        "{}: 게임 {} != {}",
        path.display(),
        game.token(),
        cfg.game.token()
    );
    match meta.get("patch").and_then(|p| p.as_str()) {
        Some(p) if p == cfg.patch => Ok(()),
        other => bail!(
            "{}: patch가 {other:?}이고 빌드 설정은 {:?}입니다",
            path.display(),
            cfg.patch
        ),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("{}을 만들 수 없습니다", dir.display()))?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    std::fs::write(path, text).with_context(|| format!("{}을 쓸 수 없습니다", path.display()))
}
