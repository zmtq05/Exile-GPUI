use std::collections::BTreeMap;
use std::path::Path;

use datapack_build::convert_route::{RouteJson, convert_act, step_id_hash};
use datapack_build::exceptions::Exceptions;
use exile_core::datapack::{Names, QuestRewards};
use exile_core::guide::conditions::{Bandit, When};
use exile_core::guide::{GuideFile, parse_file};
use serde_json::{Value, json};

fn names() -> Names {
    serde_json::from_str(include_str!("../fixtures/names_act1.json")).unwrap()
}
fn rewards() -> QuestRewards {
    serde_json::from_value(json!({"offers":{"a1q1":{"quest":"a1q1","npcs":[],"choices":[]}}}))
        .unwrap()
}
fn route(parts: Value) -> RouteJson {
    serde_json::from_value(json!({"act":1,"commit":"test","lines":[{"line":2,"kind":"step","cond":null,"parts":parts,"area_after":"1_1_1"}]})).unwrap()
}
fn convert(r: &RouteJson) -> (String, Vec<String>) {
    convert_act(
        r,
        None,
        &names(),
        &rewards(),
        &BTreeMap::new(),
        &Exceptions::default(),
    )
    .unwrap()
}
fn parsed(r: &RouteJson) -> GuideFile {
    parse_file(Path::new("act-1.toml"), &convert(r).0).unwrap()
}

