use std::path::{Path, PathBuf};

use exile_core::acquire::{AcquireLine, BuildPlan, Source};
use exile_core::datapack::DataPack;
use exile_core::game::Game;
use exile_core::guide::check::{build_page_warnings, check, check_with_build};
use exile_core::guide::view::{Guide, guide_files_in, read_guide_files};
use exile_core::{Diagnostic, DiagnosticKind};

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn pack() -> DataPack {
    DataPack::load(&manifest().join("tests/fixtures/datapack-mini"), Game::Poe1).unwrap()
}

fn guide_of(paths: &[PathBuf]) -> Guide {
    read_guide_files(paths).unwrap()
}

fn fixture(rel: &str) -> (PathBuf, String) {
    let path = manifest().join("tests/fixtures/guide").join(rel);
    let text = std::fs::read_to_string(&path).unwrap();
    (path, text)
}

fn line_containing(text: &str, needle: &str) -> u32 {
    text.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1
}

fn check_one(rel: &str) -> (Vec<Diagnostic>, String) {
    let (path, text) = fixture(rel);
    (check(&guide_of(&[path]), &pack()), text)
}

#[test]
fn valid_guide_has_no_diagnostics() {
    let files = guide_files_in(&manifest().join("tests/fixtures/guide/valid"));
    assert_eq!(files.len(), 2);
    assert_eq!(check(&guide_of(&files), &pack()), Vec::new());
}

#[test]
fn bad_inline_icon_reports_its_text_line() {
    let (path, text) = fixture("bad_icon.toml");
    let diags = check(&guide_of(std::slice::from_ref(&path)), &pack());
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::Parse);
    assert_eq!(diags[0].line, line_containing(&text, "{@teleport}"));
    assert_eq!(diags[0].file, path);
    assert!(diags[0].message.contains("알 수 없는 아이콘 이름"));
}

#[test]
fn empty_section() {
    let (d, text) = check_one("empty_section.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::EmptySection);
    assert_eq!(d[0].line, line_containing(&text, "id = \"empty-section\""));
}

#[test]
fn unknown_id_with_suggestion() {
    let (d, text) = check_one("unknown_id.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::UnknownId);
    assert_eq!(d[0].line, line_containing(&text, "area = \"1_1_31\""));
    assert!(d[0].suggestions.contains(&"1_1_3".to_owned()));
}

#[test]
fn empty_step_id_cannot_be_saved_as_an_absent_progress_marker() {
    let (_, text) = fixture("valid/act-1.toml");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("act-1.toml");
    let needle = "id = \"a1-003\"";
    std::fs::write(&path, text.replace(needle, "id = \"\"")).unwrap();
    let errors = check(&guide_of(&[path]), &pack());
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].line, line_containing(&text, needle));
    assert_eq!(errors[0].kind, DiagnosticKind::Parse);
}

#[test]
fn duplicate_id_across_files() {
    use exile_core::guide::parse_file;

    let pack = pack();
    let (copy1, text1) = fixture("duplicate_id/act-1.toml");
    let (copy2, text2) = fixture("duplicate_id/act-2.toml");
    let pack1 = pack.dir.join("guide/act-1.toml");
    let pack2 = pack.dir.join("guide/act-2.toml");
    let line1 = line_containing(&text1, "id = \"a1-007\"");
    let line2 = line_containing(&text2, "id = \"a1-007\"");
    let at1 = format!("act-1.toml:{line1}");
    let at2 = format!("act-2.toml:{line2}");
    for (one, two, file, line, other) in [
        (&copy1, &copy2, &copy2, line2, &at1),
        (&pack1, &pack2, &pack2, line2, &at1),
        (&pack1, &copy2, &copy2, line2, &at1),
        (&copy1, &pack2, &copy1, line1, &at2),
    ] {
        let guide = Guide::new(vec![
            parse_file(one, &text1).unwrap(),
            parse_file(two, &text2).unwrap(),
        ]);
        let d = check(&guide, &pack);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].kind, DiagnosticKind::DuplicateId);
        assert_eq!(&d[0].file, file);
        assert_eq!(d[0].line, line);
        assert!(d[0].message.contains(other), "{}", d[0].message);
    }
}

