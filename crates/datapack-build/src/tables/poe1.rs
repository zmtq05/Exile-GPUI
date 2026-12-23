use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use anyhow::Context;
use exile_core::anoints::RECIPES_FILE;
use exile_core::datapack::{
    AreaEntry, Choice, GemEntry, Gems, NameEntry, Names, Offer, QuestEntry, QuestRewards,
};
use exile_core::ids::{AreaId, ClassId, GemId, ItemClassId, MonsterId, NpcId, OfferId, QuestId};
use serde::Deserialize;

use crate::config::BuildConfig;
use crate::exceptions::Exceptions;
use crate::staging;

use super::items::build_items;
use super::raw::{Pair, Tables, validate_quest_rows};
use super::{
    Ctx, PASSIVE_NAMES_FILE, TablesReport, act, add_class_names, add_client_strings, anoints,
    areas_by_act, check_extract_meta, check_korean, duplicate_gem_names, passive_names, write_json,
};

const CONFIRM_AREA_KO: &str = "라이온아이 초소";
const GEM_ITEM_CLASSES: [&str; 2] = ["Active Skill Gem", "Support Skill Gem"];

fn is_campaign_area(id: &str) -> bool {
    let b = id.as_bytes();
    if !matches!(b.first(), Some(b'1' | b'2')) || b.get(1) != Some(&b'_') {
        return false;
    }
    let rest = &id[2..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && rest[digits..].starts_with('_')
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

#[derive(Deserialize)]
struct LevelingGem {
    required_level: u32,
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
            level: (e.AreaLevel > 0).then_some(e.AreaLevel),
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

    let leveling_gems: HashMap<GemId, LevelingGem> = serde_json::from_str(include_str!(
        "../../../../tools/extract/vendor/exile-leveling/common/data/json/gems.json"
    ))
    .context("exile-leveling의 gems.json을 해석할 수 없습니다")?;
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
            required_level: leveling_gems
                .get(&id)
                .map_or(base.DropLevel, |gem| gem.required_level),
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
    let passive_skills = Pair::load(raw_dir, "PassiveSkills")?;
    let passives = passive_names(&passive_skills);
    let anoints = anoints::build(
        raw_dir,
        cfg.game,
        &passive_skills.en,
        &mut ctx.english_fallback,
    )?;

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
        ("PassiveSkills".to_owned(), passives.len()),
        (
            "anoints".into(),
            anoints.amulets.len() + anoints.rings.len(),
        ),
    ]);

    let regex_ko: BTreeSet<&GemId> = ex
        .korean_search_gem
        .iter()
        .map(|entry| &entry.gem)
        .collect();
    staging::publish_tables(out_dir, || {
        write_json(&out_dir.join("game/names.json"), &names)?;
        write_json(&out_dir.join("game/quest_rewards.json"), &rewards)?;
        write_json(&out_dir.join("game/gems.json"), &gems)?;
        write_json(&out_dir.join("game/items.json"), &items)?;
        write_json(&out_dir.join("game/regex_ko.json"), &regex_ko)?;
        write_json(&out_dir.join(RECIPES_FILE), &anoints)?;
        write_json(&out_dir.join(PASSIVE_NAMES_FILE), &passives)?;
        write_json(&out_dir.join("build-cache/area_bosses.json"), &area_bosses)
    })?;

    Ok(TablesReport {
        rows,
        areas_by_act: areas_by_act(&names),
        gem_types: BTreeMap::new(),
        duplicate_gem_names,
        english_fallback: ctx.english_fallback,
        item_name_warnings,
    })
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