#[test]
fn id_hash_examples() {
    let refs = BTreeMap::from([(
        "monster".into(),
        "monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal".into(),
    )]);
    assert_eq!(
        step_id_hash("Kill {monster}", &[], &refs, &When::default()),
        "1b6700"
    );
    let refs = BTreeMap::from([("area".into(), "area:1_1_town".into())]);
    let when = When {
        bandit: Some(vec![Bandit::Alira, Bandit::None]),
        league_start: Some(true),
        ..When::default()
    };
    assert_eq!(
        step_id_hash("{area} ➞ Waypoint", &["Talk to {npc}".into()], &refs, &when),
        "487bbd"
    );
}
#[test]
fn hash_normalizes_unicode_and_edge_whitespace() {
    assert_eq!(
        step_id_hash(" é ", &[" é ".into()], &BTreeMap::new(), &When::default()),
        step_id_hash(
            "e\u{301}",
            &["e\u{301}".into()],
            &BTreeMap::new(),
            &When::default()
        )
    );
    assert_ne!(
        step_id_hash("a b", &[], &BTreeMap::new(), &When::default()),
        step_id_hash("a  b", &[], &BTreeMap::new(), &When::default())
    );
}
#[test]
fn matches_fixture() {
    let r = serde_json::from_str(include_str!("../fixtures/routes_act1.json")).unwrap();
    let expected = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/converted_act1.toml"),
    )
    .unwrap();
    assert_eq!(convert(&r), (expected, vec![]));
}
#[test]
fn identical_steps_get_suffix() {
    let mut r = route(json!(["Kill"]));
    r.lines.push(
        serde_json::from_value(
            json!({"line":3,"kind":"step","cond":null,"parts":["Kill"],"area_after":"1_1_1"}),
        )
        .unwrap(),
    );
    let g = parsed(&r);
    assert_eq!(
        g.sections[0].pages[0].steps[1].id.0,
        format!("{}.2", g.sections[0].pages[0].steps[0].id)
    );
}
#[test]
fn act_start_transition_belongs_to_previous_act_area() {
    let mut r = route(json!(["➞ ", {"type":"enter","areaId":"1_1_town"}]));
    r.lines[0].area_after = "1_1_town".into();
    let (out, _) = convert_act(
        &r,
        Some(&"1_1_1".into()),
        &names(),
        &rewards(),
        &BTreeMap::new(),
        &Exceptions::default(),
    )
    .unwrap();
    let g = parse_file(Path::new("act-1.toml"), &out).unwrap();
    let step = &g.sections[0].pages[0].steps[0];
    assert_eq!(g.sections[0].pages[0].area.as_str(), "1_1_1");
    assert!(step.id.0.starts_with("a1.1_1_1."));
}
#[test]
fn fragment_table() {
    let cases = [
        (
            json!({"type":"enter","areaId":"1_1_town"}),
            "{area}",
            Some(("area", "area:1_1_town")),
        ),
        (
            json!({"type":"area","areaId":"1_1_town"}),
            "{area}",
            Some(("area", "area:1_1_town")),
        ),
        (
            json!({"type":"waypoint_use","dstAreaId":"1_1_town"}),
            "{@waypoint}Waypoint ➞ {area}",
            Some(("area", "area:1_1_town")),
        ),
        (json!({"type":"waypoint"}), "{@waypoint}Waypoint", None),
        (json!({"type":"waypoint_get"}), "{@waypoint}Waypoint", None),
        (
            json!({"type":"logout","areaId":"1_1_town"}),
            "{@logout}Logout ➞ {area}",
            Some(("area", "area:1_1_town")),
        ),
        (json!({"type":"portal_set"}), "{@portal}Portal", None),
        (
            json!({"type":"portal_use","dstAreaId":"1_1_town"}),
            "{@portal}Portal ➞ {area}",
            Some(("area", "area:1_1_town")),
        ),
        (
            json!({"type":"kill","value":"Hillock"}),
            "{@kill}{monster}",
            Some((
                "monster",
                "monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal",
            )),
        ),
        (
            json!({"type":"kill","value":"Everything"}),
            "{@kill}Everything",
            None,
        ),
        (
            json!({"type":"quest","questId":"a1q1","rewardOffers":[]}),
            "{@quest}{quest}",
            Some(("quest", "quest:a1q1")),
        ),
        (json!({"type":"arena","value":"Arena"}), "Arena", None),
        (
            json!({"type":"quest_text","value":"Glyph"}),
            "{@quest_item}Glyph",
            None,
        ),
        (json!({"type":"generic","value":"Text"}), "Text", None),
        (json!({"type":"trial"}), "{@trial}Trial of Ascendancy", None),
        (
            json!({"type":"ascend","version":"Normal"}),
            "{@trial}Ascend (Normal)",
            None,
        ),
        (
            json!({"type":"crafting","crafting_recipes":["Movement Speed","Life"]}),
            "{@crafting}Crafting: Movement Speed, Life",
            None,
        ),
        (json!({"type":"dir","dirIndex":6}), "←", None),
    ];
    for (fragment, text, reference) in cases {
        let r = route(json!([fragment]));
        let (out, warnings) = convert(&r);
        let g = parse_file(Path::new("test.toml"), &out).unwrap();
        let step = &g.sections[0].pages[0].steps[0];
        assert_eq!(step.text, text, "{fragment}");
        assert_eq!(
            step.refs,
            reference
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect()
        );
        assert_eq!(
            warnings.len(),
            usize::from(fragment["value"] == "Everything")
        );
        if fragment["type"] == "quest" {
            assert_eq!(step.reward_offers[0].as_str(), "a1q1");
        }
    }
}

#[test]
fn inline_icons_stay_with_their_fragments() {
    let r = route(json!([
        "➞ ",
        {"type":"area","areaId":"1_1_town"},
        ", kill ",
        {"type":"kill","value":"Hillock"},
        ", complete ",
        {"type":"quest","questId":"a1q1"},
        ", then ",
        {"type":"waypoint_use","dstAreaId":"1_1_1"},
    ]));
    let guide = parsed(&r);
    let step = &guide.sections[0].pages[0].steps[0];
    assert_eq!(
        step.text,
        "{@area_move}➞ {area}, kill {@kill}{monster}, complete {@quest}{quest}, then {@waypoint}Waypoint ➞ {area2}"
    );
    let hash = step_id_hash(
        "➞ {area}, kill {monster}, complete {quest}, then Waypoint ➞ {area2}",
        &[],
        &step.refs,
        &step.when,
    );
    assert_eq!(step.id.as_str(), format!("a1.1_1_1.{hash}"));
}

#[test]
fn later_arrows_and_escaped_literals_are_not_area_moves() {
    let guide = parsed(&route(json!([
        "➞ {area}, then ➞ ",
        {"type":"enter","areaId":"1_1_town"},
    ])));
    assert_eq!(
        guide.sections[0].pages[0].steps[0].text,
        "➞ {{area}}, then ➞ {area}"
    );
}

