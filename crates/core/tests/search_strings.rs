use std::path::Path;

use exile_core::search_strings::{
    Cursor, DEFAULT_SEARCH_STRINGS_TOML, Entry, EntryBody, NumberRange, SearchStrings, TooLong,
};
use exile_core::{Diagnostic, DiagnosticKind, Severity};

fn parse(text: &str) -> Result<SearchStrings, Diagnostic> {
    SearchStrings::parse(Path::new("search_strings.toml"), text)
}

fn entry(body: &str) -> Result<SearchStrings, Diagnostic> {
    parse(&format!(
        "[[list]]\nid = 'vendor'\nname = '상인'\n[[list.entry]]\nname = '검색'\n{body}\n"
    ))
}

fn strings(values: &[&str]) -> Entry {
    Entry {
        name: "검색".into(),
        body: EntryBody::Strings(values.iter().map(|s| (*s).into()).collect()),
    }
}

fn template(start: i32, min: i32, max: i32) -> Entry {
    Entry {
        name: "숫자".into(),
        body: EntryBody::Template {
            template: "황.{n}\\d".into(),
            n: NumberRange { start, min, max },
        },
    }
}

#[test]
fn default_file_parses_to_one_empty_vendor_list() {
    let parsed = parse(DEFAULT_SEARCH_STRINGS_TOML).unwrap();
    assert_eq!(parsed.lists.len(), 1);
    assert_eq!(parsed.lists[0].id, "vendor");
    assert_eq!(parsed.lists[0].name, "상인");
    assert!(parsed.lists[0].entries.is_empty());
}

#[test]
fn entries_parse_in_file_order() {
    let parsed = parse("[[list]]\nid = 'vendor'\nname = '상인'\n[[list.entry]]\nname = '여럿'\nstrings = ['가', '나']\n[[list.entry]]\nname = '하나'\nstrings = ['다']\n[[list]]\nid = '항해'\nname = '항해 목록'\n[[list.entry]]\nname = '숫자'\ntemplate = '값{n}'\nn = { start = 1, min = 0, max = 9 }\n").unwrap();
    assert_eq!(
        parsed
            .lists
            .iter()
            .map(|l| l.id.as_str())
            .collect::<Vec<_>>(),
        ["vendor", "항해"]
    );
    assert_eq!(parsed.lists[1].name, "항해 목록");
    assert_eq!(parsed.lists[0].entries[0].name, "여럿");
    assert_eq!(
        parsed.lists[0].entries[0].body,
        EntryBody::Strings(vec!["가".into(), "나".into()])
    );
    assert_eq!(parsed.lists[0].entries[1].name, "하나");
    assert_eq!(
        parsed.lists[0].entries[1].body,
        EntryBody::Strings(vec!["다".into()])
    );
    assert_eq!(parsed.lists[1].entries[0].name, "숫자");
    assert_eq!(
        parsed.lists[1].entries[0].body,
        EntryBody::Template {
            template: "값{n}".into(),
            n: NumberRange {
                start: 1,
                min: 0,
                max: 9
            }
        }
    );
}

#[test]
fn reserved_passive_tree_id_rejected_with_line() {
    for id in ["passive_tree", "Passive_Tree", "PASSIVE_TREE"] {
        let error = parse(&format!("# 안내\n[[list]]\nid = '{id}'\nname = '트리'\n")).unwrap_err();
        assert_eq!(error.line, 3);
        assert_eq!(error.column, 6);
        assert_eq!(error.file, Path::new("search_strings.toml"));
        assert_eq!(error.kind, DiagnosticKind::Parse);
        assert_eq!(error.severity, Severity::Error);
    }
}

#[test]
fn duplicate_id_rejected() {
    let first = "[[list]]\nid = 'VeNdOr'\nname = '상인'\n";
    assert_eq!(parse(first).unwrap().lists[0].id, "VeNdOr");
    for id in ["VeNdOr", "vendor"] {
        let error = parse(&format!("{first}[[list]]\nid = '{id}'\nname = '중복'\n")).unwrap_err();
        assert_eq!((error.line, error.column), (5, 6));
        assert!(error.message.contains("중복"));
    }
}

#[test]
fn universal_requires_lowercase_at_the_id_value() {
    for id in ["Universal", "UNIVERSAL"] {
        let error = parse(&format!("[[list]]\nid = '{id}'\nname = '범용'\n")).unwrap_err();
        assert_eq!((error.line, error.column), (2, 6));
        assert!(error.message.contains("소문자 universal"));
    }
}