#[test]
fn duplicate_act_number() {
    let (path, _) = fixture("valid/act-1.toml");
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("dup-act.toml");
    std::fs::copy(&path, &copy).unwrap();
    let d = check(&guide_of(&[path, copy.clone()]), &pack());
    assert!(
        d.iter()
            .any(|d| d.kind == DiagnosticKind::DuplicateId && d.file == copy && d.line == 3)
    );
}

#[test]
fn missing_placeholder() {
    let (d, text) = check_one("missing_placeholder.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::MissingPlaceholder);
    assert_eq!(d[0].line, line_containing(&text, "{place}"));
    assert!(d[0].message.contains("refs"));
}

#[test]
fn kind_mismatch() {
    let (d, text) = check_one("kind_mismatch.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::KindMismatch);
    assert_eq!(d[0].line, line_containing(&text, "item:x"));
}

#[test]
fn datapack_too_old() {
    let (d, text) = check_one("datapack_too_old.toml");
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::Parse);
    assert_eq!(d[0].line, line_containing(&text, "datapack_min"));
    assert!(d[0].message.contains("3.30") && d[0].message.contains("3.29"));
}

fn doc(min: &str, step_body: &str) -> String {
    format!(
        "[meta]\nformat_version = 3\nact = 1\ndatapack_min = \"{min}\"\n\n[[section]]\nid = \"s\"\n\n[[section.page]]\narea = \"1_1_1\"\n\n[[section.page.step]]\nid = \"x\"\n{step_body}\n"
    )
}

fn inline(text: &str) -> Guide {
    let file = exile_core::guide::parse_file(Path::new("mem/act-1.toml"), text).unwrap();
    Guide::new(vec![file])
}

fn check_inline(text: &str) -> Vec<Diagnostic> {
    check(&inline(text), &pack())
}

const OK_BODY: &str = "text = \"t\"";

#[test]
fn duplicate_reward_offer_within_step() {
    use exile_core::guide::sources::{SourceDirs, load_guide};
    let offers = r#"reward_offers = ["a1q4b", "a1q4b"]"#;
    let text = doc("3.29", &format!("{OK_BODY}\n{offers}"));
    let errors = check_inline(&text);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].kind, DiagnosticKind::DuplicateRewardOffer);
    assert_eq!(
        errors[0].column,
        offers.rfind("\"a1q4b\"").unwrap() as u32 + 1
    );
    assert!(check_inline(&text.replacen("a1q4b", "a1q4", 1)).is_empty());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("act-1.toml"), text).unwrap();
    let dirs = SourceDirs {
        guide_dir: Some(dir.path()),
        user_dir: dir.path(),
        pack_dir: dir.path(),
    };
    let (guide, warnings) = load_guide(&dirs, &pack()).unwrap();
    assert_eq!(guide.files.len(), 1);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].severity, exile_core::Severity::Warning);
}

#[test]
fn poe2_checks_league_start_and_optionals_combinations() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    let text = doc(
        "3.29",
        &format!("{OK_BODY}\nwhen = {{ league_start = true }}"),
    );
    let diagnostics = check(&inline(&text), &pack);
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    for diagnostic in diagnostics {
        assert_eq!(diagnostic.kind, DiagnosticKind::EmptySection);
        assert!(diagnostic.message.ends_with(": league_start=false"));
    }

    let text = format!(
        "{text}\n[[section.page.step]]\nid = \"later\"\n{OK_BODY}\nwhen = {{ league_start = false }}"
    );
    assert_eq!(check(&inline(&text), &pack), Vec::new());

    let text = doc(
        "3.29",
        &format!("{OK_BODY}\nwhen = {{ league_start = true, optionals = false }}"),
    );
    let text = format!(
        "{text}\n[[section.page.step]]\nid = \"later\"\n{OK_BODY}\nwhen = {{ league_start = false }}"
    );
    let diagnostics = check(&inline(&text), &pack);
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    for diagnostic in diagnostics {
        assert_eq!(diagnostic.kind, DiagnosticKind::EmptySection);
        assert!(
            diagnostic
                .message
                .ends_with(": league_start=true, optionals=true")
        );
    }

    let text = format!(
        "{text}\n[[section.page.step]]\nid = \"optional\"\n{OK_BODY}\nwhen = {{ optionals = true }}"
    );
    assert_eq!(check(&inline(&text), &pack), Vec::new());
}