#[test]
fn quest_text_adds_inline_icons_without_changing_step_id() {
    let route_with = |kind| {
        let mut r = route(json!([
            {"type":"waypoint_get"},
            ", take ",
            {"type":kind,"value":"{Medicine Chest}"},
            " and ",
            {"type":kind,"value":"Glyph"},
            " (literal {@quest_item})",
        ]));
        r.lines.push(
            serde_json::from_value(json!({
                "line":3,"kind":"sub","cond":null,
                "parts":["Bring ",{"type":kind,"value":"Allflame"}],
                "area_after":"1_1_1",
            }))
            .unwrap(),
        );
        r
    };
    let original = parsed(&route_with("generic"));
    let converted = parsed(&route_with("quest_text"));
    let original = &original.sections[0].pages[0].steps[0];
    let converted = &converted.sections[0].pages[0].steps[0];
    assert_eq!(converted.id, original.id);
    assert_eq!(
        converted.text,
        "{@waypoint}Waypoint, take {@quest_item}{{Medicine Chest}} and {@quest_item}Glyph (literal {{@quest_item}})"
    );
    assert_eq!(converted.sub, ["Bring {@quest_item}Allflame"]);
}

#[test]
fn unsupported_fragment_fails() {
    for fragment in [
        json!({"type":"copy"}),
        json!({"type":"reward_quest"}),
        json!({"type":"reward_vendor"}),
        json!({"type":"dir","dirIndex":8}),
    ] {
        assert!(
            convert_act(
                &route(json!([fragment])),
                None,
                &names(),
                &rewards(),
                &BTreeMap::new(),
                &Exceptions::default()
            )
            .is_err()
        );
    }
}
#[test]
fn condition_mapping() {
    for (symbol, expected) in [
        ("LEAGUE_START", json!({"league_start":false})),
        ("LIBRARY", json!({"library":false})),
        ("BANDIT_OAK", json!({"bandit":["none","alira","kraityn"]})),
    ] {
        let mut r = route(json!(["Text"]));
        r.lines[0].cond =
            Some(serde_json::from_value(json!({"symbol":symbol,"negate":true})).unwrap());
        assert_eq!(
            serde_json::to_value(&parsed(&r).sections[0].pages[0].steps[0].when).unwrap(),
            expected
        );
    }
    for (symbol, bandit) in [
        ("BANDIT_KILL", "none"),
        ("BANDIT_ALIRA", "alira"),
        ("BANDIT_KRAITYN", "kraityn"),
    ] {
        let mut r = route(json!(["Text"]));
        r.lines[0].cond =
            Some(serde_json::from_value(json!({"symbol":symbol,"negate":false})).unwrap());
        assert_eq!(
            serde_json::to_value(&parsed(&r).sections[0].pages[0].steps[0].when).unwrap(),
            json!({"bandit":[bandit]})
        );
    }
}
#[test]
fn converted_toml_parses() {
    let r = serde_json::from_str(include_str!("../fixtures/routes_act1.json")).unwrap();
    let g = parsed(&r);
    // 같은 지역이 이어지는 단계는 한 페이지로 묶인다. 지역이 바뀔 때마다 새 페이지다.
    let pages: Vec<(&str, usize)> = g.sections[0]
        .pages
        .iter()
        .map(|p| (p.area.as_str(), p.steps.len()))
        .collect();
    assert_eq!(
        pages,
        [
            ("1_1_1", 2),
            ("1_1_town", 2),
            ("1_1_2", 2),
            ("1_1_3", 2),
            ("1_1_4_1", 1),
            ("1_1_2", 1),
            ("1_1_2a", 1),
        ]
    );
    assert!(
        g.sections[0]
            .pages
            .iter()
            .flat_map(|p| &p.steps)
            .all(|s| s.source.is_none())
    );
    assert_eq!(
        g.sections[0].pages[6].steps[0].sub,
        [
            "Go ←",
            "If you find a ledge, turn around and go →",
            "Recommended Level: 4"
        ]
    );
}
#[test]
fn literals_comments_repeated_refs_and_sub_area() {
    let mut r = route(
        json!(["{x} ", {"type":"enter","areaId":"1_1_town"}, " / ", {"type":"area","areaId":"1_1_2"}, " # ignore"]),
    );
    r.lines.push(serde_json::from_value(json!({"line":3,"kind":"sub","cond":null,"parts":["Quote \" slash \\ newline\n"],"area_after":"1_1_2"})).unwrap());
    let g = parsed(&r);
    let s = &g.sections[0].pages[0].steps[0];
    assert_eq!(s.text, "{{x}} {area} / {area2}");
    assert_eq!(g.sections[0].pages[0].area.as_str(), "1_1_1");
    assert_eq!(s.refs["area2"], "area:1_1_2");
    assert_eq!(s.sub[0], "Quote \" slash \\ newline");
}
#[test]
fn unknown_offer_fails() {
    assert!(
        convert_act(
            &route(json!([{"type":"quest","questId":"a1q1","rewardOffers":["missing"]}])),
            None,
            &names(),
            &rewards(),
            &BTreeMap::new(),
            &Exceptions::default()
        )
        .is_err()
    );
}
#[test]
fn bosses_disambiguate_monsters() {
    let mut n = names();
    n.monsters.insert(
        "other".into(),
        n.monsters
            .values()
            .find(|v| v.en == "Hillock")
            .unwrap()
            .clone(),
    );
    let bosses = BTreeMap::from([(
        "1_1_1".into(),
        vec!["Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal".into()],
    )]);
    let (out, warnings) = convert_act(
        &route(json!([{"type":"kill","value":"Hillock"}])),
        None,
        &n,
        &rewards(),
        &bosses,
        &Exceptions::default(),
    )
    .unwrap();
    assert!(warnings.is_empty());
    assert!(out.contains("monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal"));
}
#[test]
fn non_gem_offers_are_dropped_with_warning() {
    let r = route(json!([{"type":"quest","questId":"a1q1","rewardOffers":["equipment","a1q1"]}]));
    let (out, warnings) = convert(&r);
    let g = parse_file(Path::new("test.toml"), &out).unwrap();
    assert_eq!(
        g.sections[0].pages[0].steps[0].reward_offers,
        vec!["a1q1".into()]
    );
    assert_eq!(
        warnings,
        ["act 1 line 2: offer equipment has no gem rewards, dropped"]
    );
    let r = route(json!([{"type":"quest","questId":"a1q7","rewardOffers":["a1q7"]}]));
    let (out, warnings) = convert(&r);
    assert!(!out.contains("reward_offers"));
    assert_eq!(
        warnings,
        ["act 1 line 2: offer a1q7 has no gem rewards, dropped"]
    );
}
#[test]
fn conditional_sub_is_promoted_after_parent_subs() {
    let mut r = route(json!(["Parent"]));
    for (line, cond, text, area) in [
        (
            3,
            json!({"symbol":"LEAGUE_START","negate":false}),
            "League hint",
            "1_1_town",
        ),
        (4, Value::Null, "Parent hint", "1_1_2"),
    ] {
        r.lines.push(
            serde_json::from_value(
                json!({"line":line,"kind":"sub","cond":cond,"parts":[text],"area_after":area}),
            )
            .unwrap(),
        );
    }
    let (out, warnings) = convert(&r);
    let g = parse_file(Path::new("test.toml"), &out).unwrap();
    let steps = &g.sections[0].pages[0].steps;
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].sub, ["Parent hint"]);
    assert_eq!(steps[1].text, "League hint");
    assert_eq!(g.sections[0].pages.len(), 1);
    assert_eq!(steps[1].when.league_start, Some(true));
    assert_ne!(steps[1].id, steps[0].id);
    assert_eq!(warnings, ["act 1 line 3: conditional sub promoted to step"]);
}