#[test]
fn strings_and_template_both_rejected() {
    assert!(
        entry("strings = ['a']\ntemplate = '{n}'\nn = { start = 0, min = 0, max = 1 }").is_err()
    );
}

#[test]
fn missing_body_rejected() {
    assert!(entry("").is_err());
}

#[test]
fn template_without_n_rejected() {
    assert!(entry("template = '숫자 없음'\nn = { start = 0, min = 0, max = 1 }").is_err());
    assert!(entry("template = '{n}'").is_err());
}

#[test]
fn template_with_two_n_rejected() {
    assert!(entry("template = '{n}{n}'\nn = { start = 0, min = 0, max = 1 }").is_err());
}

#[test]
fn empty_template_rejected() {
    assert!(entry("template = ''\nn = { start = 0, min = 0, max = 1 }").is_err());
}

#[test]
fn start_outside_range_rejected() {
    for range in [
        "{ start = -1, min = 0, max = 2 }",
        "{ start = 3, min = 0, max = 2 }",
        "{ start = 1, min = 2, max = 0 }",
    ] {
        assert!(entry(&format!("template = '{{n}}'\nn = {range}")).is_err());
    }
}

#[test]
fn empty_strings_rejected() {
    assert!(entry("strings = []").is_err());
}

#[test]
fn empty_string_mixed_with_others_rejected() {
    assert!(entry("strings = ['', '값']").is_err());
    assert!(entry("strings = ['값', '']").is_err());
}

#[test]
fn single_empty_string_is_disabled_entry() {
    let parsed = entry("strings = ['']").unwrap();
    let disabled = &parsed.lists[0].entries[0];
    assert!(!disabled.enabled());
    assert!(!disabled.scrollable());
    assert!(strings(&["값"]).enabled());
    assert!(template(0, 0, 0).enabled());
}

#[test]
fn id_unusable_as_file_name_rejected() {
    for id in [
        "",
        "a/b",
        "a?b",
        "con",
        "끝점.",
        "끝공백 ",
        "a<b",
        "a>b",
        "a:b",
        "a\"b",
        "a\\b",
        "a|b",
        "a*b",
        "a\u{7f}b",
        "PRN",
        "AuX",
        "NUL",
        "COM1",
        "com9",
        "LPT1",
        "lpt9",
        "COM¹",
        "LPT²",
        "com³",
    ] {
        let id = id
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\u{7f}', "\\u007f");
        assert!(
            parse(&format!("[[list]]\nid = \"{id}\"\nname = '목록'\n")).is_err(),
            "{id}"
        );
    }
    for id in ["항해", "console", "com10", "COM0", "COM10", "LPT0", "LPT10"] {
        assert!(
            parse(&format!("[[list]]\nid = '{id}'\nname = '목록'\n")).is_ok(),
            "{id}"
        );
    }
    for id in [
        "con.txt",
        "NUL.log",
        "COM1.png",
        "lPt9.backup.png",
        "CON .foo",
        "lPt³ .foo",
    ] {
        assert!(
            parse(&format!("[[list]]\nid = '{id}'\nname = '목록'\n")).is_err(),
            "{id}"
        );
    }
}

#[test]
fn universal_excluded_from_detect_lists() {
    let parsed = parse("[[list]]\nid = 'vendor'\nname = '상인'\n[[list]]\nid = 'universal'\nname = '범용'\n[[list]]\nid = '항해'\nname = '항해'\n").unwrap();
    assert_eq!(
        parsed
            .detect_lists()
            .map(|l| l.id.as_str())
            .collect::<Vec<_>>(),
        ["vendor", "항해"]
    );
    assert_eq!(parsed.universal().unwrap().name, "범용");
    assert!(
        parse(DEFAULT_SEARCH_STRINGS_TOML)
            .unwrap()
            .universal()
            .is_none()
    );
}

#[test]
fn wheel_stops_at_ends() {
    let entry = strings(&["가", "나", "다"]);
    let first = entry.first();
    assert_eq!(first, Cursor { index: 0, n: 0 });
    assert!(entry.scrollable());
    assert!(!strings(&["가"]).scrollable());
    assert_eq!(entry.wheel(first, true), None);
    let second = entry.wheel(first, false).unwrap();
    assert_eq!(entry.render(second).unwrap(), "나");
    assert_eq!(entry.wheel(second, true), Some(first));
    let third = entry.wheel(second, false).unwrap();
    assert_eq!(third.index, 2);
    assert_eq!(entry.wheel(third, false), None);
}

