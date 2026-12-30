use super::harness::{check, check_sequence};
use super::mini_pack;
use super::search::{draft, rendering, round_trip};
use exile_core::colored_text::ColoredText;
use exile_core::game::Game;
use exile_core::item_text::{self, NotParsed};
use exile_core::pob::{self, PobError, notes};
use exile_core::rune_ninja::{NinjaLeague, parse_index_state_leagues, parse_reward_line};
use exile_core::search_strings::{EntryBody, MAX_STRING_CHARS};
use exile_core::{item_info, log};
use quick_xml::escape::escape;

#[test]
fn xml_colors_json_and_search_toml_preserve_the_same_characters() {
    check(0x8b01, |rng| {
        let mut body = rng.poe_text(8);
        body.retain(|c| !c.is_control() && !matches!(c, '^' | '\u{fffe}' | '\u{ffff}'));
        body.push_str(" &<>'\"😀\u{301}\u{200d}");
        let rgb = 1 + rng.below(0xfffffe) as u32;
        let plain = format!("시작{body}끝");
        let markup = format!("시작^x{rgb:06x}{body}^7끝");
        let tag = rng.pick(&["PathOfBuilding", "PathOfBuilding2"]);
        let xml = format!("<{tag}><Notes>{}</Notes></{tag}>", escape(&markup));
        assert_eq!(notes::notes_text(xml.as_bytes()), Some(markup));
        let sections = notes::notes_from_raw(&xml).unwrap().sections;
        let mut text = ColoredText::default();
        for span in &sections[0].lines[0] {
            text.push_str(&span.text, span.rgb);
        }
        assert_eq!(text.text(), plain);
        assert_eq!(
            text.colors(),
            &[("시작".len()..("시작".len() + body.len()), rgb)]
        );
        let saved = serde_json::to_string(&text).unwrap();
        let restored: ColoredText = serde_json::from_str(&saved).unwrap();
        assert_eq!(text, restored);
        let query = draft(EntryBody::Strings(vec![restored.text().to_owned()]));
        round_trip(&query, true);
        let entry = &query.lists[0].entries[0];
        assert_eq!(entry.render(entry.first()), rendering(&plain));
    });
}

#[test]
fn malformed_xml_around_notes_fails_both_public_readers() {
    let pack = mini_pack(Game::Poe1);
    let inside = "<Build className='Witch'/><Skills><SkillSet id='1'/></Skills><Notes>한</Notes>";
    let valid = format!("<PathOfBuilding>{inside}</PathOfBuilding>");
    assert!(pob::parse(&valid, &pack).is_ok());
    assert_eq!(notes::notes_text(valid.as_bytes()).as_deref(), Some("한"));
    for xml in [
        format!("extra{valid}"),
        format!("{valid}extra"),
        format!("{valid}<PathOfBuilding/>"),
        format!("<!DOCTYPE PathOfBuilding>{valid}"),
        format!("<Other>{inside}</Other>"),
        valid.replace("한", "\u{1}"),
        valid.replace("한", "&#1;"),
        valid.replace("한", "&missing;"),
        valid.replace("<Notes>", "<Notes a='&#x1;'>"),
        valid.replace("<Notes>", "<Notes a='a&#xFFFE;b'>"),
        valid.replace("<Notes>", "<Ignored a='&#xFFFF;'/><Notes>"),
        valid.replace("<Notes>", "<Notes a='1' a='2'>"),
        valid.replace("<Notes>", "<Ignored>&missing;</Ignored><Notes>"),
        valid.replace("<Notes>", "<!--bad--comment--><Notes>"),
    ] {
        assert!(
            matches!(
                pob::xml::parse_xml(xml.as_bytes(), &pack),
                Err(PobError::Xml { .. })
            ),
            "{xml:?}"
        );
        assert_eq!(notes::notes_text(xml.as_bytes()), None, "{xml:?}");
    }
    for c in ('\0'..='\u{1f}').chain(['\u{fffe}', '\u{ffff}']) {
        for prefix in ["", "한😀"] {
            let xml = valid.replace("한", &format!("\r\n{prefix}{c}"));
            let parsed = pob::xml::parse_xml(xml.as_bytes(), &pack);
            let note = notes::notes_text(xml.as_bytes());
            if matches!(c, '\t' | '\n' | '\r') {
                parsed.unwrap();
                assert!(note.is_some());
            } else {
                assert!(
                    matches!(parsed, Err(PobError::Xml { line: 2, column, .. })
                        if column == prefix.chars().count() as u32 + 1),
                    "{xml:?}"
                );
                assert_eq!(note, None);
            }
        }
    }
}