#[test]
fn poe2_rejects_bandit_and_library_predicates() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    let text = doc(
        "3.29",
        &format!("{OK_BODY}\nwhen = {{ bandit = [\"none\"], library = false }}"),
    );
    let diagnostics = check(&inline(&text), &pack);
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    for condition in ["bandit", "library"] {
        assert!(
            diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::Parse && d.message.contains(condition))
        );
    }
}

#[test]
fn when_diagnostics_point_at_their_condition() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    let text = doc(
        "3.29",
        &format!("{OK_BODY}\nwhen = {{ bandit = [\"none\"], library = false }}"),
    );
    let line = line_containing(&text, "when =");
    let when = text.lines().nth(line as usize - 1).unwrap();
    let diagnostics = check(&inline(&text), &pack);
    for (condition, value) in [("bandit", "[\"none\"]"), ("library", "false")] {
        let diagnostic = diagnostics
            .iter()
            .find(|d| d.message.contains(condition))
            .unwrap();
        assert_eq!(
            (diagnostic.line, diagnostic.column),
            (line, when.find(value).unwrap() as u32 + 1),
            "{condition}"
        );
    }
}

#[test]
fn inline_baseline_is_clean() {
    assert_eq!(check_inline(&doc("3.29", OK_BODY)), Vec::new());
}

#[test]
fn inline_icons_do_not_need_refs() {
    let text = doc(
        "3.29",
        "text = \"{@quest_item} 물품 획득\"\nsub = [\"{@dir_3} 이동\"]",
    );
    assert_eq!(check_inline(&text), Vec::new());
}

#[test]
fn picture_hint_requires_both_a_picture_and_an_emphasis() {
    let mut pack = pack();
    let dir = tempfile::tempdir().unwrap();
    pack.dir = dir.path().to_path_buf();
    std::fs::create_dir(dir.path().join("hints")).unwrap();
    std::fs::write(dir.path().join("hints/road+sign.jpg"), []).unwrap();

    for (body, expected) in [
        ("sub = [\"{@hint:표지판}\"]\nhint = \"road+sign\"", None),
        (
            "hint = \"road+sign\"",
            Some((DiagnosticKind::MissingPlaceholder, "hint =")),
        ),
        (
            "sub = [\"{@hint:표지판}\"]",
            Some((DiagnosticKind::MissingPlaceholder, "sub =")),
        ),
        (
            "sub = [\"{@hint:표지판}\"]\nhint = \"missing\"",
            Some((DiagnosticKind::UnknownId, "hint =")),
        ),
        (
            "sub = [\"{@hint:표지판}\"]\nhint = \"../hidden\"",
            Some((DiagnosticKind::Parse, "hint =")),
        ),
    ] {
        let text = doc("3.29", &format!("{OK_BODY}\n{body}"));
        let diagnostics = check(&inline(&text), &pack);
        if let Some((kind, field)) = expected {
            let [d] = diagnostics.as_slice() else {
                panic!("{diagnostics:?}");
            };
            assert_eq!(d.kind, kind);
            assert_eq!(d.line, line_containing(&text, field));
        } else {
            assert!(diagnostics.is_empty(), "{diagnostics:?}");
        }
    }
}

#[test]
fn rejected_guide_values_keep_source_locations_without_echoing_private_paths() {
    let private = r"C:\Users\synthetic-private-user\secret.png";
    let hint = format!("text = '{{@hint:그림}}'\nhint = '{private}'");
    for (body, field, kind) in [
        (hint, "hint =", DiagnosticKind::Parse),
        (
            format!("{OK_BODY}\nrefs = {{ a = '{private}' }}"),
            "refs =",
            DiagnosticKind::KindMismatch,
        ),
        (
            format!("text = '{{@{private}}}'"),
            "text =",
            DiagnosticKind::Parse,
        ),
        (
            format!("{OK_BODY}\nreward_offers = ['{private}']"),
            "reward_offers =",
            DiagnosticKind::UnknownId,
        ),
    ] {
        let text = doc("3.29", &body);
        let diagnostics = check_inline(&text);
        let [diagnostic] = diagnostics.as_slice() else {
            panic!("{diagnostics:?}");
        };
        assert_eq!(diagnostic.kind, kind);
        assert!(diagnostic.file.ends_with("act-1.toml"));
        assert_eq!(diagnostic.line, line_containing(&text, field));
        assert!(!diagnostic.message.contains("synthetic-private-user"));
        assert!(!diagnostic.message.contains("secret.png"));
        if field == "hint =" {
            assert!(diagnostic.message.contains("hint"));
            assert!(!diagnostic.message.contains(private));
        }
    }
}

