use std::collections::HashMap;

use super::names::Names;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Table {
    Areas,
    Quests,
    Npcs,
    Gems,
    ItemClasses,
    Characters,
    Ascendancies,
    Monsters,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    One(String),
    /// 사전순 `Id`.
    Many(Vec<String>),
    None,
}

type Map = HashMap<Table, HashMap<String, Vec<String>>>;

/// 이름 → `Id` 역색인. 이름은 글자 그대로 비교한다.
#[derive(Debug, Clone)]
pub struct NameIndex {
    ko: Map,
    en: Map,
}

fn add<'a>(
    ko: &mut Map,
    en: &mut Map,
    t: Table,
    rows: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) {
    for (id, e, k) in rows {
        en.entry(t)
            .or_default()
            .entry(e.to_owned())
            .or_default()
            .push(id.to_owned());
        ko.entry(t)
            .or_default()
            .entry(k.to_owned())
            .or_default()
            .push(id.to_owned());
    }
}

impl NameIndex {
    pub fn build(names: &Names) -> NameIndex {
        let (mut ko, mut en) = (Map::new(), Map::new());
        // BTreeMap 순서로 넣으므로 같은 이름의 Id는 이미 사전순이다.
        add(
            &mut ko,
            &mut en,
            Table::Areas,
            names
                .areas
                .iter()
                .map(|(i, v)| (i.as_str(), &*v.en, &*v.ko)),
        );
        add(
            &mut ko,
            &mut en,
            Table::Quests,
            names
                .quests
                .iter()
                .map(|(i, v)| (i.as_str(), &*v.en, &*v.ko)),
        );
        add(
            &mut ko,
            &mut en,
            Table::Npcs,
            names.npcs.iter().map(|(i, v)| (i.as_str(), &*v.en, &*v.ko)),
        );
        add(
            &mut ko,
            &mut en,
            Table::Gems,
            names.gems.iter().map(|(i, v)| (i.as_str(), &*v.en, &*v.ko)),
        );
        add(
            &mut ko,
            &mut en,
            Table::ItemClasses,
            names
                .item_classes
                .iter()
                .map(|(i, v)| (i.as_str(), &*v.en, &*v.ko)),
        );
        add(
            &mut ko,
            &mut en,
            Table::Characters,
            names
                .characters
                .iter()
                .map(|(i, v)| (i.as_str(), &*v.en, &*v.ko)),
        );
        add(
            &mut ko,
            &mut en,
            Table::Ascendancies,
            names
                .ascendancies
                .iter()
                .map(|(i, v)| (i.as_str(), &*v.en, &*v.ko)),
        );
        add(
            &mut ko,
            &mut en,
            Table::Monsters,
            names
                .monsters
                .iter()
                .map(|(i, v)| (i.as_str(), &*v.en, &*v.ko)),
        );
        NameIndex { ko, en }
    }

    pub fn lookup_ko(&self, t: Table, name: &str) -> Lookup {
        Self::get(&self.ko, t, name)
    }

    pub fn lookup_en(&self, t: Table, name: &str) -> Lookup {
        Self::get(&self.en, t, name)
    }

    fn get(map: &Map, t: Table, name: &str) -> Lookup {
        match map.get(&t).and_then(|m| m.get(name)).map(Vec::as_slice) {
            None | Some([]) => Lookup::None,
            Some([one]) => Lookup::One(one.clone()),
            Some(many) => Lookup::Many(many.to_vec()),
        }
    }
}
