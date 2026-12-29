use super::harness::{check, check_sequence};
use super::mini_pack;
use exile_core::game::Game;
use exile_core::ids::GemId;
use exile_core::map_info::{MapModOverrides, ModDanger};
use exile_core::map_regex::{MapRegexOptions, generate_avoid_regex};
use exile_core::regex::{RegexError, vendor_regex};
use exile_core::search_strings::{
    Condition, Cursor, Entry, EntryBody, LevelRange, List, MAX_STRING_CHARS, NumberRange,
    SearchStrings, TooLong,
};
use regex::Regex;
use std::path::Path;

pub(super) fn draft(body: EntryBody) -> SearchStrings {
    SearchStrings {
        lists: vec![List {
            id: "vendor".into(),
            name: "상점".into(),
            enabled: true,
            entries: vec![Entry {
                name: "젬".into(),
                body,
                when: Vec::new(),
            }],
        }],
    }
}

pub(super) fn round_trip(search: &SearchStrings, valid: bool) {
    assert_eq!(search.issues(None).iter().all(|i| i.warning), valid);
    let text = search.to_toml();
    let parsed = SearchStrings::parse(Path::new("search.toml"), &text);
    if valid {
        let parsed = parsed.unwrap();
        assert_eq!(&parsed, search);
        assert_eq!(parsed.to_toml(), text);
    } else {
        let err = parsed.unwrap_err();
        assert!(err.line > 0 && err.column > 0);
    }
}

#[test]
fn search_toml_preserves_escapes_line_breaks_and_conditions() {
    check_sequence(
        0x4a01,
        |rng| rng.poe_text(12).chars().collect(),
        |chars| {
            let value: String = chars.iter().collect();
            let mut search = draft(EntryBody::Strings(vec![value.clone()]));
            let list = &mut search.lists[0];
            list.enabled = chars.len().is_multiple_of(2);
            list.name = format!("\"'\\{value}");
            list.entries[0].name.clone_from(&value);
            list.entries[0].when.push(Condition {
                town: Some(vec![format!("지역{value}")]),
                previous: None,
                level: Some(LevelRange {
                    min: Some(0),
                    max: Some(u32::MAX),
                }),
            });
            round_trip(&search, !value.contains('\0'));
        },
    );
}

pub(super) fn rendering(text: &str) -> Result<String, TooLong> {
    let chars = text.chars().count();
    if chars <= MAX_STRING_CHARS {
        Ok(text.into())
    } else {
        Err(TooLong { chars })
    }
}

#[test]
fn numeric_templates_measure_the_rendered_text_at_i32_boundaries() {
    check(0x4a02, |rng| {
        let mut points = [i32::MIN, rng.next() as i32, i32::MAX];
        if rng.below(2) == 0 {
            points[0] = rng.next() as i32;
            points[2] = rng.next() as i32;
            points.sort_unstable();
        }
        let [min, start, max] = points;
        let prefix = rng.pick(&["한", "😀", "x"]).repeat(235 + rng.below(20));
        let template = format!("{prefix}{{n}}끝");
        let search = draft(EntryBody::Template {
            template,
            n: NumberRange { start, min, max },
        });
        let entry = &search.lists[0].entries[0];
        let first = entry.first();
        assert_eq!(first, Cursor { index: 0, n: start });
        for (up, n) in [(true, min), (false, max)] {
            let edge = entry.far_end(up);
            assert_eq!(edge.n, n);
            assert_eq!(entry.wheel(edge, !up), None);
            for cursor in [first, edge] {
                assert_eq!(
                    entry.render(cursor),
                    rendering(&format!("{prefix}{}끝", cursor.n))
                );
                let step = i64::from(cursor.n) + if up { 1 } else { -1 };
                let next = entry.wheel(cursor, up);
                if (i64::from(min)..=i64::from(max)).contains(&step) {
                    assert_eq!(next.unwrap().n, step as i32);
                    assert_eq!(entry.wheel(next.unwrap(), !up), Some(cursor));
                } else {
                    assert!(next.is_none());
                }
            }
        }
        let too_long = [min, max]
            .iter()
            .any(|n| rendering(&format!("{prefix}{n}끝")).is_err());
        assert_eq!(search.issues(None).iter().any(|i| i.warning), too_long);
    });
}

#[test]
fn page_order_and_original_indices_survive_blank_and_oversized_rows() {
    check_sequence(
        0x4a03,
        |rng| {
            rng.sequence(9, |rng| match rng.below(3) {
                0 => rng.pick(&["", " ", "\t\n", "　"]).to_owned(),
                1 => "😀".repeat(249 + rng.below(3)),
                _ => rng.poe_text(4),
            })
        },
        |rows| {
            let search = draft(EntryBody::Strings(rows.to_vec()));
            let entry = &search.lists[0].entries[0];
            let mut order: Vec<_> = (0..rows.len())
                .filter(|&i| !rows[i].trim().is_empty())
                .collect();
            assert_eq!(entry.enabled(), !order.is_empty());
            assert_eq!(entry.scrollable(), order.len() > 1);
            for up in [false, true] {
                let mut cursor = entry.enabled().then(|| entry.far_end(up));
                if !up && entry.enabled() {
                    assert_eq!(cursor, Some(entry.first()));
                }
                for &i in &order {
                    let c = cursor.unwrap();
                    assert_eq!(c.index, i);
                    assert_eq!(entry.render(c), rendering(&rows[i]));
                    cursor = entry.wheel(c, up);
                }
                assert_eq!(cursor, None);
                order.reverse();
            }
        },
    );
}

