use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, ensure};
use exile_core::datapack::{
    Classes, Gems, Names, QuestRewards, Unresolved, VendorReward, VendorRewards,
};
use exile_core::ids::{ClassId, GemId, NpcId, QuestId};
use serde::Deserialize;

use crate::exceptions::Exceptions;

use super::{CargoRow, ENDPOINT, LICENSE, SkippedRule, WikiReport};

const CLASS_TABLE: [(&str, &str, &str); 7] = [
    ("Str", "Marauder", "Metadata/Characters/Str/Str"),
    ("Dex", "Ranger", "Metadata/Characters/Dex/Dex"),
    ("Int", "Witch", "Metadata/Characters/Int/Int"),
    ("StrDex", "Duelist", "Metadata/Characters/StrDex/StrDex"),
    ("StrInt", "Templar", "Metadata/Characters/StrInt/StrInt"),
    ("DexInt", "Shadow", "Metadata/Characters/DexInt/DexInt"),
    (
        "StrDexInt",
        "Scion",
        "Metadata/Characters/StrDexInt/StrDexInt",
    ),
];

fn tokens(text: &str) -> BTreeSet<&str> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn classes(row: &CargoRow, names: &Names) -> Result<Classes, String> {
    let codes = tokens(&row.class_ids);
    let english = tokens(&row.classes);
    if codes.is_empty() {
        if !(english.is_empty()
            || english.len() == CLASS_TABLE.len()
                && CLASS_TABLE
                    .iter()
                    .all(|(_, name, _)| english.contains(name))
            || english.len() == 1 && english.contains("All"))
        {
            return Err("class_ids/classes mismatch for all classes".into());
        }
        return Ok(Classes::All);
    }
    let mut expected = BTreeSet::new();
    let mut ids = Vec::with_capacity(codes.len());
    for code in codes {
        let (_, name, id) = CLASS_TABLE
            .iter()
            .find(|(known, _, _)| *known == code)
            .ok_or_else(|| format!("unknown class code: {code}"))?;
        let id = ClassId::from(*id);
        if names
            .characters
            .get(&id)
            .is_none_or(|entry| entry.en != *name)
        {
            return Err(format!(
                "class is absent or inconsistent in Characters: {code}"
            ));
        }
        expected.insert(*name);
        ids.push(id);
    }
    if expected != english {
        return Err("class_ids/classes mismatch".into());
    }
    ids.sort();
    Ok(Classes::List(ids))
}

pub(super) fn load_npc_shops(path: &Path) -> anyhow::Result<BTreeMap<String, u8>> {
    fn has_shop<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
        Ok(Option::<serde::de::IgnoredAny>::deserialize(d)?.is_some())
    }
    #[derive(Deserialize)]
    struct RawNpc {
        #[serde(rename = "Id")]
        id: String,
        #[serde(rename = "ShopSet", deserialize_with = "has_shop")]
        has_shop: bool,
    }
    let file = fs::File::open(path).with_context(|| format!("Reading {}", path.display()))?;
    let rows: Vec<RawNpc> = serde_json::from_reader(std::io::BufReader::new(file))
        .context("Invalid NPCs.json: Id and ShopSet columns are required")?;
    ensure!(!rows.is_empty(), "NPCs.json contains no NPC rows");
    Ok(rows
        .into_iter()
        .filter(|row| row.has_shop)
        .filter_map(|row| {
            let act = row
                .id
                .strip_prefix("Metadata/NPC/Act")?
                .split_once('/')?
                .0
                .parse::<u8>()
                .ok()?;
            Some((row.id, act))
        })
        .collect())
}