#[test]
fn page_length_counts_only_lines_visible_together() {
    let text = doc(
        "3.29",
        &format!(
            r#"{OK_BODY}
sub = ["a", "b", "c"]

[[section.page.step]]
id = "library"
text = "도서관을 들를 때만"
sub = ["d", "e", "f"]
when = {{ library = true }}

[[section.page.step]]
id = "extra"
{OK_BODY}
when = {{ bandit = ["oak"], league_start = false }}
"#
        ),
    );

    let diagnostics = check_inline(&text);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let warning = &diagnostics[0];
    assert_eq!(warning.kind, DiagnosticKind::PageTooLong);
    assert_eq!(warning.line, line_containing(&text, "id = \"x\""));
    for detail in [
        "1막 가이드 페이지",
        "bandit=Oak",
        "league_start=false",
        "library=true",
        "9줄",
    ] {
        assert!(warning.message.contains(detail), "{warning:?}");
    }
}

#[test]
fn page_length_checks_same_area_pages_merged_across_a_hidden_page() {
    let eight_lines = format!("{OK_BODY}\nsub = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\"]");
    let unconditional = format!(
        r#"{}
[[section.page]]
area = "1_1_town"

[[section.page.step]]
id = "separator"
{OK_BODY}

[[section.page]]
area = "1_1_1"

[[section.page.step]]
id = "last"
{eight_lines}
"#,
        doc("3.29", &eight_lines)
    );
    let conditional = unconditional.replace(
        &format!("id = \"separator\"\n{OK_BODY}"),
        &format!("id = \"separator\"\n{OK_BODY}\nwhen = {{ library = true }}"),
    );
    let diagnostics = check_inline(&conditional);
    let [warning] = diagnostics.as_slice() else {
        panic!("{diagnostics:?}");
    };
    assert_eq!(warning.kind, DiagnosticKind::PageTooLong);
    assert_eq!(warning.line, line_containing(&conditional, "id = \"x\""));
    assert!(warning.message.contains("16줄"), "{warning:?}");
    assert!(warning.message.contains("library=false"), "{warning:?}");
    assert!(check_inline(&unconditional).is_empty());
}

#[test]
fn page_length_checks_same_area_pages_merged_when_the_build_hides_an_optional_reward() {
    let five_lines = format!("{OK_BODY}\nsub = [\"a\", \"b\", \"c\", \"d\"]");
    let text = format!(
        r#"{}
[[section.page]]
area = "1_1_town"

[[section.page.step]]
id = "reward"
{OK_BODY}
reward_offers = ["a1q1"]
optional = true

[[section.page]]
area = "1_1_1"

[[section.page.step]]
id = "last"
{five_lines}
"#,
        doc("3.29", &five_lines)
    );
    let guide = inline(&text);
    let pack = pack();
    assert!(check(&guide, &pack).is_empty());

    let mut build = BuildPlan::default();
    let diagnostics = check_with_build(&guide, &pack, &build);
    let [warning] = diagnostics.as_slice() else {
        panic!("{diagnostics:?}");
    };
    assert_eq!(warning.kind, DiagnosticKind::PageTooLong);
    assert_eq!(warning.line, line_containing(&text, "id = \"x\""));
    assert!(warning.message.contains("10줄"), "{warning:?}");
    assert_eq!(build_page_warnings(&guide, Game::Poe1, &build), diagnostics);

    build.lines_by_offer.insert(
        "a1q1".into(),
        vec![AcquireLine {
            gem: "Fireball".into(),
            source: Source::Quest,
            npc: "Metadata/NPC/Act1/Tarkleigh".into(),
        }],
    );
    assert!(check_with_build(&guide, &pack, &build).is_empty());
    assert!(build_page_warnings(&guide, Game::Poe1, &build).is_empty());
}

