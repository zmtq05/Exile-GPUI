mod cargo;
mod mapping;
#[cfg(test)]
mod test_fixtures;
#[cfg(test)]
mod tests;

pub use cargo::parse_page;
pub use mapping::map_rows;

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, ensure};
use exile_core::datapack::{Gems, Names, QuestRewards, VendorRewards};
use exile_core::http_identity::user_agent;
use exile_core::ids::QuestId;
use exile_core::state::store::utc_civil_secs;
use serde::{Deserialize, Serialize};

use crate::config::BuildConfig;
use crate::exceptions;
use crate::staging;

pub use cargo::Unavailable;
use cargo::{FETCH_LIMITS, fetch};
use mapping::load_npc_shops;

const LOG_TARGET: &str = module_path!();

const ENDPOINT: &str = "https://www.poewiki.net/w/api.php";
const LICENSE: &str = "CC BY-NC-SA 3.0";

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
    staging::require_complete_tables(&staging)?;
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
mod publication_tests {
    use std::sync::Mutex;

    use super::test_fixtures::{Temp, expect_fixture_ok, with_server, write_shop_table};
    use super::tests::data;
    use super::*;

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
    fn incomplete_fetch_keeps_previous_vendor() {
        let temp = Temp::new();
        let build = temp.0.join("build");
        let game = build.join("pack-staging/fixture/game");
        let vendor = build.join("pack-staging/fixture/vendor");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&vendor).unwrap();
        let (names, gems, rewards) = data();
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
                    include_str!("../../tests/fixtures/cargo_page.json").into(),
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
                    include_str!("../../tests/fixtures/cargo_page.json").into(),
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
            expect_fixture_ok(std::fs::read_dir(vendor.parent().unwrap()), &diagnostics).count(),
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
        let (names, gems, rewards) = data();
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
                    include_str!("../../tests/fixtures/cargo_page.json").into(),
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
        assert!(
            error.downcast_ref::<std::io::Error>().is_some(),
            "{diagnostics}"
        );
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
            expect_fixture_ok(std::fs::read_dir(vendor.parent().unwrap()), &diagnostics).count(),
            3,
            "{diagnostics}"
        );
        assert_eq!(
            expect_fixture_ok(std::fs::read_dir(report.parent().unwrap()), &diagnostics).count(),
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
        let (names, gems, rewards) = data();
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
        let unmatched = include_str!("../../tests/fixtures/cargo_page.json")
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
                    include_str!("../../tests/fixtures/cargo_page.json").into(),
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