pub fn map_rows(
    rows: &[CargoRow],
    names: &Names,
    gems: &Gems,
    rewards: &QuestRewards,
    npc_shops: &BTreeMap<String, u8>,
    exceptions: &Exceptions,
    fetched_at: &str,
) -> WikiReport {
    let mut resolved_gems = BTreeSet::new();
    let mut unidentified_gems = BTreeSet::new();
    let mut matched = BTreeSet::new();
    let mut skipped_counts = vec![0; exceptions.quest_rule.len()];
    let mut vendor = VendorRewards {
        source: ENDPOINT.into(),
        license: LICENSE.into(),
        fetched_at: fetched_at.into(),
        rewards: Vec::new(),
        unresolved: Vec::new(),
    };
    let mut gem_titles: BTreeMap<&str, Vec<&GemId>> = BTreeMap::new();
    for (id, name) in &names.gems {
        if gems.contains_key(id) {
            gem_titles.entry(&name.en).or_default().push(id);
        }
    }
    let mut npc_names: BTreeMap<&str, BTreeSet<&NpcId>> = BTreeMap::new();
    for (id, name) in &names.npcs {
        npc_names.entry(&name.en).or_default().insert(id);
    }
    for row in rows {
        let metadata_id = row.metadata_id.as_deref().filter(|s| !s.trim().is_empty());
        let gem = if let Some(id) = metadata_id {
            let gem = GemId::from(id);
            if gems.contains_key(&gem) && names.gems.contains_key(&gem) {
                Ok(gem)
            } else {
                Err(format!("unmatched metadata_id: {id}"))
            }
        } else {
            match gem_titles.get(row.wiki_page.as_str()).map(Vec::as_slice) {
                Some([gem]) => Ok((*gem).clone()),
                _ => Err("missing or ambiguous gem title".into()),
            }
        };
        match &gem {
            Ok(gem) => {
                resolved_gems.insert(gem.clone());
            }
            Err(_) => {
                unidentified_gems.insert(metadata_id.unwrap_or(&row.wiki_page));
            }
        }
        let result = (|| -> Result<Option<VendorReward>, String> {
            let gem = gem?;
            let quest_id = row.quest_id.as_deref().ok_or("missing required quest_id")?;
            let mut quest = QuestId::from(quest_id);
            let mut rules = exceptions
                .quest_rule
                .iter()
                .enumerate()
                .filter(|(_, rule)| {
                    rule.quest == quest && (rule.gems.is_empty() || rule.gems.contains(&gem))
                });
            let rule = rules.next();
            if rules.next().is_some() {
                return Err("overlapping quest rules".into());
            }
            if let Some((index, rule)) = rule {
                if rule.skip == Some(true) {
                    skipped_counts[index] += 1;
                    matched.insert(gem);
                    return Ok(None);
                }
                let target = rule
                    .target_offer
                    .as_ref()
                    .and_then(|id| rewards.offers.get(id))
                    .ok_or_else(|| "quest_rule target_offer does not exist".to_owned())?;
                quest = target.quest.clone();
            }
            let npc_name = row.npc.as_deref().ok_or("missing required npc")?;
            let act = row.act.ok_or("missing required act")?;
            let quest_entry = names
                .quests
                .get(&quest)
                .ok_or_else(|| format!("unknown quest: {quest}"))?;
            if quest_entry.act != act {
                return Err("quest act mismatch".into());
            }
            let classes = classes(row, names)?;
            let alias = exceptions
                .npc_alias
                .iter()
                .find(|alias| alias.name == npc_name);
            let npc = if let Some(alias) = alias {
                &alias.npc
            } else {
                let candidates = npc_names
                    .get(npc_name)
                    .ok_or_else(|| "unknown NPC name".to_owned())?;
                if candidates.len() == 1 {
                    *candidates.first().expect("one candidate")
                } else {
                    let mut possible = candidates
                        .iter()
                        .copied()
                        .filter(|id| npc_shops.get(id.as_str()) == Some(&act));
                    let npc = possible
                        .next()
                        .ok_or_else(|| "no NPC matches act and ShopSet".to_owned())?;
                    if possible.next().is_some() {
                        return Err("ambiguous NPC after act and ShopSet".into());
                    }
                    npc
                }
            };
            if !names.npcs.contains_key(npc) {
                return Err("NPC alias points to an unknown NPC".into());
            }
            Ok(Some(VendorReward {
                gem,
                quest,
                npc: npc.clone(),
                act,
                classes,
            }))
        })();
        match result {
            Ok(Some(reward)) => {
                matched.insert(reward.gem.clone());
                vendor.rewards.push(reward);
            }
            Ok(None) => {}
            Err(reason) => vendor.unresolved.push(Unresolved {
                wiki_page: row.wiki_page.clone(),
                reason: format!(
                    "quest={:?} act={:?} npc={:?}: {reason}",
                    row.quest_id, row.act, row.npc
                ),
            }),
        }
    }
    // 사라진 은총을 마친 뒤 릴리는 다른 상인의 젬을 모든 직업에 판다. 위키에는 일부 행이 빠져 있다.
    let mut missing: BTreeSet<_> = vendor.rewards.iter().map(|r| r.gem.clone()).collect();
    let mut lilly = None;
    vendor.rewards.retain_mut(|reward| {
        if reward.quest.as_str() != "a6q4" || reward.npc.as_str() != "Metadata/NPC/Act6/Lilly" {
            return true;
        }
        if let Classes::List(ids) = &reward.classes
            && ids.len() != CLASS_TABLE.len()
        {
            return true;
        }
        reward.classes = Classes::All;
        lilly.get_or_insert_with(|| reward.clone());
        // 같은 젬이 두 표기로 오면 첫 판매 행만 남긴다.
        missing.remove(&reward.gem)
    });
    if let Some(template) = lilly {
        vendor
            .rewards
            .extend(missing.into_iter().map(|gem| VendorReward {
                gem,
                ..template.clone()
            }));
    }
    let skipped = exceptions
        .quest_rule
        .iter()
        .zip(skipped_counts)
        .filter(|(_, count)| *count != 0)
        .map(|(rule, rows)| SkippedRule {
            quest: rule.quest.clone(),
            reason: rule.reason.clone(),
            checked_on: rule.checked_on.clone(),
            rows,
        })
        .collect();
    WikiReport {
        vendor,
        rows: rows.len(),
        server_count: None,
        duplicate_rows: 0,
        requests: 0,
        wiki_gems: resolved_gems.len() + unidentified_gems.len(),
        matched_gems: matched.len(),
        skipped,
    }
}