#[test]
fn build_warnings_follow_the_first_visible_step_even_if_the_page_stays() {
    let text = doc(
        "3.29",
        r#"text = "기본 안내"
when = { optionals = false }

[[section.page.step]]
id = "reward"
text = "젬 선택"
when = { optionals = true }
optional = true
reward_offers = ["a1q1"]

[[section.page.step]]
id = "after"
text = "이동"
sub = ["a", "b", "c", "d", "e", "f", "g", "h"]"#,
    );
    let mut guide = inline(&text);
    let build = BuildPlan::default();
    let warnings = build_page_warnings(&guide, Game::Poe1, &build);
    let [warning] = warnings.as_slice() else {
        panic!("{warnings:?}");
    };
    assert_eq!(warning.line, line_containing(&text, "id = \"after\""));
    assert!(warning.message.contains("9줄"));
    assert!(warning.message.contains("optionals=true"));
    assert!(check_with_build(&guide, &pack(), &build).contains(warning));

    // 항상 첫 단계가 보이면 선택 보상을 건너뛰어도 원래 경고 위치와 같다.
    guide.files[0].sections[0].pages[0].steps[0].when.optionals = None;
    assert!(build_page_warnings(&guide, Game::Poe1, &build).is_empty());
}

#[test]
fn build_warnings_match_full_check_order_and_deduplication_on_broken_copies() {
    let text = doc(
        "3.29",
        r#"text = "젬 선택"
optional = true
reward_offers = ["a1q1"]

[[section.page.step]]
id = "after"
text = "{@unknown}"
sub = ["a", "b", "c", "d", "e", "f", "g", "h"]"#,
    );
    let mut guide = inline(&text);
    let mut other = guide.files[0].clone();
    other.path = "mem/copy/act-1.toml".into();
    guide.files.insert(0, other.clone());
    guide.files.push(other);
    let build = BuildPlan::default();
    let expected: Vec<_> = check_with_build(&guide, &pack(), &build)
        .into_iter()
        .filter(|d| d.kind == DiagnosticKind::PageTooLong)
        .collect();
    assert_eq!(expected.len(), 2);
    assert_eq!(build_page_warnings(&guide, Game::Poe1, &build), expected);
}

#[test]
fn eight_lines_are_allowed() {
    let text = doc(
        "3.29",
        &format!(
            "{OK_BODY}\nsub = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\"]\nrecommended_level = 4"
        ),
    );
    assert_eq!(check_inline(&text), Vec::new());
}

#[test]
fn page_area_must_exist_in_the_pack() {
    let text = doc("3.29", OK_BODY).replace("area = \"1_1_1\"", "area = \"1_1_31\"");
    let d = check_inline(&text);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::UnknownId);
    assert_eq!(d[0].line, line_containing(&text, "area = "));
    assert!(d[0].suggestions.contains(&"1_1_3".to_owned()));
}

#[test]
fn page_without_steps_and_section_without_pages_are_reported() {
    let text = doc("3.29", OK_BODY);
    let empty_page = format!("{text}\n[[section.page]]\narea = \"1_1_town\"\n");
    let d = check_inline(&empty_page);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::EmptySection);
    assert_eq!(d[0].line, line_containing(&empty_page, "1_1_town"));

    let empty_section = format!("{text}\n[[section]]\nid = \"none\"\n");
    let d = check_inline(&empty_section);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::EmptySection);
    assert_eq!(d[0].line, line_containing(&empty_section, "id = \"none\""));
}

#[test]
fn page_hidden_by_conditions_is_ignored() {
    let text = format!(
        "{}\n[[section.page]]\narea = \"1_1_town\"\n\n[[section.page.step]]\nid = \"late\"\ntext = \"t\"\nwhen = {{ league_start = false }}\n",
        doc("3.29", OK_BODY)
    );
    assert_eq!(check_inline(&text), Vec::new());
}

#[test]
fn empty_section_depends_on_conditions() {
    let text = doc(
        "3.29",
        &format!("{OK_BODY}\nwhen = {{ league_start = true }}"),
    );
    let d = check_inline(&text);
    assert_eq!(d.len(), 2, "{d:?}");
    let section = d
        .iter()
        .find(|d| d.line == line_containing(&text, "id = \"s\""))
        .unwrap();
    assert_eq!(section.kind, DiagnosticKind::EmptySection);
    assert!(section.message.contains("league_start=false"));
    assert!(!section.message.contains("league_start=true"));

    assert_eq!(check_inline(&doc("3.29", OK_BODY)), Vec::new());
}

