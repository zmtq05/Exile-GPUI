use super::harness::{check, check_sequence};
use super::mini_pack;
use super::search::{draft, round_trip};
use exile_core::datapack::{DataPack, GemKind};
use exile_core::game::Game;
use exile_core::gem_cut;
use exile_core::pob::{self, SkillSet};
use exile_core::regex::{RegexError, vendor_regex};
use exile_core::search_strings::{
    EntryBody, MAX_NEW_LIST_ID_CHARS, MAX_STRING_CHARS, SearchStrings, new_list_id_error,
};
use regex::Regex;
use std::path::Path;

fn fireball(pack: &DataPack) -> SkillSet {
    let root = match pack.meta.game {
        Game::Poe1 => "PathOfBuilding",
        Game::Poe2 => "PathOfBuilding2",
    };
    let xml = format!(
        "<{root}><Build className='Witch'/><Skills><SkillSet id='1'>\
        <Skill enabled='true'><Gem nameSpec='Fireball'/></Skill></SkillSet></Skills></{root}>"
    );
    pob::parse(&xml, pack).unwrap().skill_sets.remove(0)
}

fn patterns(pack: &DataPack, set: &SkillSet) -> Result<Vec<String>, RegexError> {
    match pack.meta.game {
        Game::Poe1 => {
            let id = set.groups[0].gems[0].gem.as_ref().unwrap();
            vendor_regex(std::slice::from_ref(id), pack)
        }
        Game::Poe2 => {
            let cut = gem_cut::for_set(set, GemKind::Skill, pack, &[], None, false)?;
            assert_eq!(cut.groups.len(), 1);
            assert_eq!(cut.groups[0].patterns, cut.all_patterns);
            Ok(cut.all_patterns)
        }
    }
}

#[test]
fn gem_queries_survive_toml_and_render_the_name_from_the_selected_language() {
    let mut one = mini_pack(Game::Poe1);
    let mut two = mini_pack(Game::Poe2);
    let set1 = fireball(&one);
    let set2 = fireball(&two);
    check(0x9001, |rng| {
        let choice = rng.below(3);
        let (pack, set) = if choice == 0 {
            (&mut two, &set2)
        } else {
            (&mut one, &set1)
        };
        let id = set.groups[0].gems[0].gem.as_ref().unwrap();
        let name = format!(
            "{}[{}] (\\+) {}",
            rng.hangul(),
            rng.poe_text(5),
            rng.hangul()
        );
        if choice == 1 {
            pack.regex_ko.remove(id);
            let row = pack.names.gems.get_mut(id).unwrap();
            row.en.clone_from(&name);
            row.ko = "사용 안 함\0".into();
        } else {
            pack.regex_ko.insert(id.clone());
            let row = pack.names.gems.get_mut(id).unwrap();
            row.ko.clone_from(&name);
            row.en = "unused\0".into();
        }
        let result = patterns(pack, set);
        if name.contains('\0') {
            assert_eq!(result, Err(RegexError::MissingGem(id.clone())));
            return;
        }
        let query = result.unwrap();
        assert_eq!(query.len(), 1);
        let search = draft(EntryBody::Strings(query.clone()));
        let file = Path::new("search.toml");
        let parsed = SearchStrings::parse(file, &search.to_toml()).unwrap();
        assert_eq!(parsed, search);
        let entry = &parsed.lists[0].entries[0];
        let pattern = entry.render(entry.first()).unwrap();
        assert_eq!(pattern, query[0]);
        assert!(pattern.chars().count() <= MAX_STRING_CHARS);
        let compiled = Regex::new(&pattern).unwrap();
        assert!(compiled.is_match(&name));
        assert!(!compiled.is_match(&format!("{name}x")));
        assert!(!compiled.is_match(""));
    });
}

#[test]
fn a_nul_in_a_gem_name_never_reaches_a_clipboard_query() {
    for game in Game::ALL {
        let mut pack = mini_pack(game);
        let set = fireball(&pack);
        let id = set.groups[0].gems[0].gem.as_ref().unwrap();
        for name in ["\0", "a\0", "한\0글"] {
            let row = pack.names.gems.get_mut(id).unwrap();
            row.en = name.into();
            row.ko = name.into();
            assert_eq!(
                patterns(&pack, &set),
                Err(RegexError::MissingGem(id.clone()))
            );
        }
    }
}

#[test]
fn an_untranslated_korean_gem_never_turns_into_a_wildcard_query() {
    let mut pack = mini_pack(Game::Poe2);
    let set = fireball(&pack);
    let id = set.groups[0].gems[0].gem.as_ref().unwrap();
    let mut mixed = set.clone();
    let mut other = set.groups[0].gems[0].clone();
    other.name_spec = "Arcanist Brand".into();
    other.gem = pob::gems::resolve(&other.name_spec, &pack);
    mixed.groups[0].gems.push(other);
    for blank in ["", " ", "\t", "  ", "\u{3000}"] {
        pack.names.gems.get_mut(id).unwrap().ko = blank.into();
        assert!(patterns(&pack, &set).unwrap().is_empty(), "{blank:?}");
        let queries = patterns(&pack, &mixed).unwrap();
        assert_eq!(queries.len(), 1);
        let re = Regex::new(&queries[0]).unwrap();
        assert!(re.is_match("신비학자 낙인"));
        assert!(!re.is_match("x"));
    }
}

#[test]
fn new_and_legacy_list_ids_differ_only_at_the_character_limit() {
    let other = draft(EntryBody::Strings(vec!["test".into()]));
    check_sequence(
        0x9002,
        |rng| {
            let mut id = rng
                .pick(&["", "VENdor", "LPT", "목록", "uniVERSAL", "CON", "한."])
                .to_owned();
            match rng.below(3) {
                0 => id.push_str(&rng.poe_text(5)),
                1 => id.push_str(&"한".repeat(MAX_NEW_LIST_ID_CHARS - 6 + rng.below(9))),
                _ => {}
            }
            id.chars().collect()
        },
        |chars| {
            let id: String = chars.iter().collect();
            let can_add = new_list_id_error(&id, &other).is_none();
            let mut search = other.clone();
            let mut second = other.lists[0].clone();
            second.id = id;
            search.lists.push(second);
            let can_read = search.issues(None).iter().all(|issue| issue.warning);
            assert_eq!(can_add, can_read && chars.len() <= MAX_NEW_LIST_ID_CHARS);
            round_trip(&search, can_read);
        },
    );
}