#[test]
fn invalid_templates_are_rejected_before_rendering() {
    check(0x4a04, |rng| {
        let prefix = rng.poe_text(6);
        let suffix = rng.pick(&["", "{n}", "{n}{n}", "\0{n}", "{N}"]);
        let template = format!("{prefix}{suffix}");
        let n = NumberRange {
            start: rng.next() as i32,
            min: rng.next() as i32,
            max: rng.next() as i32,
        };
        let valid = (n.min..=n.max).contains(&n.start)
            && !template.contains('\0')
            && template.matches("{n}").count() == 1;
        round_trip(&draft(EntryBody::Template { template, n }), valid);
    });
}

#[test]
fn vendor_regex_escapes_literals_before_counting_unicode_characters() {
    let mut pack = mini_pack(Game::Poe1);
    let id = GemId::from("Metadata/Items/Gems/SkillGemFireball");
    pack.regex_ko.insert(id.clone());
    let ids = [id.clone(), id.clone()];
    check(0x4a05, |rng| {
        let mut name = format!("{}😀", rng.hangul());
        for _ in 0..rng.below(14) {
            name.push(rng.pick(&[
                '+', '[', ']', '\\', '^', '$', '?', '.', '|', '(', ')', ' ', '*', '{', '}',
                '\u{301}',
            ]));
        }
        if rng.below(4) == 0 {
            name.push_str(&"한".repeat(220 + rng.below(30)));
        }
        pack.names.gems.get_mut(&id).unwrap().ko.clone_from(&name);
        let result = vendor_regex(&ids, &pack);
        let length = regex::escape(&name).chars().count() + 4;
        if length > MAX_STRING_CHARS {
            assert_eq!(result, Err(RegexError::NameTooLong(id.clone())));
        } else {
            let patterns = result.unwrap();
            assert_eq!(patterns.len(), 1);
            assert_eq!(patterns[0].chars().count(), length);
            let re = Regex::new(&patterns[0]).unwrap();
            assert!(re.is_match(&name));
            assert!(!re.is_match(&format!("x{name}")));
            assert!(!re.is_match(&format!("{name}x")));
        }
    });
}

#[test]
fn every_map_rule_group_forms_a_valid_game_search() {
    for game in Game::ALL {
        let options = MapRegexOptions {
            min_danger: ModDanger::Safe,
            max_chars: usize::MAX,
        };
        let out = generate_avoid_regex(game, &MapModOverrides::new(), options);
        assert!(!out.patterns.is_empty());
        for query in out.patterns {
            assert!(query.chars().count() <= MAX_STRING_CHARS);
            let re = Regex::new(
                query
                    .strip_prefix("!\"")
                    .unwrap()
                    .strip_suffix('"')
                    .unwrap(),
            )
            .unwrap();
            assert!(!re.is_match(""));
        }
    }
}

#[test]
fn an_empty_vendor_name_cannot_add_an_empty_alternative() {
    let mut pack = mini_pack(Game::Poe1);
    let bad = GemId::from("Metadata/Items/Gems/SkillGemFireball");
    let valid = GemId::from("Metadata/Items/Gems/SkillGemArcanistBrand");
    for name in ["", " ", "\t", "\u{3000}"] {
        for korean in [true, false] {
            if korean {
                pack.regex_ko.insert(bad.clone());
            } else {
                pack.regex_ko.remove(&bad);
            }
            let entry = pack.names.gems.get_mut(&bad).unwrap();
            entry.ko = name.into();
            entry.en = if korean {
                "Fireball".into()
            } else {
                name.into()
            };
            assert_eq!(
                vendor_regex(&[valid.clone(), bad.clone()], &pack),
                Err(RegexError::MissingGem(bad.clone()))
            );
        }
    }
}

#[test]
fn vendor_pages_are_unchanged_by_reordering_and_duplicates() {
    let mut pack = mini_pack(Game::Poe1);
    let ids: Vec<_> = pack.gems.keys().take(12).cloned().collect();
    assert_eq!(ids.len(), 12);
    pack.regex_ko.extend(ids.iter().cloned());
    for (i, id) in ids.iter().enumerate() {
        let entry = pack.names.gems.get_mut(id).unwrap();
        entry.en = format!("Test {i}");
        entry.ko = format!("[{i}]{}+끝", "가".repeat(52 + i * 7));
    }
    check(0x4a06, |rng| {
        let mut sequence = rng.sequence(18, |rng| ids[rng.below(ids.len())].clone());
        let pages = vendor_regex(&sequence, &pack).unwrap();
        sequence.reverse();
        sequence.dedup();
        assert_eq!(vendor_regex(&sequence, &pack).unwrap(), pages);
        let mut seen = Vec::new();
        for page in pages {
            assert!(page.chars().count() <= MAX_STRING_CHARS);
            let body = page.strip_prefix("^(").unwrap().strip_suffix(")$").unwrap();
            seen.extend(body.split('|').map(str::to_owned));
        }
        sequence.sort_unstable();
        sequence.dedup();
        let mut expected: Vec<_> = sequence
            .iter()
            .map(|id| regex::escape(&pack.names.gems[id].ko))
            .collect();
        expected.sort_unstable();
        seen.sort_unstable();
        assert_eq!(seen, expected);
    });
}
