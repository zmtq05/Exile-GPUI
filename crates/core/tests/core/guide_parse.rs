use std::collections::HashSet;
use std::path::{Path, PathBuf};

use exile_core::DiagnosticKind;
use exile_core::guide::conditions::{Bandit, Conditions, When, all_combinations};
use exile_core::guide::schema::GUIDE_FORMAT;
use exile_core::guide::{GuideFile, parse_file};

fn fixture(rel: &str) -> (PathBuf, String) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/guide")
        .join(rel);
    let text = std::fs::read_to_string(&path).unwrap();
    (path, text)
}

fn parse(rel: &str) -> (GuideFile, String) {
    let (path, text) = fixture(rel);
    (parse_file(&path, &text).unwrap(), text)
}

/// 1부터 세는 줄 번호. `[[section]]`/`[[section.step]]` 개수로 S, T번째 단계를 찾고
/// 그 안에서 `key`로 시작하는 첫 줄을 돌려준다.
fn line_of_step_key(text: &str, section: usize, step: usize, key: &str) -> u32 {
    let (mut s, mut t) = (-1i64, -1i64);
    for (i, line) in text.lines().enumerate() {
        if line.starts_with("[[section]]") {
            s += 1;
            t = -1;
        } else if line.starts_with("[[section.step]]") {
            t += 1;
        } else if s == section as i64 && t == step as i64 && line.starts_with(key) {
            return i as u32 + 1;
        }
    }
    panic!("키 {key}를 찾지 못했습니다");
}

fn line_containing(text: &str, needle: &str) -> u32 {
    text.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1
}

#[test]
fn valid_file_parses() {
    let (g, text) = parse("valid/act-1.toml");
    assert_eq!(g.meta.act, 1);
    assert_eq!(g.meta.format_version, GUIDE_FORMAT);
    assert_eq!(g.sections.len(), text.matches("[[section]]").count());
    assert_eq!(
        g.sections.iter().map(|s| s.steps.len()).sum::<usize>(),
        text.matches("[[section.step]]").count()
    );
    assert_eq!(g.sections.len(), 2);
    assert!(g.sections.iter().map(|s| s.steps.len()).sum::<usize>() >= 12);

    let loc = g.locations.get("section[0].step[1].target_area").unwrap();
    assert_eq!(loc.line, line_of_step_key(&text, 0, 1, "target_area"));
    let line = text.lines().nth(loc.line as usize - 1).unwrap();
    assert_eq!(&line[loc.column as usize - 1..][..7], "\"1_1_1\"");

    // 표 자체와 다른 경로
    assert_eq!(
        g.locations.get("meta.format_version").unwrap().line,
        line_containing(&text, "format_version")
    );
    assert_eq!(
        g.locations.get("section[1]").unwrap().line,
        line_containing(&text, "coast-to-prison") - 1
    );
    assert_eq!(
        g.locations.get("section[1].id").unwrap().line,
        line_containing(&text, "coast-to-prison")
    );
    assert_eq!(
        g.locations.get("section[1].step[0]").unwrap().line,
        line_containing(&text, "a1-007") - 1
    );
    assert_eq!(
        g.locations
            .get("section[0].step[2].reward_offers")
            .unwrap()
            .line,
        line_containing(&text, "reward_offers")
    );
    assert_eq!(
        g.locations.get("section[0].step[2].quest").unwrap().line,
        line_containing(&text, "quest = \"a1q1\"")
    );
    assert_eq!(
        g.locations.get("section[0].step[4].when").unwrap().line,
        line_containing(&text, "league_start = false")
    );
    assert_eq!(
        g.locations.get("section[0].step[1].sub[1]").unwrap().line,
        line_containing(&text, "Skip the side cave")
    );
    assert!(g.locations.get("section[9]").is_none());

    // 값
    let s = &g.sections[0].steps;
    assert_eq!(s[0].id.as_str(), "a1-001");
    assert!(g.sections[1].steps[1].passing);
    assert_eq!(s[4].when.league_start, Some(false));
    assert_eq!(g.sections[1].steps[6].when.bandit, Some(vec![Bandit::Oak]));
    assert_eq!(s[2].text, "Hand in {@quest}{quest} to {@town}{npc}.");
    assert_eq!(g.sections[1].steps[7].source.as_ref().unwrap().line, 12);

    let (g2, _) = parse("valid/act-2.toml");
    assert_eq!(g2.meta.act, 2);
    assert_eq!(g2.sections.len(), 1);
    assert_eq!(g2.sections[0].steps.len(), 4);
}

#[test]
fn refs_location() {
    let (g, text) = parse("valid/act-1.toml");
    let loc = g.locations.get("section[0].step[0].refs.boss").unwrap();
    assert_eq!(loc.line, line_of_step_key(&text, 0, 0, "refs"));
    assert!(g.locations.get("section[0].step[2].refs.npc").is_some());
    assert_eq!(
        g.sections[0].steps[0].refs.get("boss").map(String::as_str),
        Some("monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal")
    );
}

#[test]
fn unknown_field_reports_line() {
    let (path, text) = fixture("unknown_field.toml");
    let diags = parse_file(&path, &text).unwrap_err();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::Parse);
    assert_eq!(diags[0].line, line_containing(&text, "colour"));
}

#[test]
fn newer_format_refused() {
    let (path, text) = fixture("newer_format.toml");
    let diags = parse_file(&path, &text).unwrap_err();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::Parse);
    assert_eq!(diags[0].line, 2);
    assert!(diags[0].message.contains("지원하지 않는 가이드 형식 3"));
}