#[test]
fn generic_control_characters_round_trip() {
    let text = "Before\nmiddle\u{1}after";
    let g = parsed(&route(json!([{"type":"generic","value":text}])));
    assert_eq!(g.sections[0].pages[0].steps[0].text, text);
}

#[test]
fn consecutive_conditional_subs_share_promoted_step() {
    let mut r = route(json!(["Parent"]));
    for (line, symbol, text) in [
        (3, "LEAGUE_START", "First"),
        (4, "LEAGUE_START", "Second"),
        (5, "LIBRARY", "Other"),
        (6, "LEAGUE_START", "New run"),
    ] {
        r.lines.push(serde_json::from_value(json!({"line":line,"kind":"sub","cond":{"symbol":symbol,"negate":false},"parts":[text],"area_after":"1_1_town"})).unwrap());
    }
    let (out, warnings) = convert(&r);
    let g = parse_file(Path::new("test.toml"), &out).unwrap();
    let steps = &g.sections[0].pages[0].steps;
    assert_eq!(steps.len(), 4);
    assert_eq!(steps[1].text, "First");
    assert_eq!(steps[1].sub, ["Second"]);
    assert_eq!(steps[2].text, "Other");
    assert_eq!(steps[3].text, "New run");
    assert_eq!(g.sections[0].pages.len(), 1);
    assert_eq!(warnings.len(), 3);
}