#[test]
fn template_wheel_up_increments() {
    let entry = template(1, 0, 2);
    let first = entry.first();
    assert_eq!(first, Cursor { index: 0, n: 1 });
    assert!(entry.scrollable());
    let top = entry.wheel(first, true).unwrap();
    assert_eq!(top.n, 2);
    assert_eq!(entry.wheel(top, true), None);
    let bottom = entry
        .wheel(entry.wheel(top, false).unwrap(), false)
        .unwrap();
    assert_eq!(bottom.n, 0);
    assert_eq!(entry.wheel(bottom, false), None);
}

#[test]
fn template_wheel_handles_i32_boundaries() {
    let max = template(i32::MAX, i32::MIN, i32::MAX);
    assert_eq!(max.wheel(max.first(), true), None);
    let min = template(i32::MIN, i32::MIN, i32::MAX);
    assert_eq!(min.wheel(min.first(), false), None);
}

#[test]
fn render_substitutes_n() {
    let entry = template(7, -9, 9);
    assert_eq!(entry.render(entry.first()).unwrap(), "황.7\\d");
    assert_eq!(
        entry.render(Cursor { index: 0, n: -7 }).unwrap(),
        "황.-7\\d"
    );
}

#[test]
fn render_rejects_over_250_chars() {
    for ch in ["a", "한"] {
        let long = ch.repeat(251);
        let short = ch.repeat(250);
        let entry = strings(&[&long, &short]);
        assert_eq!(entry.render(entry.first()), Err(TooLong { chars: 251 }));
        assert_eq!(entry.render(Cursor { index: 1, n: 0 }).unwrap(), short);
        assert!(self::entry(&format!("strings = ['{long}']")).is_ok());
    }
    let entry = Entry {
        name: "숫자".into(),
        body: EntryBody::Template {
            template: format!("{}{{n}}", "한".repeat(249)),
            n: NumberRange {
                start: 10,
                min: 0,
                max: 10,
            },
        },
    };
    assert_eq!(entry.render(entry.first()), Err(TooLong { chars: 251 }));
    assert_eq!(
        entry
            .render(Cursor { index: 0, n: 1 })
            .unwrap()
            .chars()
            .count(),
        250
    );
}

#[test]
fn position_label_formats() {
    assert_eq!(
        strings(&["가", "나", "다"]).position_label(Cursor { index: 1, n: 0 }),
        "2/3"
    );
    assert_eq!(
        template(7, 0, 9).position_label(Cursor { index: 0, n: 7 }),
        "숫자 7"
    );
}

#[test]
fn unknown_fields_and_orphan_number_range_rejected() {
    for text in [
        "extra = 1",
        "[[list]]\nid = 'vendor'\nname = '상인'\nextra = 1",
    ] {
        assert!(parse(text).is_err());
    }
    for body in [
        "strings = ['a']\nextra = 1",
        "strings = ['a']\nn = { start = 0, min = 0, max = 1 }",
        "template = '{n}'\nn = { start = 0, min = 0, max = 1, extra = 1 }",
    ] {
        assert!(entry(body).is_err());
    }
}

#[test]
fn semantic_errors_point_to_the_relevant_value() {
    let error = entry("strings = []").unwrap_err();
    assert_eq!((error.line, error.column), (6, 11));
    let error = entry("template = '잘못됨'\nn = { start = 0, min = 0, max = 1 }").unwrap_err();
    assert_eq!((error.line, error.column), (6, 12));
    let error = entry("template = '{n}'\nn = { start = 2, min = 0, max = 1 }").unwrap_err();
    assert_eq!((error.line, error.column), (7, 5));
}

// CF_UNICODETEXT는 첫 NUL에서 끝나므로 NUL이 든 문자열은 잘려 붙고 복원 비교가 어긋난다.
#[test]
fn nul_in_strings_rejected_at_its_line() {
    let error = entry("strings = [\"a\\u0000b\"]").unwrap_err();
    assert_eq!((error.line, error.column), (6, 12));
    assert!(error.message.contains("NUL"), "{}", error.message);
    let error = entry("strings = [\n  \"앞\",\n  \"뒤\\u0000\",\n]").unwrap_err();
    assert_eq!((error.line, error.column), (8, 3));
    assert!(error.message.contains("NUL"), "{}", error.message);
}

#[test]
fn nul_in_template_rejected_at_its_line() {
    let error =
        entry("template = \"a\\u0000{n}\"\nn = { start = 0, min = 0, max = 1 }").unwrap_err();
    assert_eq!((error.line, error.column), (6, 12));
    assert!(error.message.contains("NUL"), "{}", error.message);
}

#[test]
fn malformed_toml_has_a_location() {
    let error = parse("[[list]]\nid = [\n").unwrap_err();
    assert!(error.line >= 2);
    assert!(error.column >= 1);
}
