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

fn line_of_step_key(text: &str, section: usize, page: usize, step: usize, key: &str) -> u32 {
    let (mut s, mut p, mut t) = (-1i64, -1i64, -1i64);
    for (i, line) in text.lines().enumerate() {
        if line.starts_with("[[section]]") {
            s += 1;
            p = -1;
            t = -1;
        } else if line.starts_with("[[section.page]]") {
            p += 1;
            t = -1;
        } else if line.starts_with("[[section.page.step]]") {
            t += 1;
        } else if (s, p, t) == (section as i64, page as i64, step as i64) && line.starts_with(key) {
            return i as u32 + 1;
        }
    }
    panic!("키 {key}를 찾지 못했습니다");
}

fn line_containing(text: &str, needle: &str) -> u32 {
    text.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1
}

fn step_count(section: &exile_core::guide::Section) -> usize {
    section.pages.iter().map(|page| page.steps.len()).sum()
}

#[test]
fn valid_file_parses() {
    let (g, text) = parse("valid/act-1.toml");
    assert_eq!(g.meta.act, 1);
    assert_eq!(g.meta.format_version, GUIDE_FORMAT);
    assert_eq!(g.sections.len(), text.matches("[[section]]").count());
    assert_eq!(
        g.sections.iter().map(|s| s.pages.len()).sum::<usize>(),
        text.matches("[[section.page]]").count()
    );
    assert_eq!(
        g.sections.iter().map(step_count).sum::<usize>(),
        text.matches("[[section.page.step]]").count()
    );
    assert_eq!(g.sections.len(), 2);
    assert_eq!(g.sections[0].pages.len(), 2);
    assert_eq!(g.sections[1].pages.len(), 7);
    assert!(g.sections.iter().map(step_count).sum::<usize>() >= 12);

    let loc = g.locations.get("section[0].page[0].area").unwrap();
    assert_eq!(loc.line, line_containing(&text, "area = \"1_1_1\""));
    let line = text.lines().nth(loc.line as usize - 1).unwrap();
    assert_eq!(&line[loc.column as usize - 1..][..7], "\"1_1_1\"");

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
        g.locations.get("section[1].page[0]").unwrap().line,
        line_containing(&text, "area = \"1_1_2\"") - 1
    );
    assert_eq!(
        g.locations.get("section[1].page[0].step[0]").unwrap().line,
        line_containing(&text, "a1-007") - 1
    );
    assert_eq!(
        g.locations
            .get("section[0].page[1].step[0].reward_offers")
            .unwrap()
            .line,
        line_containing(&text, "reward_offers")
    );
    assert_eq!(
        g.locations
            .get("section[0].page[1].step[0].quest")
            .unwrap()
            .line,
        line_containing(&text, "quest = \"a1q1\"")
    );
    assert_eq!(
        g.locations
            .get("section[0].page[1].step[2].when")
            .unwrap()
            .line,
        line_containing(&text, "league_start = false")
    );
    assert_eq!(
        g.locations
            .get("section[0].page[0].step[1].sub[1]")
            .unwrap()
            .line,
        line_containing(&text, "Skip the side cave")
    );
    assert_eq!(
        g.locations
            .get("section[0].page[0].step[1].sub")
            .unwrap()
            .line,
        line_of_step_key(&text, 0, 0, 1, "sub")
    );
    assert!(g.locations.get("section[9]").is_none());

    let first = &g.sections[0];
    assert_eq!(first.pages[0].area.as_str(), "1_1_1");
    assert_eq!(first.pages[1].area.as_str(), "1_1_town");
    assert_eq!(first.pages[0].steps[0].id.as_str(), "a1-001");
    assert_eq!(first.pages[1].steps[2].when.league_start, Some(false));
    let second = &g.sections[1];
    assert_eq!(second.pages[5].area.as_str(), "1_1_7_1");
    assert_eq!(
        second.pages[5].steps[1].when.bandit,
        Some(vec![Bandit::Oak])
    );
    assert_eq!(
        first.pages[1].steps[0].text,
        "Hand in {@quest}{quest} to {@town}{npc}."
    );
    assert_eq!(second.pages[6].steps[0].source.as_ref().unwrap().line, 12);

    let (g2, _) = parse("valid/act-2.toml");
    assert_eq!(g2.meta.act, 2);
    assert_eq!(g2.sections.len(), 1);
    assert_eq!(step_count(&g2.sections[0]), 4);
}

