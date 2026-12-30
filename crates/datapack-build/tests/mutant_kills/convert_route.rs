use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use datapack_build::convert_route::{LineKind, RouteJson, RouteLine, convert_act};
use datapack_build::exceptions::Exceptions;
use exile_core::datapack::DataPack;
use exile_core::guide::{Step, parse_file};
use serde_json::{Value, json};

use super::{PATCH, config, mini_pack, staging, write_tables};

fn convert(
    parts: Vec<Value>,
    pack: &DataPack,
    exceptions: &Exceptions,
) -> anyhow::Result<(Step, Vec<String>)> {
    let route = RouteJson {
        act: 1,
        commit: "fixture".into(),
        lines: vec![RouteLine {
            line: 1,
            kind: LineKind::Step,
            cond: None,
            parts,
            area_after: "1_1_1".into(),
        }],
    };
    let (toml, warnings) = convert_act(
        &route,
        None,
        &pack.names,
        &pack.quest_rewards,
        &Default::default(),
        exceptions,
    )?;
    let guide = parse_file(Path::new("act-1.toml"), &toml).unwrap();
    Ok((guide.sections[0].pages[0].steps[0].clone(), warnings))
}

#[test]
fn three_destinations_keep_their_numbered_placeholders_and_targets() {
    let repo = routes_with_parts(&[
        json!({"type": "area", "areaId": "1_1_town"}),
        json!(" / "),
        json!({"type": "area", "areaId": "1_1_2"}),
        json!(" / "),
        json!({"type": "area", "areaId": "1_1_3"}),
    ]);
    publish_with_timeout(repo.path());

    let path = repo.path().join("tools/datapack/converted/act-1.toml");
    let guide = parse_file(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    let step = &guide.sections[0].pages[0].steps[0];
    assert_eq!(step.text, "{area} / {area2} / {area3}");
    assert_eq!(step.refs["area"], "area:1_1_town");
    assert_eq!(step.refs["area2"], "area:1_1_2");
    assert_eq!(step.refs["area3"], "area:1_1_3");
}

#[test]
fn monster_override_must_match_both_the_route_name_and_area() {
    use datapack_build::exceptions::MonsterName;

    let alias = |name: &str, area: &str, monster: &str| MonsterName {
        name: name.into(),
        area: area.into(),
        monster: monster.into(),
        reason: "Route shorthand".into(),
        checked_on: "2026-01-01".into(),
    };
    let exceptions = Exceptions {
        monster_name: vec![
            alias("Giant", "1_1_2", "Metadata/Monsters/Brute/BossBrute"),
            alias(
                "Witch",
                "1_1_1",
                "Metadata/Monsters/Cannibal/CannibalFemaleBossWitch",
            ),
            alias(
                "Giant",
                "1_1_1",
                "Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal",
            ),
        ],
        ..Exceptions::default()
    };
    let (step, warnings) = convert(
        vec![json!({"type": "kill", "value": "Giant"})],
        &mini_pack(),
        &exceptions,
    )
    .unwrap();

    assert!(warnings.is_empty());
    assert_eq!(
        step.refs["monster"],
        "monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal"
    );
}

fn quest(id: &str, offer: &str) -> Value {
    json!({"type": "quest", "questId": id, "rewardOffers": [offer]})
}

#[test]
fn one_step_can_combine_offers_from_the_same_quest_only() {
    let pack = mini_pack();
    let exceptions = Exceptions::default();
    let (step, _) = convert(
        vec![quest("a1q2", "a1q2b"), quest("a1q2", "a1q2")],
        &pack,
        &exceptions,
    )
    .unwrap();
    assert_eq!(step.quest.unwrap().as_str(), "a1q2");
    assert_eq!(step.reward_offers, ["a1q2".into(), "a1q2b".into()]);

    assert!(
        convert(
            vec![quest("a1q2", "a1q2b"), quest("a1q1", "a1q1")],
            &pack,
            &exceptions,
        )
        .is_err()
    );
}

#[test]
fn a_known_offer_from_another_quest_cannot_be_attached_to_the_step() {
    let result = convert(
        vec![quest("a1q1", "a1q2b")],
        &mini_pack(),
        &Exceptions::default(),
    );
    assert!(result.is_err(), "{result:?}");
}

#[test]
fn each_quest_fragment_must_resolve_even_when_the_offer_is_already_in_the_step() {
    let pack = mini_pack();
    let exceptions = Exceptions::default();
    let repeated = |second| {
        convert(
            vec![quest("a1q1", "a1q1"), quest("a1q1", second)],
            &pack,
            &exceptions,
        )
    };
    let (step, _) = repeated("a1q1").unwrap();
    assert_eq!(step.reward_offers, ["a1q1".into()]);
    assert!(repeated("missing").is_err());
}

fn routes() -> tempfile::TempDir {
    routes_with_parts(&[json!({"type": "kill", "value": "Unlisted Boss"})])
}

fn routes_with_parts(parts: &[Value]) -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let stage = staging(repo.path());
    write_tables(&stage, &mini_pack());
    fs::create_dir(stage.join("build-cache")).unwrap();
    fs::write(stage.join("build-cache/area_bosses.json"), "{}").unwrap();
    let routes = repo.path().join("build/routes");
    fs::create_dir_all(&routes).unwrap();
    for act in 1..=10 {
        let route = json!({
            "act": act, "commit": "",
            "lines": [{
                "kind": "step", "line": 1, "area_after": "1_1_1",
                "parts": parts
            }]
        });
        fs::write(routes.join(format!("act-{act}.json")), route.to_string()).unwrap();
    }
    repo
}

