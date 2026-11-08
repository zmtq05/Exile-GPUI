//! `tools/datapack/exceptions.toml`: 사람이 확인해 둔 예외. 모든 항목에 이유와 확인한 날짜가 있다.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Context;
use exile_core::datapack::Names;
use exile_core::ids::{AreaId, GemId, MonsterId, NpcId, OfferId, QuestId};
use serde::Deserialize;

pub const EXCEPTIONS_PATH: &str = "tools/datapack/exceptions.toml";

/// `allow_empty_ko.table`에 쓸 수 있는 원본 표 이름.
pub const NAME_TABLES: [&str; 9] = [
    "WorldAreas",
    "Quest",
    "NPCs",
    "BaseItemTypes",
    "ItemClasses",
    "Characters",
    "Ascendancy",
    "MonsterVarieties",
    "ClientStrings",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exceptions {
    #[serde(default)]
    pub quest_rule: Vec<QuestRule>,
    #[serde(default)]
    pub allow_empty_ko: Vec<AllowEmptyKo>,
    #[serde(default)]
    pub npc_alias: Vec<NpcAlias>,
    #[serde(default)]
    pub extra_monster: Vec<ExtraMonster>,
    #[serde(default)]
    pub extra_area: Vec<ExtraArea>,
    #[serde(default)]
    pub monster_name: Vec<MonsterName>,
    #[serde(default)]
    pub korean_search_gem: Vec<KoreanSearchGem>,
}

/// `gems`가 빈 배열이면 그 퀘스트 전체다. `target_offer`와 `skip = true` 중 정확히 하나를 쓴다.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestRule {
    pub quest: QuestId,
    #[serde(default)]
    pub gems: Vec<GemId>,
    pub target_offer: Option<OfferId>,
    pub skip: Option<bool>,
    pub reason: String,
    pub checked_on: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowEmptyKo {
    pub table: String,
    pub id: String,
    pub reason: String,
    pub checked_on: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcAlias {
    pub name: String,
    pub npc: NpcId,
    pub reason: String,
    pub checked_on: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtraMonster {
    pub monster: MonsterId,
    pub reason: String,
    pub checked_on: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtraArea {
    pub area: AreaId,
    pub reason: String,
    pub checked_on: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonsterName {
    pub name: String,
    pub area: AreaId,
    pub monster: MonsterId,
    pub reason: String,
    pub checked_on: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KoreanSearchGem {
    pub gem: GemId,
    pub reason: String,
    pub checked_on: String,
}

/// `repo` 아래 `tools/datapack/exceptions.toml`을 읽는다. 알 수 없는 키는 오류다.
pub fn load(repo: &Path) -> anyhow::Result<Exceptions> {
    let path = repo.join(EXCEPTIONS_PATH);
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("{}을 읽을 수 없습니다", path.display()))?;
    toml::from_str(&text).with_context(|| format!("{}을 해석할 수 없습니다", path.display()))
}

impl Exceptions {
    /// 없는 `Id`, 같은 조건 중복, 잘못된 `checked_on`, 빈 `reason`을 모두 모아 돌려준다.
    pub fn validate(&self, names: &Names) -> Vec<String> {
        let mut errs = Vec::new();

        for (i, r) in self.quest_rule.iter().enumerate() {
            let at = format!("quest_rule[{i}] ({})", r.quest);
            common(&at, &r.reason, &r.checked_on, &mut errs);
            if !names.quests.contains_key(&r.quest) {
                errs.push(format!("{at}: 없는 퀘스트 Id"));
            }
            for g in &r.gems {
                if !names.gems.contains_key(g) {
                    errs.push(format!("{at}: 없는 젬 Id {g}"));
                }
            }
            let skip = r.skip == Some(true);
            match (&r.target_offer, skip) {
                (Some(_), true) => errs.push(format!(
                    "{at}: target_offer와 skip = true 중 하나만 써야 합니다"
                )),
                (None, false) => errs.push(format!(
                    "{at}: target_offer나 skip = true 중 하나가 필요합니다"
                )),
                _ => {}
            }
        }
        // 같은 퀘스트의 규칙은 서로 다른 젬만 다룰 수 있다. 빈 젬 목록(퀘스트 전체)은 다른 규칙과 겹친다.
        for (i, a) in self.quest_rule.iter().enumerate() {
            for (j, b) in self.quest_rule.iter().enumerate().skip(i + 1) {
                if a.quest != b.quest {
                    continue;
                }
                let overlap = a.gems.is_empty()
                    || b.gems.is_empty()
                    || a.gems.iter().any(|g| b.gems.contains(g));
                if overlap {
                    errs.push(format!(
                        "quest_rule[{i}]와 quest_rule[{j}]: 같은 퀘스트 {}의 같은 조건이 겹칩니다",
                        a.quest
                    ));
                }
            }
        }

        for (i, r) in self.allow_empty_ko.iter().enumerate() {
            let at = format!("allow_empty_ko[{i}] ({} {})", r.table, r.id);
            common(&at, &r.reason, &r.checked_on, &mut errs);
            if !NAME_TABLES.contains(&r.table.as_str()) {
                errs.push(format!("{at}: 알 수 없는 표 이름"));
            }
        }
        duplicates(
            "allow_empty_ko",
            self.allow_empty_ko.iter().map(|r| (&r.table, &r.id)),
            &mut errs,
        );

        for (i, r) in self.npc_alias.iter().enumerate() {
            let at = format!("npc_alias[{i}] ({})", r.name);
            common(&at, &r.reason, &r.checked_on, &mut errs);
            if !names.npcs.contains_key(&r.npc) {
                errs.push(format!("{at}: 없는 NPC Id {}", r.npc));
            }
        }
        duplicates(
            "npc_alias",
            self.npc_alias.iter().map(|r| &r.name),
            &mut errs,
        );

        for (i, r) in self.extra_monster.iter().enumerate() {
            let at = format!("extra_monster[{i}] ({})", r.monster);
            common(&at, &r.reason, &r.checked_on, &mut errs);
            if !names.monsters.contains_key(&r.monster) {
                errs.push(format!("{at}: 없는 몬스터 Id"));
            }
        }
        for (i, r) in self.extra_area.iter().enumerate() {
            let at = format!("extra_area[{i}] ({})", r.area);
            common(&at, &r.reason, &r.checked_on, &mut errs);
            if !names.areas.contains_key(&r.area) {
                errs.push(format!("{at}: 원본 WorldAreas에 없는 지역 Id"));
            }
        }
        duplicates(
            "extra_area",
            self.extra_area.iter().map(|r| &r.area),
            &mut errs,
        );
        duplicates(
            "extra_monster",
            self.extra_monster.iter().map(|r| &r.monster),
            &mut errs,
        );

        for (i, r) in self.monster_name.iter().enumerate() {
            let at = format!("monster_name[{i}] ({})", r.name);
            common(&at, &r.reason, &r.checked_on, &mut errs);
            if !names.areas.contains_key(&r.area) {
                errs.push(format!("{at}: 없는 지역 Id {}", r.area));
            }
            if !names.monsters.contains_key(&r.monster) {
                errs.push(format!("{at}: 없는 몬스터 Id {}", r.monster));
            }
        }
        duplicates(
            "monster_name",
            self.monster_name.iter().map(|r| (&r.name, &r.area)),
            &mut errs,
        );

        for (i, r) in self.korean_search_gem.iter().enumerate() {
            let at = format!("korean_search_gem[{i}] ({})", r.gem);
            common(&at, &r.reason, &r.checked_on, &mut errs);
            if !names.gems.contains_key(&r.gem) {
                errs.push(format!("{at}: 없는 젬 Id"));
            }
        }
        duplicates(
            "korean_search_gem",
            self.korean_search_gem.iter().map(|r| &r.gem),
            &mut errs,
        );

        errs
    }
}

fn common(at: &str, reason: &str, checked_on: &str, errs: &mut Vec<String>) {
    if reason.trim().is_empty() {
        errs.push(format!("{at}: reason이 비었습니다"));
    }
    if !is_date(checked_on) {
        errs.push(format!(
            "{at}: checked_on은 YYYY-MM-DD 형식이어야 합니다 ({checked_on:?})"
        ));
    }
}

fn duplicates<K: Ord + std::fmt::Debug>(
    table: &str,
    keys: impl Iterator<Item = K>,
    errs: &mut Vec<String>,
) {
    let mut seen = BTreeSet::new();
    for k in keys {
        if let Some(dup) = seen.replace(k) {
            errs.push(format!("{table}: 같은 조건이 두 번 있습니다 {dup:?}"));
        }
    }
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return false;
    }
    let month: u32 = s[5..7].parse().unwrap_or(0);
    let day: u32 = s[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}