#[test]
fn long_empty_and_multibyte_boundaries_obey_each_consumers_unit() {
    let pack = mini_pack(Game::Poe1);
    for symbol in [
        "x",
        "한",
        "😀",
        "\u{301}",
        "\u{200d}",
        "\u{feff}",
        "\u{fffd}",
        "\u{10ffff}",
    ] {
        for n in [
            0,
            1,
            MAX_STRING_CHARS - 1,
            MAX_STRING_CHARS,
            MAX_STRING_CHARS + 1,
            notes::MAX_NOTE_CHARS + 1,
        ] {
            let value = symbol.repeat(n);
            let probe = draft(EntryBody::Strings(vec![value.clone()]));
            round_trip(&probe, true);
            let entry = &probe.lists[0].entries[0];
            if entry.enabled() {
                assert_eq!(entry.render(entry.first()), rendering(&value));
            }
            let mut text = ColoredText::default();
            text.push_str(&value, Some(0xabcdef));
            assert_eq!(
                text.single_line(MAX_STRING_CHARS).text().chars().count(),
                n.min(MAX_STRING_CHARS)
            );
            let xml = format!("<PathOfBuilding><Notes>{value}</Notes></PathOfBuilding>");
            assert_eq!(
                notes::notes_text(xml.as_bytes()).unwrap(),
                symbol.repeat(n.min(notes::MAX_NOTE_CHARS))
            );
            let item = item_text::parse(
                &format!("아이템 종류: 갑옷\n아이템 희귀도: 희귀\n{value}\n--------"),
                &pack,
            );
            if n == 0 {
                assert_eq!(item, Err(NotParsed::Unresolved));
            } else {
                assert_eq!(item.unwrap().name, value);
            }
            let mut state = log::tail::TailState::at_end(super::log::ID, 0);
            let frame = state.on_bytes(format!("{value}\n").as_bytes());
            assert_eq!(
                frame.oversized,
                u32::from(value.len() > log::tail::MAX_PARTIAL)
            );
            assert_eq!(
                frame.lines.len(),
                usize::from(n > 0 && value.len() <= log::tail::MAX_PARTIAL)
            );
        }
    }
}

#[test]
fn arbitrary_clipboard_text_can_pass_through_each_parser_without_panicking() {
    let pack = mini_pack(Game::Poe2);
    check_sequence(
        0x8b02,
        |rng| rng.poe_text(12).chars().collect(),
        |chars| {
            let text: String = chars.iter().collect();
            let _ = log::parse_log_time(&text);
            let _ = log::parse_line(&format!("[합성] {text}"));
            let _ = pob::decode::decode(&text);
            let _ = pob::link::parse_pobbin_url(&text);
            let _ = notes::parse_notes(&text);
            let _ = item_text::parse(&text, &pack);
            let _ = item_info::parse(&format!("검사\n--------\n물리 피해: {text}"), &pack);
            assert_eq!(parse_reward_line(&text, false, &[]).raw, text);
        },
    );
}

#[test]
fn ocr_league_json_never_drops_or_invents_a_name() {
    check(0x8b03, |rng| {
        let leagues = rng.sequence(3, |rng| NinjaLeague {
            name: rng.poe_text(4),
            display_name: rng.poe_text(6),
        });
        let mut json = serde_json::json!({"economyLeagues":leagues});
        assert_eq!(
            parse_index_state_leagues(&json.to_string()).unwrap(),
            leagues
        );
        if leagues.is_empty() {
            json.as_object_mut().unwrap().remove("economyLeagues");
        } else {
            let i = rng.below(leagues.len());
            let field = rng.pick(&["name", "displayName"]);
            json["economyLeagues"][i]
                .as_object_mut()
                .unwrap()
                .remove(field)
                .unwrap();
        }
        assert!(parse_index_state_leagues(&json.to_string()).is_err());
    });
}