fn publish(root: &Path) -> anyhow::Result<()> {
    datapack_build::convert_route::run(&root.join("build"), root, &config(), &Exceptions::default())
}

fn converter(root: &Path) -> Command {
    let dir = root.join("tools/datapack");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("build.toml"),
        "tree_leagues = 0\nclient_strings = []\n",
    )
    .unwrap();
    fs::write(dir.join("exceptions.toml"), "").unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_datapack-build"));
    command
        .current_dir(root)
        .args(["--patch", PATCH, "convert-route"]);
    command
}

// 참조 번호가 멈춰도 변환기만 종료하고 나머지 테스트를 계속한다.
fn publish_with_timeout(root: &Path) {
    let mut child = converter(root).stdout(Stdio::null()).spawn().unwrap();
    let timeout = Duration::from_secs(10);
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "convert-route exited with {status}");
            return;
        }
        if start.elapsed() >= timeout {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("convert-route did not finish within {timeout:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn conversion_counts_all_warnings_and_preserves_unresolved_monster_names() {
    let repo = routes_with_parts(&[
        json!({"type": "kill", "value": "Unlisted Boss"}),
        json!({"type": "kill", "value": "Unknown Guard"}),
    ]);
    let result = converter(repo.path()).output().unwrap();
    let warnings = String::from_utf8(result.stderr).unwrap();
    let summary = String::from_utf8(result.stdout).unwrap();
    assert!(result.status.success(), "{warnings}");
    assert_eq!(warnings.matches("Unlisted Boss").count(), 10);
    assert_eq!(warnings.matches("Unknown Guard").count(), 10);
    assert!(
        summary
            .split(|c: char| !c.is_ascii_digit())
            .any(|n| n == "20"),
        "{summary}"
    );
    let output = repo.path().join("tools/datapack/converted/act-10.toml");
    let guide = parse_file(&output, &fs::read_to_string(&output).unwrap()).unwrap();
    let text = &guide.sections[0].pages[0].steps[0].text;
    assert!(text.contains("Unlisted Boss") && text.contains("Unknown Guard"));
}

#[cfg(target_os = "linux")]
#[test]
fn an_unreadable_previous_guide_directory_cannot_be_replaced() {
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::PermissionsExt;
    let repo = routes();
    let output = repo.path().join("tools/datapack/converted");
    fs::create_dir_all(&output).unwrap();
    fs::set_permissions(&output, fs::Permissions::from_mode(0o000)).unwrap();
    let result = fs::read_dir(&output).is_err().then(|| publish(repo.path()));
    fs::set_permissions(&output, fs::Permissions::from_mode(0o700)).unwrap();
    if let Some(result) = result {
        let error = result.unwrap_err();
        assert_eq!(
            error.downcast_ref::<Error>().map(Error::kind),
            Some(ErrorKind::PermissionDenied)
        );
        assert!(fs::read_dir(output).unwrap().next().is_none());
    }
}

#[test]
fn republishing_leaves_no_backup_or_partial_guide_beside_the_active_one() {
    let repo = routes();
    let parent = repo.path().join("tools/datapack");
    let entries = || {
        fs::read_dir(&parent)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    publish(repo.path()).unwrap();
    let original = entries();
    publish(repo.path()).unwrap();
    assert_eq!(entries(), original);

    let notes = parent.join("converted/notes.txt");
    fs::write(&notes, "keep").unwrap();
    assert!(publish(repo.path()).is_err());
    assert_eq!(fs::read(notes).unwrap(), b"keep");
    assert_eq!(entries(), original);
}
