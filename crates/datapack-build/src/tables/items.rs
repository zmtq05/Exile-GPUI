use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use exile_core::datapack::{BaseEntry, Items, NameEntry};
use exile_core::ids::ItemClassId;

use super::Ctx;
use super::raw::{Pair, Tables, Words};

struct NameGroup<'a, T> {
    en: &'a str,
    first: T,
    conflicting_english: BTreeSet<&'a str>,
}

/// 복사한 글에는 한국어 종류명과 아이템 이름만 있다. 고유 이름은 종류 정보가 없다.
pub(super) fn unambiguous_names<'a, T>(
    table: &str,
    rows: impl Iterator<Item = (&'a str, &'a str, T)>,
    class_label: impl Fn(&T) -> Option<&'a str>,
    warnings: &mut Vec<String>,
) -> impl Iterator<Item = (&'a str, &'a str, T)> {
    let mut names = BTreeMap::new();
    for (ko, en, row) in rows.filter(|(ko, _, _)| !ko.trim().is_empty()) {
        match names.entry((ko, class_label(&row))) {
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
    names.retain(|(ko, _), group| {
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
        .map(|((ko, _), group)| (ko, group.en, group.first))
}

pub(super) fn defence_flags(
    base_count: usize,
    rows: impl Iterator<Item = (usize, [i32; 3])>,
    ctx: &mut Ctx,
) -> Vec<[bool; 3]> {
    let mut defence = vec![[false; 3]; base_count];
    for (index, (base, values)) in rows.enumerate() {
        if let Some(flags) = defence.get_mut(base) {
            *flags = values.map(|value| value > 0);
        } else {
            ctx.err(format!(
                "ArmourTypes 행 {index}: 없는 BaseItemTypes 행 {base}"
            ));
        }
    }
    defence
}

pub(super) fn build_items(t: &Tables, ctx: &mut Ctx, warnings: &mut Vec<String>) -> Items {
    let defence = defence_flags(
        t.base_item_types.en.len(),
        t.armour_types.iter().map(|row| {
            (
                row.BaseItemTypesKey,
                [row.ArmourMin, row.EvasionMin, row.EnergyShieldMin],
            )
        }),
        ctx,
    );
    let base_rows = t
        .base_item_types
        .en
        .iter()
        .zip(&t.base_item_types.ko)
        .filter(|(e, _)| !e.Id.contains("Royale"))
        .map(|(e, ko)| (ko.as_str(), e.Name.as_str(), e));
    let bases = unambiguous_names(
        "BaseItemTypes",
        base_rows,
        |row| {
            t.item_classes
                .ko
                .get(row.ItemClassesKey)
                .map(|c| c.Name.as_str())
        },
        warnings,
    )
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
    let uniques = unique_names(&t.words, warnings);
    Items { bases, uniques }
}

/// 게임에 나오지 않는 자리용 이름(`[DNT]`·`[UNUSED]` 표시, `NameGoesHere`, `DO NOT USE`).
fn placeholder_name(name: &str) -> bool {
    name.contains("[DNT")
        || name.contains("[UNUSED")
        || matches!(name.trim(), "NameGoesHere" | "DO NOT USE")
}

/// `Words`의 고유 아이템 이름(Wordlist 6). 자리용 이름은 빼고, 한국어 이름이 겹치면서 영어 이름이 다르면 뺀다.
pub(super) fn unique_names(words: &Pair<Words>, warnings: &mut Vec<String>) -> Vec<NameEntry> {
    let unique_rows = words
        .rows()
        .filter(|(e, k)| {
            e.Wordlist == 6 && !placeholder_name(&e.Text) && !placeholder_name(&k.Text2)
        })
        .map(|(e, k)| (k.Text2.as_str(), e.Text.as_str(), ()));
    unambiguous_names("Words", unique_rows, |()| None, warnings)
        .map(|(ko, en, ())| NameEntry {
            en: en.to_owned(),
            ko: ko.to_owned(),
        })
        .collect()
}
