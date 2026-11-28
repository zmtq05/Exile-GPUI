// Wiki Cargo collection and pure mapping. HTTP/clock injection stays module-private.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, ensure};
use exile_core::datapack::{
    Classes, Gems, Names, QuestRewards, Unresolved, VendorReward, VendorRewards,
};
use exile_core::http_identity::user_agent;
use exile_core::ids::{ClassId, GemId, NpcId, QuestId};
use serde::{Deserialize, Serialize};

use crate::config::BuildConfig;
use crate::exceptions::{self, Exceptions};

const ENDPOINT: &str = "https://www.poewiki.net/w/api.php";
const LICENSE: &str = "CC BY-NC-SA 3.0";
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CargoRow {
    #[serde(alias = "row id", deserialize_with = "deserialize_u64")]
    pub row_id: u64,
    pub wiki_page: String,
    #[serde(alias = "quest id")]
    pub quest_id: Option<String>,
    pub quest: String,
    #[serde(alias = "metadata id")]
    pub metadata_id: Option<String>,
    #[serde(deserialize_with = "deserialize_act")]
    pub act: Option<u8>,
    #[serde(alias = "class ids", deserialize_with = "deserialize_class_list")]
    pub class_ids: String,
    #[serde(deserialize_with = "deserialize_class_list")]
    pub classes: String,
    pub npc: Option<String>,
}

fn deserialize_u64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Integer(u64),
        Text(String),
    }
    match Number::deserialize(d)? {
        Number::Integer(n) => Ok(n),
        Number::Text(text) => text.parse().map_err(serde::de::Error::custom),
    }
}

fn deserialize_class_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

fn deserialize_act<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Act {
        Number(u8),
        Text(String),
    }
    match Option::<Act>::deserialize(d)? {
        None => Ok(None),
        Some(Act::Number(n)) => Ok(Some(n)),
        Some(Act::Text(s)) => s.parse().map(Some).map_err(serde::de::Error::custom),
    }
}

fn parse_cargo<T: serde::de::DeserializeOwned>(text: &str) -> anyhow::Result<Vec<T>> {
    #[derive(Deserialize)]
    struct Entry<T> {
        title: T,
    }
    #[derive(Deserialize)]
    struct Page<T> {
        cargoquery: Vec<Entry<T>>,
    }
    let value: serde_json::Value = serde_json::from_str(text)
        .context("Wiki response is not Cargo JSON (HTML is not success)")?;
    ensure!(
        value.get("error").is_none() && value.get("errors").is_none(),
        "Wiki API returned an error object"
    );
    let page: Page<T> = serde_json::from_value(value).context("Invalid Wiki Cargo response")?;
    Ok(page
        .cargoquery
        .into_iter()
        .map(|entry| entry.title)
        .collect())
}

pub fn parse_page(text: &str) -> anyhow::Result<Vec<CargoRow>> {
    parse_cargo(text)
}

fn parse_count(text: &str) -> anyhow::Result<usize> {
    #[derive(Deserialize)]
    struct Count {
        #[serde(deserialize_with = "deserialize_u64")]
        n: u64,
    }
    let counts: Vec<Count> = parse_cargo(text)?;
    ensure!(
        counts.len() == 1,
        "Wiki COUNT must return exactly one result"
    );
    usize::try_from(counts[0].n).context("Wiki COUNT exceeds this platform's range")
}

#[derive(Debug, Serialize)]
pub struct SkippedRule {
    pub quest: QuestId,
    pub reason: String,
    pub checked_on: String,
    pub rows: usize,
}

#[derive(Debug, Serialize)]
pub struct WikiReport {
    pub vendor: VendorRewards,
    pub rows: usize,
    pub server_count: Option<usize>,
    pub duplicate_rows: usize,
    pub requests: usize,
    pub wiki_gems: usize,
    pub matched_gems: usize,
    pub skipped: Vec<SkippedRule>,
}

