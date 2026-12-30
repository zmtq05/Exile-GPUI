use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::Path;

use anyhow::{Context, bail};
use exile_core::datapack::{Names, QuestRewards};
use exile_core::guide::{
    GUIDE_FORMAT,
    conditions::{Bandit, When},
};
use exile_core::ids::{AreaId, MonsterId, OfferId, QuestId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use crate::{config::BuildConfig, exceptions::Exceptions, staging};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteJson {
    pub act: u8,
    pub commit: String,
    pub lines: Vec<RouteLine>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteLine {
    pub line: u32,
    pub kind: LineKind,
    pub cond: Option<RouteCond>,
    pub parts: Vec<Value>,
    pub area_after: AreaId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineKind {
    Step,
    Sub,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteCond {
    pub symbol: String,
    pub negate: bool,
}

const BANDITS: [Bandit; 4] = [Bandit::None, Bandit::Alira, Bandit::Kraityn, Bandit::Oak];

fn normalized(s: &str) -> String {
    s.nfc().collect()
}

#[derive(Serialize)]
struct CanonicalStep {
    refs: BTreeMap<String, String>,
    sub: Vec<String>,
    text: String,
    when: CanonicalWhen,
}

#[derive(Serialize)]
struct CanonicalWhen {
    bandit: Option<Vec<Bandit>>,
    league_start: Option<bool>,
    library: Option<bool>,
}

fn canonical_step<'a>(
    text: &str,
    sub: impl Iterator<Item = &'a str>,
    refs: &BTreeMap<String, String>,
    when: &When,
) -> CanonicalStep {
    let refs: BTreeMap<_, _> = refs
        .iter()
        .map(|(k, v)| (normalized(k), normalized(v)))
        .collect();
    let bandit = when.bandit.as_ref().map(|set| {
        BANDITS
            .into_iter()
            .filter(|b| set.contains(b))
            .collect::<Vec<_>>()
    });
    CanonicalStep {
        refs,
        sub: sub.map(|s| normalized(s.trim())).collect(),
        text: normalized(text.trim()),
        when: CanonicalWhen {
            bandit,
            league_start: when.league_start,
            library: when.library,
        },
    }
}

fn step_id_hash_from_lines<'a>(
    text: &str,
    sub: impl Iterator<Item = &'a str>,
    refs: &BTreeMap<String, String>,
    when: &When,
) -> String {
    let canonical = canonical_step(text, sub, refs, when);
    let digest = Sha256::digest(serde_json::to_vec(&canonical).expect("JSON values serialize"));
    format!("{:02x}{:02x}{:02x}", digest[0], digest[1], digest[2])
}

fn condition(cond: Option<&RouteCond>) -> anyhow::Result<When> {
    let mut when = When::default();
    let Some(c) = cond else { return Ok(when) };
    match c.symbol.as_str() {
        "LEAGUE_START" => when.league_start = Some(!c.negate),
        "LIBRARY" => when.library = Some(!c.negate),
        symbol => {
            let selected = match symbol {
                "BANDIT_KILL" => Bandit::None,
                "BANDIT_ALIRA" => Bandit::Alira,
                "BANDIT_KRAITYN" => Bandit::Kraityn,
                "BANDIT_OAK" => Bandit::Oak,
                _ => bail!("알 수 없는 조건: {symbol}"),
            };
            when.bandit = Some(
                BANDITS
                    .into_iter()
                    .filter(|b| (*b == selected) != c.negate)
                    .collect(),
            );
        }
    }
    Ok(when)
}

#[derive(Default)]
struct ConvertedStep {
    area: Option<AreaId>,
    when: When,
    text: RenderedLine,
    refs: BTreeMap<String, String>,
    sub: Vec<RenderedLine>,
    quest: Option<QuestId>,
    offers: Vec<OfferId>,
}

impl ConvertedStep {
    fn reference(&mut self, kind: &str, id: &str) -> String {
        let mut key = kind.to_owned();
        for suffix in 2..=self.refs.len() + 1 {
            if !self.refs.contains_key(&key) {
                break;
            }
            key = format!("{kind}{suffix}");
        }
        self.refs
            .insert(key.clone(), normalized(&format!("{kind}:{id}")));
        format!("{{{key}}}")
    }
}

struct Inputs<'a> {
    act: u8,
    names: &'a Names,
    rewards: &'a QuestRewards,
    bosses: &'a BTreeMap<AreaId, Vec<MonsterId>>,
    ex: &'a Exceptions,
}

fn field<'a>(part: &'a Value, name: &str) -> anyhow::Result<&'a str> {
    part.get(name)
        .and_then(Value::as_str)
        .with_context(|| format!("조각에 문자열 {name}이 없습니다: {part}"))
}

