use datapack_build::exceptions::Exceptions;
use datapack_build::wiki::{CargoRow, WikiReport, map_rows, parse_page};
use datapack_build::{config, exceptions};
use exile_core::datapack::{Classes, Gems, Names, QuestRewards};

// Compile the module here so module-private HTTP/clock tests run under this focused target,
// without exposing a product transport interface merely for tests.
#[allow(dead_code)]
mod offline {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/wiki.rs"));

    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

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
    fn server(
        responses: Vec<(u16, String)>,
        events: Arc<Mutex<Vec<String>>>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>, Arc<AtomicU64>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = format!("http://{}/api.php", listener.local_addr().unwrap());
        let extra = Arc::new(AtomicU64::new(0));
        let seen = extra.clone();
        let handle = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut requests = Vec::new();
            let mut responses = responses.into_iter();
            let mut finished = None;
            loop {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        // Windows inherits the listener's nonblocking mode on accept.
                        stream.set_nonblocking(false).unwrap();
                        stream
                            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                            .unwrap();
                        let mut bytes = Vec::new();
                        let mut byte = [0];
                        while !bytes.ends_with(b"\r\n\r\n") {
                            stream.read_exact(&mut byte).unwrap();
                            bytes.push(byte[0]);
                        }
                        let request = String::from_utf8(bytes).unwrap();
                        events
                            .lock()
                            .unwrap()
                            .push(format!("request{}", requests.len()));
                        requests.push(request);
                        let (status, body) = responses.next().unwrap_or_else(|| {
                            seen.fetch_add(1, Ordering::Relaxed);
                            (500, "unexpected request".into())
                        });
                        write!(stream, "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                        if responses.len() == 0 {
                            finished = Some(std::time::Instant::now());
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        if finished
                            .is_some_and(|at| at.elapsed() > std::time::Duration::from_millis(200))
                        {
                            break;
                        }
                        assert!(
                            std::time::Instant::now() < deadline,
                            "local server timed out"
                        );
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            requests
        });
        (endpoint, handle, extra)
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
        let events = Arc::new(Mutex::new(Vec::new()));
        let (url, server, extra) = server(
            vec![
                (200, include_str!("fixtures/cargo_page.json").into()),
                (200, include_str!("fixtures/cargo_page.json").into()),
                (200, r#"{"cargoquery":[]}"#.into()),
            ],
            events.clone(),
        );
        let rows = fetch(&url, "fixture-agent", &mut |duration| {
            assert_eq!(duration, std::time::Duration::from_secs(1));
            events.lock().unwrap().push("wait1s".into());
        })
        .unwrap();
        assert_eq!(rows.len(), 2);
        let requests = server.join().unwrap();
        assert_eq!(
            *events.lock().unwrap(),
            ["request0", "wait1s", "request1", "wait1s", "request2"]
        );
        assert_eq!(extra.load(Ordering::Relaxed), 0);
        for (request, offset) in requests
            .iter()
            .zip(["offset=0", "offset=500", "offset=1000"])
        {
            assert!(request.contains(offset));
            assert!(request.contains("limit=500"));
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("user-agent: fixture-agent")
            );
            let decoded = request
                .replace("%2C", ",")
                .replace("%3D", "=")
                .replace("%2E", ".")
                .replace("%5F", "_");
            assert!(decoded.contains("tables=vendor_rewards,items"));
            assert!(decoded.contains("join_on=items._pageName=vendor_rewards._pageName"));
            assert!(decoded.contains(
                "order_by=vendor_rewards.act,vendor_rewards.quest_id,vendor_rewards._pageName"
            ));
            assert!(decoded.contains("vendor_rewards._pageName=wiki_page"));
        }
    }
    #[test]
    fn request_failure_is_not_retried() {
        for (status, body) in [
            (503, "unavailable"),
            (200, "<html>bot challenge</html>"),
            (200, r#"{"error":{"code":"blocked"}}"#),
        ] {
            let events = Arc::new(Mutex::new(Vec::new()));
            let (url, server, extra) = server(vec![(status, body.into())], events.clone());
            assert!(
                fetch(&url, "fixture-agent", &mut |_| panic!(
                    "must not wait after failure"
                ))
                .is_err()
            );
            assert_eq!(server.join().unwrap().len(), 1);
            assert_eq!(extra.load(Ordering::Relaxed), 0);
            assert_eq!(*events.lock().unwrap(), ["request0"]);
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
        std::fs::create_dir_all(temp.0.join("tools/datapack")).unwrap();
        std::fs::write(temp.0.join("tools/datapack/exceptions.toml"), "").unwrap();
        std::fs::write(vendor.join("vendor_rewards.ko.json"), "previous rewards").unwrap();
        std::fs::write(vendor.join("LICENSE-vendor-data"), "previous license").unwrap();
        let cfg = crate::config::BuildConfig {
            patch: "fixture".into(),
            tree_tags: vec![],
            exile_leveling_commit: "fixture".into(),
            client_strings: vec![],
        };
        let (url, server, extra) = server(
            vec![
                (200, include_str!("fixtures/cargo_page.json").into()),
                (500, "failure".into()),
            ],
            Arc::new(Mutex::new(Vec::new())),
        );
        assert!(run_with(&build, &temp.0, &cfg, &url, "fixture-time", &mut |_| {}).is_err());
        assert_eq!(server.join().unwrap().len(), 2);
        assert_eq!(extra.load(Ordering::Relaxed), 0);
        assert_eq!(
            std::fs::read_to_string(vendor.join("vendor_rewards.ko.json")).unwrap(),
            "previous rewards"
        );
        assert_eq!(
            std::fs::read_to_string(vendor.join("LICENSE-vendor-data")).unwrap(),
            "previous license"
        );
        assert!(!build.join("wiki/fixture/report.json").exists());

        // A later complete fetch replaces both vendor files together and emits provenance.
        let (url, server, extra) = self::server(
            vec![
                (200, include_str!("fixtures/cargo_page.json").into()),
                (200, r#"{"cargoquery":[]}"#.into()),
            ],
            Arc::new(Mutex::new(Vec::new())),
        );
        let report = run_with(&build, &temp.0, &cfg, &url, "fixture-time", &mut |_| {}).unwrap();
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2);
        for request in requests {
            assert!(
                request
                    .lines()
                    .any(|line| line.eq_ignore_ascii_case("User-Agent: Exile-GPUI/0.1.0"))
            );
        }
        assert_eq!(extra.load(Ordering::Relaxed), 0);
        assert_eq!(
            (report.rows, report.wiki_gems, report.matched_gems),
            (1, 1, 1)
        );
        let saved: exile_core::datapack::VendorRewards =
            serde_json::from_slice(&std::fs::read(vendor.join("vendor_rewards.ko.json")).unwrap())
                .unwrap();
        assert_eq!(saved.rewards.len(), 1);
        assert_eq!(saved.fetched_at, "fixture-time");
        assert_eq!(saved.license, "CC BY-NC-SA 3.0");
        assert_eq!(saved.source, "https://www.poewiki.net/w/api.php");
        assert!(saved.unresolved.is_empty());
        let notice = std::fs::read_to_string(vendor.join("LICENSE-vendor-data")).unwrap();
        for expected in [
            "CC BY-NC-SA 3.0",
            "https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode",
            "https://www.poewiki.net/wiki/Project:Copyrights",
            "fixture-time",
            "Transformation:",
        ] {
            assert!(notice.contains(expected), "{expected}");
        }
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(build.join("wiki/fixture/report.json")).unwrap())
                .unwrap();
        assert_eq!(report["rows"], 1);
        assert_eq!(
            report["vendor"]["rewards"][0]["gem"],
            "Metadata/Items/Gems/FixtureA"
        );
        assert_eq!(
            std::fs::read_dir(vendor.parent().unwrap()).unwrap().count(),
            2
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
            patch: "fixture".into(),
            tree_tags: vec![],
            exile_leveling_commit: "fixture".into(),
            client_strings: vec![],
        };
        let (url, server, extra) = server(
            vec![
                (200, include_str!("fixtures/cargo_page.json").into()),
                (200, r#"{"cargoquery":[]}"#.into()),
            ],
            Arc::new(Mutex::new(Vec::new())),
        );
        let result = run_with(
            &build,
            &temp.0,
            &cfg,
            &url,
            "2026-11-17T00:00:00Z",
            &mut |_| {},
        );
        drop(lock);
        assert!(result.is_err());
        assert_eq!(server.join().unwrap().len(), 2);
        assert_eq!(extra.load(Ordering::Relaxed), 0);
        assert_eq!(std::fs::read_to_string(&report).unwrap(), "previous report");
        assert_eq!(
            std::fs::read_to_string(vendor.join("vendor_rewards.ko.json")).unwrap(),
            "previous rewards"
        );
        assert_eq!(
            std::fs::read_to_string(vendor.join("LICENSE-vendor-data")).unwrap(),
            "previous license"
        );
        assert_eq!(
            std::fs::read_dir(vendor.parent().unwrap()).unwrap().count(),
            2
        );
        assert_eq!(
            std::fs::read_dir(report.parent().unwrap()).unwrap().count(),
            1
        );
    }
}
fn data() -> (Names, Gems, QuestRewards) {
    let mut names: Names = serde_json::from_value(serde_json::json!({
        "WorldAreas": {}, "Quest": {"q1":{"en":"Fixture quest","ko":"시험","act":1}, "q2":{"en":"Split quest","ko":"분할","act":1}},
        "NPCs": {"npc1":{"en":"Fixture vendor","ko":"상인"},"npc2":{"en":"Fixture vendor","ko":"상인"}},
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
    parse_page(include_str!("fixtures/cargo_page.json"))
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
    // One game-data row from the owner-approved 2026-11-17 Cargo page capture.
    let rows = parse_page(include_str!("fixtures/cargo_null_classes.json")).unwrap();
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
            serde_json::from_str(include_str!("fixtures/cargo_page.json")).unwrap();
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
            serde_json::from_str(include_str!("fixtures/cargo_page.json")).unwrap();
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
        serde_json::from_str(include_str!("fixtures/cargo_page.json")).unwrap();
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
#[test]
fn npc_tie_uses_quest_reward_npcs() {
    assert_eq!(
        map(&[row()], &Exceptions::default()).vendor.rewards[0]
            .npc
            .as_str(),
        "npc1"
    );
    let (names, gems, mut rewards) = data();
    rewards
        .offers
        .get_mut(&"offer1".into())
        .unwrap()
        .npcs
        .push("npc2".into());
    let report = map_rows(
        &[row()],
        &names,
        &gems,
        &rewards,
        &Exceptions::default(),
        "time",
    );
    assert!(report.vendor.rewards.is_empty());
    assert_eq!(report.vendor.unresolved.len(), 1);
}
#[test]
fn quest_split_and_skip_rules_apply() {
    let ex: Exceptions = toml::from_str("[[quest_rule]]\nquest='q1'\ntarget_offer='split-offer'\nreason='fixture split'\nchecked_on='2026-11-17'\n").unwrap();
    let report = map(&[row()], &ex);
    assert_eq!(report.vendor.rewards[0].quest.as_str(), "q2");
    assert_eq!(report.vendor.rewards[0].npc.as_str(), "npc2");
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
    let text = include_str!("fixtures/cargo_page.json")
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
fn p05_counts_unique_gems_not_reward_rows() {
    let report = map(&vec![row(); 1306], &Exceptions::default());
    assert_eq!(
        (report.rows, report.wiki_gems, report.matched_gems),
        (1306, 1, 1)
    );
    assert!(report.passes_p05());
    let mut rows = vec![row(); 1306];
    rows[0].metadata_id = Some("unknown".into());
    let report = map(&rows, &Exceptions::default());
    assert_eq!((report.wiki_gems, report.matched_gems), (2, 1));
    assert!(!report.passes_p05());
    assert!(!map(&[], &Exceptions::default()).passes_p05());
    assert!(!map(&[row()], &Exceptions::default()).passes_p05());
}