impl WikiReport {
    pub fn passes_p05(&self) -> bool {
        self.server_count == Some(self.rows)
            && self.duplicate_rows == 0
            && self.wiki_gems != 0
            && (self.matched_gems as u128) * 100 >= (self.wiki_gems as u128) * 95
    }
}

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

fn load_npc_shops(path: &Path) -> anyhow::Result<BTreeMap<String, u8>> {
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
    let wiki_gems = rows
        .iter()
        .map(|row| {
            row.metadata_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&row.wiki_page)
        })
        .collect::<BTreeSet<_>>()
        .len();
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
        let result = (|| -> Result<Option<VendorReward>, String> {
            let gem = if let Some(id) = row.metadata_id.as_deref().filter(|s| !s.trim().is_empty())
            {
                let gem = GemId::from(id);
                if !gems.contains_key(&gem) || !names.gems.contains_key(&gem) {
                    return Err(format!("unmatched metadata_id: {id}"));
                }
                gem
            } else {
                match gem_titles.get(row.wiki_page.as_str()).map(Vec::as_slice) {
                    Some([gem]) => (*gem).clone(),
                    _ => return Err("missing or ambiguous gem title".into()),
                }
            };
            matched.insert(gem.clone());
            let quest_id = row.quest_id.as_deref().ok_or("missing required quest_id")?;
            let npc_name = row.npc.as_deref().ok_or("missing required npc")?;
            let act = row.act.ok_or("missing required act")?;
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
                    return Ok(None);
                }
                let target = rule
                    .target_offer
                    .as_ref()
                    .and_then(|id| rewards.offers.get(id))
                    .ok_or_else(|| "quest_rule target_offer does not exist".to_owned())?;
                quest = target.quest.clone();
            }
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
            Ok(Some(reward)) => vendor.rewards.push(reward),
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
        wiki_gems,
        matched_gems: matched.len(),
        skipped,
    }
}

fn request_cargo(
    agent: &ureq::Agent,
    endpoint: &str,
    ua: &str,
    fields: &str,
    offset: Option<usize>,
) -> anyhow::Result<String> {
    let mut request = agent
        .get(endpoint)
        .header("User-Agent", ua)
        .query("action", "cargoquery")
        .query("format", "json")
        .query("tables", "vendor_rewards,items")
        .query("join_on", "items._pageName=vendor_rewards._pageName")
        .query("fields", fields);
    if let Some(offset) = offset {
        request = request
            .query("order_by", "vendor_rewards.act,vendor_rewards.quest_id,vendor_rewards._pageName,vendor_rewards._ID")
            .query("limit", "500")
            .query("offset", offset.to_string());
    }
    let mut response = request.call()?;
    ensure!(
        response.status().is_success(),
        "Wiki HTTP status {}",
        response.status()
    );
    response
        .body_mut()
        .read_to_string()
        .context("Reading Wiki response failed")
}

#[derive(Debug)]
struct FetchedRows {
    rows: Vec<CargoRow>,
    server_count: usize,
    duplicate_rows: usize,
    requests: usize,
}