#[test]
fn skill_sets_and_note_headings_follow_the_same_unsorted_level_milestones() {
    let pack = mini_pack(Game::Poe2);
    check(0x8b04, |rng| {
        let current = rng.below(102) as u32;
        let mut sets = String::new();
        let mut headings = Vec::new();
        let mut starts = Vec::new();
        let mut enabled = Vec::new();
        for i in 0..1 + rng.below(6) {
            let level = 1 + rng.below(100) as u32;
            let title = match rng.below(4) {
                0 => format!("레벨 {level}"),
                1 => format!("{level}렙"),
                2 => format!("Level: {level}"),
                _ => format!("Lv. {level}"),
            };
            sets.push_str(&format!("<SkillSet id='{}' title='^3{title}^7'/>", 50 - i));
            headings.push(format!("^3{title}^7"));
            starts.push(level);
            enabled.push(rng.below(2) == 0);
        }
        let xml = format!(
            "<PathOfBuilding2><Build className='Witch'/><Skills>{sets}</Skills><Notes>{}</Notes></PathOfBuilding2>",
            headings.join("\r\n")
        );
        let build = pob::parse(&xml, &pack).unwrap();
        let notes = notes::notes_from_raw(&xml).unwrap();
        assert_eq!(notes.sections.len(), starts.len());
        let current_set = build.skill_set_for_level(current, &[]);
        assert_eq!(notes.current_section(1, Some(current)), current_set);
        let mut ordered: Vec<_> = starts
            .iter()
            .copied()
            .enumerate()
            .filter(|(i, _)| enabled[*i])
            .collect();
        ordered.sort_by_key(|&(_, level)| level);
        let index = ordered.partition_point(|&(_, level)| level <= current);
        assert_eq!(
            build.skill_set_for_level(current, &enabled),
            ordered[..index].last().map(|&(i, _)| i)
        );
        assert_eq!(
            build.next_milestone_level(current, &[], &enabled),
            ordered.get(index).map(|&(_, level)| level)
        );
        let at_level = build.level_milestones(current, &[], &enabled);
        let selected: Vec<_> = at_level.skill_sets.iter().map(|&(i, _)| i).collect();
        assert_eq!(
            selected,
            ordered
                .iter()
                .filter(|&&(_, level)| level == current)
                .map(|&(i, _)| i)
                .collect::<Vec<_>>()
        );
    });
}

#[test]
fn only_the_first_direct_notes_are_collected_across_xml_event_types() {
    for tag in ["PathOfBuilding", "PathOfBuilding2"] {
        for (first, expected) in [
            ("<Notes/>", ""),
            ("<Notes></Notes>", ""),
            (
                "<Notes>앞<![CDATA[&amp;]]>&#x1f600;<!--skip-->나는<em>&lt;끝&gt;</em></Notes>",
                "앞&amp;😀나는<끝>",
            ),
        ] {
            let xml = format!(
                "<?xml version='1.0'?><{tag}><Items><Notes>안쪽</Notes></Items>{first}<Notes>다음</Notes></{tag}>"
            );
            assert_eq!(notes::notes_text(xml.as_bytes()).as_deref(), Some(expected));
        }
    }
}

#[test]
fn xml_limits_still_apply_to_ignored_elements_after_the_notes() {
    let pack = mini_pack(Game::Poe1);
    let prefix = "<PathOfBuilding><Build className='Witch'/><Skills><SkillSet id='1'/></Skills><Notes>끝</Notes>";
    for extra in [0, 1] {
        let depth = 63 + extra;
        let nested = format!("{}{}", "<x>".repeat(depth), "</x>".repeat(depth));
        let wide = "<x/>".repeat(65_536 - 5 + extra);
        for ignored in [nested, wide] {
            let xml = format!("{prefix}{ignored}</PathOfBuilding>");
            let parsed = pob::xml::parse_xml(xml.as_bytes(), &pack);
            let text = notes::notes_text(xml.as_bytes());
            if extra == 0 {
                parsed.unwrap();
                assert_eq!(text.as_deref(), Some("끝"));
            } else {
                assert!(matches!(parsed, Err(PobError::Xml { .. })));
                assert_eq!(text, None);
            }
        }
    }
}

