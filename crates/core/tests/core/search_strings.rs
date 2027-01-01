use std::path::Path;

use exile_core::search_strings::{
    Condition, Cursor, DEFAULT_SEARCH_STRINGS_TOML, Entry, EntryBody, Issue, LevelRange, List,
    NumberRange, NumberTemplate, SearchStrings, TooLong, new_list_id_error,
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
        when: Vec::new(),
        name: "검색".into(),
        body: EntryBody::Strings(values.iter().map(|s| (*s).into()).collect()),
    }
}

fn template(start: i32, min: i32, max: i32) -> Entry {
    Entry {
        when: Vec::new(),
        name: "숫자".into(),
        body: EntryBody::Template {
            template: "황.{n}\\d".into(),
            n: NumberRange { start, min, max },
        },
    }
}

fn list(id: &str, entries: Vec<Entry>) -> List {
    List {
        enabled: true,
        id: id.into(),
        name: "목록".into(),
        entries,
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
fn default_file_roundtrips_byte_for_byte() {
    let parsed = parse(DEFAULT_SEARCH_STRINGS_TOML).unwrap();
    assert!(parsed.issues(None).is_empty());
    assert_eq!(parsed.to_toml(), DEFAULT_SEARCH_STRINGS_TOML);
}

#[test]
fn empty_lists_serialize_to_header_only() {
    let draft = SearchStrings { lists: vec![] };
    let text = draft.to_toml();
    let (header, _) = DEFAULT_SEARCH_STRINGS_TOML.split_once("[[list]]").unwrap();
    assert_eq!(text, header);
    assert!(draft.issues(None).is_empty());
    assert_eq!(parse(&text).unwrap(), draft);
}

#[test]
fn toml_roundtrips_escaped_strings_and_multiple_lists() {
    let special = "\" ' \\ ''' 한글 {n}";
    let draft = SearchStrings {
        lists: vec![
            List {
                enabled: true,
                id: "항해'".into(),
                name: format!("{special}\r\n다음 줄"),
                entries: vec![
                    Entry {
                        when: Vec::new(),
                        name: special.into(),
                        body: EntryBody::Strings(vec![special.into(), "\n한글\t끝".into()]),
                    },
                    strings(&[""]),
                ],
            },
            List {
                enabled: true,
                id: "universal".into(),
                name: String::new(),
                entries: vec![Entry {
                    when: Vec::new(),
                    name: String::new(),
                    body: EntryBody::Template {
                        template: special.into(),
                        n: NumberRange {
                            min: -50,
                            start: -10,
                            max: 5,
                        },
                    },
                }],
            },
        ],
    };
    let text = draft.to_toml();
    assert!(text.contains("한글"));
    assert!(text.contains("strings = [\"\"]"));
    assert!(text.contains("n = { start = -10, min = -50, max = 5 }"));
    assert!(text.ends_with('\n'));
    assert!(draft.issues(None).is_empty());
    assert_eq!(parse(&text).unwrap(), draft);
}

#[test]
fn list_id_issues_match_parser_errors() {
    for id in [
        "PASSIVE_TREE",
        "Betrayal_Board",
        "UNIVERSAL",
        "a/b",
        "CON",
        "끝점.",
        "vEnDoR",
    ] {
        let draft = SearchStrings {
            lists: vec![list("Vendor", vec![]), list(id, vec![])],
        };
        let error = parse(&draft.to_toml()).unwrap_err();
        assert_eq!(
            draft.issues(None),
            [Issue {
                list: 1,
                entry: None,
                values: Vec::new(),
                condition: None,
                message: error.message,
                warning: false,
            }],
            "{id}"
        );
    }
}

#[test]
fn entry_issues_match_parser_errors() {
    let invalid_templates = ["\0{n}", "", "숫자 없음", "{n}{n}"].map(|text| Entry {
        when: Vec::new(),
        name: "숫자".into(),
        body: EntryBody::Template {
            template: text.into(),
            n: NumberRange {
                start: 0,
                min: 0,
                max: 1,
            },
        },
    });
    let invalid_entries = [
        (strings(&[]), vec![]),
        (strings(&["", "값"]), vec![0]),
        (strings(&["", ""]), vec![0, 1]),
        (strings(&["앞", "뒤\0"]), vec![1]),
        (template(-1, 0, 2), vec![]),
        (template(3, 0, 2), vec![]),
        (template(1, 2, 0), vec![]),
    ];
    let invalid_templates = invalid_templates.map(|entry| (entry, vec![0]));
    for (invalid, values) in invalid_entries.into_iter().chain(invalid_templates) {
        let draft = SearchStrings {
            lists: vec![list("vendor", vec![strings(&["값"]), invalid])],
        };
        let error = parse(&draft.to_toml()).unwrap_err();
        assert_eq!(
            draft.issues(None),
            [Issue {
                list: 0,
                entry: Some(1),
                values,
                condition: None,
                message: error.message,
                warning: false,
            }],
            "{draft:?}"
        );
    }
}

#[test]
fn mixed_string_errors_keep_parser_priority_and_all_editor_rows() {
    let draft = SearchStrings {
        lists: vec![list(
            "vendor",
            vec![strings(&["앞\0", "", " ", "뒤\0", "", "값", "값"])],
        )],
    };
    let issues = draft.issues(None);
    let error = entry("strings = [\n  \"앞\\u0000\",\n  '',\n]").unwrap_err();
    assert_eq!((error.line, error.column), (6, 11));
    assert_eq!(issues[0].message, error.message);
    assert!(issues[1].message.contains("NUL"));
    assert_eq!(
        issues
            .iter()
            .map(|issue| (issue.warning, issue.values.as_slice()))
            .collect::<Vec<_>>(),
        [
            (false, &[1, 4][..]),
            (false, &[0, 3]),
            (true, &[2]),
            (true, &[6])
        ]
    );
}

#[test]
fn long_strings_and_template_bounds_only_warn() {
    let entries = [
        strings(&[&"한".repeat(250)]),
        strings(&["값", &"한".repeat(251)]),
    ];
    let templates = [(246, -1000, 9), (247, -1, 1000)].map(|(prefix, min, max)| Entry {
        when: Vec::new(),
        name: "숫자".into(),
        body: EntryBody::Template {
            template: format!("{}{{n}}", "한".repeat(prefix)),
            n: NumberRange { start: 0, min, max },
        },
    });
    let draft = SearchStrings {
        lists: vec![list(
            "vendor",
            entries.into_iter().chain(templates).collect(),
        )],
    };
    assert_eq!(
        draft.issues(None),
        [(1, 1), (2, 0), (3, 0)].map(|(index, value)| Issue {
            list: 0,
            entry: Some(index),
            values: vec![value],
            condition: None,
            message: "정규식이 250자를 넘습니다: 251자".into(),
            warning: true,
        })
    );
    assert_eq!(parse(&draft.to_toml()).unwrap(), draft);
}

#[test]
fn template_preview_and_render_at_i32_and_length_limits() {
    let prefix = "한".repeat(239);
    let search = entry(&format!(
        "template = '{prefix}{{n}}끝'\n\
         n = {{ start = 2147483647, min = -2147483648, max = 2147483647 }}"
    ))
    .unwrap();
    let entry = &search.lists[0].entries[0];
    let EntryBody::Template { template, n } = &entry.body else {
        panic!();
    };
    let parts = NumberTemplate::split(template).unwrap();
    assert!(n.contains_start());
    assert_eq!(parts.max_chars(n), 251);
    assert_eq!(parts.expand(n.min), format!("{prefix}-2147483648끝"));
    assert_eq!(
        entry.render(entry.first()).unwrap(),
        format!("{prefix}2147483647끝")
    );
    assert_eq!(
        entry.render(entry.far_end(true)),
        Err(TooLong { chars: 251 })
    );
    assert_eq!(parse(&search.to_toml()).unwrap(), search);
    assert!(matches!(
        search.issues(None).as_slice(),
        [Issue { warning: true, .. }]
    ));
}

#[test]
fn new_list_id_validation_matches_parser() {
    let current = parse(DEFAULT_SEARCH_STRINGS_TOML).unwrap();
    for id in ["항해", "universal"] {
        assert_eq!(new_list_id_error(id, &current), None);
    }
    for id in ["Passive_Tree", "UNIVERSAL", "a/b", "CON", "끝점.", "VENDOR"] {
        let mut draft = current.clone();
        draft.lists.push(list(id, vec![]));
        let error = parse(&draft.to_toml()).unwrap_err();
        assert_eq!(
            new_list_id_error(id, &current),
            Some(error.message.as_str())
        );
    }
}

#[test]
fn new_list_id_limit_preserves_legacy_ids() {
    let current = parse(DEFAULT_SEARCH_STRINGS_TOML).unwrap();
    let limit = exile_core::search_strings::MAX_NEW_LIST_ID_CHARS;
    assert_eq!(new_list_id_error(&"한".repeat(limit), &current), None);
    let long = "한".repeat(limit + 1);
    assert_eq!(
        new_list_id_error(&long, &current),
        Some("목록 id는 64자 이하로 써야 합니다")
    );
    let mut legacy = current;
    legacy.lists.push(list(&long, vec![]));
    assert_eq!(parse(&legacy.to_toml()).unwrap(), legacy);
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
fn whitespace_only_entries_do_not_offer_quick_search() {
    for entry in [strings(&[" \u{3000}"]), strings(&["\t", "\u{a0}"])] {
        assert!(!entry.enabled());
        assert!(!entry.visible(Default::default()));
        assert!(!entry.scrollable());
    }
    let one = strings(&[" ", "  \"이동 속도\" ", "\u{3000}"]);
    assert!(one.visible(Default::default()));
    assert!(!one.scrollable());
    assert_eq!(one.render(one.first()).unwrap(), "  \"이동 속도\" ");
    assert_eq!(one.wheel(one.first(), false), None);
    assert_eq!(one.wheel(one.first(), true), None);
}

#[test]
fn quick_search_skips_blank_pages_both_ways_and_counts_only_pasteable_rows() {
    let imported =
        entry(r#"strings = ["\u3000", '  이동 속도 ', "\t", " ", '" "', "\u00a0"]"#).unwrap();
    let entry = &imported.lists[0].entries[0];
    let EntryBody::Strings(rows) = &entry.body else {
        panic!("문자열 항목");
    };
    let preview = exile_core::search_strings::string_page_indices(rows).collect::<Vec<_>>();
    assert_eq!(preview, [1, 4]);
    assert!(entry.scrollable());
    let first = entry.first();
    assert_eq!(first.index, 1);
    assert_eq!(entry.render(first).unwrap(), "  이동 속도 ");
    assert_eq!(entry.position_label(first), "1/2");
    assert_eq!(entry.wheel(first, true), None);
    let second = entry.wheel(first, false).unwrap();
    assert_eq!(second.index, 4);
    assert_eq!(entry.render(second).unwrap(), "\" \"");
    assert_eq!(entry.position_label(second), "2/2");
    assert_eq!(entry.wheel(second, false), None);
    assert_eq!(entry.wheel(second, true), Some(first));
}

#[test]
fn position_label_keeps_the_total_for_blank_and_stale_cursors() {
    let entry = strings(&["가", "\u{3000}", "나"]);
    for index in [1, 3, usize::MAX] {
        assert_eq!(entry.position_label(Cursor { index, n: 0 }), "0/2");
    }
    let empty = strings(&[" "]);
    assert_eq!(empty.position_label(empty.first()), "0/0");
}

#[test]
fn draft_warnings_point_to_original_rows_without_changing_search_text() {
    let draft = SearchStrings {
        lists: vec![list(
            "vendor",
            vec![
                strings(&["이동 속도"]),
                strings(&[
                    "\u{3000}",
                    "이동 속도",
                    " 이동 속도",
                    "이동 속도",
                    "이동 속도",
                ]),
                strings(&[""]),
            ],
        )],
    };
    let parsed = parse(&draft.to_toml()).unwrap();
    assert_eq!(parsed, draft);
    let issues = parsed.issues(None);
    assert_eq!(issues.len(), 3);
    assert!(
        issues
            .iter()
            .all(|issue| issue.list == 0 && issue.entry == Some(1) && issue.warning)
    );
    assert!(issues[0].message.contains("#1") && issues[0].message.contains("공백"));
    for (issue, row) in issues[1..].iter().zip(["#4", "#5"]) {
        assert!(issue.message.contains(row) && issue.message.contains("#2"));
    }
    let entry = &parsed.lists[0].entries[1];
    let mut cursor = entry.first();
    for expected in [" 이동 속도", "이동 속도", "이동 속도"] {
        cursor = entry.wheel(cursor, false).unwrap();
        assert_eq!(entry.render(cursor).unwrap(), expected);
    }
    assert_eq!(entry.wheel(cursor, false), None);
}

#[test]
fn fixed_number_template_can_be_pasted_but_does_not_offer_wheel_controls() {
    let entry = template(7, 7, 7);
    assert!(entry.enabled());
    assert_eq!(entry.render(entry.first()).unwrap(), r"황.7\d");
    assert!(!entry.scrollable());
    assert_eq!(entry.wheel(entry.first(), true), None);
    assert_eq!(entry.wheel(entry.first(), false), None);
}

/// 항목 밖으로 나갈 수 있게 `wheel`은 끝에서 멈추고, 거꾸로 들어온 쪽은 `far_end`에서 시작한다.
#[test]
fn wheel_stops_at_ends_and_far_end_starts_a_full_pass() {
    for (entry, passes) in [
        (
            strings(&[" ", "가", "", "나", "\u{3000}"]),
            [["가", "나"].as_slice(), &["나", "가"]],
        ),
        (
            template(5, 4, 6),
            [
                &["황.6\\d", "황.5\\d", "황.4\\d"],
                &["황.4\\d", "황.5\\d", "황.6\\d"],
            ],
        ),
        (template(7, 7, 7), [&["황.7\\d"], &["황.7\\d"]]),
        (strings(&["가"]), [&["가"], &["가"]]),
    ] {
        for (up, expected) in [false, true].into_iter().zip(passes) {
            let mut cursor = Some(entry.far_end(up));
            let mut seen = Vec::new();
            while let Some(at) = cursor {
                seen.push(entry.render(at).unwrap());
                cursor = entry.wheel(at, up);
            }
            assert_eq!(seen, expected, "up={up}");
        }
    }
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
        when: Vec::new(),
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

#[test]
fn list_enabled_defaults_to_true_and_only_false_is_serialized() {
    let path = Path::new("search_strings.toml");
    let source = "[[list]]
id = 'vendor'
name = 'Vendor'
enabled = true
                  [[list]]
id = 'maps'
name = 'Maps'
enabled = false
                  [[list]]
id = 'universal'
name = 'Universal'
enabled = false
                  [[list]]
id = 'flasks'
name = 'Flasks'
";
    let data = SearchStrings::parse(path, source).unwrap();
    assert_eq!(
        data.detect_lists()
            .map(|list| list.id.as_str())
            .collect::<Vec<_>>(),
        ["vendor", "flasks"]
    );
    assert!(data.universal().is_none());
    let saved = data.to_toml();
    assert!(!saved.contains("enabled = true"));
    assert_eq!(saved.matches("enabled = false").count(), 2);
    assert_eq!(SearchStrings::parse(path, &saved).unwrap(), data);
}

#[test]
fn screen_conditions_round_trip_and_match_alternatives() {
    use exile_core::search_strings::EntryContext;

    let text = r#"[[list]]
id = "vendor"
name = "상인"
[[list.entry]]
name = "초반 상인"
strings = ["x"]
[[list.entry.when]]
town = ["테스트 마을", "두 번째 마을"]
level = { min = 3, max = 21 }
[[list.entry.when]]
previous = ["테스트 지역"]
"#;
    let search = parse(text).unwrap();
    assert_eq!(parse(&search.to_toml()).unwrap(), search);
    let entry = &search.lists[0].entries[0];
    let town = EntryContext {
        current_town: Some("두 번째 마을"),
        level: Some(3),
        previous_area: None,
    };
    assert!(entry.visible(town));
    assert!(entry.visible(EntryContext {
        level: Some(21),
        ..town
    }));
    assert!(!entry.visible(EntryContext {
        level: Some(22),
        ..town
    }));
    assert!(!entry.visible(EntryContext {
        level: Some(2),
        ..town
    }));
    assert!(!entry.visible(EntryContext {
        level: None,
        ..town
    }));
    assert!(!entry.visible(EntryContext {
        current_town: Some("다른 마을"),
        ..town
    }));
    assert!(entry.visible(EntryContext {
        previous_area: Some("테스트 지역"),
        ..Default::default()
    }));
}

#[test]
fn invalid_condition_groups_report_spans_and_editor_issues() {
    use exile_core::{
        datapack::Names,
        search_strings::{Condition, LevelRange},
    };

    let header = "[[list]]\nid = \"vendor\"\nname = \"Vendor\"\n[[list.entry]]\nname = \"Entry\"\nstrings = [\"x\"]\n";
    for (suffix, line) in [
        ("[[list.entry.when]]\n", 7),
        ("[[list.entry.when]]\ntown = []\n", 8),
        ("[[list.entry.when]]\nlevel = {}\n", 8),
        ("[[list.entry.when]]\nlevel = { min = 4, max = 3 }\n", 8),
        ("[[list.entry.when]]\nprevious = [1]\n", 8),
        ("town = [\"테스트 마을\"]\n", 7),
    ] {
        let error = parse(&format!("{header}{suffix}")).unwrap_err();
        assert_eq!(error.line, line, "{suffix}: {error:?}");
    }
    let universal = header.replace("vendor", "universal");
    let error = parse(&format!(
        "{universal}[[list.entry.when]]\nlevel = {{ min = 1 }}"
    ))
    .unwrap_err();
    assert_eq!(error.line, 7);
    assert!(error.message.contains("범용"));

    let mut search = parse(&universal).unwrap();
    search.lists[0].entries[0].when = vec![
        Condition::default(),
        Condition {
            town: Some(vec![]),
            level: Some(LevelRange {
                min: None,
                max: None,
            }),
            previous: None,
        },
        Condition {
            previous: Some(vec!["모르는 지역".into()]),
            ..Condition::default()
        },
    ];
    let issues = search.issues(Some(&Names::default()));
    assert_eq!(issues.iter().filter(|issue| !issue.warning).count(), 4);
    let warnings: Vec<_> = issues.iter().filter(|issue| issue.warning).collect();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].message.contains("조건 묶음 3"));
    assert!(warnings[0].message.contains("모르는 지역"));
}

#[test]
fn poe2_vendor_defaults_use_inclusive_character_level_ranges() {
    use exile_core::{
        game::Game,
        search_strings::{EntryContext, default_toml},
    };
    let search = parse(default_toml(Game::Poe2)).unwrap();
    assert_eq!(parse(&search.to_toml()).unwrap(), search);
    let entries = &search.lists[0].entries;
    for (level, expected) in [
        (None, None),
        (Some(0), None),
        (Some(1), Some(0)),
        (Some(21), Some(0)),
        (Some(22), Some(1)),
        (Some(45), Some(1)),
        (Some(46), Some(2)),
    ] {
        let context = EntryContext {
            level,
            ..Default::default()
        };
        let visible: Vec<_> = entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| entry.visible(context).then_some(index))
            .collect();
        assert_eq!(visible, expected.into_iter().collect::<Vec<_>>());
        if let (Some(level), [index]) = (level, visible.as_slice()) {
            let entry = &entries[*index];
            let query = entry.render(entry.first()).unwrap();
            for term in [r#""생명력 최대치""#, r#""최대 생명력""#] {
                assert_eq!(
                    query.split('|').any(|part| part == term),
                    level <= 45,
                    "{level}레벨 상인 검색식 {query}에서 {term} 조건의 포함 여부가 다릅니다"
                );
            }
        }
    }
}

#[test]
fn blanks_are_left_out_of_what_is_saved() {
    let text = |strings: &[&str]| EntryBody::Strings(strings.iter().map(|&s| s.into()).collect());
    let entry = |body: EntryBody, when: Vec<Condition>| Entry {
        name: "항목".into(),
        body,
        when,
    };
    let level = Condition {
        level: Some(LevelRange {
            min: Some(3),
            max: None,
        }),
        ..Condition::default()
    };
    let draft = SearchStrings {
        lists: vec![List {
            id: "vendor".into(),
            name: "상인".into(),
            enabled: true,
            entries: vec![
                entry(
                    text(&["a", "", " "]),
                    vec![Condition::default(), level.clone()],
                ),
                entry(text(&["", ""]), vec![Condition::default()]),
            ],
        }],
    };
    let blocking = |lists: &SearchStrings| {
        let mut issues = lists.issues(None);
        issues.retain(|issue| !issue.warning);
        issues
    };
    assert_eq!(blocking(&draft).len(), 4);
    assert!(blocking(&draft).iter().all(Issue::is_blank));

    let saved = draft.without_blanks();
    assert!(blocking(&saved).is_empty());
    let [first, second] = saved.lists[0].entries.as_slice() else {
        panic!("항목 수가 바뀜");
    };
    assert_eq!(
        (&first.body, &first.when),
        (&text(&["a", " "]), &vec![level])
    );
    assert_eq!((&second.body, second.when.len()), (&text(&[""]), 0));
}