fn fetch(
    endpoint: &str,
    ua: &str,
    sleep: &mut impl FnMut(Duration),
) -> anyhow::Result<FetchedRows> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .build()
        .into();
    let mut requests = 1usize;
    log::info!("Wiki Cargo request {requests} (COUNT)");
    let count_text = request_cargo(&agent, endpoint, ua, "COUNT(*)=n", None)
        .context("Wiki COUNT request failed; not retried")?;
    let server_count = parse_count(&count_text)?;
    sleep(Duration::from_secs(1));
    let mut rows = Vec::new();
    let mut ids = BTreeSet::new();
    let mut duplicate_rows = 0;
    let mut offset = 0usize;
    loop {
        requests += 1;
        log::info!("Wiki Cargo request {requests} (page)");
        let text = request_cargo(&agent, endpoint, ua,
            "vendor_rewards._ID=row_id,vendor_rewards.quest_id,vendor_rewards.quest,items.metadata_id,vendor_rewards.act,vendor_rewards.class_ids,vendor_rewards.classes,vendor_rewards.npc,vendor_rewards._pageName=wiki_page",
            Some(offset)).with_context(|| format!("Wiki request failed at offset {offset}; not retried"))?;
        let page = parse_page(&text)?;
        if page.is_empty() {
            break;
        }
        for row in page {
            if !ids.insert(row.row_id) {
                duplicate_rows += 1;
            }
            rows.push(row);
        }
        offset = offset.checked_add(500).context("Wiki offset overflow")?;
        sleep(Duration::from_secs(1));
    }
    log::info!(
        "Wiki collected: server_count={server_count} rows={} duplicate_rows={duplicate_rows} requests={requests}",
        rows.len()
    );
    ensure!(
        rows.len() == server_count,
        "Wiki row count mismatch: server_count={server_count} rows={} duplicate_rows={duplicate_rows}",
        rows.len()
    );
    ensure!(
        duplicate_rows == 0,
        "Wiki duplicate row IDs: {duplicate_rows}"
    );
    Ok(FetchedRows {
        rows,
        server_count,
        duplicate_rows,
        requests,
    })
}

fn utc_rfc3339(epoch_seconds: u64) -> anyhow::Result<String> {
    ensure!(
        epoch_seconds <= 253_402_300_799,
        "Timestamp exceeds RFC3339's four-digit year range"
    );
    // Convert Unix days to Gregorian years using March-based 400-year eras.
    // March begins each era so leap days occur at the end of a year.
    let days = (epoch_seconds / 86_400) as i64 + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_month + 2) / 5 + 1;
    let month = march_month + if march_month < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    let time = epoch_seconds % 86_400;
    let hour = time / 3_600;
    let minute = time / 60 % 60;
    let second = time % 60;
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

