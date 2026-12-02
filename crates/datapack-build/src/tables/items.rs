use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use exile_core::datapack::{BaseEntry, Items, NameEntry};
use exile_core::ids::ItemClassId;

use super::Ctx;
use super::raw::Tables;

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

pub(super) fn build_items(t: &Tables, ctx: &mut Ctx, warnings: &mut Vec<String>) -> Items {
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
