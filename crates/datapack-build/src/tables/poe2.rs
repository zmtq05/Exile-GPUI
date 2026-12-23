use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context;
use exile_core::anoints::RECIPES_FILE;
use exile_core::datapack::{
    AreaEntry, BaseEntry, GemEntry, GemKind, Gems, Items, NameEntry, Names, QuestEntry,
};
use exile_core::ids::{AreaId, GemId, ItemClassId, MonsterId, NpcId, QuestId};
use exile_core::item_menu::{POE2_AUGMENT_CLASS, POE2_EQUIPMENT_CLASSES};

use crate::config::BuildConfig;
use crate::staging;

use super::items::{unambiguous_names, unique_names};
use super::raw::{self, Pair, load_rows};
use super::{
    Ctx, PASSIVE_NAMES_FILE, TablesReport, act, add_class_names, add_client_strings, anoints,
    areas_by_act, check_extract_meta, check_korean, duplicate_gem_names, passive_names, write_json,
};

const CONFIRM_POE2_AREA_KO: &str = "클리어펠 야영지";
const POE2_CURRENCY_CLASS: &str = "StackableCurrency";
pub(crate) const CURRENCY_NOTES_FILE: &str = "game/currency.json";

/// 장비·증강물·화폐 말고 poe.ninja 거래소에 시세가 있는 종류. 룬 시세가 한국어 이름으로 찾는다.
const POE2_PRICED_CLASSES: [&str; 9] = [
    "Omen",
    "VaultKey",
    "MapFragment",
    "Breachstone",
    "PinnacleKeyStackable",
    "ExpeditionLogbook",
    "Expedition2Logbooks",
    "AtlasCurrency",
    "IncubatorStackable",
];

const POE2_UNCUT_CLASSES: [&str; 3] = [
    "UncutSkillGemStackable",
    "UncutSupportGemStackable",
    "UncutReservationGemStackable",
];

fn menu_class(class_en: &str) -> bool {
    class_en == POE2_AUGMENT_CLASS
        || POE2_EQUIPMENT_CLASSES
            .iter()
            .any(|&(class, _)| class == class_en)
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
            level: e.AreaLevel.filter(|&level| level > 0),
        };
        ctx.insert(
            "WorldAreas",
            &mut names.areas,
            AreaId::from(e.Id.as_str()),
            entry,
        );
    }
    add_guide_names(raw_dir, &mut names, &mut ctx)?;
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
    let armour_types = load_rows::<raw::Poe2ArmourTypes>(raw_dir, "English", "ArmourTypes")?;
    let mut defence = vec![[false; 3]; bases.en.len()];
    for row in &armour_types {
        if let Some(flags) = defence.get_mut(row.BaseItemType) {
            *flags = [row.Armour > 0, row.Evasion > 0, row.EnergyShield > 0];
        } else {
            ctx.err(format!(
                "ArmourTypes 행 {}: 없는 BaseItemTypes 행 {}",
                row.index, row.BaseItemType
            ));
        }
    }
    let mut items = Items::default();
    let mut menu_bases = Vec::new();
    for (e, k) in bases.rows() {
        let class = classes.en.get(e.ItemClass).with_context(|| {
            format!(
                "BaseItemTypes {}: 없는 ItemClasses 행 {}",
                e.Id, e.ItemClass
            )
        })?;
        if POE2_UNCUT_CLASSES.contains(&class.Id.as_str())
            || (class.Id == "StackableCurrency"
                && exile_core::anoints::poe2_emotion_tier(&e.Id).is_some())
        {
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
        } else if !e.Name.trim().is_empty()
            && !e.Name.starts_with('[')
            && (menu_class(&class.Name)
                || class.Id == POE2_CURRENCY_CLASS
                || POE2_PRICED_CLASSES.contains(&class.Id.as_str()))
        {
            menu_bases.push((k.Name.as_str(), e.Name.as_str(), (e, class)));
        }
    }
    let mut item_name_warnings = Vec::new();
    for (ko, en, (e, class)) in unambiguous_names(
        "BaseItemTypes",
        menu_bases.into_iter(),
        |(base, _)| Some(classes.ko[base.ItemClass].Name.as_str()),
        &mut item_name_warnings,
    ) {
        let [armour, evasion, energy_shield] = defence[e.index];
        ctx.insert(
            "BaseItemTypes",
            &mut items.bases,
            e.Id.clone(),
            BaseEntry {
                en: en.to_owned(),
                ko: ko.to_owned(),
                class: ItemClassId::from(class.Id.as_str()),
                armour,
                evasion,
                energy_shield,
            },
        );
    }
    items.uniques = unique_names(&raw::load_words(raw_dir)?, &mut item_name_warnings);
    let currency = currency_notes(raw_dir, &bases, &items, &mut ctx)?;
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
    let passive_skills = Pair::load(raw_dir, "PassiveSkills")?;
    let passives = passive_names(&passive_skills);
    let anoints = anoints::build(
        raw_dir,
        cfg.game,
        &passive_skills.en,
        &mut ctx.english_fallback,
    )?;
    let rows = BTreeMap::from([
        ("WorldAreas".into(), names.areas.len()),
        ("NPCs".into(), names.npcs.len()),
        ("MonsterVarieties".into(), names.monsters.len()),
        ("Quest".into(), names.quests.len()),
        ("BaseItemTypes".into(), names.gems.len()),
        ("ItemClasses".into(), names.item_classes.len()),
        ("Characters".into(), names.characters.len()),
        ("Ascendancy".into(), names.ascendancies.len()),
        ("ClientStrings".into(), names.client_strings.len()),
        ("items.bases".into(), items.bases.len()),
        ("items.uniques".into(), items.uniques.len()),
        ("CurrencyItems".into(), currency.len()),
        ("PassiveSkills".into(), passives.len()),
        (
            "anoints".into(),
            anoints.amulets.len() + anoints.rings.len(),
        ),
    ]);
    staging::publish_tables(out_dir, || {
        write_json(&out_dir.join("game/names.json"), &names)?;
        write_json(&out_dir.join("game/gems.json"), &gems)?;
        write_json(&out_dir.join("game/items.json"), &items)?;
        write_json(&out_dir.join(CURRENCY_NOTES_FILE), &currency)?;
        write_json(&out_dir.join(RECIPES_FILE), &anoints)?;
        write_json(&out_dir.join(PASSIVE_NAMES_FILE), &passives)
    })?;
    Ok(TablesReport {
        rows,
        areas_by_act: areas_by_act(&names),
        gem_types,
        duplicate_gem_names: duplicate_gem_names(&names),
        english_fallback: ctx.english_fallback,
        item_name_warnings,
    })
}