#[test]
fn color_splices_match_unicode_scalar_edits_and_rejoin_across_lf() {
    check_sequence(
        0x8b05,
        |rng| {
            rng.sequence(12, |rng| {
                let rgb = rng.next() as u32;
                (
                    rng.below(64),
                    rng.below(64),
                    rng.poe_text(2),
                    rng.pick(&[Some(rgb), None]),
                )
            })
        },
        |edits| {
            let mut label = ColoredText::default();
            let mut plain = Vec::<(char, Option<u32>)>::new();
            for (left, right, with, color) in edits {
                let a = left % (plain.len() + 1);
                let b = right % (plain.len() + 1);
                let range = a.min(b)..a.max(b);
                let offset = |i| {
                    label
                        .text()
                        .char_indices()
                        .nth(i)
                        .map_or(label.text().len(), |(i, _)| i)
                };
                let bytes = offset(range.start)..offset(range.end);
                let source = if range.is_empty() {
                    range.start.checked_sub(1)
                } else {
                    Some(range.start)
                };
                let inherited = source.and_then(|i| plain[i].1);
                assert_eq!(label.color_for_insert(&bytes), inherited);
                let rgb = color.or(inherited);
                let mut addition = ColoredText::default();
                addition.push_str(with, rgb);
                plain.splice(
                    range,
                    with.chars().map(|c| {
                        let shade = if matches!(c, '\r' | '\n') {
                            None
                        } else {
                            rgb.map(|v| v & 0xffffff)
                        };
                        (c, shade)
                    }),
                );
                label.replace(bytes, &addition);
                assert_eq!(super::ocr::characters(&label), plain);
            }
            let mut joined = ColoredText::default();
            for (i, line) in label.lines().enumerate() {
                if i > 0 {
                    joined.push_str("\n", None);
                }
                joined.push(&line);
            }
            assert_eq!(label, joined);
            let json = serde_json::to_vec(&joined).unwrap();
            assert_eq!(serde_json::from_slice::<ColoredText>(&json).unwrap(), label);
        },
    );
}

#[test]
fn decoded_log_events_drive_the_same_search_conditions_after_toml_round_trip() {
    use exile_core::log::LogEvent;
    use exile_core::search_strings::{Condition, EntryContext, LevelRange, SearchStrings};
    use std::path::Path;

    check(0x8b06, |rng| {
        let town = format!("{}'\"\\마을😀", rng.hangul());
        let previous = format!("{}\u{301} 숲", rng.hangul());
        let random = rng.next() as u32;
        let level = rng.pick(&[0, 1, 99, 100, u32::MAX, random]);
        let transcript = format!(
            "[합성] : {previous}에 진입했습니다.\r\n[합성] : 견본(위치) 님이 {level}레벨이 되었습니다.\n[합성] : {town}에 진입했습니다.\r\n"
        );
        let mut state = log::tail::TailState::at_end(super::log::ID, 0);
        let events: Vec<_> = transcript
            .as_bytes()
            .chunks(1 + rng.below(64))
            .flat_map(|chunk| state.on_bytes(chunk).lines)
            .map(|line| log::parse_line(&line).unwrap())
            .collect();
        let [
            LogEvent::AreaEntered { name: before },
            LogEvent::LevelUp { level: reached, .. },
            LogEvent::AreaEntered { name: now },
        ] = events.as_slice()
        else {
            panic!("missing area or level event")
        };
        let min = level.saturating_sub(1);
        let max = level.saturating_add(1);
        let mut search = draft(EntryBody::Strings(vec!["질의".into()]));
        search.lists[0].entries[0].when = vec![
            Condition {
                level: Some(LevelRange {
                    min: Some(min),
                    max: Some(max),
                }),
                town: Some(vec![town]),
                previous: Some(vec![previous]),
            },
            Condition {
                town: Some(vec!["피난처".into()]),
                ..Condition::default()
            },
        ];
        let restored = SearchStrings::parse(Path::new("search.toml"), &search.to_toml()).unwrap();
        let context = EntryContext {
            current_town: Some(now),
            previous_area: Some(before),
            level: Some(*reached),
        };
        for list in [&search, &restored] {
            let entry = &list.lists[0].entries[0];
            assert!(entry.visible(context));
            assert!(!entry.visible(EntryContext {
                current_town: None,
                ..context
            }));
            assert!(!entry.visible(EntryContext {
                previous_area: Some(now),
                ..context
            }));
            assert!(!entry.visible(EntryContext {
                level: None,
                ..context
            }));
            assert!(entry.visible(EntryContext {
                current_town: Some("피난처"),
                ..EntryContext::default()
            }));
            for probe in [min, max, min.saturating_sub(1), max.saturating_add(1)] {
                assert_eq!(
                    entry.visible(EntryContext {
                        level: Some(probe),
                        ..context
                    }),
                    (min..=max).contains(&probe)
                );
            }
        }
    });
}