#[test]
fn refs_location() {
    let (g, text) = parse("valid/act-1.toml");
    let loc = g
        .locations
        .get("section[0].page[0].step[0].refs.boss")
        .unwrap();
    assert_eq!(loc.line, line_of_step_key(&text, 0, 0, 0, "refs"));
    assert!(
        g.locations
            .get("section[0].page[1].step[0].refs.npc")
            .is_some()
    );
    assert_eq!(
        g.sections[0].pages[0].steps[0]
            .refs
            .get("boss")
            .map(String::as_str),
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
fn array_meta_with_zero_act_reports_parse_error() {
    let diag = assert_single_parse_on("meta = [3, 0, \"3.30\"]\nsection = []", "meta");
    assert_eq!(diag.column, 8);
}

#[test]
fn table_meta_with_zero_act_keeps_the_act_location() {
    let text = "section = []\n[meta]\nformat_version = 3\nact = 0\ndatapack_min = '3.30'";
    let diag = assert_single_parse_on(text, "act = 0");
    assert_eq!(diag.column, 7);
    assert_eq!(diag.message, "막 번호는 1 이상이어야 합니다");
}

#[test]
fn array_meta_cannot_bypass_format_version() {
    for (version, message) in [(999, "보다 새롭습니다"), (2, "이전 가이드 형식")] {
        let text = format!("meta = [{version}, 1, \"3.30\"]\n[[section]]\nid = 's'");
        let diag = assert_single_parse_on(&text, "meta");
        assert_eq!(diag.column, 8);
        assert!(diag.message.contains(message), "{diag:?}");
    }
}

#[test]
fn meta_requires_a_table_with_an_integer_version() {
    for value in ["[3, 1, '3.30']", "['3', 1, '3.30']", "false", "'bad'", "3"] {
        let text = format!("\nmeta = {value}\n[[section]]\nid = 's'");
        let diag = assert_single_parse_on(&text, "meta");
        assert_eq!(diag.column, 8);
    }
    for value in ["'3'", "3.0", "true"] {
        let text = format!(
            "section = []\n[meta]\nformat_version = {value}\nact = 1\ndatapack_min = '3.30'"
        );
        assert_single_parse_on(&text, "format_version");
    }
}

#[test]
fn newer_format_refused() {
    let (path, text) = fixture("newer_format.toml");
    let diags = parse_file(&path, &text).unwrap_err();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::Parse);
    assert_eq!(diags[0].line, 2);
    assert_eq!(
        diags[0].message,
        format!("가이드 형식이 지원 형식 {GUIDE_FORMAT}보다 새롭습니다")
    );
}

#[test]
fn unsupported_format_diagnostic_omits_the_supplied_version() {
    let diag = assert_single_parse_on("[meta]\nformat_version = 987654321\n", "format_version");
    assert!(!diag.message.contains("987654321"));
    assert!(diag.message.contains(&format!("지원 형식 {GUIDE_FORMAT}")));
}

#[test]
fn old_format_is_refused_before_the_removed_icons_field_is_read() {
    for version in [-1, 0, 1, 2] {
        let text = format!(
            "[meta]\nformat_version = {version}\nact = 1\ndatapack_min = \"3.29\"\n\n[[section]]\nid = \"s\"\n\n[[section.step]]\nid = \"x\"\ntext = \"Go.\"\nicons = [\"town\"]\n"
        );
        let diag = assert_single_parse_on(&text, "format_version");
        assert!(diag.message.contains("이전 가이드 형식"));
        assert!(
            diag.message
                .contains(&format!("지원 형식은 {GUIDE_FORMAT}"))
        );
        assert!(!diag.message.contains(&version.to_string()));
        assert!(diag.message.contains("`guide reset` 뒤에 해당 막 번호"));
    }
}

#[test]
fn toml_syntax_error_is_parse_diagnostic() {
    let diags = parse_file(Path::new("x.toml"), "[meta\nformat_version = 3\n").unwrap_err();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::Parse);
    assert_eq!(diags[0].line, 1);
}

#[test]
fn toml_schema_diagnostic_omits_rejected_key_and_value() {
    let path = Path::new("act-1.toml");
    let text = "[meta]\nformat_version = 3\nact = 1\ndatapack_min = '3.29'\n\
                'private-key-xyz' = 'private-value-xyz'\n";
    let diagnostics = parse_file(path, text).unwrap_err();
    let [diagnostic] = diagnostics.as_slice() else {
        panic!("{diagnostics:?}");
    };
    assert_eq!(diagnostic.kind, DiagnosticKind::Parse);
    assert_eq!(diagnostic.file, path);
    assert_eq!(diagnostic.line, 5);
    assert!(!diagnostic.message.contains("private-key-xyz"));
    assert!(!diagnostic.message.contains("private-value-xyz"));
}

#[test]
fn conditions_matching() {
    let all = all_combinations();
    assert_eq!(all[0], Conditions::default());
    assert_eq!(all.iter().collect::<HashSet<_>>().len(), 32);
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
        ..When::default()
    };
    assert_eq!(all.iter().filter(|c| both.matches(c)).count(), 4);
}

const HEAD: &str = "[meta]\nformat_version = 3\nact = 1\ndatapack_min = \"3.29\"\n\n[[section]]\nid = \"s\"\n\n[[section.page]]\narea = \"1_1_1\"\n\n[[section.page.step]]\nid = \"x\"\n";

fn parse_err(text: &str) -> Vec<exile_core::Diagnostic> {
    parse_file(Path::new("inline.toml"), text).unwrap_err()
}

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
fn removed_step_area_and_page_unknown_keys_rejected() {
    let step_area = HEAD.to_owned() + "target_area = \"1_1_1\"\ntext = \"Go.\"\n";
    assert_single_parse_on(&step_area, "target_area");

    let page =
        HEAD.replace("area = \"1_1_1\"\n", "area = \"1_1_1\"\ncolour = 1\n") + "text = \"Go.\"\n";
    assert_single_parse_on(&page, "colour");

    let page_without_area = HEAD.replace("area = \"1_1_1\"\n", "") + "text = \"Go.\"\n";
    assert_eq!(parse_err(&page_without_area).len(), 1);
}

#[test]
fn unknown_keys_in_other_tables_rejected() {
    let meta = HEAD.replace("act = 1\n", "act = 1\ncolour = 1\n") + "text = \"Go.\"\n";
    assert_single_parse_on(&meta, "colour");

    let section = HEAD.replace("id = \"s\"\n", "id = \"s\"\ncolour = 1\n") + "text = \"Go.\"\n";
    assert_single_parse_on(&section, "colour");

    let source = format!(
        "{HEAD}text = \"Go.\"\n\n[section.page.step.source]\nrepo = \"r\"\ncommit = \"c\"\nfile = \"f\"\nline = 1\ncolour = 1\n"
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
fn current_format_rejects_step_icons_field() {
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