pub fn run(build_dir: &Path, repo: &Path, cfg: &BuildConfig) -> anyhow::Result<WikiReport> {
    let fetched_at = utc_rfc3339(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    run_with(
        build_dir,
        repo,
        cfg,
        ENDPOINT,
        &fetched_at,
        &mut std::thread::sleep,
    )
}

fn run_with(
    build_dir: &Path,
    repo: &Path,
    cfg: &BuildConfig,
    endpoint: &str,
    fetched_at: &str,
    sleep: &mut impl FnMut(Duration),
) -> anyhow::Result<WikiReport> {
    let ua = user_agent(env!("CARGO_PKG_VERSION"))?;
    let staging = build_dir.join("pack-staging").join(&cfg.patch);
    let read = |file: &str| -> anyhow::Result<String> {
        let path = staging.join("game").join(file);
        fs::read_to_string(&path).with_context(|| format!("Reading {}", path.display()))
    };
    let names: Names = serde_json::from_str(&read("names.json")?)?;
    let gems: Gems = serde_json::from_str(&read("gems.json")?)?;
    let rewards: QuestRewards = serde_json::from_str(&read("quest_rewards.json")?)?;
    let exceptions = exceptions::load(repo)?;
    let errors = exceptions.validate(&names);
    ensure!(
        errors.is_empty(),
        "Invalid mapping exceptions: {}",
        errors.join("\n")
    );
    let npc_shops = load_npc_shops(
        &build_dir
            .join("raw")
            .join(&cfg.patch)
            .join("tables/English/NPCs.json"),
    )?;
    let fetched = fetch(endpoint, &ua, sleep)?;
    let mut report = map_rows(
        &fetched.rows,
        &names,
        &gems,
        &rewards,
        &npc_shops,
        &exceptions,
        fetched_at,
    );
    report.server_count = Some(fetched.server_count);
    report.duplicate_rows = fetched.duplicate_rows;
    report.requests = fetched.requests;
    let match_rate = if report.wiki_gems == 0 {
        0.0
    } else {
        (report.matched_gems as f64) * 100.0 / (report.wiki_gems as f64)
    };
    ensure!(
        report.passes_p05(),
        "P0-5 실패로 vendor/와 report.json을 교체하지 않습니다: server_count={:?} rows={} duplicate_rows={} matched_gems={}/{} ({match_rate:.2}%)",
        report.server_count,
        report.rows,
        report.duplicate_rows,
        report.matched_gems,
        report.wiki_gems,
    );
    let output = build_dir.join("wiki").join(&cfg.patch);
    fs::create_dir_all(&output)?;
    // Unique temporary directories preserve an existing completed vendor directory on errors.
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let temporary = staging.join(format!(".vendor-{}-{nonce}", std::process::id()));
    let backup = staging.join(format!(".vendor-previous-{}-{nonce}", std::process::id()));
    let vendor = staging.join("vendor");
    let report_path = output.join("report.json");
    let temporary_report = output.join(format!(".report-{}-{nonce}.json", std::process::id()));
    let backup_report = output.join(format!(
        ".report-previous-{}-{nonce}.json",
        std::process::id()
    ));
    fs::create_dir(&temporary)?;
    let result = (|| -> anyhow::Result<()> {
        fs::write(
            temporary.join("vendor_rewards.ko.json"),
            serde_json::to_vec_pretty(&report.vendor)?,
        )?;
        fs::write(
            temporary.join("LICENSE-vendor-data"),
            format!(
                "Source: Path of Exile Wiki — {ENDPOINT}\nLicense: Creative Commons Attribution-NonCommercial-ShareAlike 3.0 Unported (CC BY-NC-SA 3.0)\nOriginal license: https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode\nWiki Copyrights: https://www.poewiki.net/wiki/Project:Copyrights\nFetched at: {fetched_at}\nTransformation: Cargo vendor_rewards/items join; metadata/title gem matching; Character class-code mapping; quest/NPC resolution; approved exceptions. Korean names remain in game/names.json. Unresolved rows and skipped-rule counts are recorded in report.json.\n"
            ),
        )?;
        fs::write(&temporary_report, serde_json::to_vec_pretty(&report)?)?;
        let mut report_backed_up = false;
        let mut vendor_backed_up = false;
        let mut vendor_installed = false;
        let publish = (|| -> anyhow::Result<()> {
            if report_path.exists() {
                fs::rename(&report_path, &backup_report)?;
                report_backed_up = true;
            }
            if vendor.exists() {
                fs::rename(&vendor, &backup)?;
                vendor_backed_up = true;
            }
            fs::rename(&temporary, &vendor)?;
            vendor_installed = true;
            fs::rename(&temporary_report, &report_path)?;
            Ok(())
        })();
        if let Err(error) = publish {
            // Attempt both restorations even if one fails; retain backups on failure.
            let restore_vendor = (|| -> std::io::Result<()> {
                if vendor_installed {
                    fs::remove_dir_all(&vendor)?;
                }
                if vendor_backed_up {
                    fs::rename(&backup, &vendor)?;
                }
                Ok(())
            })();
            let restore_report = if report_backed_up {
                fs::rename(&backup_report, &report_path)
            } else {
                Ok(())
            };
            restore_vendor.context("Restoring previous vendor directory failed")?;
            restore_report.context("Restoring previous Wiki report failed")?;
            return Err(error);
        }
        // Both new outputs are installed. Only now discard the previous generation.
        if vendor_backed_up {
            fs::remove_dir_all(&backup)?;
        }
        if report_backed_up {
            fs::remove_file(&backup_report)?;
        }
        Ok(())
    })();
    if temporary.exists() {
        fs::remove_dir_all(&temporary).context("Cleaning incomplete vendor directory failed")?;
    }
    if temporary_report.exists() {
        fs::remove_file(&temporary_report).context("Cleaning incomplete Wiki report failed")?;
    }
    result?;
    Ok(report)
}