fn currency_notes(
    raw_dir: &Path,
    bases: &Pair<raw::Poe2BaseItemTypes>,
    items: &Items,
    ctx: &mut Ctx,
) -> anyhow::Result<BTreeMap<String, String>> {
    let rows = Pair::<raw::Poe2CurrencyItems>::load(raw_dir, "CurrencyItems")?;
    let mut notes = BTreeMap::new();
    for (e, k) in rows.rows() {
        let Some(base) = bases.en.get(e.BaseItemType) else {
            ctx.err(format!(
                "CurrencyItems 행 {}: 없는 BaseItemTypes 행 {}",
                e.index, e.BaseItemType
            ));
            continue;
        };
        if !items
            .bases
            .get(&base.Id)
            .is_some_and(|entry| entry.class.as_str() == POE2_CURRENCY_CLASS)
        {
            continue;
        }
        let text = exile_core::item_info::strip_markup(&strip_markup(&ctx.ko(
            "CurrencyItems",
            &base.Id,
            &k.Description,
            &e.Description,
        )));
        if !text.is_empty() {
            notes.insert(base.Id.clone(), text);
        }
    }
    Ok(notes)
}

/// `<tag>{본문}` 꼴의 게임 서식을 본문만 남기고 지운다. `[Tag|보이는 글]` 꼴은
/// [`exile_core::item_info::strip_markup`]이 지운다.
fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        match after.find(">{") {
            Some(end) if !after[1..end].contains(['<', '>']) => {
                let inner = &after[end + 2..];
                let close = inner.find('}').unwrap_or(inner.len());
                out.push_str(&inner[..close]);
                rest = inner.get(close + 1..).unwrap_or("");
            }
            _ => {
                out.push('<');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn add_guide_names(raw_dir: &Path, names: &mut Names, ctx: &mut Ctx) -> anyhow::Result<()> {
    let npcs = Pair::<raw::NPCs>::load(raw_dir, "NPCs")?;
    for (e, k) in npcs.rows().filter(|(e, _)| !e.Name.trim().is_empty()) {
        let entry = NameEntry {
            en: e.Name.clone(),
            ko: ctx.ko("NPCs", &e.Id, &k.Name, &e.Name),
        };
        ctx.insert("NPCs", &mut names.npcs, NpcId::from(e.Id.as_str()), entry);
    }

    let monsters = Pair::<raw::MonsterVarieties>::load(raw_dir, "MonsterVarieties")?;
    for (e, k) in monsters.rows().filter(|(e, _)| !e.Name.trim().is_empty()) {
        let entry = NameEntry {
            en: e.Name.clone(),
            ko: ctx.ko("MonsterVarieties", &e.Id, &k.Name, &e.Name),
        };
        ctx.insert(
            "MonsterVarieties",
            &mut names.monsters,
            MonsterId::from(e.Id.as_str()),
            entry,
        );
    }

    let quests = Pair::<raw::Quest>::load(raw_dir, "Quest")?;
    for (e, k) in quests.rows().filter(|(e, _)| (1..=6).contains(&e.Act)) {
        let entry = QuestEntry {
            en: e.Name.clone(),
            ko: ctx.ko("Quest", &e.Id, &k.Name, &e.Name),
            act: act("Quest", &e.Id, e.Act, ctx),
        };
        ctx.insert(
            "Quest",
            &mut names.quests,
            QuestId::from(e.Id.as_str()),
            entry,
        );
    }
    Ok(())
}