fn literal(text: &str) -> String {
    text.replace('{', "{{").replace('}', "}}")
}

#[derive(Default)]
struct RenderedLine {
    plain: String,
    decorated: Option<String>,
}

impl RenderedLine {
    fn push_str(&mut self, fragment: &str) {
        self.plain.push_str(fragment);
        if let Some(decorated) = &mut self.decorated {
            decorated.push_str(fragment);
        }
    }

    fn push_icon(&mut self, token: &str) {
        self.decorated
            .get_or_insert_with(|| self.plain.clone())
            .push_str(token);
    }

    fn display(&self) -> &str {
        self.decorated.as_deref().unwrap_or(&self.plain)
    }
}

fn render_line(
    line: &RouteLine,
    step: &mut ConvertedStep,
    inputs: &Inputs<'_>,
    warnings: &mut Vec<String>,
) -> anyhow::Result<RenderedLine> {
    let mut text = RenderedLine::default();
    for part in &line.parts {
        if let Some(s) = part.as_str() {
            let (s, comment) = s.split_once('#').map_or((s, false), |(s, _)| (s, true));
            text.push_str(&literal(s));
            if comment {
                break;
            }
            continue;
        }
        let kind = field(part, "type")?;
        let fragment = match kind {
            "enter" | "area" => step.reference("area", field(part, "areaId")?),
            "waypoint_use" | "logout" | "portal_use" => {
                let (icon, label, key) = match kind {
                    "waypoint_use" => ("{@waypoint}", "Waypoint", "dstAreaId"),
                    "logout" => ("{@logout}", "Logout", "areaId"),
                    _ => ("{@portal}", "Portal", "dstAreaId"),
                };
                text.push_icon(icon);
                format!("{label} ➞ {}", step.reference("area", field(part, key)?))
            }
            "waypoint" | "waypoint_get" => {
                text.push_icon("{@waypoint}");
                "Waypoint".into()
            }
            "portal_set" => {
                text.push_icon("{@portal}");
                "Portal".into()
            }
            "kill" => {
                text.push_icon("{@kill}");
                let name = field(part, "value")?;
                let candidates: Vec<_> = inputs
                    .names
                    .monsters
                    .iter()
                    .filter(|(_, n)| n.en == name)
                    .map(|(id, _)| id)
                    .collect();
                let selected = if candidates.len() == 1 {
                    candidates.first().copied()
                } else {
                    let in_area: Vec<_> = candidates
                        .iter()
                        .copied()
                        .filter(|id| {
                            inputs
                                .bosses
                                .get(step.area.as_ref().expect("step area"))
                                .is_some_and(|bosses| bosses.contains(id))
                        })
                        .collect();
                    if in_area.len() == 1 {
                        in_area.first().copied()
                    } else {
                        inputs
                            .ex
                            .monster_name
                            .iter()
                            .find(|e| e.name == name && Some(&e.area) == step.area.as_ref())
                            .map(|e| &e.monster)
                    }
                };
                if let Some(id) = selected {
                    step.reference("monster", id.as_str())
                } else {
                    warnings.push(format!(
                        "줄 {}: 몬스터 이름을 확정하지 못했습니다: {name}",
                        line.line
                    ));
                    literal(name)
                }
            }
            "quest" => {
                text.push_icon("{@quest}");
                let quest = QuestId::from(field(part, "questId")?);
                let explicit: Vec<OfferId> = serde_json::from_value(
                    part.get("rewardOffers")
                        .cloned()
                        .unwrap_or_else(|| json!([])),
                )?;
                let has_explicit = !explicit.is_empty();
                let offers = if has_explicit {
                    explicit
                } else {
                    inputs
                        .rewards
                        .offers
                        .iter()
                        .filter(|(_, o)| o.quest == quest)
                        .map(|(id, _)| id.clone())
                        .collect()
                };
                let mut matched_offer = false;
                for id in offers {
                    let Some(offer) = inputs.rewards.offers.get(&id) else {
                        warnings.push(format!(
                            "act {} line {}: offer {id} has no gem rewards, dropped",
                            inputs.act, line.line
                        ));
                        continue;
                    };
                    if offer.quest != quest {
                        bail!(
                            "퀘스트 {quest}에 지정한 {id}는 퀘스트 {}의 보상 묶음입니다",
                            offer.quest
                        );
                    }
                    matched_offer = true;
                    if !step.offers.contains(&id) {
                        step.offers.push(id);
                    }
                }
                if has_explicit
                    && !matched_offer
                    && inputs.rewards.offers.values().any(|o| o.quest == quest)
                {
                    bail!("퀘스트 {quest}에 젬 보상이 있지만 지정한 묶음은 모두 알 수 없습니다");
                }
                step.offers.sort();
                if step.quest.as_ref().is_some_and(|q| q != &quest) {
                    bail!("한 단계의 퀘스트가 서로 다릅니다");
                }
                step.quest = Some(quest.clone());
                step.reference("quest", quest.as_str())
            }
            "arena" | "generic" => literal(field(part, "value")?),
            "quest_text" => {
                text.push_icon("{@quest_item}");
                literal(field(part, "value")?)
            }
            "trial" => {
                text.push_icon("{@trial}");
                "Trial of Ascendancy".into()
            }
            "ascend" => {
                text.push_icon("{@trial}");
                format!("Ascend ({})", literal(field(part, "version")?))
            }
            "crafting" => {
                text.push_icon("{@crafting}");
                let recipes: Vec<String> = serde_json::from_value(
                    part.get("crafting_recipes")
                        .cloned()
                        .context("crafting_recipes가 없습니다")?,
                )?;
                format!("Crafting: {}", literal(&recipes.join(", ")))
            }
            "dir" => {
                const ARROWS: [&str; 8] = ["↑", "↗", "→", "↘", "↓", "↙", "←", "↖"];
                let index = part
                    .get("dirIndex")
                    .and_then(Value::as_u64)
                    .filter(|i| *i < 8)
                    .context("dirIndex는 0..7이어야 합니다")?;
                ARROWS[index as usize].to_owned()
            }
            _ => bail!("지원하지 않는 조각: {kind}"),
        };
        text.push_str(&fragment);
    }
    text.plain = normalized(text.plain.trim());
    text.decorated = text.decorated.map(|s| normalized(s.trim()));
    if text
        .display()
        .strip_prefix("➞ {")
        .and_then(|rest| rest.split_once('}'))
        .and_then(|(name, _)| step.refs.get(name))
        .is_some_and(|reference| reference.starts_with("area:"))
    {
        text.decorated
            .get_or_insert_with(|| text.plain.clone())
            .insert_str(0, "{@area_move}");
    }
    Ok(text)
}