#[test]
fn old_format_is_refused_before_the_removed_icons_field_is_read() {
    for version in [-1, 0, 1] {
        let text = format!(
            "[meta]\nformat_version = {version}\nact = 1\ndatapack_min = \"3.29\"\n\n[[section]]\nid = \"s\"\n\n[[section.step]]\nid = \"x\"\ntext = \"Go.\"\nicons = [\"town\"]\n"
        );
        let diag = assert_single_parse_on(&text, "format_version");
        assert!(diag.message.contains(&format!("가이드 형식 {version}")));
        assert!(diag.message.contains("`guide reset`"));
    }
}

#[test]
fn toml_syntax_error_is_parse_diagnostic() {
    let diags = parse_file(Path::new("x.toml"), "[meta\nformat_version = 2\n").unwrap_err();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::Parse);
    assert_eq!(diags[0].line, 1);
}

#[test]
fn conditions_matching() {
    let all = all_combinations();
    assert_eq!(all[0], Conditions::default());
    assert_eq!(all.iter().collect::<HashSet<_>>().len(), 16);
    assert_eq!(
        all[..4]
            .iter()
            .map(|c| (c.league_start, c.library))
            .collect::<Vec<_>>(),
        vec![(true, false), (true, true), (false, false), (false, true)]
    );
    assert!(all[..4].iter().all(|c| c.bandit == Bandit::None));
    assert_eq!(all[4].bandit, Bandit::Alira);
    assert_eq!(all[8].bandit, Bandit::Kraityn);
    assert_eq!(all[12].bandit, Bandit::Oak);

    let any = When::default();
    assert!(all.iter().all(|c| any.matches(c)));

    let oak = When {
        bandit: Some(vec![Bandit::Oak]),
        ..When::default()
    };
    assert!(
        all.iter()
            .all(|c| oak.matches(c) == (c.bandit == Bandit::Oak))
    );

    let two = When {
        bandit: Some(vec![Bandit::Alira, Bandit::None]),
        ..When::default()
    };
    assert!(
        all.iter()
            .all(|c| two.matches(c) == matches!(c.bandit, Bandit::Alira | Bandit::None))
    );

    let late = When {
        league_start: Some(false),
        ..When::default()
    };
    assert!(all.iter().all(|c| late.matches(c) == !c.league_start));

    let lib = When {
        library: Some(true),
        ..When::default()
    };
    assert!(all.iter().all(|c| lib.matches(c) == c.library));

    let both = When {
        bandit: Some(vec![Bandit::Kraityn]),
        library: Some(true),
        league_start: None,
    };
    assert_eq!(all.iter().filter(|c| both.matches(c)).count(), 2);
}

const HEAD: &str = "[meta]\nformat_version = 2\nact = 1\ndatapack_min = \"3.29\"\n\n[[section]]\nid = \"s\"\n\n[[section.step]]\nid = \"x\"\n";

fn parse_err(text: &str) -> Vec<exile_core::Diagnostic> {
    parse_file(Path::new("inline.toml"), text).unwrap_err()
}

/// 진단이 하나이고 `Parse`이며, `needle`이 든 줄에 있는지 확인한다.
fn assert_single_parse_on(text: &str, needle: &str) -> exile_core::Diagnostic {
    let diags = parse_err(text);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].kind, DiagnosticKind::Parse);
    assert_eq!(diags[0].line, line_containing(text, needle), "{diags:?}");
    diags.into_iter().next().unwrap()
}

#[test]
fn unknown_when_key_rejected() {
    let text = format!("{HEAD}when = {{ colour = true }}\ntext = \"Go.\"\n");
    assert_single_parse_on(&text, "colour");
}

#[test]
fn unknown_keys_in_other_tables_rejected() {
    let meta = HEAD.replace("act = 1\n", "act = 1\ncolour = 1\n") + "text = \"Go.\"\n";
    assert_single_parse_on(&meta, "colour");

    let section = HEAD.replace("id = \"s\"\n", "id = \"s\"\ncolour = 1\n") + "text = \"Go.\"\n";
    assert_single_parse_on(&section, "colour");

    let source = format!(
        "{HEAD}text = \"Go.\"\n\n[section.step.source]\nrepo = \"r\"\ncommit = \"c\"\nfile = \"f\"\nline = 1\ncolour = 1\n"
    );
    assert_single_parse_on(&source, "colour");
}

#[test]
fn multiline_array_error_points_at_item() {
    let text = format!("{HEAD}text = \"Go.\"\nsub = [\n  \"Hint\",\n  false,\n]\n");
    let d = assert_single_parse_on(&text, "false");
    assert_eq!(d.column, 3);
}

#[test]
fn version_two_rejects_step_icons_field() {
    let text = format!("{HEAD}text = \"Go.\"\nicons = [\"town\"]\n");
    assert_single_parse_on(&text, "icons");
}

#[test]
fn error_column_counts_chars() {
    let text = format!("{HEAD}text = \"Go.\"\nsub = [\"한글한글\", 1]\n");
    let d = assert_single_parse_on(&text, "한글한글");
    let line = text.lines().nth(d.line as usize - 1).unwrap();
    let chars_before = line[..line.find(", 1").unwrap() + 2].chars().count() as u32;
    assert_eq!(d.column, chars_before + 1);
    assert!(
        line.len() > line.chars().count(),
        "바이트와 글자 수가 달라야 의미가 있다"
    );
}

#[test]
fn serialize_round_trip() {
    let (g, _) = parse("valid/act-1.toml");
    let out = toml::to_string(&g).unwrap();
    let back = parse_file(Path::new("round.toml"), &out).unwrap();
    assert_eq!(back.meta, g.meta);
    assert_eq!(back.sections, g.sections);
}
