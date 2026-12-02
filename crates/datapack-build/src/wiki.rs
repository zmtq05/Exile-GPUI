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
use exile_core::state::store::utc_civil_secs;
use serde::{Deserialize, Serialize};

use crate::config::BuildConfig;
use crate::exceptions::{self, Exceptions};
use crate::staging;

const ENDPOINT: &str = "https://www.poewiki.net/w/api.php";
const LICENSE: &str = "CC BY-NC-SA 3.0";
const PAGE_ROWS: usize = 500;
const MAX_RESPONSE_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Copy)]
struct FetchLimits {
    pages: usize,
    total_bytes: usize,
}

const FETCH_LIMITS: FetchLimits = FetchLimits {
    pages: 1024,
    total_bytes: 128 * 1024 * 1024,
};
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
    byte_budget: usize,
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
            .query("limit", PAGE_ROWS.to_string())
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
        .with_config()
        .limit(byte_budget as u64)
        .lossy_utf8(true)
        .read_to_string()
        .context("Reading Wiki response failed")
}

#[derive(Debug)]
struct FetchedRows {
    rows: Vec<CargoRow>,
    server_count: usize,
    requests: usize,
}

fn fetch(
    endpoint: &str,
    ua: &str,
    sleep: &mut impl FnMut(Duration),
    limits: FetchLimits,
) -> anyhow::Result<FetchedRows> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    log::info!("Wiki Cargo request 1 (COUNT)");
    let count_text = request_cargo(
        &agent,
        endpoint,
        ua,
        "COUNT(*)=n",
        None,
        limits.total_bytes.min(MAX_RESPONSE_BYTES),
    )
    .context("Wiki COUNT request failed; not retried")?;
    let server_count = parse_count(&count_text)?;
    let mut remaining_bytes = limits.total_bytes - count_text.len();
    let mut rows = Vec::new();
    let mut ids = BTreeSet::new();
    // The final empty page consumes the same request and byte budgets.
    for page_index in 0..limits.pages {
        ensure!(remaining_bytes != 0, "Wiki total byte limit exhausted");
        sleep(Duration::from_secs(1));
        let requests = page_index + 2;
        let offset = page_index * PAGE_ROWS;
        log::info!("Wiki Cargo request {requests} (page)");
        let text = request_cargo(&agent, endpoint, ua,
            "vendor_rewards._ID=row_id,vendor_rewards.quest_id,vendor_rewards.quest,items.metadata_id,vendor_rewards.act,vendor_rewards.class_ids,vendor_rewards.classes,vendor_rewards.npc,vendor_rewards._pageName=wiki_page",
            Some(offset), remaining_bytes.min(MAX_RESPONSE_BYTES)).with_context(|| format!("Wiki request failed at offset {offset}; not retried"))?;
        remaining_bytes -= text.len();
        let page = parse_page(&text)?;
        ensure!(
            page.len() <= PAGE_ROWS,
            "Wiki page row limit exceeded at offset {offset}"
        );
        ensure!(
            rows.len() + page.len() <= server_count,
            "Wiki row count exceeds COUNT at offset {offset}: server_count={server_count} rows={}",
            rows.len() + page.len()
        );
        if page.is_empty() {
            ensure!(
                rows.len() == server_count,
                "Wiki row count mismatch: server_count={server_count} rows={}",
                rows.len()
            );
            log::info!(
                "Wiki collected: server_count={server_count} rows={} requests={requests}",
                rows.len()
            );
            return Ok(FetchedRows {
                rows,
                server_count,
                requests,
            });
        }
        for row in page {
            ensure!(
                ids.insert(row.row_id),
                "Wiki duplicate row IDs at offset {offset}: {}",
                row.row_id
            );
            rows.push(row);
        }
    }
    anyhow::bail!("Wiki page limit exhausted before the final empty page")
}