/// 모든 입력을 명시적으로 받아 같은 바이트를 만든다. 보스 목록은 빌드 전용 캐시다.
///
/// 단계의 지역은 그 줄을 평가하기 전의 지역, 곧 그 일을 하는 지역이다. 같은 지역이 이어지는 단계는
/// 한 페이지(`[[section.page]]`의 `area`)가 된다. `➞ 다음 지역` 같은 이동 줄은 떠나는 지역에 붙어
/// 앞 일과 한 페이지가 된다. `start_area`는 앞 막 마지막 줄의
/// `area_after`이고, 없으면 첫 줄의 `area_after`를 쓴다.
pub fn convert_act(
    route: &RouteJson,
    start_area: Option<&AreaId>,
    names: &Names,
    rewards: &QuestRewards,
    bosses: &BTreeMap<AreaId, Vec<MonsterId>>,
    ex: &Exceptions,
) -> anyhow::Result<(String, Vec<String>)> {
    let inputs = Inputs {
        act: route.act,
        names,
        rewards,
        bosses,
        ex,
    };
    let mut steps: Vec<ConvertedStep> = Vec::new();
    let mut warnings = Vec::new();
    let mut parent = None;
    let mut promoted: Option<usize> = None;
    let mut current = start_area;
    for line in &route.lines {
        let when = condition(line.cond.as_ref())?;
        let (index, is_step) = if line.kind == LineKind::Step {
            let index = steps.len();
            parent = Some(index);
            promoted = None;
            steps.push(ConvertedStep {
                area: Some(current.unwrap_or(&line.area_after).clone()),
                when,
                ..Default::default()
            });
            (index, true)
        } else {
            let parent = parent.context("첫 단계 앞에 하위 줄이 있습니다")?;
            if steps[parent].when == when {
                promoted = None;
                (parent, false)
            } else if let Some(index) = promoted.filter(|&i| steps[i].when == when) {
                (index, false)
            } else {
                let index = steps.len();
                promoted = Some(index);
                steps.push(ConvertedStep {
                    area: steps[parent].area.clone(),
                    when,
                    ..Default::default()
                });
                warnings.push(format!(
                    "act {} line {}: conditional sub promoted to step",
                    route.act, line.line
                ));
                (index, true)
            }
        };
        current = Some(&line.area_after);
        let step = &mut steps[index];
        let text = render_line(line, step, &inputs, &mut warnings)
            .with_context(|| format!("{}막 줄 {}", route.act, line.line))?;
        if is_step {
            step.text = text;
        } else {
            step.sub.push(text);
        }
    }
    let mut out = format!(
        "[meta]\nformat_version = {GUIDE_FORMAT}\nact = {}\ndatapack_min = \"3.29\"\n\n[[section]]\nid = \"a{}\"\n",
        route.act, route.act
    );
    let mut ids = BTreeMap::<String, usize>::new();
    let mut page_area: Option<&AreaId> = None;
    for step in &steps {
        let area = step.area.as_ref().expect("step area");
        if page_area != Some(area) {
            let name = names
                .areas
                .get(area)
                .with_context(|| format!("알 수 없는 지역: {area}"))?;
            write!(
                out,
                "\n  [[section.page]]\n  area = {} # {} / {}\n",
                quoted(area.as_str()),
                name.ko.replace(|c: char| c.is_control() && c != '\t', " "),
                name.en.replace(|c: char| c.is_control() && c != '\t', " ")
            )?;
            page_area = Some(area);
        }
        let base = format!(
            "a{}.{}.{}",
            route.act,
            area,
            step_id_hash_from_lines(
                &step.text.plain,
                step.sub.iter().map(|line| line.plain.as_str()),
                &step.refs,
                &step.when,
            )
        );
        let count = ids.entry(base.clone()).or_default();
        *count += 1;
        let id = if *count == 1 {
            base
        } else {
            format!("{base}.{count}")
        };
        write!(
            out,
            "\n    [[section.page.step]]\n    id = {}\n",
            quoted(&id)
        )?;
        let mut when = Vec::new();
        if let Some(bandits) = &step.when.bandit {
            when.push(format!(
                "bandit = {}",
                array(bandits.iter().map(|b| match b {
                    Bandit::None => "none",
                    Bandit::Alira => "alira",
                    Bandit::Kraityn => "kraityn",
                    Bandit::Oak => "oak",
                }))
            ));
        }
        if let Some(v) = step.when.league_start {
            when.push(format!("league_start = {v}"));
        }
        if let Some(v) = step.when.library {
            when.push(format!("library = {v}"));
        }
        if !when.is_empty() {
            writeln!(out, "    when = {{ {} }}", when.join(", "))?;
        }
        writeln!(out, "    text = {}", quoted(step.text.display()))?;
        if !step.refs.is_empty() {
            writeln!(
                out,
                "    refs = {{ {} }}",
                step.refs
                    .iter()
                    .map(|(k, v)| format!("{k} = {}", quoted(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            )?;
        }
        if !step.sub.is_empty() {
            writeln!(
                out,
                "    sub = {}",
                array(step.sub.iter().map(RenderedLine::display))
            )?;
        }
        if let Some(q) = &step.quest {
            writeln!(out, "    quest = {}", quoted(q.as_str()))?;
        }
        if !step.offers.is_empty() {
            writeln!(
                out,
                "    reward_offers = {}",
                array(step.offers.iter().map(OfferId::as_str))
            )?;
        }
    }
    Ok((out, warnings))
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c <= '\u{1f}' || c == '\u{7f}' => {
                write!(out, "\\u{:04X}", c as u32).expect("String write");
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn array<'a>(items: impl Iterator<Item = &'a str>) -> String {
    format!("[{}]", items.map(quoted).collect::<Vec<_>>().join(", "))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
    let bytes = fs::read(path).with_context(|| format!("{}을 읽을 수 없습니다", path.display()))?;
    serde_json::from_slice(&bytes)
        .with_context(|| format!("{}을 해석할 수 없습니다", path.display()))
}

pub fn run(
    build_dir: &Path,
    repo: &Path,
    cfg: &BuildConfig,
    ex: &Exceptions,
) -> anyhow::Result<()> {
    let staging = build_dir.join("pack-staging").join(&cfg.patch);
    let (names, rewards, bosses) = {
        let _lock = staging::Lock::acquire(&staging)?;
        staging::require_complete_tables(&staging)?;
        let names = staging.join("game/names.json");
        let rewards = staging.join("game/quest_rewards.json");
        let bosses = staging.join("build-cache/area_bosses.json");
        for path in [&names, &rewards, &bosses] {
            staging::check_file(path)?;
        }
        (
            read_json(&names)?,
            read_json(&rewards)?,
            read_json(&bosses)?,
        )
    };
    let mut converted = Vec::new();
    let mut warning_count = 0;
    let mut previous_end: Option<AreaId> = None;
    for act in 1..=10 {
        let route: RouteJson = read_json(&build_dir.join(format!("routes/act-{act}.json")))?;
        if route.act != act {
            bail!("act-{act}.json의 act가 {}입니다", route.act);
        }
        if route.commit != cfg.exile_leveling_commit {
            bail!(
                "act-{act}.json commit {} differs from configured {}",
                route.commit,
                cfg.exile_leveling_commit
            );
        }
        let (text, warnings) =
            convert_act(&route, previous_end.as_ref(), &names, &rewards, &bosses, ex)?;
        previous_end = route.lines.last().map(|line| line.area_after.clone());
        warning_count += warnings.len();
        for warning in warnings {
            eprintln!("경고: {act}막 {warning}");
        }
        println!(
            "{act}막: {} 단계",
            text.matches("[[section.page.step]]").count()
        );
        converted.push((act, text));
    }
    let parent = repo.join("tools/datapack");
    let out_dir = parent.join("converted");
    let _lock = staging::Lock::acquire(&parent).context("가이드 변환 게시 잠금 실패")?;
    let (temporary, backup) =
        staging::generation_paths(&parent, "converted", "", &staging::generation_id()?);
    fs::create_dir(&temporary)?;
    let result = publish_acts(&temporary, &out_dir, &backup, converted);
    if result.is_err() {
        remove_temporary(&temporary);
    }
    result?;
    println!("경고: {warning_count}개\n출력: {}", out_dir.display());
    Ok(())
}

fn publish_acts(
    temporary: &Path,
    out_dir: &Path,
    backup: &Path,
    converted: Vec<(u8, String)>,
) -> anyhow::Result<()> {
    let previous = match fs::read_dir(out_dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name();
                if !entry.file_type()?.is_file()
                    || !(1..=10).any(|act| name == format!("act-{act}.toml").as_str())
                {
                    bail!(
                        "기존 변환 폴더에 예상하지 않은 항목: {}",
                        entry.path().display()
                    );
                }
            }
            Some(backup)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(error)
                .with_context(|| format!("기존 변환 폴더 확인 실패: {}", out_dir.display()));
        }
    };
    for (act, text) in converted {
        let path = temporary.join(format!("act-{act}.toml"));
        fs::write(&path, text)
            .with_context(|| format!("변환 가이드 쓰기 실패: {}", path.display()))?;
    }
    staging::replace_dir(temporary, out_dir, previous, || Ok(()))?;
    if let Some(previous) = previous {
        remove_temporary(previous);
    }
    Ok(())
}

fn remove_temporary(path: &Path) {
    if let Err(error) = fs::remove_dir_all(path) {
        eprintln!(
            "임시 변환 가이드 폴더 제거 실패: {}: {error}",
            path.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unexpected_file_preserves_all_published_acts_and_notes() {
        let parent = tempfile::tempdir().unwrap();
        let out_dir = parent.path().join("converted");
        let temporary = parent.path().join(".converted-temporary");
        let backup = parent.path().join(".converted-previous");
        fs::create_dir(&out_dir).unwrap();
        fs::create_dir(&temporary).unwrap();
        let previous: Vec<_> = (1..=10)
            .map(|act| {
                (
                    out_dir.join(format!("act-{act}.toml")),
                    format!("previous = {act}\n").into_bytes(),
                )
            })
            .chain([(out_dir.join("notes.txt"), b"keep these notes\r\n".to_vec())])
            .collect();
        for (path, bytes) in &previous {
            fs::write(path, bytes).unwrap();
        }
        let converted = (1..=10)
            .map(|act| (act, format!("new = {act}\n")))
            .collect();

        let error = publish_acts(&temporary, &out_dir, &backup, converted).unwrap_err();
        assert!(format!("{error:#}").contains("notes.txt"), "{error:#}");
        assert!(!backup.exists());
        for (path, bytes) in previous {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }

    #[test]
    fn a_staged_write_failure_preserves_all_published_acts() {
        let parent = tempfile::tempdir().unwrap();
        let out_dir = parent.path().join("converted");
        let temporary = parent.path().join(".converted-temporary");
        let backup = parent.path().join(".converted-previous");
        fs::create_dir(&out_dir).unwrap();
        fs::create_dir_all(temporary.join("act-6.toml")).unwrap();
        let previous: Vec<_> = (1..=10)
            .map(|act| {
                let path = out_dir.join(format!("act-{act}.toml"));
                let bytes = format!("previous = {act}\n").into_bytes();
                fs::write(&path, &bytes).unwrap();
                (path, bytes)
            })
            .collect();
        let converted = (1..=10)
            .map(|act| (act, format!("new = {act}\n")))
            .collect();

        let error = publish_acts(&temporary, &out_dir, &backup, converted).unwrap_err();
        assert!(format!("{error:#}").contains("act-6.toml"), "{error:#}");
        assert!(temporary.join("act-5.toml").is_file());
        assert!(!temporary.join("act-7.toml").exists());
        assert!(!backup.exists());
        for (path, bytes) in previous {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }

    #[test]
    fn id_hash_examples() {
        let refs = BTreeMap::from([(
            "monster".into(),
            "monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal".into(),
        )]);
        assert_eq!(
            step_id_hash_from_lines(
                "Kill {monster}",
                std::iter::empty(),
                &refs,
                &When::default()
            ),
            "1b6700"
        );
        let refs = BTreeMap::from([("area".into(), "area:1_1_town".into())]);
        let when = When {
            bandit: Some(vec![Bandit::Alira, Bandit::None]),
            league_start: Some(true),
            ..When::default()
        };
        assert_eq!(
            step_id_hash_from_lines(
                "{area} ➞ Waypoint",
                ["Talk to {npc}"].into_iter(),
                &refs,
                &when
            ),
            "487bbd"
        );
    }

    #[test]
    fn hash_normalizes_unicode_and_edge_whitespace() {
        assert_eq!(
            step_id_hash_from_lines(
                " é ",
                [" é "].into_iter(),
                &BTreeMap::new(),
                &When::default()
            ),
            step_id_hash_from_lines(
                "e\u{301}",
                ["e\u{301}"].into_iter(),
                &BTreeMap::new(),
                &When::default()
            )
        );
        assert_ne!(
            step_id_hash_from_lines(
                "a b",
                std::iter::empty(),
                &BTreeMap::new(),
                &When::default()
            ),
            step_id_hash_from_lines(
                "a  b",
                std::iter::empty(),
                &BTreeMap::new(),
                &When::default()
            )
        );
    }

    #[test]
    fn canonical_step_serializes_fields_in_hash_order() {
        let refs = BTreeMap::from([("area".into(), "area:1_1_town".into())]);
        let when = When {
            bandit: Some(vec![Bandit::Alira, Bandit::None]),
            league_start: Some(true),
            ..When::default()
        };
        let sub = ["Talk to {npc}".to_owned()];
        let canonical = canonical_step(
            "{area} ➞ Waypoint",
            sub.iter().map(String::as_str),
            &refs,
            &when,
        );
        assert_eq!(
            serde_json::to_string(&canonical).unwrap(),
            r#"{"refs":{"area":"area:1_1_town"},"sub":["Talk to {npc}"],"text":"{area} ➞ Waypoint","when":{"bandit":["none","alira"],"league_start":true,"library":null}}"#
        );
    }
}
