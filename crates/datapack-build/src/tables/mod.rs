use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;
use std::path::Path;

use anyhow::{Context, bail};
use exile_core::anoints::AnointDatabase;
use exile_core::datapack::{AscendancyEntry, Items, NameEntry, Names, QuestEntry};
use exile_core::game::Game;
use exile_core::ids::{AreaId, AscendancyId, ClassId, GemId, ItemClassId, QuestId};
use serde::Serialize;

use crate::config::BuildConfig;
use crate::staging;

use raw::Pair;

mod anoints;
mod items;
mod poe1;
mod poe2;
#[allow(non_snake_case, reason = "게임 원본 표의 열 이름을 필드 이름으로 쓴다")]
mod raw;
mod stat_text;

pub use poe1::run;
pub use poe2::run_poe2;

const CONFIRM_GEM_KO: &str = "화염구";
const CONFIRM_CLIENT_STRING_KO: &str = "아이템 종류";

fn build_passives(
    raw_dir: &Path,
    game: Game,
    ctx: &mut Ctx,
) -> anyhow::Result<(BTreeMap<String, String>, AnointDatabase)> {
    let skills = Pair::load(raw_dir, "PassiveSkills")?;
    let names = passive_names(&skills);
    let anoints = anoints::build(raw_dir, game, &skills.en, &mut ctx.english_fallback)?;
    Ok((names, anoints))
}

fn passive_names(passives: &Pair<raw::PassiveSkills>) -> BTreeMap<String, String> {
    let mut names: BTreeMap<String, Option<String>> = BTreeMap::new();
    for (e, k) in passives.rows().filter(|(e, _)| e.IsNotable) {
        let (en, ko) = (e.Name.trim(), k.Name.trim());
        if en.is_empty() || ko.is_empty() || en == ko {
            continue;
        }
        match names.entry(en.to_owned()) {
            Entry::Vacant(entry) => {
                entry.insert(Some(ko.to_owned()));
            }
            Entry::Occupied(mut entry) => {
                if entry.get().as_deref() != Some(ko) {
                    entry.insert(None);
                }
            }
        }
    }
    names
        .into_iter()
        .filter_map(|(en, ko)| Some((en, ko?)))
        .collect()
}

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

#[derive(Default)]
struct Ctx {
    errs: Vec<String>,
    english_fallback: Vec<String>,
}

impl Ctx {
    fn err(&mut self, msg: String) {
        self.errs.push(msg);
    }

    fn ko(&mut self, table: &str, id: impl fmt::Display, ko: &str, en: &str) -> String {
        if !ko.trim().is_empty() {
            return ko.to_owned();
        }
        if !en.trim().is_empty() {
            self.english_fallback.push(format!("{table} {id}: {en}"));
        }
        en.to_owned()
    }

    fn insert_name<K: Ord + fmt::Display>(
        &mut self,
        table: &str,
        map: &mut BTreeMap<K, NameEntry>,
        id: K,
        en: &str,
        ko: &str,
    ) {
        let entry = NameEntry {
            en: en.to_owned(),
            ko: self.ko(table, &id, ko, en),
        };
        self.insert(table, map, id, entry);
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

fn act(table: &str, id: &str, value: i32, ctx: &mut Ctx) -> u8 {
    u8::try_from(value).unwrap_or_else(|_| {
        ctx.err(format!("{table} {id}: Act {value}를 읽을 수 없습니다"));
        0
    })
}

fn common_rows(
    names: &Names,
    items: &Items,
    passives: &BTreeMap<String, String>,
    anoints: &AnointDatabase,
) -> BTreeMap<String, usize> {
    BTreeMap::from([
        ("WorldAreas".into(), names.areas.len()),
        ("Quest".into(), names.quests.len()),
        ("NPCs".into(), names.npcs.len()),
        ("BaseItemTypes".into(), names.gems.len()),
        ("ItemClasses".into(), names.item_classes.len()),
        ("Characters".into(), names.characters.len()),
        ("Ascendancy".into(), names.ascendancies.len()),
        ("MonsterVarieties".into(), names.monsters.len()),
        ("ClientStrings".into(), names.client_strings.len()),
        ("items.bases".into(), items.bases.len()),
        ("items.uniques".into(), items.uniques.len()),
        ("PassiveSkills".into(), passives.len()),
        (
            "anoints".into(),
            anoints.amulets.len() + anoints.rings.len(),
        ),
    ])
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

fn add_quest_names(quests: &Pair<raw::Quest>, last_act: i32, names: &mut Names, ctx: &mut Ctx) {
    for (e, k) in quests
        .rows()
        .filter(|(e, _)| (1..=last_act).contains(&e.Act))
    {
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
}

fn add_item_class_names(classes: &Pair<raw::ItemClasses>, names: &mut Names, ctx: &mut Ctx) {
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
}

fn add_class_names(
    characters: &Pair<raw::Characters>,
    ascendancy: &Pair<raw::Ascendancy>,
    names: &mut Names,
    ctx: &mut Ctx,
) {
    for (e, k) in characters.rows() {
        ctx.insert_name(
            "Characters",
            &mut names.characters,
            ClassId::from(e.Id.as_str()),
            &e.Name,
            &k.Name,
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
                ctx.insert_name(
                    "ClientStrings",
                    &mut names.client_strings,
                    e.Id.clone(),
                    &e.Text,
                    &k.Text,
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
    staging::metadata_if_present(path)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("{}을 만들 수 없습니다", dir.display()))?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    std::fs::write(path, text).with_context(|| format!("{}을 쓸 수 없습니다", path.display()))
}