#[test]
fn datapack_min_compares_numbers_not_strings() {
    assert_eq!(check_inline(&doc("3.9", OK_BODY)), Vec::new());
}

#[test]
fn datapack_min_uses_the_games_league_numbers() {
    let mut pack = pack();
    pack.meta.patch = "1.0.1".into();
    let text = doc("1.0.2", OK_BODY);
    let guide = inline(&text);
    assert!(check(&guide, &pack).is_empty());
    pack.meta.game = Game::Poe2;
    let diagnostics = check(&guide, &pack);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].line, line_containing(&text, "datapack_min"));
    assert_eq!(diagnostics[0].kind, DiagnosticKind::Parse);
    assert!(check(&inline(&doc("1.0.1.9", OK_BODY)), &pack).is_empty());
}

#[test]
fn unparseable_datapack_min() {
    let text = doc("abc", OK_BODY);
    let d = check_inline(&text);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::Parse);
    assert_eq!(d[0].line, line_containing(&text, "datapack_min"));
}

#[test]
fn unparseable_pack_patch() {
    let mut p = pack();
    p.meta.patch = "bad".to_owned();
    let d = check(&inline(&doc("3.29", OK_BODY)), &p);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::Parse);
    assert_eq!(d[0].line, 1);
    assert!(d[0].file.ends_with("meta.json"));
}

#[test]
fn unknown_quest() {
    let text = doc("3.29", &format!("{OK_BODY}\nquest = \"nope\""));
    let d = check_inline(&text);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::UnknownId);
    assert_eq!(d[0].line, line_containing(&text, "quest = "));
}

#[test]
fn unknown_reward_offer() {
    let text = doc(
        "3.29",
        &format!("{OK_BODY}\nreward_offers = [\"a1q1\", \"nope\"]"),
    );
    let d = check_inline(&text);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::UnknownId);
    assert_eq!(d[0].line, line_containing(&text, "reward_offers"));
    assert!(d[0].message.contains("보상 제안 Id"));
}

#[test]
fn unknown_ref_has_suggestions() {
    let text = doc("3.29", "text = \"{a}\"\nrefs = { a = \"area:1_1_31\" }");
    let d = check_inline(&text);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::UnknownId);
    assert_eq!(d[0].line, line_containing(&text, "refs = "));
    assert!(d[0].suggestions.contains(&"1_1_3".to_owned()));
}

#[test]
fn repeated_unknown_ids_keep_each_location_and_suggest_only_from_their_kind() {
    let body = r#"text = "{a} {n} {q}"
refs = { a = "area:1_1_31", n = "npc:1_1_31", q = "quest:a1q4bx" }
quest = "a1q4bx"
reward_offers = ["a1q4bx", "a1q4bx"]"#;
    let first = doc("3.29", body).replace("\"1_1_1\"", "\"1_1_31\"");
    let guide = inline(&format!(
        r#"{first}
[[section.page]]
area = "1_1_31"
[[section.page.step]]
id = "y"
{body}"#
    ));
    let mut pack = pack();
    let issues = check(&guide, &pack);
    assert_eq!(issues.len(), 14, "{issues:?}");
    assert!(issues.is_sorted_by(|a, b| (a.line, a.column) < (b.line, b.column)));
    for page in issues.as_chunks::<7>().0 {
        assert!(
            page[..6]
                .iter()
                .all(|d| d.kind == DiagnosticKind::UnknownId)
        );
        assert_eq!(page[0].suggestions, page[1].suggestions);
        assert!(page[0].suggestions.iter().any(|id| id == "1_1_3"));
        assert!(page[2].suggestions.is_empty());
        assert_eq!(page[3].suggestions, page[4].suggestions);
        assert!(!page[4].suggestions.iter().any(|id| id == "a1q4b"));
        assert_eq!(page[5].suggestions[0], "a1q4b");
        assert_eq!(page[6].kind, DiagnosticKind::DuplicateRewardOffer);
    }

    pack.names.areas.clear();
    let rechecked = check(&guide, &pack);
    assert!(rechecked[0].suggestions.is_empty());
    assert!(rechecked[1].suggestions.is_empty());
}