#[test]
fn name_comments_replace_control_characters_except_tab() {
    let mut n = names();
    let name = n.areas.get_mut(&"1_1_1".into()).unwrap();
    name.ko = "a\u{0}\u{1}\u{7f}\u{85}\r\n\tb".into();
    let (out, _) = convert_act(
        &route(json!(["Text"])),
        None,
        &n,
        &rewards(),
        &BTreeMap::new(),
        &Exceptions::default(),
    )
    .unwrap();
    assert!(out.contains("# a      \tb / The Twilight Strand"));
    parse_file(Path::new("test.toml"), &out).unwrap();
}

#[test]
fn all_real_converted_guides_parse() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/datapack/converted");
    if !dir.exists() {
        eprintln!(
            "SKIP: real converted guides folder is missing: {}",
            dir.display()
        );
        return;
    }
    for act in 1..=10 {
        let path = dir.join(format!("act-{act}.toml"));
        let text = std::fs::read_to_string(&path).unwrap();
        let guide = parse_file(&path, &text).unwrap();
        assert_eq!(guide.meta.act, act);
        assert!(!guide.sections[0].pages[0].steps.is_empty());
    }
}

#[test]
fn cli_rejects_route_commit_mismatch_without_writing_guides() {
    let root = std::env::temp_dir().join(format!("exile-convert-commit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let build = root.join("build");
    let staging = build.join("pack-staging/3.29.3.4");
    std::fs::create_dir_all(staging.join("game")).unwrap();
    std::fs::create_dir_all(staging.join("build-cache")).unwrap();
    std::fs::create_dir_all(build.join("routes")).unwrap();
    std::fs::create_dir_all(root.join("tools/datapack")).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/datapack/build.toml"),
        root.join("tools/datapack/build.toml"),
    )
    .unwrap();
    std::fs::write(root.join("tools/datapack/exceptions.toml"), "").unwrap();
    std::fs::write(
        staging.join("game/names.json"),
        include_str!("../fixtures/names_act1.json"),
    )
    .unwrap();
    std::fs::write(
        staging.join("game/quest_rewards.json"),
        serde_json::to_vec(&rewards()).unwrap(),
    )
    .unwrap();
    std::fs::write(staging.join("build-cache/area_bosses.json"), "{}").unwrap();
    let mut r: Value = serde_json::from_str(include_str!("../fixtures/routes_act1.json")).unwrap();
    r["commit"] = json!("wrong-commit");
    std::fs::write(
        build.join("routes/act-1.json"),
        serde_json::to_vec(&r).unwrap(),
    )
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .args(["--build-dir"])
        .arg(&build)
        .args(["--repo"])
        .arg(&root)
        .args(["--patch", "3.29.3.4", "convert-route"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("wrong-commit")
            && stderr.contains("b7b2dd0ed62ae25cf55c74085fa64a1f4d7cf4ba"),
        "{stderr}"
    );
    assert!(!root.join("tools/datapack/converted").exists());
    std::fs::remove_dir_all(root).unwrap();
}