fn utc_rfc3339(epoch_seconds: u64) -> anyhow::Result<String> {
    ensure!(
        epoch_seconds <= 253_402_300_799,
        "Timestamp exceeds RFC3339's four-digit year range"
    );
    let (year, month, day, hour, minute, second) = utc_civil_secs(epoch_seconds);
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
    let _lock = staging::Lock::acquire(&staging)?;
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
    let fetched = fetch(endpoint, &ua, sleep, FETCH_LIMITS)?;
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
    let id = staging::generation_id()?;
    let (temporary, backup) = staging::generation_paths(&staging, "vendor", "", &id);
    let vendor = staging.join("vendor");
    let report_path = output.join("report.json");
    let (temporary_report, backup_report) =
        staging::generation_paths(&output, "report", ".json", &id);
    fs::create_dir(&temporary)?;
    let result = (|| -> anyhow::Result<()> {
        fs::write(
            temporary.join("vendor_rewards.ko.json"),
            serde_json::to_vec_pretty(&report.vendor)?,
        )?;
        fs::write(
            temporary.join("LICENSE-vendor-data"),
            format!(
                "Source: Path of Exile Wiki — {ENDPOINT}\nOriginal authors: Path of Exile Wiki contributors (https://www.poewiki.net/)\nLicense: Creative Commons Attribution-NonCommercial-ShareAlike 3.0 Unported (CC BY-NC-SA 3.0)\nOriginal license: https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode\nWiki Copyrights: https://www.poewiki.net/wiki/Project:Copyrights\nFetched at: {fetched_at}\nTransformation: Cargo vendor_rewards/items join; metadata/title gem matching; Character class-code mapping; quest/NPC resolution; approved exceptions. Korean names remain in game/names.json. Unresolved rows and skipped-rule counts are recorded in report.json.\n"
            ),
        )?;
        fs::write(&temporary_report, serde_json::to_vec_pretty(&report)?)?;
        let report_backed_up = report_path.exists();
        if report_backed_up {
            fs::rename(&report_path, &backup_report)?;
        }
        let previous_vendor = vendor.exists().then_some(backup.as_path());
        if let Err(error) = staging::replace_dir(&temporary, &vendor, previous_vendor, || {
            fs::rename(&temporary_report, &report_path).context("Installing Wiki report failed")
        }) {
            if report_backed_up {
                fs::rename(&backup_report, &report_path).with_context(|| {
                    format!("Restoring previous Wiki report failed after {error:#}")
                })?;
            }
            return Err(error);
        }
        if let Some(previous) = previous_vendor {
            fs::remove_dir_all(previous)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    mod offline {
        use super::*;
        use std::io::{self, Read, Write};
        use std::net::{Shutdown, TcpListener, TcpStream};
        use std::panic::{self, AssertUnwindSafe};
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::{Mutex, mpsc};
        use std::time::Instant;

        static NEXT: AtomicU64 = AtomicU64::new(0);
        struct Temp(std::path::PathBuf);
        impl Temp {
            fn new() -> Self {
                let path = std::env::temp_dir().join(format!(
                    "exile-wiki-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                std::fs::create_dir_all(&path).unwrap();
                Self(path)
            }
        }
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        fn write_shop_table(build: &Path) {
            let path = build.join("raw/fixture/tables/English/NPCs.json");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, include_str!("../tests/fixtures/npc_shops.json")).unwrap();
        }

        pub(super) fn shops() -> BTreeMap<String, u8> {
            load_npc_shops(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/npc_shops.json"),
            )
            .unwrap()
        }

        #[test]
        fn npc_shop_source_is_required_and_requires_the_column() {
            let temp = Temp::new();
            let path = temp.0.join("NPCs.json");
            assert!(load_npc_shops(&path).is_err());
            std::fs::write(&path, r#"[{"Id":"Metadata/NPC/Act3/ClarissaTown"}]"#).unwrap();
            assert!(load_npc_shops(&path).is_err());
            std::fs::write(
                &path,
                r#"[{"Id":"Metadata/NPC/Act3/ClarissaTown","ShopSet":null}]"#,
            )
            .unwrap();
            assert!(load_npc_shops(&path).unwrap().is_empty());
            assert_eq!(shops()["Metadata/NPC/Act3/ClarissaTown"], 3);
            assert!(!shops().contains_key("Metadata/NPC/Act3/ClarissaSlums"));
            assert!(!shops().contains_key("Metadata/NPC/Epilogue/Lilly"));
        }

        const SOCKET_TIMEOUT: Duration = Duration::from_secs(2);

        #[derive(Default)]
        struct ServerTrace {
            requests: Vec<String>,
            extra: usize,
            events: Vec<String>,
            first_os_error: Option<i32>,
            failed: bool,
        }

        impl ServerTrace {
            fn stage(&mut self, sequence: usize, stage: &str) {
                self.events.push(format!("request{sequence} {stage}"));
            }

            fn io_error(&mut self, sequence: usize, stage: &str, error: &io::Error) {
                self.first_os_error = self.first_os_error.or(error.raw_os_error());
                self.stage(sequence, &format!("{stage}: {error} ({:?})", error.kind()));
            }

            fn serve(
                &mut self,
                listener: TcpListener,
                responses: Vec<(u16, String)>,
                requests_and_waits: &Mutex<Vec<String>>,
                done: mpsc::Receiver<()>,
            ) {
                let deadline = Instant::now() + Duration::from_secs(10);
                let mut responses = responses.into_iter();
                let mut client_done = false;
                let mut sequence = 0;
                loop {
                    let poll_in = match listener.accept() {
                        Ok((mut stream, _)) => {
                            self.stage(sequence, "accept");
                            let (status, body) = responses.next().unwrap_or_else(|| {
                                self.extra += 1;
                                (500, "unexpected request".into())
                            });
                            self.serve_request(
                                &mut stream,
                                sequence,
                                status,
                                &body,
                                requests_and_waits,
                            );
                            drop(stream);
                            self.stage(sequence, "close");
                            sequence += 1;
                            continue;
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            Duration::from_millis(2)
                        }
                        Err(error) => {
                            self.io_error(sequence, "accept failed", &error);
                            self.failed = true;
                            deadline.saturating_duration_since(Instant::now())
                        }
                    };
                    if client_done {
                        break;
                    }
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    match done.recv_timeout(poll_in.min(remaining)) {
                        Ok(()) => client_done = true,
                        Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            self.stage(
                                sequence,
                                "accept deadline elapsed before client completion",
                            );
                            self.failed = true;
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            self.stage(sequence, "client completion channel disconnected");
                            self.failed = true;
                            break;
                        }
                    }
                }
                drop(listener);
                let closure = if client_done {
                    "client complete; listener closed"
                } else {
                    "listener closed without client completion"
                };
                self.events.push(closure.into());
            }

            fn serve_request(
                &mut self,
                stream: &mut TcpStream,
                sequence: usize,
                status: u16,
                body: &str,
                requests_and_waits: &Mutex<Vec<String>>,
            ) {
                let mut stage = "configure socket";
                let response = (|| -> io::Result<()> {
                    // Windows inherits the listener's nonblocking mode on accept.
                    stream.set_nonblocking(false)?;
                    stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
                    stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;

                    stage = "read headers";
                    self.stage(sequence, stage);
                    let mut headers = Vec::new();
                    let mut byte = [0];
                    while !headers.ends_with(b"\r\n\r\n") {
                        stream.read_exact(&mut byte)?;
                        headers.push(byte[0]);
                    }
                    self.requests.push(String::from_utf8(headers).map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 request headers")
                    })?);
                    stage = "record request";
                    requests_and_waits
                        .lock()
                        .map_err(|_| io::Error::other("request order mutex poisoned"))?
                        .push(format!("request{sequence}"));

                    stage = "write response";
                    self.stage(sequence, stage);
                    let response = format!(
                        "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    stream.write_all(response.as_bytes())?;

                    stage = "shutdown(Write)";
                    self.stage(sequence, stage);
                    stream.shutdown(Shutdown::Write)
                })();
                if let Err(error) = response {
                    self.io_error(sequence, stage, &error);
                    self.failed = true;
                    return;
                }

                self.stage(sequence, "drain peer EOF");
                match drain_peer_eof(stream) {
                    Ok(true) => self.stage(sequence, "peer EOF confirmed"),
                    Ok(false) => {
                        self.stage(sequence, "peer EOF drain deadline elapsed (not confirmed)")
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                    {
                        self.io_error(sequence, "peer EOF read timed out (not confirmed)", &error);
                    }
                    Err(error) => self.io_error(sequence, "peer EOF drain error", &error),
                }
            }
        }

        fn drain_peer_eof(stream: &mut TcpStream) -> io::Result<bool> {
            let deadline = Instant::now() + SOCKET_TIMEOUT;
            let mut discard = [0; 1024];
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Ok(false);
                }
                stream.set_read_timeout(Some(remaining))?;
                match stream.read(&mut discard) {
                    Ok(0) => return Ok(true),
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            }
        }

        fn first_client_os_error(error: &anyhow::Error) -> Option<i32> {
            // ureq::Error does not expose its inner I/O error via Error::source.
            error.chain().find_map(|mut cause| {
                loop {
                    if let Some(ureq::Error::Io(inner)) = cause.downcast_ref::<ureq::Error>() {
                        cause = inner;
                    } else {
                        let io = cause.downcast_ref::<io::Error>()?;
                        if let Some(code) = io.raw_os_error() {
                            return Some(code);
                        }
                        cause = io.get_ref()?;
                    }
                }
            })
        }

        fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
            if let Some(message) = payload.downcast_ref::<String>() {
                message
            } else {
                payload
                    .downcast_ref::<&str>()
                    .copied()
                    .unwrap_or("unknown panic")
            }
        }

        fn with_server<T>(
            responses: Vec<(u16, String)>,
            events: &Mutex<Vec<String>>,
            client: impl FnOnce(&str) -> anyhow::Result<T>,
        ) -> (anyhow::Result<T>, Vec<String>, usize, String) {
            let listener = TcpListener::bind("127.0.0.1:0").expect("binding fixture listener");
            listener
                .set_nonblocking(true)
                .expect("configuring fixture listener");
            let endpoint = format!("http://{}/api.php", listener.local_addr().unwrap());
            let (finish, done) = mpsc::channel();
            let mut server = ServerTrace::default();
            let (result, joined) = std::thread::scope(|scope| {
                let trace = &mut server;
                let worker = scope.spawn(move || trace.serve(listener, responses, events, done));
                let result = panic::catch_unwind(AssertUnwindSafe(|| client(&endpoint)));
                let _ = finish.send(());
                (result, worker.join())
            });

            if let Err(payload) = joined {
                server
                    .events
                    .push(format!("server panicked: {}", panic_message(&*payload)));
                server.failed = true;
            }
            let (client_status, client_os_error) = match &result {
                Ok(Ok(_)) => ("client succeeded".into(), None),
                Ok(Err(error)) => (
                    format!("client failed: {error:#}"),
                    first_client_os_error(error),
                ),
                Err(payload) => (
                    format!("client panicked: {}", panic_message(&**payload)),
                    None,
                ),
            };
            let os_error =
                |code: Option<i32>| code.map_or_else(|| "none".into(), |code| code.to_string());
            let diagnostics = format!(
                "{client_status}; first client OS error: {}; first server OS error: {}; server trace: {}",
                os_error(client_os_error),
                os_error(server.first_os_error),
                server.events.join(" -> ")
            );
            assert!(!server.failed, "{diagnostics}");
            let result = result.unwrap_or_else(|_| panic!("{diagnostics}"));
            (result, server.requests, server.extra, diagnostics)
        }

        fn expect_fixture_ok<T, E: std::fmt::Display>(
            result: Result<T, E>,
            diagnostics: &str,
        ) -> T {
            result.unwrap_or_else(|error| panic!("{error}; {diagnostics}"))
        }

        fn connect_fixture(url: &str) -> io::Result<TcpStream> {
            let address = url
                .strip_prefix("http://")
                .unwrap()
                .split('/')
                .next()
                .unwrap();
            let stream = TcpStream::connect(address)?;
            stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
            Ok(stream)
        }

        #[test]
        fn local_fixture_half_closes_and_joins_after_client_error() {
            let (result, requests, extra, diagnostics) = with_server(
                vec![(200, "response fixture".into()), (500, "unused".into())],
                &Mutex::new(Vec::new()),
                |url| -> anyhow::Result<()> {
                    let mut stream = connect_fixture(url)?;
                    stream.write_all(
                        b"GET /api.php HTTP/1.1\r\nContent-Length: 12\r\n\r\nprivate-body",
                    )?;
                    let mut response = String::new();
                    stream.read_to_string(&mut response)?;
                    assert!(response.ends_with("\r\n\r\nresponse fixture"));
                    Err(ureq::Error::Io(io::Error::from_raw_os_error(10054)))
                        .context("synthetic client error")
                },
            );
            assert!(result.is_err(), "{diagnostics}");
            assert_eq!(requests.len(), 1, "{diagnostics}");
            assert_eq!(extra, 0, "{diagnostics}");
            for expected in [
                "first client OS error: 10054",
                "first server OS error: none",
                "request0 peer EOF confirmed",
                "request0 close",
                "client complete; listener closed",
            ] {
                assert!(diagnostics.contains(expected), "{diagnostics}");
            }
            assert!(!diagnostics.contains("private-body"));
        }

        #[test]
        fn local_fixture_keeps_listening_after_server_failure_until_client_completion() {
            let panic = std::panic::catch_unwind(|| {
                let _ = with_server(
                    vec![(200, "unused".into()), (200, "second response".into())],
                    &Mutex::new(Vec::new()),
                    |url| -> anyhow::Result<()> {
                        let mut incomplete = connect_fixture(url)?;
                        incomplete.write_all(b"GET /api.php HTTP/1.1\r\n")?;
                        incomplete.shutdown(Shutdown::Write)?;
                        assert_eq!(incomplete.read(&mut [0])?, 0, "failed stream stayed open");

                        let mut next = connect_fixture(url)?;
                        next.write_all(b"GET /api.php HTTP/1.1\r\n\r\n")?;
                        next.shutdown(Shutdown::Write)?;
                        let mut response = String::new();
                        next.read_to_string(&mut response)?;
                        assert!(response.ends_with("\r\n\r\nsecond response"));
                        Ok(())
                    },
                );
            })
            .unwrap_err();
            let message = panic.downcast_ref::<String>().unwrap();
            for expected in [
                "client succeeded",
                "request0 read headers:",
                "request0 close -> request1 accept",
                "request1 close -> client complete; listener closed",
            ] {
                assert!(message.contains(expected), "{message}");
            }
        }

        #[test]
        fn local_fixture_joins_after_client_panic() {
            let panic = std::panic::catch_unwind(|| {
                let _ = with_server(
                    vec![(200, "unused".into())],
                    &Mutex::new(Vec::new()),
                    |_| -> anyhow::Result<()> { panic!("synthetic client panic") },
                );
            })
            .unwrap_err();
            let message = panic.downcast_ref::<String>().unwrap();
            assert!(
                message.contains("client panicked: synthetic client panic"),
                "{message}"
            );
            assert!(
                message.contains("client complete; listener closed"),
                "{message}"
            );
        }

        #[test]
        fn fetched_at_formats_fixed_epochs_as_utc_rfc3339() {
            for (epoch, expected) in [
                (0, "1970-01-01T00:00:00Z"),
                (86_399, "1970-01-01T23:59:59Z"),
                (86_400, "1970-01-02T00:00:00Z"),
                (951_782_400, "2000-02-29T00:00:00Z"),
                (1_709_164_800, "2024-02-29T00:00:00Z"),
                (4_107_542_400, "2100-03-01T00:00:00Z"),
                (253_402_300_799, "9999-12-31T23:59:59Z"),
            ] {
                assert_eq!(utc_rfc3339(epoch).unwrap(), expected);
            }
            assert!(utc_rfc3339(253_402_300_800).is_err());
        }
        #[test]
        fn pagination_waits_one_second_and_stops_on_empty() {
            let events = Mutex::new(Vec::new());
            let second = include_str!("../tests/fixtures/cargo_page.json")
                .replace("\"row_id\": \"1\"", "\"row_id\": \"2\"");
            let (result, requests, extra, diagnostics) = with_server(
                vec![
                    (200, r#"{"cargoquery":[{"title":{"n":"2"}}]}"#.into()),
                    (
                        200,
                        include_str!("../tests/fixtures/cargo_page.json").into(),
                    ),
                    (200, second),
                    (200, r#"{"cargoquery":[]}"#.into()),
                ],
                &events,
                |url| {
                    fetch(
                        url,
                        "fixture-agent",
                        &mut |duration| {
                            assert_eq!(duration, Duration::from_secs(1));
                            events.lock().unwrap().push("wait1s".into());
                        },
                        FETCH_LIMITS,
                    )
                },
            );
            let fetched = expect_fixture_ok(result, &diagnostics);
            assert_eq!(
                (fetched.server_count, fetched.rows.len(), fetched.requests),
                (2, 2, 4),
                "{diagnostics}"
            );
            assert_eq!(requests.len(), 4, "{diagnostics}");
            assert_eq!(
                *events.lock().unwrap(),
                [
                    "request0", "wait1s", "request1", "wait1s", "request2", "wait1s", "request3"
                ],
                "{diagnostics}"
            );
            assert_eq!(extra, 0, "{diagnostics}");
            let decode = |request: &str| {
                request
                    .replace("%2C", ",")
                    .replace("%3D", "=")
                    .replace("%2E", ".")
                    .replace("%5F", "_")
                    .replace("%28", "(")
                    .replace("%29", ")")
                    .replace("%2A", "*")
            };
            assert!(
                decode(&requests[0]).contains("fields=COUNT(*)=n"),
                "{diagnostics}"
            );
            for request in &requests {
                let decoded = decode(request);
                assert!(
                    decoded.contains("tables=vendor_rewards,items"),
                    "{diagnostics}"
                );
                assert!(
                    decoded.contains("join_on=items._pageName=vendor_rewards._pageName"),
                    "{diagnostics}"
                );
                assert!(
                    request
                        .to_ascii_lowercase()
                        .contains("user-agent: fixture-agent"),
                    "{diagnostics}"
                );
            }
            for (request, offset) in
                requests[1..]
                    .iter()
                    .zip(["offset=0", "offset=500", "offset=1000"])
            {
                assert!(request.contains(offset), "missing {offset}; {diagnostics}");
                assert!(request.contains("limit=500"), "{diagnostics}");
                let decoded = decode(request);
                assert!(
                    decoded.contains("order_by=vendor_rewards.act,vendor_rewards.quest_id,vendor_rewards._pageName,vendor_rewards._ID"),
                    "{diagnostics}"
                );
                assert!(
                    decoded.contains("vendor_rewards._pageName=wiki_page"),
                    "{diagnostics}"
                );
                assert!(
                    decoded.contains("vendor_rewards._ID=row_id"),
                    "{diagnostics}"
                );
            }
        }

        #[test]
        fn count_mismatch_and_duplicate_row_ids_fail() {
            for (count, duplicate, expected) in [
                (2, false, "row count mismatch"),
                (2, true, "duplicate row IDs"),
            ] {
                let mut responses = vec![
                    (
                        200,
                        format!(r#"{{"cargoquery":[{{"title":{{"n":"{count}"}}}}]}}"#),
                    ),
                    (
                        200,
                        include_str!("../tests/fixtures/cargo_page.json").into(),
                    ),
                ];
                if duplicate {
                    responses.push((
                        200,
                        include_str!("../tests/fixtures/cargo_page.json").into(),
                    ));
                }
                responses.push((200, r#"{"cargoquery":[]}"#.into()));
                let (result, requests, extra, diagnostics) =
                    with_server(responses, &Mutex::new(Vec::new()), |url| {
                        fetch(url, "fixture-agent", &mut |_| {}, FETCH_LIMITS)
                    });
                let Err(error) = result else {
                    panic!("expected {expected}; {diagnostics}");
                };
                assert!(error.to_string().contains(expected), "{diagnostics}");
                assert_eq!(requests.len(), 3, "{diagnostics}");
                assert_eq!(extra, 0, "{diagnostics}");
            }
        }

        #[test]
        fn overfull_wiki_pages_stop_before_waiting_or_requesting_again() {
            let fixture = include_str!("../tests/fixtures/cargo_page.json");
            let raw: serde_json::Value = serde_json::from_str(fixture).unwrap();
            let oversized = serde_json::json!({"cargoquery": vec![raw["cargoquery"][0].clone(); PAGE_ROWS + 1]}).to_string();
            for (step, (count, page, expected)) in [
                (PAGE_ROWS + 1, oversized.as_str(), "page row limit exceeded"),
                (0, fixture, "row count exceeds COUNT"),
                (1, r#"{"cargoquery":[]}"#, "row count mismatch"),
            ]
            .into_iter()
            .enumerate()
            {
                let events = Mutex::new(Vec::new());
                let (result, requests, extra, diagnostics) = with_server(
                    vec![
                        (
                            200,
                            format!(r#"{{"cargoquery":[{{"title":{{"n":{count}}}}}]}}"#),
                        ),
                        (200, page.into()),
                    ],
                    &events,
                    |url| {
                        fetch(
                            url,
                            "fixture-agent",
                            &mut |_| events.lock().unwrap().push("wait".into()),
                            FETCH_LIMITS,
                        )
                    },
                );
                let context = format!("step={step} {diagnostics}");
                let error = result.expect_err(&context);
                assert!(
                    format!("{error:#}").contains(expected),
                    "{context}: {error:#}"
                );
                assert_eq!(requests.len(), 2, "{context}");
                assert_eq!(extra, 0, "{context}");
                assert_eq!(
                    *events.lock().unwrap(),
                    ["request0", "wait", "request1"],
                    "{context}"
                );
            }
        }

        #[test]
        fn wiki_page_and_total_byte_budgets_include_the_final_empty_page() {
            let count = r#"{"cargoquery":[{"title":{"n":1}}]}"#;
            let page = include_str!("../tests/fixtures/cargo_page.json");
            let empty = r#"{"cargoquery":[]}"#;
            let used = count.len() + page.len();
            for (step, (limits, expected_requests, error)) in [
                (
                    FetchLimits {
                        pages: 1,
                        total_bytes: used + empty.len(),
                    },
                    2,
                    Some("page limit exhausted"),
                ),
                (
                    FetchLimits {
                        pages: 2,
                        total_bytes: used,
                    },
                    2,
                    Some("total byte limit exhausted"),
                ),
                (
                    FetchLimits {
                        pages: 2,
                        total_bytes: used - 1,
                    },
                    2,
                    Some("Reading Wiki response failed"),
                ),
                (
                    FetchLimits {
                        pages: 2,
                        total_bytes: used + empty.len(),
                    },
                    3,
                    None,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let bodies = [count, page, empty]
                    .into_iter()
                    .map(|body| (200, body.into()))
                    .collect();
                let events = Mutex::new(Vec::new());
                let (result, requests, extra, diagnostics) = with_server(bodies, &events, |url| {
                    fetch(
                        url,
                        "fixture-agent",
                        &mut |_| events.lock().unwrap().push("wait".into()),
                        limits,
                    )
                });
                let context = format!("step={step} {diagnostics}");
                if let Some(expected) = error {
                    let error = result.expect_err(&context);
                    assert!(
                        format!("{error:#}").contains(expected),
                        "{context}: {error:#}"
                    );
                } else {
                    assert_eq!(
                        result.expect(&context).requests,
                        expected_requests,
                        "{context}"
                    );
                }
                assert_eq!(requests.len(), expected_requests, "{context}");
                assert_eq!(extra, 0, "{context}");
                assert_eq!(
                    events
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|event| event.as_str() == "wait")
                        .count(),
                    expected_requests - 1,
                    "{context}"
                );
            }
        }

        #[test]
        fn request_failure_is_not_retried() {
            for (status, body, expected) in [
                (503, "unavailable", "http status: 503"),
                (
                    200,
                    "<html>bot challenge</html>",
                    "Wiki response is not Cargo JSON",
                ),
                (
                    200,
                    r#"{"error":{"code":"blocked"}}"#,
                    "Wiki API returned an error object",
                ),
            ] {
                let events = Mutex::new(Vec::new());
                let (result, requests, extra, diagnostics) =
                    with_server(vec![(status, body.into())], &events, |url| {
                        fetch(
                            url,
                            "fixture-agent",
                            &mut |_| {
                                panic!("must not wait after failure");
                            },
                            FETCH_LIMITS,
                        )
                    });
                let Err(error) = result else {
                    panic!("expected {expected}; {diagnostics}");
                };
                assert!(format!("{error:#}").contains(expected), "{diagnostics}");
                assert_eq!(requests.len(), 1, "{diagnostics}");
                assert_eq!(extra, 0, "{diagnostics}");
                assert_eq!(*events.lock().unwrap(), ["request0"], "{diagnostics}");
            }
        }
        #[test]
        fn incomplete_fetch_keeps_previous_vendor() {
            let temp = Temp::new();
            let build = temp.0.join("build");
            let game = build.join("pack-staging/fixture/game");
            let vendor = build.join("pack-staging/fixture/vendor");
            std::fs::create_dir_all(&game).unwrap();
            std::fs::create_dir_all(&vendor).unwrap();
            let (names, gems, rewards) = super::data();
            for (file, value) in [
                ("names.json", serde_json::to_vec(&names).unwrap()),
                ("gems.json", serde_json::to_vec(&gems).unwrap()),
                ("quest_rewards.json", serde_json::to_vec(&rewards).unwrap()),
            ] {
                std::fs::write(game.join(file), value).unwrap();
            }
            write_shop_table(&build);
            std::fs::create_dir_all(temp.0.join("tools/datapack")).unwrap();
            std::fs::write(temp.0.join("tools/datapack/exceptions.toml"), "").unwrap();
            std::fs::write(vendor.join("vendor_rewards.ko.json"), "previous rewards").unwrap();
            std::fs::write(vendor.join("LICENSE-vendor-data"), "previous license").unwrap();
            let cfg = crate::config::BuildConfig {
                game: exile_core::game::Game::Poe1,
                patch: "fixture".into(),
                tree_leagues: 0,
                tree_legacy_leagues: 0,
                exile_leveling_commit: "fixture".into(),
                client_strings: vec![],
            };
            let (result, requests, extra, diagnostics) = with_server(
                vec![
                    (200, r#"{"cargoquery":[{"title":{"n":"1"}}]}"#.into()),
                    (
                        200,
                        include_str!("../tests/fixtures/cargo_page.json").into(),
                    ),
                    (500, "failure".into()),
                ],
                &Mutex::new(Vec::new()),
                |url| run_with(&build, &temp.0, &cfg, url, "fixture-time", &mut |_| {}),
            );
            let Err(error) = result else {
                panic!("expected the fixture's HTTP 500; {diagnostics}");
            };
            assert!(
                matches!(
                    error.downcast_ref::<ureq::Error>(),
                    Some(ureq::Error::StatusCode(500))
                ),
                "{diagnostics}"
            );
            assert_eq!(requests.len(), 3, "{diagnostics}");
            assert_eq!(extra, 0, "{diagnostics}");
            assert_eq!(
                expect_fixture_ok(
                    std::fs::read_to_string(vendor.join("vendor_rewards.ko.json")),
                    &diagnostics
                ),
                "previous rewards",
                "{diagnostics}"
            );
            assert_eq!(
                expect_fixture_ok(
                    std::fs::read_to_string(vendor.join("LICENSE-vendor-data")),
                    &diagnostics
                ),
                "previous license",
                "{diagnostics}"
            );
            assert!(
                !build.join("wiki/fixture/report.json").exists(),
                "{diagnostics}"
            );

            let (result, requests, extra, diagnostics) = with_server(
                vec![
                    (200, r#"{"cargoquery":[{"title":{"n":"1"}}]}"#.into()),
                    (
                        200,
                        include_str!("../tests/fixtures/cargo_page.json").into(),
                    ),
                    (200, r#"{"cargoquery":[]}"#.into()),
                ],
                &Mutex::new(Vec::new()),
                |url| run_with(&build, &temp.0, &cfg, url, "fixture-time", &mut |_| {}),
            );
            let report = expect_fixture_ok(result, &diagnostics);
            assert_eq!(requests.len(), 3, "{diagnostics}");
            for request in requests {
                assert!(
                    request
                        .lines()
                        .any(|line| line.eq_ignore_ascii_case("User-Agent: Exile-GPUI/0.1.0")),
                    "{diagnostics}"
                );
            }
            assert_eq!(extra, 0, "{diagnostics}");
            assert_eq!(
                (report.rows, report.wiki_gems, report.matched_gems),
                (1, 1, 1),
                "{diagnostics}"
            );
            let bytes = expect_fixture_ok(
                std::fs::read(vendor.join("vendor_rewards.ko.json")),
                &diagnostics,
            );
            let saved: exile_core::datapack::VendorRewards =
                expect_fixture_ok(serde_json::from_slice(&bytes), &diagnostics);
            assert_eq!(saved.rewards.len(), 1, "{diagnostics}");
            assert_eq!(saved.fetched_at, "fixture-time", "{diagnostics}");
            assert_eq!(saved.license, "CC BY-NC-SA 3.0", "{diagnostics}");
            assert_eq!(
                saved.source, "https://www.poewiki.net/w/api.php",
                "{diagnostics}"
            );
            assert!(saved.unresolved.is_empty(), "{diagnostics}");
            let notice = expect_fixture_ok(
                std::fs::read_to_string(vendor.join("LICENSE-vendor-data")),
                &diagnostics,
            );
            for expected in [
                "Original authors: Path of Exile Wiki contributors (https://www.poewiki.net/)",
                "CC BY-NC-SA 3.0",
                "https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode",
                "https://www.poewiki.net/wiki/Project:Copyrights",
                "fixture-time",
                "Transformation:",
            ] {
                assert!(
                    notice.contains(expected),
                    "missing {expected}; {diagnostics}"
                );
            }
            let bytes = expect_fixture_ok(
                std::fs::read(build.join("wiki/fixture/report.json")),
                &diagnostics,
            );
            let report: serde_json::Value =
                expect_fixture_ok(serde_json::from_slice(&bytes), &diagnostics);
            assert_eq!(report["rows"], 1, "{diagnostics}");
            assert_eq!(
                report["vendor"]["rewards"][0]["gem"], "Metadata/Items/Gems/FixtureA",
                "{diagnostics}"
            );
            assert_eq!(
                expect_fixture_ok(std::fs::read_dir(vendor.parent().unwrap()), &diagnostics)
                    .count(),
                3,
                "{diagnostics}"
            );
        }
        #[cfg(windows)]
        #[test]
        fn vendor_replacement_failure_preserves_existing_report() {
            use std::os::windows::fs::OpenOptionsExt;

            let temp = Temp::new();
            let build = temp.0.join("build");
            let game = build.join("pack-staging/fixture/game");
            let vendor = build.join("pack-staging/fixture/vendor");
            let report = build.join("wiki/fixture/report.json");
            std::fs::create_dir_all(&game).unwrap();
            std::fs::create_dir_all(&vendor).unwrap();
            std::fs::create_dir_all(report.parent().unwrap()).unwrap();
            let (names, gems, rewards) = super::data();
            for (file, value) in [
                ("names.json", serde_json::to_vec(&names).unwrap()),
                ("gems.json", serde_json::to_vec(&gems).unwrap()),
                ("quest_rewards.json", serde_json::to_vec(&rewards).unwrap()),
            ] {
                std::fs::write(game.join(file), value).unwrap();
            }
            write_shop_table(&build);
            std::fs::create_dir_all(temp.0.join("tools/datapack")).unwrap();
            std::fs::write(temp.0.join("tools/datapack/exceptions.toml"), "").unwrap();
            std::fs::write(vendor.join("vendor_rewards.ko.json"), "previous rewards").unwrap();
            std::fs::write(vendor.join("LICENSE-vendor-data"), "previous license").unwrap();
            std::fs::write(&report, "previous report").unwrap();
            // FILE_FLAG_BACKUP_SEMANTICS permits opening a directory; withholding sharing
            // makes the real vendor rename fail on Windows without a product filesystem hook.
            let lock = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .custom_flags(0x02000000)
                .open(&vendor)
                .unwrap();
            let cfg = crate::config::BuildConfig {
                game: exile_core::game::Game::Poe1,
                patch: "fixture".into(),
                tree_leagues: 0,
                tree_legacy_leagues: 0,
                exile_leveling_commit: "fixture".into(),
                client_strings: vec![],
            };
            let (result, requests, extra, diagnostics) = with_server(
                vec![
                    (200, r#"{"cargoquery":[{"title":{"n":"1"}}]}"#.into()),
                    (
                        200,
                        include_str!("../tests/fixtures/cargo_page.json").into(),
                    ),
                    (200, r#"{"cargoquery":[]}"#.into()),
                ],
                &Mutex::new(Vec::new()),
                |url| {
                    run_with(
                        &build,
                        &temp.0,
                        &cfg,
                        url,
                        "2026-11-17T00:00:00Z",
                        &mut |_| {},
                    )
                },
            );
            drop(lock);
            let Err(error) = result else {
                panic!("expected the directory lock to prevent replacement; {diagnostics}");
            };
            assert!(error.downcast_ref::<io::Error>().is_some(), "{diagnostics}");
            assert_eq!(requests.len(), 3, "{diagnostics}");
            assert_eq!(extra, 0, "{diagnostics}");
            assert_eq!(
                expect_fixture_ok(std::fs::read_to_string(&report), &diagnostics),
                "previous report",
                "{diagnostics}"
            );
            assert_eq!(
                expect_fixture_ok(
                    std::fs::read_to_string(vendor.join("vendor_rewards.ko.json")),
                    &diagnostics
                ),
                "previous rewards",
                "{diagnostics}"
            );
            assert_eq!(
                expect_fixture_ok(
                    std::fs::read_to_string(vendor.join("LICENSE-vendor-data")),
                    &diagnostics
                ),
                "previous license",
                "{diagnostics}"
            );
            assert_eq!(
                expect_fixture_ok(std::fs::read_dir(vendor.parent().unwrap()), &diagnostics)
                    .count(),
                3,
                "{diagnostics}"
            );
            assert_eq!(
                expect_fixture_ok(std::fs::read_dir(report.parent().unwrap()), &diagnostics)
                    .count(),
                1,
                "{diagnostics}"
            );
        }

        #[test]
        fn p05_match_rate_below_threshold_preserves_existing_vendor_and_report() {
            let temp = Temp::new();
            let build = temp.0.join("build");
            let game = build.join("pack-staging/fixture/game");
            let vendor = build.join("pack-staging/fixture/vendor");
            let report_path = build.join("wiki/fixture/report.json");
            std::fs::create_dir_all(&game).unwrap();
            std::fs::create_dir_all(&vendor).unwrap();
            std::fs::create_dir_all(report_path.parent().unwrap()).unwrap();
            let (names, gems, rewards) = super::data();
            for (file, value) in [
                ("names.json", serde_json::to_vec(&names).unwrap()),
                ("gems.json", serde_json::to_vec(&gems).unwrap()),
                ("quest_rewards.json", serde_json::to_vec(&rewards).unwrap()),
            ] {
                std::fs::write(game.join(file), value).unwrap();
            }
            write_shop_table(&build);
            std::fs::create_dir_all(temp.0.join("tools/datapack")).unwrap();
            std::fs::write(temp.0.join("tools/datapack/exceptions.toml"), "").unwrap();
            std::fs::write(vendor.join("vendor_rewards.ko.json"), "previous rewards").unwrap();
            std::fs::write(vendor.join("LICENSE-vendor-data"), "previous license").unwrap();
            std::fs::write(&report_path, "previous report").unwrap();
            let cfg = crate::config::BuildConfig {
                game: exile_core::game::Game::Poe1,
                patch: "fixture".into(),
                tree_leagues: 0,
                tree_legacy_leagues: 0,
                exile_leveling_commit: "fixture".into(),
                client_strings: vec![],
            };
            let unmatched = include_str!("../tests/fixtures/cargo_page.json")
                .replace("\"row_id\": \"1\"", "\"row_id\": \"2\"")
                .replace(
                    "Metadata/Items/Gems/FixtureA",
                    "Metadata/Items/Gems/UnknownGem",
                );
            let (result, requests, extra, diagnostics) = with_server(
                vec![
                    (200, r#"{"cargoquery":[{"title":{"n":"2"}}]}"#.into()),
                    (
                        200,
                        include_str!("../tests/fixtures/cargo_page.json").into(),
                    ),
                    (200, unmatched),
                    (200, r#"{"cargoquery":[]}"#.into()),
                ],
                &Mutex::new(Vec::new()),
                |url| run_with(&build, &temp.0, &cfg, url, "fixture-time", &mut |_| {}),
            );
            let Err(error) = result else {
                panic!("expected P0-5 failure for 50% match rate; {diagnostics}");
            };
            let message = error.to_string();
            assert!(message.contains("matched_gems=1/2"), "{message}");
            assert!(message.contains("50.00%"), "{message}");
            assert_eq!(requests.len(), 4, "{diagnostics}");
            assert_eq!(extra, 0, "{diagnostics}");
            assert_eq!(
                std::fs::read_to_string(vendor.join("vendor_rewards.ko.json")).unwrap(),
                "previous rewards"
            );
            assert_eq!(
                std::fs::read_to_string(vendor.join("LICENSE-vendor-data")).unwrap(),
                "previous license"
            );
            assert_eq!(
                std::fs::read_to_string(&report_path).unwrap(),
                "previous report"
            );
        }
    }
    fn data() -> (Names, Gems, QuestRewards) {
        let mut names: Names = serde_json::from_value(serde_json::json!({
            "WorldAreas": {}, "Quest": {"q1":{"en":"Fixture quest","ko":"시험","act":1}, "q2":{"en":"Split quest","ko":"분할","act":1}},
            "NPCs": {"npc1":{"en":"Fixture vendor","ko":"상인"},"npc2":{"en":"Split fixture vendor","ko":"상인"}},
            "BaseItemTypes": {"Metadata/Items/Gems/FixtureA":{"en":"Fixture A","ko":"시험 A"},"Metadata/Items/Gems/FixtureB":{"en":"Fixture B","ko":"시험 B"}},
            "ItemClasses": {}, "Characters": {}, "Ascendancy": {}, "MonsterVarieties": {}, "ClientStrings": {}
        })).unwrap();
        for (code, name) in [
            ("Str", "Marauder"),
            ("Dex", "Ranger"),
            ("Int", "Witch"),
            ("StrDex", "Duelist"),
            ("StrInt", "Templar"),
            ("DexInt", "Shadow"),
            ("StrDexInt", "Scion"),
        ] {
            names.characters.insert(
                format!("Metadata/Characters/{code}/{code}").as_str().into(),
                exile_core::datapack::NameEntry {
                    en: name.into(),
                    ko: "시험".into(),
                },
            );
        }
        let gems = serde_json::from_value(serde_json::json!({
            "Metadata/Items/Gems/FixtureA":{"support":false,"vaal":false,"required_level":1},
            "Metadata/Items/Gems/FixtureB":{"support":true,"vaal":false,"required_level":1}
        }))
        .unwrap();
        let rewards = serde_json::from_value(serde_json::json!({"offers":{
            "offer1":{"quest":"q1","npcs":["npc1"],"choices":[]},
            "split-offer":{"quest":"q2","npcs":["npc2"],"choices":[]}
        }}))
        .unwrap();
        (names, gems, rewards)
    }
    fn row() -> CargoRow {
        parse_page(include_str!("../tests/fixtures/cargo_page.json"))
            .unwrap()
            .remove(0)
    }
    fn map(rows: &[CargoRow], exceptions: &Exceptions) -> WikiReport {
        let (names, gems, rewards) = data();
        map_rows(
            rows,
            &names,
            &gems,
            &rewards,
            &offline::shops(),
            exceptions,
            "2026-11-17T00:00:00Z",
        )
    }
    #[test]
    fn class_codes_map_to_character_ids() {
        for (code, name, want) in [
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
        ] {
            let mut r = row();
            r.class_ids = code.into();
            r.classes = name.into();
            let report = map(&[r], &Exceptions::default());
            assert_eq!(
                report.vendor.rewards[0].classes,
                Classes::List(vec![want.into()])
            );
        }
        let mut r = row();
        r.class_ids = "Int,Str,Int".into();
        r.classes = "Marauder,Witch".into();
        assert_eq!(
            map(&[r], &Exceptions::default()).vendor.rewards[0].classes,
            Classes::List(vec![
                "Metadata/Characters/Int/Int".into(),
                "Metadata/Characters/Str/Str".into()
            ])
        );
    }
    #[test]
    fn empty_class_ids_means_all() {
        let mut r = row();
        r.class_ids.clear();
        r.classes.clear();
        assert_eq!(
            map(&[r], &Exceptions::default()).vendor.rewards[0].classes,
            Classes::All
        );
    }

    #[test]
    fn observed_paired_null_classes_mean_all() {
        let rows = parse_page(include_str!("../tests/fixtures/cargo_null_classes.json")).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].wiki_page, "Clarity");
        assert!(rows[0].class_ids.is_empty());
        assert!(rows[0].classes.is_empty());
        let mut fixture = row();
        fixture.class_ids.clone_from(&rows[0].class_ids);
        fixture.classes.clone_from(&rows[0].classes);
        let report = map(&[fixture], &Exceptions::default());
        assert!(report.vendor.unresolved.is_empty());
        assert_eq!(report.vendor.rewards[0].classes, Classes::All);
    }

    #[test]
    fn one_sided_null_class_restrictions_remain_unresolved() {
        for field in ["class ids", "classes"] {
            let mut page: serde_json::Value =
                serde_json::from_str(include_str!("../tests/fixtures/cargo_page.json")).unwrap();
            page["cargoquery"][0]["title"]["class ids"] = "Int".into();
            page["cargoquery"][0]["title"]["classes"] = "Witch".into();
            page["cargoquery"][0]["title"][field] = serde_json::Value::Null;
            let rows = parse_page(&page.to_string()).unwrap();
            let report = map(&rows, &Exceptions::default());
            assert!(report.vendor.rewards.is_empty(), "{field}");
            assert_eq!(report.vendor.unresolved.len(), 1, "{field}");
            assert!(report.vendor.unresolved[0].reason.contains("class"));
        }
    }

    #[test]
    fn null_required_fields_are_unresolved_not_dropped() {
        for (field, reason) in [
            ("quest id", "missing required quest_id"),
            ("npc", "missing required npc"),
            ("act", "missing required act"),
        ] {
            let mut page: serde_json::Value =
                serde_json::from_str(include_str!("../tests/fixtures/cargo_page.json")).unwrap();
            page["cargoquery"][0]["title"][field] = serde_json::Value::Null;
            let rows = parse_page(&page.to_string()).unwrap();
            let report = map(&rows, &Exceptions::default());
            assert_eq!(report.rows, 1);
            assert!(report.vendor.rewards.is_empty(), "{field}");
            assert_eq!(report.vendor.unresolved.len(), 1, "{field}");
            assert!(
                report.vendor.unresolved[0].reason.contains(reason),
                "{field}"
            );
        }
    }

    #[test]
    fn null_metadata_uses_title_fallback() {
        let mut page: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/cargo_page.json")).unwrap();
        page["cargoquery"][0]["title"]["metadata id"] = serde_json::Value::Null;
        page["cargoquery"][0]["title"]["wiki_page"] = "Fixture B".into();
        let rows = parse_page(&page.to_string()).unwrap();
        let report = map(&rows, &Exceptions::default());
        assert!(report.vendor.unresolved.is_empty());
        assert_eq!(
            report.vendor.rewards[0].gem.as_str(),
            "Metadata/Items/Gems/FixtureB"
        );
    }
    #[test]
    fn class_name_mismatch_is_unresolved() {
        let mut r = row();
        r.classes = "Witch".into();
        let report = map(&[r], &Exceptions::default());
        assert!(report.vendor.rewards.is_empty());
        assert_eq!(report.vendor.unresolved.len(), 1);
        assert!(report.vendor.unresolved[0].reason.contains("class"));
    }
    #[test]
    fn metadata_id_wins_over_page_name() {
        let mut r = row();
        r.wiki_page = "Fixture B".into();
        assert_eq!(
            map(&[r.clone()], &Exceptions::default()).vendor.rewards[0]
                .gem
                .as_str(),
            "Metadata/Items/Gems/FixtureA"
        );
        r.metadata_id = Some("missing".into());
        assert!(map(&[r], &Exceptions::default()).vendor.rewards.is_empty());
    }
    #[test]
    fn missing_metadata_uses_title() {
        let mut r = row();
        r.metadata_id = None;
        r.wiki_page = "Fixture B".into();
        assert_eq!(
            map(&[r], &Exceptions::default()).vendor.rewards[0]
                .gem
                .as_str(),
            "Metadata/Items/Gems/FixtureB"
        );
    }
    fn npc_cases() -> (Names, Gems, QuestRewards) {
        let (mut names, gems, rewards) = data();
        names.npcs.clear();
        let raw: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/npc_shops.json")).unwrap();
        for npc in raw.as_array().unwrap() {
            names.npcs.insert(
                npc["Id"].as_str().unwrap().into(),
                exile_core::datapack::NameEntry {
                    en: npc["Name"].as_str().unwrap().into(),
                    ko: "시험".into(),
                },
            );
        }
        (names, gems, rewards)
    }

    #[test]
    fn npc_tie_uses_act_and_non_null_shop_set() {
        for (name, act, expected) in [
            ("Clarissa", 3, "Metadata/NPC/Act3/ClarissaTown"),
            ("Nessa", 1, "Metadata/NPC/Act1/Nessa"),
            ("Lilly Roth", 6, "Metadata/NPC/Act6/Lilly"),
            ("Lilly Roth", 10, "Metadata/NPC/Act10/Lilly"),
        ] {
            let (mut names, gems, rewards) = npc_cases();
            names.quests.get_mut(&"q1".into()).unwrap().act = act;
            let mut r = row();
            r.npc = Some(name.into());
            r.act = Some(act);
            let report = map_rows(
                &[r],
                &names,
                &gems,
                &rewards,
                &offline::shops(),
                &Exceptions::default(),
                "time",
            );
            assert!(report.vendor.unresolved.is_empty());
            assert_eq!(report.vendor.rewards[0].npc.as_str(), expected);
        }
    }

    #[test]
    fn npc_tie_zero_or_multiple_shops_stays_unresolved() {
        let (mut names, gems, rewards) = npc_cases();
        names.quests.get_mut(&"q1".into()).unwrap().act = 3;
        let mut r = row();
        r.npc = Some("Clarissa".into());
        r.act = Some(3);
        for (shops, expected) in [
            (
                std::collections::BTreeMap::new(),
                "no NPC matches act and ShopSet",
            ),
            (
                std::collections::BTreeMap::from([
                    ("Metadata/NPC/Act3/ClarissaTown".into(), 3),
                    ("Metadata/NPC/Act3/ClarissaSlums".into(), 3),
                ]),
                "ambiguous NPC after act and ShopSet",
            ),
        ] {
            let report = map_rows(
                &[r.clone()],
                &names,
                &gems,
                &rewards,
                &shops,
                &Exceptions::default(),
                "time",
            );
            assert!(report.vendor.rewards.is_empty());
            assert_eq!(report.vendor.unresolved.len(), 1);
            assert!(report.vendor.unresolved[0].reason.contains(expected));
        }
    }

    #[test]
    fn single_npc_and_explicit_alias_do_not_require_shop_filtering() {
        let (names, gems, rewards) = data();
        let report = map_rows(
            &[row()],
            &names,
            &gems,
            &rewards,
            &std::collections::BTreeMap::new(),
            &Exceptions::default(),
            "time",
        );
        assert_eq!(report.vendor.rewards[0].npc.as_str(), "npc1");
        let (mut names, gems, rewards) = npc_cases();
        names.quests.get_mut(&"q1".into()).unwrap().act = 3;
        let mut r = row();
        r.npc = Some("Clarissa".into());
        r.act = Some(3);
        let aliases: Exceptions = toml::from_str("[[npc_alias]]\nname='Clarissa'\nnpc='Metadata/NPC/Act3/ClarissaSlums'\nreason='fixture alias'\nchecked_on='2026-11-18'\n").unwrap();
        let report = map_rows(
            &[r],
            &names,
            &gems,
            &rewards,
            &offline::shops(),
            &aliases,
            "time",
        );
        assert_eq!(
            report.vendor.rewards[0].npc.as_str(),
            "Metadata/NPC/Act3/ClarissaSlums"
        );
    }
    #[test]
    fn quest_split_and_skip_rules_apply() {
        let ex: Exceptions = toml::from_str("[[quest_rule]]\nquest='q1'\ntarget_offer='split-offer'\nreason='fixture split'\nchecked_on='2026-11-17'\n").unwrap();
        let report = map(&[row()], &ex);
        assert_eq!(report.vendor.rewards[0].quest.as_str(), "q2");
        assert_eq!(report.vendor.rewards[0].npc.as_str(), "npc1");
        let skip: Exceptions = toml::from_str("[[quest_rule]]\nquest='q1'\nskip=true\nreason='fixture obsolete'\nchecked_on='2026-11-17'\n").unwrap();
        let report = map(&[row(), row()], &skip);
        assert!(report.vendor.rewards.is_empty());
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["skipped"][0]["rows"], 2);
        assert_eq!(json["skipped"][0]["reason"], "fixture obsolete");
    }
    #[test]
    fn normalized_cargo_keys_are_read() {
        let r = row();
        assert_eq!(r.quest_id.as_deref(), Some("q1"));
        assert_eq!(
            r.metadata_id.as_deref(),
            Some("Metadata/Items/Gems/FixtureA")
        );
        assert_eq!(
            r.class_ids,
            "Str, Dex, Int, StrDex, StrInt, DexInt, StrDexInt"
        );
        let text = include_str!("../tests/fixtures/cargo_page.json")
            .replace("quest id", "quest_id")
            .replace("metadata id", "metadata_id")
            .replace("class ids", "class_ids");
        assert_eq!(
            parse_page(&text).unwrap()[0].quest_id.as_deref(),
            Some("q1")
        );
    }
    #[test]
    fn html_200_is_not_cargo_success() {
        for text in [
            "<html>bot check</html>",
            r#"{"error":{"code":"badquery"}}"#,
            r#"{}"#,
            r#"{"cargoquery":[{"title":{"wiki_page":"missing fields"}}]}"#,
        ] {
            assert!(parse_page(text).is_err(), "{text}");
        }
        assert!(parse_page(r#"{"cargoquery":[]}"#).unwrap().is_empty());
    }
    #[test]
    fn p05_uses_server_count_and_unique_gems_not_reward_rows() {
        let mut report = map(&vec![row(); 1308], &Exceptions::default());
        report.server_count = Some(1308);
        assert_eq!(
            (report.rows, report.wiki_gems, report.matched_gems),
            (1308, 1, 1)
        );
        assert!(report.passes_p05());
        report.server_count = Some(1306);
        assert!(!report.passes_p05());
        report.server_count = Some(1308);
        report.duplicate_rows = 1;
        assert!(!report.passes_p05());
        let mut rows = vec![row(); 1308];
        rows[0].metadata_id = Some("unknown".into());
        let mut report = map(&rows, &Exceptions::default());
        report.server_count = Some(1308);
        assert_eq!((report.wiki_gems, report.matched_gems), (2, 1));
        assert!(!report.passes_p05());
        assert!(!map(&[], &Exceptions::default()).passes_p05());
        assert!(!map(&[row()], &Exceptions::default()).passes_p05());
    }

    #[test]
    fn unresolved_quest_or_npc_rows_do_not_count_toward_p05_matched_gems() {
        let mut bad = row();
        bad.npc = None;
        let mut report = map(&[bad], &Exceptions::default());
        report.server_count = Some(1);
        assert!(report.vendor.rewards.is_empty());
        assert_eq!(report.vendor.unresolved.len(), 1);
        assert_eq!(report.wiki_gems, 1);
        assert_eq!(report.matched_gems, 0);
        assert!(!report.passes_p05());

        let skip: Exceptions = toml::from_str(
            "[[quest_rule]]\nquest='q1'\nskip=true\nreason='fixture obsolete'\nchecked_on='2026-11-17'\n",
        )
        .unwrap();
        let mut skipped_report = map(&[row()], &skip);
        skipped_report.server_count = Some(1);
        assert!(skipped_report.vendor.rewards.is_empty());
        assert!(skipped_report.vendor.unresolved.is_empty());
        assert_eq!(skipped_report.wiki_gems, 1);
        assert_eq!(skipped_report.matched_gems, 1);
        assert!(skipped_report.passes_p05());
    }
}