#[test]
fn template_parse_failure_in_text() {
    let text = doc("3.29", "text = \"{a\"");
    let d = check_inline(&text);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::Parse);
    assert_eq!(d[0].line, line_containing(&text, "text = "));
}

#[test]
fn template_parse_failure_in_sub() {
    let text = doc("3.29", "text = \"t\"\nsub = [\"fine\", \"}\"]");
    let d = check_inline(&text);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::Parse);
    assert_eq!(d[0].line, line_containing(&text, "sub = "));
}

#[test]
fn missing_placeholder_in_sub_only() {
    let text = doc("3.29", "text = \"t\"\nsub = [\"use {b}\"]");
    let d = check_inline(&text);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].kind, DiagnosticKind::MissingPlaceholder);
    assert_eq!(d[0].line, line_containing(&text, "sub = "));
    assert!(d[0].message.contains("refs"));
}

#[test]
fn file_without_sections_is_rejected_at_meta_act() {
    let text = "section = []\n[meta]\nformat_version = 3\nact = 1\ndatapack_min = \"3.29\"\n";
    let files = guide_files_in(&manifest().join("tests/fixtures/guide/valid"));
    let mut guide = guide_of(&files);
    guide.files[0] = inline(text).files.remove(0);
    let diagnostics = check(&guide, &pack());
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::EmptySection);
    assert_eq!(diagnostics[0].line, 4);
}

#[test]
fn globally_empty_combinations_are_reported_once_at_first_meta_act() {
    let text = doc(
        "3.29",
        &format!("{OK_BODY}\nwhen = {{ league_start = true }}"),
    );
    let diagnostics = check_inline(&text);
    let global: Vec<_> = diagnostics.iter().filter(|d| d.line == 3).collect();
    assert_eq!(global.len(), 1, "{diagnostics:?}");
    assert_eq!(global[0].kind, DiagnosticKind::EmptySection);
    assert_eq!(global[0].message.matches("league_start=false").count(), 8);
    assert!(!global[0].message.contains("league_start=true"));
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
}

#[test]
fn recorded_toml_spans_match_a_linear_unicode_reference() {
    use exile_core::guide::{SourceLocation, parse_file};

    fn linear(text: &str, offset: usize) -> SourceLocation {
        let mut location = SourceLocation { line: 1, column: 1 };
        for (byte, ch) in text.char_indices() {
            if byte + ch.len_utf8() > offset {
                break;
            }
            if ch == '\n' {
                location = SourceLocation {
                    line: location.line + 1,
                    column: 1,
                };
            } else {
                location.column += 1;
            }
        }
        location
    }

    for seed in [0x5EED_2026, 0xC0DE_0001] {
        let mut rng = seed;
        let mut text = String::from(
            "[meta]\r\nformat_version = 3\nact = 1\r\ndatapack_min = '3.29'\n[[section]]\r\nid = '합성'\n[[section.page]]\r\narea = '1_1_1'\n",
        );
        let mut offsets = Vec::new();
        for step in 0..160 {
            let newline = if super::xorshift64(&mut rng) & 1 == 0 {
                "\r\n"
            } else {
                "\n"
            };
            text.push_str(&format!("[[section.page.step]]{newline}id = 'synthetic-{step}'{newline}text = '한글😀'{newline}sub = ['가😀', "));
            let base = format!("section[0].page[0].step[{step}]");
            offsets.push((format!("{base}.sub[1]"), text.len()));
            text.push_str(&format!("'둘째']{newline}refs = {{ '한글😀' = "));
            offsets.push((format!("{base}.refs.한글😀"), text.len()));
            text.push_str(&format!("'area:1_1_1' }} # 합성 🧪{newline}"));
        }
        let file = parse_file(Path::new("act-1.toml"), &text)
            .unwrap_or_else(|error| panic!("seed={seed:#x} step=160: {error:?}"));
        for (index, (path, offset)) in offsets.into_iter().enumerate() {
            assert_eq!(
                file.locations.get(&path),
                Some(linear(&text, offset)),
                "seed={seed:#x} step={} path={path}",
                index / 2
            );
        }
        let short = "한글😀\r\n행\r\n\n끝";
        for step in 0..=short.len() + 1 {
            let loc = linear(short, step);
            assert_eq!(
                exile_core::line_col(short, step),
                (loc.line, loc.column),
                "seed={seed:#x} step={step}"
            );
        }
    }
}
