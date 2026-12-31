use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use exile_core::datapack::{
    AscendancyEntry, Choice, DataPack, GemColor, GemEntry, NameEntry, Offer,
};
use exile_core::game::Game;
use exile_core::guide::Bandit;
use exile_core::ids::{AscendancyId, ClassId, GemId};
use exile_core::pob::{
    self, MainGroup, NetworkFailure, Pob, PobError, PobbinRef, decode, gems, link, xml,
};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};

const INPUT_LIMIT: usize = 2 * 1024 * 1024;
const XML_LIMIT: usize = 64 * 1024 * 1024;

fn fixture(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pob")
            .join(name),
    )
    .unwrap()
}

fn encoded(bytes: &[u8]) -> String {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).unwrap();
    STANDARD.encode(encoder.finish().unwrap())
}

fn encoded_repeated(length: usize) -> String {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    io::copy(&mut io::repeat(b'x').take(length as u64), &mut encoder).unwrap();
    STANDARD.encode(encoder.finish().unwrap())
}

#[test]
fn raw_xml_is_accepted() {
    let xml = fixture("fixed_build.xml");
    let text = std::str::from_utf8(&xml).unwrap();
    assert_eq!(decode::decode(text).unwrap(), text.trim_ascii().as_bytes());
    assert_eq!(
        decode::decode(" \t\r\n\x0c<Build title=\"합성 예제\"/>\r\n ").unwrap(),
        "<Build title=\"합성 예제\"/>".as_bytes(),
    );
    assert_eq!(
        decode::decode(" \t<Build>\r\n\t<Skills/>\n</Build>\r\n ").unwrap(),
        b"<Build>\r\n\t<Skills/>\n</Build>",
    );
}

#[test]
fn raw_xml_with_utf8_bom_parses_to_the_same_pob() {
    let pack = pack();
    let xml = document(r#"<Skills><SkillSet id="1"/></Skills>"#);
    let expected = pob::parse(&xml, &pack).unwrap();
    for prefix in ["\u{FEFF}", " \t\r\n\u{FEFF}", "\u{FEFF}\r\n", "\u{FEFF}  "] {
        assert_eq!(
            pob::parse(&format!("{prefix}{xml}"), &pack).unwrap(),
            expected
        );
    }
}

#[test]
fn empty_input_is_explicit() {
    for input in ["", " \t\r\n\x0c"] {
        assert_eq!(decode::decode(input), Err(PobError::Empty));
    }
}

#[test]
fn corrupt_base64_reports_original_offset() {
    let corrupt = String::from_utf8(fixture("corrupt_base64.txt")).unwrap();
    assert_eq!(
        decode::decode(&corrupt),
        Err(PobError::Base64 { offset: 8 })
    );
    assert_eq!(
        decode::decode(&format!(" \r\n\t{corrupt}\r\n")),
        Err(PobError::Base64 { offset: 12 }),
    );
    for (input, offset) in [(" \tAA!A\r", 4), (" \tAB\r", 3), (" \tA\r", 3)] {
        assert_eq!(decode::decode(input), Err(PobError::Base64 { offset }));
    }
}

#[test]
fn corrupt_zlib_is_explicit() {
    let corrupt = String::from_utf8(fixture("corrupt_zlib.txt")).unwrap();
    assert_eq!(decode::decode(&corrupt), Err(PobError::Zlib));
    assert_eq!(decode::decode("AAAA"), Err(PobError::Zlib));
}

#[test]
fn truncated_zlib_is_rejected() {
    let compressed = STANDARD.decode(encoded(b"<Build/>")).unwrap();
    for length in [0, 1, compressed.len() - 1, compressed.len() - 4] {
        let input = STANDARD.encode(&compressed[..length]);
        let expected = if length == 0 {
            PobError::Empty
        } else {
            PobError::Zlib
        };
        assert_eq!(decode::decode(&input), Err(expected));
    }
}

#[test]
fn only_outer_ascii_whitespace_is_removed() {
    assert_eq!(
        decode::decode("\u{a0}<Build/>"),
        Err(PobError::Base64 { offset: 0 })
    );
    assert_eq!(
        decode::decode(" \tAA A"),
        Err(PobError::Base64 { offset: 4 })
    );
    assert_eq!(
        decode::decode(" \tAA\u{a0}A"),
        Err(PobError::Base64 { offset: 4 })
    );
}

#[test]
fn input_at_two_mib_is_accepted() {
    let mut xml = String::with_capacity(INPUT_LIMIT);
    xml.push('<');
    xml.extend(std::iter::repeat_n('x', INPUT_LIMIT - 1));
    assert_eq!(decode::decode(&xml).unwrap(), xml.as_bytes());
    let mut padded = String::from("<Build/>");
    padded.extend(std::iter::repeat_n(' ', INPUT_LIMIT - padded.len()));
    assert_eq!(decode::decode(&padded).unwrap(), b"<Build/>");
}

#[test]
fn input_above_two_mib_is_rejected_before_decode() {
    for input in [" ".repeat(INPUT_LIMIT + 1), "!".repeat(INPUT_LIMIT + 1)] {
        assert_eq!(
            decode::decode(&input),
            Err(PobError::TooLarge { limit: INPUT_LIMIT })
        );
    }
    let xml = format!("<{}", "x".repeat(INPUT_LIMIT));
    assert_eq!(
        decode::decode(&xml),
        Err(PobError::TooLarge { limit: INPUT_LIMIT })
    );
    let multibyte = "합".repeat(INPUT_LIMIT / 3 + 1);
    assert_eq!(
        decode::decode(&multibyte),
        Err(PobError::TooLarge { limit: INPUT_LIMIT })
    );
}

#[test]
fn inflate_at_sixty_four_mib_is_accepted() {
    let input = encoded_repeated(XML_LIMIT);
    assert!(input.len() < INPUT_LIMIT);
    let output = decode::decode(&input).unwrap();
    assert_eq!(output.len(), XML_LIMIT);
    assert!(output.iter().all(|&byte| byte == b'x'));
}

#[test]
fn inflate_above_sixty_four_mib_is_stopped() {
    let input = encoded_repeated(XML_LIMIT + 1);
    assert!(input.len() < INPUT_LIMIT);
    assert_eq!(
        decode::decode(&input),
        Err(PobError::TooLarge { limit: XML_LIMIT })
    );
}

#[test]
fn decoded_bytes_are_not_reinterpreted_as_utf8_or_xml() {
    assert_eq!(
        decode::decode(&encoded(&[0xff, 0x00, 0xfe])).unwrap(),
        [0xff, 0x00, 0xfe]
    );
}

#[test]
fn pobbin_general_and_user_links() {
    for (input, user, id, raw) in [
        (
            "https://pobb.in/Ab_12-",
            None,
            "Ab_12-",
            "https://pobb.in/Ab_12-/raw",
        ),
        (
            "http://pobb.in/Ab_12-/",
            None,
            "Ab_12-",
            "https://pobb.in/Ab_12-/raw",
        ),
        (
            "https://pobb.in/u/synthetic/Ab_12-",
            Some("synthetic"),
            "Ab_12-",
            "https://pobb.in/u/synthetic/Ab_12-/raw",
        ),
        (
            "http://pobb.in/u/synthetic/Ab_12-/",
            Some("synthetic"),
            "Ab_12-",
            "https://pobb.in/u/synthetic/Ab_12-/raw",
        ),
    ] {
        let reference = link::parse_pobbin(input).unwrap();
        assert_eq!(
            reference,
            PobbinRef {
                user: user.map(str::to_owned),
                id: id.to_owned()
            }
        );
        assert_eq!(link::raw_url(&reference), raw);
    }
    let links = String::from_utf8(fixture("pobbin_links.txt")).unwrap();
    for input in links.lines() {
        assert!(link::parse_pobbin(input).is_some());
    }
}

#[test]
fn non_pobbin_host_or_query_is_rejected() {
    for input in [
        "",
        "https://example.invalid/id",
        "https://pobb.in.evil.invalid/id",
        "https://evil.invalid/pobb.in/id",
        "https://pobb.in@evil.invalid/id",
        "https://pobb.in:443/id",
        "https://POBB.IN/id",
        "HTTPS://pobb.in/id",
        "ftp://pobb.in/id",
        "pobb.in/id",
        "https://pobb.in/",
        "https://pobb.in/id?x=1",
        "https://pobb.in/id#fragment",
        "https://pobb.in/u/synthetic/id?x=1",
        "https://pobb.in/u/synthetic/id#fragment",
        "https://pobb.in/id/raw",
        "https://pobb.in/id//",
        "https://pobb.in/u//id",
        "https://pobb.in/u/./id",
        "https://pobb.in/u/../id",
        "https://pobb.in/u/a/b/id",
        "https://pobb.in/id.with.dot",
        "https://pobb.in/한글",
        " https://pobb.in/id",
        "https://pobb.in/id\n",
        "https://pobb.in/id\\raw",
    ] {
        assert!(
            link::parse_pobbin(input).is_none(),
            "accepted synthetic input: {input:?}"
        );
    }
}

#[test]
fn pasted_pobbin_user_decodes_utf8_once_without_relaxing_paths() {
    let expected = link::parse_pobbin("https://pobb.in/u/합성 예제/Ab_12-").unwrap();
    for user in ["합성 예제", "%ED%95%A9%EC%84%B1%20%EC%98%88%EC%A0%9C"] {
        let input = format!("https://pobb.in/u/{user}/Ab_12-");
        assert_eq!(link::parse_pobbin_url(&input).unwrap(), expected);
    }
    for user in [
        "%2e", ".%2E", "a%2Fb", "a%5cb", "a%3Fb", "a%23b", "%00", "%FF", "%zz", "a%252Fb",
    ] {
        let input = format!("https://pobb.in/u/{user}/Ab_12-");
        assert!(link::parse_pobbin_url(&input).is_none(), "{user}");
    }
}

#[test]
fn username_is_encoded_as_one_path_segment() {
    for (username, expected) in [
        ("합성 예제", "%ED%95%A9%EC%84%B1%20%EC%98%88%EC%A0%9C"),
        ("test?x=1#fragment", "test%3Fx%3D1%23fragment"),
        ("a%2Fb", "a%252Fb"),
        ("a@b:c", "a%40b%3Ac"),
    ] {
        let reference =
            link::parse_pobbin(&format!("https://pobb.in/u/{username}/Ab_12-")).unwrap();
        assert_eq!(reference.user.as_deref(), Some(username));
        assert_eq!(
            link::raw_url(&reference),
            format!("https://pobb.in/u/{expected}/Ab_12-/raw")
        );
    }
    let reference = PobbinRef {
        user: Some("a/b\\c".into()),
        id: "Ab_12-".into(),
    };
    assert_eq!(
        link::raw_url(&reference),
        "https://pobb.in/u/a%2Fb%5Cc/Ab_12-/raw"
    );
    for (dot_user, encoded) in [(".", "%2E"), ("..", "%2E%2E")] {
        let reference = PobbinRef {
            user: Some(dot_user.into()),
            id: "Ab_12-".into(),
        };
        assert_eq!(
            link::raw_url(&reference),
            format!("https://pobb.in/u/{encoded}/Ab_12-/raw")
        );
    }
}

#[test]
fn errors_do_not_display_input_or_xml_fragments() {
    let private = "<private synthetic='https://example.invalid/private'/>";
    for error in [
        PobError::Empty,
        PobError::InvalidLink,
        PobError::NotFound,
        PobError::TooLarge { limit: INPUT_LIMIT },
        PobError::Base64 { offset: 7 },
        PobError::Zlib,
        PobError::NoSkillSet,
        PobError::Xml {
            line: 3,
            column: 4,
            message: private.to_owned(),
        },
        PobError::Network(NetworkFailure::Timeout),
        PobError::Network(NetworkFailure::Transport),
        PobError::Network(NetworkFailure::Http(503)),
    ] {
        let display = error.to_string();
        assert!(!display.is_empty());
        assert!(!display.contains(private));
        assert!(!display.contains("example.invalid"));
        assert!(!display.contains("<private"));
    }
    assert_eq!(
        PobError::NoSkillSet.to_string(),
        "옛 PoB 형식은 지원하지 않습니다. 현재 PoB Community에서 다시 내보내세요",
    );
    assert!(
        PobError::Network(NetworkFailure::Timeout)
            .to_string()
            .contains("링크에서 코드를 받지 못했습니다. 코드를 직접 붙여넣으세요",)
    );
}

fn pack() -> DataPack {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini");
    DataPack::load(&path, Game::Poe1).unwrap()
}

pub(super) const POE2_XML: &str = include_str!("../fixtures/pob/poe2.xml");

pub(super) fn poe2_pack() -> DataPack {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    pack.names.ascendancies.insert(
        "Infernalist".into(),
        AscendancyEntry {
            en: "Infernalist".into(),
            ko: "합성 전직".into(),
            character: "Metadata/Characters/Int/Int".into(),
        },
    );
    pack
}

#[test]
fn poe2_export_keeps_skill_sets_and_ignores_passive_tree() {
    let pack = poe2_pack();
    let code = URL_SAFE_NO_PAD.encode(STANDARD.decode(encoded(POE2_XML.as_bytes())).unwrap());
    let build = pob::parse(&code, &pack).unwrap();
    assert_eq!(pob::parse(POE2_XML, &pack).unwrap(), build);
    assert_eq!(build.game, Game::Poe2);
    assert_eq!(build.class, ClassId::from("Metadata/Characters/Int/Int"));
    assert_eq!(build.ascendancy, Some(AscendancyId::from("Infernalist")));
    assert_eq!(build.bandit, Bandit::None);
    assert_eq!(build.active_skill_set, Some(3));
    assert_eq!(
        build
            .skill_sets
            .iter()
            .map(|set| set.id)
            .collect::<Vec<_>>(),
        [8, 3]
    );
    assert_eq!(build.active_spec, None);
    assert!(build.specs.is_empty());
}

#[test]
fn rejects_pob_for_other_game_before_pack_name_resolution() {
    let poe1_xml = document("<Skills><SkillSet id='1'/></Skills>");
    for (input, pack, found) in [
        (POE2_XML, pack(), Game::Poe2),
        (poe1_xml.as_str(), poe2_pack(), Game::Poe1),
    ] {
        let expected = pack.meta.game;
        let error = pob::parse(input, &pack).unwrap_err();
        assert_eq!(error, PobError::GameMismatch { expected, found });
        assert!(error.to_string().contains(found.label()));
        assert!(error.to_string().contains(expected.label()));
    }
}

fn document(body: &str) -> String {
    format!(
        "<PathOfBuilding><Build className=\"Witch\" ascendClassName=\"Elementalist\" bandit=\"None\"/>{body}</PathOfBuilding>"
    )
}

fn poe2_parsed(skills: &str) -> Pob {
    let raw = format!(r#"<PathOfBuilding2><Build className="Witch"/>{skills}</PathOfBuilding2>"#);
    pob::parse(&raw, &poe2_pack()).unwrap()
}

fn parsed(body: &str) -> Pob {
    pob::parse(&document(body), &pack()).unwrap()
}

fn assert_xml_error(input: &[u8]) -> PobError {
    let error = xml::parse_xml(input, &pack()).unwrap_err();
    assert!(matches!(error, PobError::Xml { line, column, .. } if line > 0 && column > 0));
    error
}

fn assert_xml_limit_at_second_line(input: &str, message: &str) {
    assert_eq!(
        assert_xml_error(input.as_bytes()),
        PobError::Xml {
            line: 2,
            column: 1,
            message: message.into()
        }
    );
}

#[test]
fn xml_depth_includes_root_and_ignored_start_and_empty_elements() {
    let at_depth = |nested: usize, leaf: &str| {
        document(&format!(
            "<Skills><SkillSet id='1'/></Skills><Notes>{}\n{leaf}{}</Notes>",
            "<Ignored>".repeat(nested),
            "</Ignored>".repeat(nested),
        ))
    };
    for leaf in ["<Leaf/>", "<Leaf></Leaf>"] {
        assert!(xml::parse_xml(at_depth(61, leaf).as_bytes(), &pack()).is_ok());
        assert_xml_limit_at_second_line(&at_depth(62, leaf), "XML nesting limit exceeded");
    }
}

#[test]
fn xml_element_limit_includes_empty_elements_in_ignored_subtrees() {
    let leaves = "<Ignored/>".repeat(65_536 - 5);
    let at_count = |extra: &str| {
        document(&format!(
            "<Skills><SkillSet id='1'/></Skills><Items>{leaves}\n{extra}</Items>"
        ))
    };
    assert!(xml::parse_xml(at_count("").as_bytes(), &pack()).is_ok());
    assert_xml_limit_at_second_line(&at_count("<Ignored/>"), "XML element limit exceeded");
}

#[test]
fn xml_gem_limit_counts_retained_gems_across_sets() {
    let gems = "<Gem nameSpec='Fireball'/>".repeat(2_048);
    let body = |extra: &str| {
        format!(
            "<Skills><SkillSet id='1'><Skill>{gems}</Skill></SkillSet>\
            <SkillSet id='2'><Skill>{gems}\n{extra}</Skill></SkillSet></Skills><Import><Gem/></Import>"
        )
    };
    let pob = parsed(&body(
        r#"<Gem nameSpec="" level="1" quality="0" enabled="true"/>"#,
    ));
    for set in &pob.skill_sets {
        assert_eq!(set.groups[0].gems.len(), 2_048);
    }
    assert_xml_limit_at_second_line(&document(&body("<Gem/>")), "Gem limit exceeded");
}

#[test]
fn poe1_unnamed_gem_slot_is_ignored() {
    let build = parsed(
        r#"<Skills><SkillSet id="1"><Skill><Gem nameSpec="" level="1" quality="0" enabled="true"/><Gem nameSpec="Fireball"/></Skill></SkillSet></Skills>"#,
    );
    let gems = &build.skill_sets[0].groups[0].gems;
    assert_eq!(gems.len(), 1);
    assert_eq!(gems[0].name_spec, "Fireball");
    assert_eq!(
        gems[0].gem,
        Some(GemId::from("Metadata/Items/Gems/SkillGemFireball"))
    );
    assert!(build.warnings.is_empty());
}

#[test]
fn fixed_build_has_nine_sets_and_nine_specs() {
    let pob = xml::parse_xml(&fixture("fixed_build.xml"), &pack()).unwrap();
    assert_eq!(pob.class, ClassId::from("Metadata/Characters/Int/Int"));
    assert_eq!(pob.ascendancy, Some(AscendancyId::from("Elementalist")));
    assert_eq!(pob.bandit, Bandit::None);
    assert_eq!(pob.skill_sets.len(), 9);
    assert_eq!(pob.specs.len(), 9);
    assert_eq!(pob.active_spec, Some(5));
    assert_eq!(
        pob.skill_sets
            .iter()
            .map(|set| set.groups.len())
            .sum::<usize>(),
        58,
    );
    assert_eq!(
        pob.skill_sets
            .iter()
            .flat_map(|set| &set.groups)
            .map(|group| group.gems.len())
            .sum::<usize>(),
        170,
    );
    assert!(pob.warnings.is_empty());
    let spec = &pob.specs[0];
    assert_eq!(spec.title.as_str(), "Level 1-12");
    assert_eq!(spec.tree_version, "3_29");
    assert_eq!(spec.class_id, 3);
    assert_eq!(spec.ascendancy_id, 2);
    assert_eq!(spec.nodes.len(), 15);
    assert!(spec.nodes.contains(&27203));
    assert!(spec.mastery_effects.is_empty());
    assert_eq!(pob.specs[1].mastery_effects.get(&40271), Some(&6216));
}

#[test]
fn skill_set_ids_keep_document_order() {
    let mut pob = xml::parse_xml(&fixture("fixed_build.xml"), &pack()).unwrap();
    assert_eq!(
        pob.skill_sets.iter().map(|set| set.id).collect::<Vec<_>>(),
        [6, 7, 8, 4, 5, 1, 3, 2, 9],
    );
    assert_eq!(pob.active_skill_set, Some(1));
    assert_eq!(pob.active_skill_set_index(), Some(5));
    assert_eq!(pob.skill_sets[5].title.as_str(), "Early Game");
    for id in [None, Some(99)] {
        pob.active_skill_set = id;
        assert_eq!(pob.active_skill_set_index(), None);
    }
}

const ENCODED_BUILDS: [&str; 5] = [
    "urlsafe_padded.txt",
    "urlsafe_unpadded.txt",
    "standard_padded.txt",
    "standard_unpadded.txt",
    "with_whitespace.txt",
];

#[test]
fn all_encoded_variants_parse_to_the_same_pob() {
    let pack = pack();
    let xml = fixture("fixed_build.xml");
    let expected = xml::parse_xml(&xml, &pack).unwrap();
    for name in ENCODED_BUILDS {
        let input = String::from_utf8(fixture(name)).unwrap();
        assert!(decode::decode(&input).unwrap() == xml, "{name}");
        assert_eq!(pob::parse(&input, &pack).unwrap(), expected, "{name}");
    }
}

#[test]
fn last_spec_ascendancy_does_not_override_build() {
    let pob = xml::parse_xml(&fixture("fixed_build.xml"), &pack()).unwrap();
    assert_eq!(pob.specs.last().unwrap().ascendancy_id, 1);
    assert_eq!(pob.ascendancy, Some(AscendancyId::from("Elementalist")));
}

#[test]
fn disabled_gem_is_preserved_as_disabled() {
    let pob = xml::parse_xml(&fixture("fixed_build.xml"), &pack()).unwrap();
    let group = &pob.skill_sets[0].groups[0];
    assert!(group.enabled);
    assert_eq!(
        group
            .gems
            .iter()
            .map(|gem| gem.name_spec.as_str())
            .collect::<Vec<_>>(),
        [
            "Kinetic Bolt",
            "Added Lightning Damage",
            "Added Cold Damage",
            "Prismatic Burst"
        ],
    );
    let gem = &group.gems[3];
    assert!(!gem.enabled);
    assert_eq!(
        gem.xml_gem_id.as_deref(),
        Some("Metadata/Items/Gems/SupportGemPrismaticBurst")
    );
    assert_eq!(
        gem.gem,
        Some(GemId::from("Metadata/Items/Gems/SupportGemPrismaticBurst"))
    );
    assert_eq!(
        pob.skill_sets
            .iter()
            .flat_map(|set| &set.groups)
            .flat_map(|group| &group.gems)
            .filter(|gem| !gem.enabled)
            .count(),
        6,
    );
}

#[test]
fn empty_skill_group_is_valid() {
    let pob = parsed(
        r#"<Skills><SkillSet id="8" title="Empty"><Skill label="empty"/><Skill enabled="false" slot="Weapon 1"><Gem nameSpec="Fireball"/></Skill></SkillSet></Skills>"#,
    );
    assert_eq!(pob.skill_sets[0].groups.len(), 2);
    let groups = &pob.skill_sets[0].groups;
    assert!(groups[0].enabled);
    assert_eq!(groups[0].label, "empty");
    assert!(groups[0].gems.is_empty());
    assert_eq!(groups[0].slot, None);
    assert!(!groups[1].enabled);
    assert_eq!(groups[1].slot.as_deref(), Some("Weapon 1"));
    assert!(groups[1].gems[0].enabled);
    assert_eq!(groups[1].gems[0].xml_gem_id, None);
    let fixed = xml::parse_xml(&fixture("fixed_build.xml"), &pack()).unwrap();
    assert!(
        fixed
            .skill_sets
            .iter()
            .flat_map(|set| &set.groups)
            .any(|group| group.enabled && group.gems.is_empty())
    );
}

#[test]
fn old_skills_without_sets_is_rejected() {
    let input = document(r#"<Skills><Skill><Gem nameSpec="Fireball"/></Skill></Skills>"#);
    assert_eq!(pob::parse(&input, &pack()), Err(PobError::NoSkillSet));
}

#[test]
fn doctype_and_custom_entities_are_rejected() {
    for input in [
        format!(
            "<!DOCTYPE PathOfBuilding>{}",
            document(r#"<Skills><SkillSet id="1"/></Skills>"#)
        ),
        format!(
            "<!DOCTYPE PathOfBuilding [<!ENTITY secret \"private-synthetic\">]>{}",
            document(r#"<Skills><SkillSet id="1" title="&secret;"/></Skills>"#)
        ),
        document(r#"<Skills><SkillSet id="1" title="&secret;"/></Skills>"#),
        document(r#"<Notes>&secret;</Notes><Skills><SkillSet id="1"/></Skills>"#),
        document(r#"<Import value="&secret;"/><Skills><SkillSet id="1"/></Skills>"#),
        document(r#"<Items><Item value="&secret;"/></Items><Skills><SkillSet id="1"/></Skills>"#),
    ] {
        assert_xml_error(input.as_bytes());
    }
}

#[test]
fn xml_error_has_line_and_column() {
    let input = b"<PathOfBuilding>\n<Build className=\"Witch\"/>\n  <Skills><SkillSet id=\"1\"/><SkillSet id=\"1\"/></Skills>\n</PathOfBuilding>";
    let error = assert_xml_error(input);
    assert!(matches!(error, PobError::Xml { line: 3, column, .. } if column > 3));
    assert_xml_error(b"<PathOfBuilding>\n<Build>\n</Different>");
}

#[test]
fn poe1_transfigured_gem_uses_base_reward_and_keeps_its_name_in_links() {
    use exile_core::acquire::{self, Source};
    use exile_core::gem_links::{LinkTarget, links_for};
    use exile_core::ids::OfferId;
    use exile_core::state::{SlotState, initial_skill_selection};

    let pack = pack();
    let xml = document(
        r#"<Skills><SkillSet id="1"><Skill>
            <Gem nameSpec="Kinetic Bolt of Fragmentation" gemId="Metadata/Items/Gems/SkillGemKineticBolt" variantId="KineticBoltAltX"/>
            <Gem nameSpec="Kinetic Bolt of Fragmentation" gemId="Metadata/Items/Gems/SkillGemFireball"/>
        </Skill></SkillSet></Skills>"#,
    );
    let pob = pob::parse(&xml, &pack).unwrap();
    assert_eq!(pob.warnings.len(), 1, "이름과 gemId가 어긋난 젬");

    let base = GemId::from("Metadata/Items/Gems/SkillGemKineticBolt");
    let slot = SlotState {
        skill_set_selection: initial_skill_selection(&pob),
        ..SlotState::default()
    };
    let plan = acquire::plan(&slot, &pob, &pack);
    let reward = &plan.lines_by_offer[&OfferId::from("a1q1")][0];
    assert_eq!(reward.source, Source::Quest);
    assert_eq!(reward.gem, base);

    let links = links_for(&pob, &LinkTarget::Cut(base), &pack);
    let gem = &links[0].groups[0].gems[0];
    assert!(gem.target);
    assert_eq!(gem.name_spec, "Kinetic Bolt of Fragmentation");
}

#[test]
fn unknown_gems_warn_without_aborting() {
    let pob = parsed(
        r#"<Skills><SkillSet id="1"><Skill><Gem nameSpec="Synthetic Unknown" gemId="Metadata/Items/Gems/SkillGemFireball"/><Gem nameSpec="Fireball" gemId="Metadata/Items/Gems/SkillGemWrong"/></Skill></SkillSet></Skills>"#,
    );
    assert_eq!(pob.warnings.len(), 1);
    assert_eq!(pob.warnings[0].name_spec, "Synthetic Unknown");
    let gems = &pob.skill_sets[0].groups[0].gems;
    assert_eq!(gems[0].gem, None);
    assert_eq!(
        gems[1].gem,
        Some(GemId::from("Metadata/Items/Gems/SkillGemFireball"))
    );
}

#[test]
fn repeated_name_specs_preserve_resolution_and_warning_order() {
    let pob = parsed(concat!(
        "<Skills><SkillSet id='1'><Skill>",
        "<Gem nameSpec='Fireball'/><Gem nameSpec='Unknown A'/><Gem nameSpec='Momentum'/>",
        "</Skill><Skill>",
        "<Gem nameSpec='Unknown B'/><Gem nameSpec='Fire&#98;all'/><Gem nameSpec='Unknown A'/>",
        "<Gem nameSpec='Momentum'/><Gem nameSpec='Unknown B'/></Skill></SkillSet></Skills>"
    ));
    let resolved: Vec<_> = pob.skill_sets[0]
        .groups
        .iter()
        .flat_map(|group| &group.gems)
        .map(|gem| gem.gem.as_ref().map(GemId::as_str))
        .collect();
    let fireball = Some("Metadata/Items/Gems/SkillGemFireball");
    let momentum = Some("Metadata/Items/Gems/SupportGemOnslaught");
    assert_eq!(
        resolved,
        [
            fireball, None, momentum, None, fireball, None, momentum, None
        ]
    );
    let warnings: Vec<_> = pob
        .warnings
        .iter()
        .map(|warning| warning.name_spec.as_str())
        .collect();
    assert_eq!(
        warnings,
        ["Unknown A", "Unknown B", "Unknown A", "Unknown B"]
    );
}

fn add_gem(pack: &mut DataPack, id: &str, name: &str, level: u32) {
    pack.names.gems.insert(
        GemId::from(id),
        NameEntry {
            en: name.into(),
            ko: "합성 젬".into(),
        },
    );
    pack.gems.insert(
        GemId::from(id),
        GemEntry {
            support: false,
            vaal: false,
            required_level: level,
            color: GemColor::White,
            kind: None,
        },
    );
}

#[test]
fn duplicate_names_use_reward_level_id_order() {
    let mut pack = pack();
    for (id, level) in [
        ("Synthetic/ZReward", 20),
        ("Synthetic/AVendor", 30),
        ("Synthetic/ANone", 1),
        ("Synthetic/BTie", 20),
    ] {
        add_gem(&mut pack, id, "Synthetic Duplicate", level);
    }
    pack.quest_rewards.offers.insert(
        "synthetic".into(),
        Offer {
            quest: "synthetic".into(),
            npcs: vec![],
            choices: vec![Choice {
                gem: "Synthetic/ZReward".into(),
                classes: vec![],
            }],
        },
    );
    let mut vendor = pack.vendor.as_ref().unwrap().rewards[0].clone();
    vendor.gem = "Synthetic/AVendor".into();
    pack.vendor.as_mut().unwrap().rewards.push(vendor);
    assert_eq!(
        gems::resolve("Synthetic Duplicate", &pack),
        Some("Synthetic/ZReward".into())
    );
    pack.gems
        .get_mut(&GemId::from("Synthetic/AVendor"))
        .unwrap()
        .required_level = 20;
    assert_eq!(
        gems::resolve("Synthetic Duplicate", &pack),
        Some("Synthetic/AVendor".into())
    );
    pack.vendor = None;
    assert_eq!(
        gems::resolve("Synthetic Duplicate", &pack),
        Some("Synthetic/ZReward".into())
    );
    pack.quest_rewards.offers.clear();
    assert_eq!(
        gems::resolve("Synthetic Duplicate", &pack),
        Some("Synthetic/ANone".into())
    );
    pack.gems
        .get_mut(&GemId::from("Synthetic/ANone"))
        .unwrap()
        .required_level = 20;
    assert_eq!(
        gems::resolve("Synthetic Duplicate", &pack),
        Some("Synthetic/ANone".into())
    );
}

#[test]
fn royale_candidates_are_excluded() {
    let mut pack = pack();
    add_gem(
        &mut pack,
        "Metadata/Items/Gems/RoyaleSynthetic",
        "Synthetic Gem",
        1,
    );
    add_gem(&mut pack, "Synthetic/Normal", "Synthetic Gem", 30);
    assert_eq!(
        gems::resolve("Synthetic Gem", &pack),
        Some("Synthetic/Normal".into())
    );
    pack.gems.remove(&GemId::from("Synthetic/Normal"));
    assert_eq!(gems::resolve("Synthetic Gem", &pack), None);
}

#[test]
fn exact_names_precede_support_suffix_and_do_not_guess() {
    let mut pack = pack();
    add_gem(&mut pack, "Synthetic/Exact", "Synthetic Name", 50);
    add_gem(&mut pack, "Synthetic/Support", "Synthetic Name Support", 1);
    assert_eq!(
        gems::resolve("Synthetic Name", &pack),
        Some("Synthetic/Exact".into())
    );
    assert_eq!(
        gems::resolve("Synthetic Name Support", &pack),
        Some("Synthetic/Support".into())
    );
    for name in [
        "synthetic name",
        " Synthetic Name",
        "SkillGemFireball",
        "Synthetic Nam",
    ] {
        assert_eq!(gems::resolve(name, &pack), None);
    }
}

#[test]
fn momentum_maps_to_support_gem_onslaught() {
    assert_eq!(
        gems::resolve("Momentum", &pack()),
        Some("Metadata/Items/Gems/SupportGemOnslaught".into())
    );
}

#[test]
fn inspiration_maps_to_support_gem_reduced_mana() {
    assert_eq!(
        gems::resolve("Inspiration", &pack()),
        Some("Metadata/Items/Gems/SupportGemReducedMana".into())
    );
}

#[test]
fn infused_channelling_maps_to_storm_barrier() {
    assert_eq!(
        gems::resolve("Infused Channelling", &pack()),
        Some("Metadata/Items/Gems/SupportGemStormBarrier".into())
    );
}

#[test]
fn zealotry_maps_to_spell_damage_aura() {
    assert_eq!(
        gems::resolve("Zealotry", &pack()),
        Some("Metadata/Items/Gems/SkillGemSpellDamageAura".into())
    );
}

#[test]
fn basic_xml_escapes_and_numeric_references_are_allowed() {
    let pob = parsed(
        r#"<Notes>&amp; &lt; &gt; &quot; &apos; &#65; &#x42;</Notes><Skills><SkillSet id="1" title="A &amp; B &#xD55C;"><Skill label="&lt;skill&gt;" slot="Weapon &quot;1&quot;"><Gem nameSpec="Assassin&apos;s Mark"/></Skill></SkillSet></Skills>"#,
    );
    assert_eq!(pob.skill_sets[0].title.as_str(), "A & B 한");
    assert_eq!(pob.skill_sets[0].groups[0].label, "<skill>");
    assert_eq!(
        pob.skill_sets[0].groups[0].slot.as_deref(),
        Some("Weapon \"1\"")
    );
    assert_eq!(
        pob.skill_sets[0].groups[0].gems[0].gem,
        Some("Metadata/Items/Gems/SkillGemCriticalWeakness".into())
    );
}

#[test]
fn skipped_subtrees_cannot_inject_build_sets_or_specs() {
    let pob = parsed(
        r#"<Import accountName="synthetic-private"><Build className="Unknown"/><Skills><SkillSet id="99"/></Skills></Import><Items><SkillSet id="98"/></Items><Notes><![CDATA[<Build className="Unknown"/>]]></Notes><Skills activeSkillSet="4"><SkillSet id="4"/></Skills>"#,
    );
    assert_eq!(pob.class, ClassId::from("Metadata/Characters/Int/Int"));
    assert_eq!(pob.skill_sets.len(), 1);
    assert_eq!(pob.skill_sets[0].id, 4);
    assert!(pob.specs.is_empty());
    assert!(!format!("{pob:?}").contains("synthetic-private"));
}

#[test]
fn class_and_ascendancy_require_matching_english_pack_names() {
    for build in [
        r#"<Build className="Synthetic Unknown"/>"#,
        r#"<Build className="Witch" ascendClassName="Synthetic Unknown"/>"#,
        r#"<Build className="Witch" ascendClassName="Assassin"/>"#,
        r#"<Build className="위치" ascendClassName="Elementalist"/>"#,
    ] {
        assert_xml_error(
            format!(
                "<PathOfBuilding>{build}<Skills><SkillSet id=\"1\"/></Skills></PathOfBuilding>"
            )
            .as_bytes(),
        );
    }
    for ascendancy in ["", "None"] {
        let input = format!(
            "<PathOfBuilding><Build className=\"Witch\" ascendClassName=\"{ascendancy}\"/><Skills><SkillSet id=\"1\"/></Skills></PathOfBuilding>"
        );
        assert_eq!(pob::parse(&input, &pack()).unwrap().ascendancy, None);
    }
}

#[test]
fn active_spec_is_checked_and_specs_keep_document_order() {
    let pob = parsed(
        r#"<Tree activeSpec="2"><Spec title="first" treeVersion="3_29" classId="3" ascendClassId="2" nodes="9,2,9" masteryEffects="{9,17},{2,18}"/><Spec title="second" treeVersion="3_28" classId="3" ascendClassId="1" nodes="" masteryEffects=""/></Tree><Skills><SkillSet id="1"/></Skills>"#,
    );
    assert_eq!(pob.active_spec, Some(1));
    assert_eq!(
        pob.specs
            .iter()
            .map(|spec| spec.title.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!(
        pob.specs[0].nodes.iter().copied().collect::<Vec<_>>(),
        [2, 9]
    );
    assert_eq!(pob.specs[0].mastery_effects.get(&9), Some(&17));
    assert_eq!(pob.specs[0].mastery_effects.get(&2), Some(&18));
    for active in ["0", "2", "invalid", "4294967296"] {
        let input = document(&format!(
            "<Tree activeSpec=\"{active}\"><Spec classId=\"3\" ascendClassId=\"2\"/></Tree><Skills><SkillSet id=\"1\"/></Skills>"
        ));
        assert_xml_error(input.as_bytes());
    }
    assert_eq!(
        parsed(r#"<Skills><SkillSet id="1"/></Skills>"#).active_spec,
        None
    );
}

#[test]
fn malformed_required_values_and_xml_are_rejected_without_leaking() {
    for body in [
        r#"<Skills><SkillSet id="private-synthetic"/></Skills>"#,
        r#"<Skills><SkillSet/></Skills>"#,
        r#"<Skills><SkillSet id="1" id="2"/></Skills>"#,
        r#"<Skills><SkillSet id="1"><Skill enabled="private-synthetic"/></SkillSet></Skills>"#,
        r#"<Skills><SkillSet id="1"><Skill><Gem nameSpec="Fireball" enabled="private-synthetic"/></Skill></SkillSet></Skills>"#,
        r#"<Tree><Spec classId="private-synthetic" ascendClassId="2"/></Tree><Skills><SkillSet id="1"/></Skills>"#,
        r#"<Tree><Spec classId="3" ascendClassId="2" nodes="1,private-synthetic"/></Tree><Skills><SkillSet id="1"/></Skills>"#,
        r#"<Tree><Spec classId="3" ascendClassId="2" masteryEffects="{1,private-synthetic}"/></Tree><Skills><SkillSet id="1"/></Skills>"#,
        r#"<Skills><SkillSet id="1"><Skill><Gem/></Skill></SkillSet></Skills>"#,
        r#"<Skills><SkillSet id="1"><Skill><Gem nameSpec="" gemId="Metadata/Items/Gems/SkillGemFireball"/></Skill></SkillSet></Skills>"#,
        r#"<Skills><SkillSet id="1" title="&private-synthetic;"/></Skills>"#,
    ] {
        let error = assert_xml_error(document(body).as_bytes());
        assert!(!error.to_string().contains("private-synthetic"));
        assert!(!format!("{error:?}").contains("private-synthetic"));
    }
    for input in [
        b"<Wrong/>".as_slice(),
        b"<PathOfBuilding/>",
        b"<PathOfBuilding><Build className=\"Witch\"/><Skills><SkillSet id=\"1\"/></Skills>",
        b"<PathOfBuilding><Build className=\"Witch\"/><Skills><SkillSet id=\"1\"/></Skills></PathOfBuilding><extra/>",
        b"<PathOfBuilding><Build className=\"Witch\"/><Skills><SkillSet id=\"1\"/></Skills></PathOfBuilding>private-synthetic",
        b"<PathOfBuilding>\xff</PathOfBuilding>",
    ] {
        assert_xml_error(input);
    }
}

#[test]
fn bandit_values_are_imported_without_case_guessing() {
    for (name, expected) in [
        ("None", Bandit::None),
        ("Alira", Bandit::Alira),
        ("Kraityn", Bandit::Kraityn),
        ("Oak", Bandit::Oak),
    ] {
        let input = format!(
            "<PathOfBuilding><Build className=\"Witch\" bandit=\"{name}\"/><Skills><SkillSet id=\"1\"/></Skills></PathOfBuilding>"
        );
        assert_eq!(pob::parse(&input, &pack()).unwrap().bandit, expected);
    }
    assert_xml_error(
        b"<PathOfBuilding><Build className=\"Witch\" bandit=\"unknown\"/><Skills><SkillSet id=\"1\"/></Skills></PathOfBuilding>",
    );
}

#[test]
fn xml_error_locations_follow_xml_line_endings() {
    for newline in ["\n", "\r\n", "\r"] {
        let input = format!(
            "<PathOfBuilding>{newline}<Build className=\"Synthetic Unknown\"/></PathOfBuilding>"
        );
        assert!(matches!(
            assert_xml_error(input.as_bytes()),
            PobError::Xml {
                line: 2,
                column: 1,
                ..
            }
        ));
    }
    let input = "<PathOfBuilding>\n한<Build className=\"Synthetic Unknown\"/></PathOfBuilding>";
    assert!(matches!(
        assert_xml_error(input.as_bytes()),
        PobError::Xml {
            line: 2,
            column: 2,
            ..
        }
    ));
}

#[test]
fn xml_declaration_after_whitespace_comment_or_pi_is_rejected() {
    let body = document(r#"<Skills><SkillSet id="1"/></Skills>"#);
    for prefix in [
        " \t\r\n",
        "<!--synthetic-private-->",
        "<?synthetic private?>",
        "\u{feff} ",
        "\u{feff}<!--synthetic-private-->",
        "\u{feff}<?synthetic private?>",
    ] {
        let input = format!("{prefix}<?xml version=\"1.0\"?>{body}");
        let error = assert_xml_error(input.as_bytes());
        assert!(!format!("{error:?}").contains("synthetic-private"));
    }
}

#[test]
fn xml_declaration_first_or_immediately_after_bom_is_accepted() {
    let pack = pack();
    let body = document(r#"<Skills><SkillSet id="1"/></Skills>"#);
    let expected = xml::parse_xml(body.as_bytes(), &pack).unwrap();
    for prefix in ["", "\u{feff}"] {
        let input = format!("{prefix}<?xml version=\"1.0\"?>{body}");
        assert_eq!(xml::parse_xml(input.as_bytes(), &pack).unwrap(), expected);
    }
}

fn elements() -> Vec<(String, BTreeMap<String, String>)> {
    let xml = fixture("fixed_build.xml");
    let mut reader = Reader::from_reader(xml.as_slice());
    let mut elements = Vec::new();
    loop {
        match reader.read_event().unwrap() {
            Event::Start(element) | Event::Empty(element) => {
                let name = element.name().as_ref().to_owned();
                let attributes = element
                    .attributes()
                    .map(|attribute| {
                        let attribute = attribute.unwrap();
                        (
                            attribute.key.as_ref().to_owned(),
                            attribute
                                .normalized_value(XmlVersion::Implicit1_0)
                                .unwrap()
                                .into_owned(),
                        )
                    })
                    .collect();
                elements.push((name, attributes));
            }
            Event::Eof => break,
            Event::End(_)
            | Event::Text(_)
            | Event::CData(_)
            | Event::Comment(_)
            | Event::Decl(_)
            | Event::PI(_)
            | Event::DocType(_)
            | Event::GeneralRef(_) => {}
        }
    }
    elements
}

#[test]
fn fixture_has_no_import_element_or_import_link() {
    for (name, attributes) in elements() {
        assert_ne!(name, "Import");
        for key in attributes.keys() {
            let lower = key.to_ascii_lowercase();
            assert!(!lower.contains("importlink"));
            assert!(!lower.contains("account"));
            assert!(!lower.contains("profile"));
            assert!(!lower.contains("email"));
            if lower.contains("character") {
                assert_eq!(
                    (name.as_str(), key.as_str()),
                    ("Build", "characterLevelAutoMode")
                );
                assert!(matches!(attributes[key].as_str(), "true" | "false"));
            }
        }
    }
}

#[test]
fn seeded_export_encodings_agree_and_errors_hide_input() {
    let pack = pack();
    let expected = xml::parse_xml(&fixture("fixed_build.xml"), &pack).unwrap();
    let encodings = ENCODED_BUILDS.map(|name| String::from_utf8(fixture(name)).unwrap());
    for seed in [0x5EED_2026, 0xC0DE_0001] {
        let mut rng = seed;
        for step in 0..40 {
            let encoding = &encodings[(step + seed as usize) % encodings.len()];
            let spaces = " \t\r\n".repeat((super::xorshift64(&mut rng) % 7) as usize);
            let input = format!("{spaces}{encoding}{spaces}");
            let context = format!("seed={seed:#x} step={step}");
            assert_eq!(
                pob::parse(&input, &pack).unwrap_or_else(|error| panic!("{context}: {error}")),
                expected,
                "{context}"
            );
            let marker = format!("SYNTHETIC_EXPORT_{seed:x}_{step}");
            let invalid = format!("{marker}!{input}");
            let error = pob::parse(&invalid, &pack).expect_err(&context);
            assert!(!format!("{error:?} {error}").contains(&marker), "{context}");
        }
    }
}

#[test]
fn pob_notes_debug_output_hides_note_text() {
    let notes = exile_core::pob::notes::parse_notes(
        "Act 1
secret route",
    )
    .unwrap();
    let debug = format!("{notes:?}");
    assert!(
        !debug.contains("secret") && !debug.contains("Act 1"),
        "{debug}"
    );
    assert!(debug.contains("<12 chars>"), "{debug}");
}

#[test]
fn pob_notes_split_by_act_and_level_headings_with_colors() {
    use exile_core::pob::notes::{NoteSpan, SectionKey, notes_from_raw, notes_text, parse_notes};

    let xml = "<PathOfBuilding><Build/><Notes>\n  Intro &amp; plan\n^xFF8000Act 1^7 - start\nUse ^2green^7 gem\n&#51088;\n## Acts 3-4 ##\nlevel 12 you should swap\n2~3막\n</Notes><Items><Notes>skip</Notes></Items></PathOfBuilding>";
    let text = notes_text(xml.as_bytes()).unwrap();
    assert!(text.contains("Intro & plan") && text.contains('자') && !text.contains("skip"));
    let notes = parse_notes(&text).unwrap();
    let keys: Vec<_> = notes.sections.iter().map(|section| section.key).collect();
    assert_eq!(
        keys,
        [
            None,
            Some(SectionKey::Act(1)),
            Some(SectionKey::Act(3)),
            Some(SectionKey::Act(2)),
        ]
    );
    assert_eq!(notes.sections[2].lines.len(), 2);
    assert_eq!(
        notes.sections[1].lines[0],
        [
            NoteSpan {
                rgb: Some(0xff_8000),
                text: "Act 1".into(),
            },
            NoteSpan {
                rgb: None,
                text: " - start".into(),
            },
        ]
    );
    assert_eq!(notes.sections[1].lines[1][1].rgb, Some(0x00_ff00));
    assert_eq!(notes.current_section(1, Some(5)), Some(1));
    assert_eq!(notes.current_section(2, None), Some(3));
    assert_eq!(notes.current_section(5, None), Some(2));

    let levels = parse_notes("Lvl 1\na\nLevel 12:\nb\nLV 28\nc").unwrap();
    assert_eq!(levels.current_section(1, Some(20)), Some(1));
    assert_eq!(levels.current_section(1, None), None);
    let korean = parse_notes("액트 1\na\n액트2 - 보스\nb\n액트 팁\nc").unwrap();
    let korean_keys: Vec<_> = korean.sections.iter().map(|section| section.key).collect();
    assert_eq!(
        korean_keys,
        [Some(SectionKey::Act(1)), Some(SectionKey::Act(2))]
    );
    let korean_levels =
        parse_notes("시작\n30레벨\na\n12~24 레벨: 링크\nb\n30레벨부터 쓰는 젬\nc\n45렙\nd")
            .unwrap();
    let level_keys: Vec<_> = korean_levels.sections.iter().map(|s| s.key).collect();
    assert_eq!(
        level_keys,
        [
            None,
            Some(SectionKey::Level(30)),
            Some(SectionKey::Level(12)),
            Some(SectionKey::Level(45))
        ]
    );
    assert_eq!(korean_levels.level_heading(30).as_deref(), Some("30레벨"));
    let spaced = parse_notes("Intro\n\nAct 1\n\na\n\n\nAct 2\nb").unwrap();
    let line_counts: Vec<_> = spaced.sections.iter().map(|s| s.lines.len()).collect();
    assert_eq!(line_counts, [1, 3, 2]);
    let none = parse_notes("plain notes only").unwrap();
    assert_eq!(none.current_section(3, Some(30)), None);

    assert!(parse_notes(" \n\n ").is_none());
    assert!(
        notes_from_raw("<PathOfBuilding><Build/><Notes>\n\n</Notes></PathOfBuilding>").is_none()
    );
    let encoded = STANDARD.encode({
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(xml.as_bytes()).unwrap();
        encoder.finish().unwrap()
    });
    assert_eq!(notes_from_raw(&encoded), Some(notes));
}

#[test]
fn imported_titles_drop_colors_before_reading_levels() {
    let pob = poe2_parsed(
        r#"<Skills><SkillSet id="1" title="^x00ff0012-24^7">
            <Skill label="^X00FF00Level 12^7" enabled="true"/><Skill label="12^x12345" enabled="true"/>
        </SkillSet></Skills>"#,
    );
    let milestones = pob.level_milestones(12, &[], &[]);
    assert_eq!(milestones.skill_sets, [(0, "12-24")]);
    assert_eq!(milestones.groups, ["Level 12"]);
    assert_eq!(pob.skill_sets[0].groups[1].label, "12^x12345");
}

#[test]
fn color_codes_do_not_count_toward_the_title_limit() {
    let pob = poe2_parsed(
        r#"<Skills><SkillSet id="1" title="1레벨"/><SkillSet id="2" title="^212레벨^7 - ^x00ccff주문 피해^7 → ^x00ccff시전 속도^7 → ^xffcc00원소 과부하^7"/></Skills>"#,
    );
    assert_eq!(
        pob.level_milestones(12, &[], &[]).skill_sets,
        [(1, "12레벨 - 주문 피해 → 시전 속도 → 원소 과부하")],
        "색상 코드를 포함해 60자가 넘어도 전환 알림에 제목이 표시돼야 한다"
    );
}

/// 표본 트리(3.29)를 읽을 수 있는 PoE1 팩.
fn tree_pack() -> DataPack {
    let mut pack = pack();
    pack.dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    pack.tree_index = Some(
        serde_json::from_str(r#"{"3_29":{"tag":"3.29.1","file":"data-3.29.1.json"}}"#).unwrap(),
    );
    pack
}

#[test]
fn poe1_stages_follow_tree_points_instead_of_numbers_in_titles() {
    let raw = String::from_utf8(fixture("fixed_build.xml"))
        .unwrap()
        .replace("Level 1-12", "1 - Leveling")
        .replace("Level 12-34 (first lab)", "2-Handed Setup")
        .replace("Before Swap Level 55 (second lab)", "3 - Endgame");
    let pob = pob::parse(&raw, &tree_pack()).unwrap();
    // 12, 34, 55는 원래 제목에 적힌 레벨이고 92는 PoB가 활성 트리로 계산해 저장한 레벨이다.
    // `Early swap`(32)과 `Winter Orb Swap`(55)은 앞 트리보다 늦게 끝나지 않아 건너뛴다.
    let expected = [
        (1, 0),
        (11, 0),
        (12, 1),
        (33, 1),
        (34, 3),
        (54, 3),
        (55, 5),
        (91, 5),
        (92, 6),
    ];
    for (level, index) in expected {
        assert_eq!(pob.tree_for_level(level, &[]), Some(index), "Lv.{level}");
        assert_eq!(
            pob.skill_set_for_level(level, &[]),
            Some(index),
            "Lv.{level}"
        );
    }
    assert_eq!(pob.next_milestone_level(1, &[], &[]), Some(12));
    let switch = pob.level_milestones(12, &[], &[]);
    assert_eq!(switch.trees, [(1, "2-Handed Setup")]);
    assert_eq!(switch.skill_sets, [(1, "2-Handed Setup")]);
}

#[test]
fn poe2_titles_name_the_level_they_start_at() {
    let mut pob = poe2_parsed(r#"<Skills><SkillSet id="1"/></Skills>"#);
    for (title, level) in [
        ("Level 30", Some(30)),
        ("lvl 12-24", Some(12)),
        ("LV.68 maps", Some(68)),
        ("Act 3 (lvl 30)", Some(30)),
        ("30레벨 트리", Some(30)),
        ("12~24 레벨", Some(12)),
        ("30렙 트리", Some(30)),
        ("12-24렙", Some(12)),
        ("12-24레벨", Some(12)),
        ("초반 12-24레벨", Some(12)),
        ("초반 12—24레벨", Some(12)),
        ("액트 (8 — 12렙)", Some(8)),
        ("3. 12-24레벨", Some(12)),
        ("12—24레벨", Some(12)),
        ("[12—24레벨]", Some(12)),
        ("(12 — 24렙)", Some(12)),
        ("12렙 ~ 24레벨", Some(12)),
        ("Lv.12 - Level 24", Some(12)),
        ("12—24", Some(12)),
        ("12 — 24", Some(12)),
        ("Act 3 - 12레벨", Some(12)),
        ("12레벨 4링크", Some(12)),
        ("Act 3 — 12레벨", Some(12)),
        ("4링크 무기 (12렙)", Some(12)),
        ("Act 3 — 장비 4소켓", None),
        ("2-Handed Setup", None),
        ("3 - Endgame", None),
        ("38 - Spark", Some(38)),
        ("38 - [Boss] Spark", Some(38)),
        ("12 — (번개 화살)", Some(12)),
        ("3 - [Endgame]", None),
        ("38 - []", None),
        ("38 - (4-Link)", None),
        ("12 - 번개 화살", Some(12)),
        ("38 - ", None),
        ("3–Endgame", None),
        ("4—6링크 무기", None),
        ("4-Link Setup", None),
        ("6 Link Fireball", None),
        ("4-6 Links", None),
        ("4–6링크 무기", None),
        ("12 레벨 4링크", Some(12)),
        ("12~24 레벨 4링크", Some(12)),
        ("12-24 4-Link", Some(12)),
        ("4-12 4-Link", Some(4)),
        ("Level 1 - 4 Link", Some(1)),
        ("Level 30 - 6 Link", Some(30)),
        ("Level 4 4-Link", Some(4)),
        ("Lvl 4 4링크", Some(4)),
        ("Level 4 - 4-Link", Some(4)),
        ("Level 2 - Link Setup", Some(2)),
        ("Level 4-12 Links", Some(4)),
        ("4-12 Links", Some(4)),
        ("4-28 링크", Some(4)),
        ("레벨링 4링크", None),
        ("액트 (12-24레벨)", Some(12)),
        ("액트 - 12-24레벨", Some(12)),
        ("액트 (8-12레벨)", Some(8)),
        ("Act - 12-24 Level", Some(12)),
        ("[Act 3 - 30레벨]", Some(30)),
        ("Act-3 - 30레벨", Some(30)),
        ("Act 3 레벨 30", Some(30)),
        ("Act 3 Leveling", None),
        ("렙 45", Some(45)),
        ("레벨 45~", Some(45)),
        ("초반레벨 20", Some(20)),
        ("12-24", Some(12)),
        ("90+", Some(90)),
        ("100+", Some(100)),
        ("0", None),
        ("101+", None),
        ("4294967295+", None),
        ("Level 101", None),
        ("101-120레벨", None),
        ("101 레벨", None),
        ("55", Some(55)),
        ("Leveling", None),
        ("1 Fire Trap", None),
        ("Evolve 3", None),
        ("3.25 build", None),
        ("100% crit", None),
        ("Solv 3", None),
        ("Default", None),
        ("", None),
    ] {
        pob.skill_sets[0].title = title.into();
        let start = pob.skill_set_start_level(&pob.skill_sets[0]);
        assert_eq!(start, level, "{title:?}");
    }
}

#[test]
fn poe2_titles_outside_character_levels_do_not_create_milestones() {
    let pob = poe2_parsed(
        r#"<Skills>
            <SkillSet id="1" title="Level 1"><Skill label="Level 101" enabled="true"/></SkillSet>
            <SkillSet id="2" title="120+ 정신력"/>
        </Skills>"#,
    );
    let set = &pob.skill_sets[1];
    assert_eq!(set.title.as_str(), "120+ 정신력");
    assert_eq!(pob.skill_set_start_level(set), None);
    assert_eq!(pob.next_milestone_level(30, &[], &[true, true]), None);
}

#[test]
fn imported_level_ranges_switch_at_the_start_not_the_end() {
    let pob = poe2_parsed(
        r#"<Skills>
    <SkillSet id="1" title="Lv 1"/>
    <SkillSet id="2" title="12렙 ~ 24레벨"><Skill label="Lv.12 - Level 24" enabled="true"/></SkillSet>
</Skills>"#,
    );
    let checked = [true, true];
    assert_eq!(pob.next_milestone_level(1, &[], &checked), Some(12));
    assert_eq!(pob.skill_set_for_level(11, &checked), Some(0));
    assert_eq!(pob.skill_set_for_level(12, &checked), Some(1));
    assert_eq!(pob.skill_set_for_level(18, &checked), Some(1));
    let switch = pob.level_milestones(12, &[], &checked);
    assert_eq!(switch.skill_sets, [(1, "12렙 ~ 24레벨")]);
    assert_eq!(switch.groups, ["Lv.12 - Level 24"]);
    assert!(pob.level_milestones(24, &[], &checked).is_empty());
}

#[test]
fn imported_sets_switch_at_character_levels_not_act_or_version_numbers() {
    let pob = poe2_parsed(
        r#"<Skills><SkillSet id="1" title="Level 1"/><SkillSet id="2" title="3.25 - 12레벨"/>
            <SkillSet id="3" title="[Act 3 - 30레벨]"/></Skills>"#,
    );
    assert_eq!(
        [11, 12, 29, 30].map(|level| pob.skill_set_for_level(level, &[true; 3])),
        [Some(0), Some(1), Some(1), Some(2)],
        "12레벨과 30레벨에 스킬 세트가 전환되어야 합니다"
    );
}

#[test]
fn imported_level_titles_do_not_use_act_version_or_link_counts() {
    for (title, expected) in [
        ("[Act 3 - 30레벨]", Some(30)),
        ("(액트 3 - 30레벨)", Some(30)),
        ("Act: 3 - 30레벨", Some(30)),
        ("Act\u{a0}3 - 30레벨", Some(30)),
        ("3.25 - 12레벨", Some(12)),
        ("[Act 3 — 30레벨]", Some(30)),
        ("(액트 3 — 30레벨)", Some(30)),
        ("Act: 3 — 30레벨", Some(30)),
        ("3.25 — 12레벨", Some(12)),
        ("4—6 링크 무기", None),
        ("4 — 6 Links", None),
        ("4-Link Setup", None),
        ("4-6 Links", None),
        ("12 레벨 4링크", Some(12)),
        ("12 레벨 4~6링크", Some(12)),
        ("12 레벨 4 ~ 6링크", Some(12)),
        ("캐릭터 레벨 4링크", None),
    ] {
        let pob = poe2_parsed(&format!(
            r#"<Skills><SkillSet id="1" title="{title}"/></Skills>"#
        ));
        assert_eq!(
            pob.next_milestone_level(1, &[], &[]),
            expected,
            "{title:?}의 다음 전환 레벨"
        );
    }
}

#[test]
fn separate_gem_and_character_levels_keep_the_character_milestone() {
    for label in [
        "CWDT Gem Lv.1 (Character Level 38)",
        "CWDT Gem Level 1 (Character Level 38)",
        "Gem Level 1 (Character Lv. 38)",
        "Gem Level 1 (Character Lvl. 38-50)",
        "젬 레벨 1 (캐릭터 레벨 38)",
        "젬 레벨 1 - 캐릭터 레벨 38",
        "Gem Level 1 - Character Lv. 38",
        "Gem Level 1 - Character Level\u{a0}38",
        "Gem Level 1 - Character\u{202f}Level 38",
        "Gem Level 1 (38 Character Level)",
        "Gem Level 1 - 38 Character Level",
        "Gem Level 1 - 38-50 Character Level",
        "38 - 50 Character Level",
        "젬 1렙 (캐릭터렙 38)",
        "젬 1렙 (캐릭터 38렙)",
        "캐릭터 38렙 - 젬 1레벨",
        "젬 레벨 1 (캐릭터 38~50레벨)",
    ] {
        let pob = poe2_parsed(&format!(
            r#"<Skills><SkillSet id="1"><Skill label="{label}" enabled="true"/></SkillSet></Skills>"#
        ));
        assert_eq!(pob.next_milestone_level(1, &[], &[]), Some(38), "{label}");
        assert!(pob.level_milestones(1, &[], &[]).is_empty());
        assert_eq!(pob.level_milestones(38, &[], &[]).groups, [label]);

        let pob = poe2_parsed(&format!(
            r#"<Skills><SkillSet id="1" title="Level 1"/>
            <SkillSet id="2" title="{label}"/>
            </Skills>"#
        ));
        assert_eq!(pob.next_milestone_level(12, &[], &[]), Some(38), "{label}");
        assert_eq!(
            [12, 37, 38].map(|level| pob.skill_set_for_level(level, &[])),
            [Some(0), Some(0), Some(1)],
            "{label}"
        );
        assert_eq!(pob.level_milestones(38, &[], &[]).skill_sets, [(1, label)]);
    }
}

#[test]
fn settings_badge_and_milestone_agree_for_indented_ranges() {
    let pob = poe2_parsed(r#"<Skills><SkillSet id="1" title=" [12—24레벨]"/></Skills>"#);
    let badge = pob.skill_set_start_level(&pob.skill_sets[0]);
    let next = pob.next_milestone_level(1, &[], &[]);
    assert_eq!((badge, next), (Some(12), Some(12)));
}

#[test]
fn poe2_level_milestones_list_checked_skill_sets_and_groups_at_that_level() {
    let pob = poe2_parsed(
        r#"<Skills>
<SkillSet id="1" title="Lvl 1-11"><Skill label="Lvl 12 Arc" enabled="true"/></SkillSet><SkillSet id="2" title="Level 12"><Skill label="lvl 12 Arc" enabled="false"/><Skill label="Lvl 12 Arc" enabled="true"/></SkillSet><SkillSet id="3" title="12 backup"><Skill label="12-20 Aura" enabled="true"/></SkillSet>
</Skills>"#,
    );
    let checked = pob.level_milestones(12, &[], &[true, true, false]);
    assert_eq!(checked.skill_sets, [(1, "Level 12")]);
    assert_eq!(checked.groups, ["Lvl 12 Arc"]);
    let stale = pob.level_milestones(12, &[], &[true]);
    assert_eq!(stale.skill_sets, [(1, "Level 12")]);
    assert_eq!(stale.groups, ["Lvl 12 Arc", "12-20 Aura"]);
    assert!(pob.level_milestones(13, &[], &[]).is_empty());
    assert_eq!(
        pob.next_milestone_level(1, &[], &[true, false, false]),
        Some(12)
    );
    assert_eq!(pob.next_milestone_level(12, &[], &[]), None);
    assert_eq!(pob.skill_set_for_level(11, &[]), Some(0));
    assert_eq!(pob.skill_set_for_level(40, &[]), Some(1));
    assert_eq!(pob.skill_set_for_level(40, &[true, false, true]), Some(0));
}

#[test]
fn poe1_unchecked_trees_are_not_stages() {
    let pob = xml::parse_xml(&fixture("fixed_build.xml"), &tree_pack()).unwrap();
    let mut trees = vec![true; pob.specs.len()];
    trees[1] = false;
    assert_eq!(pob.tree_for_level(20, &trees), Some(0));
    assert_eq!(pob.tree_for_level(34, &trees), Some(3));
    assert!(pob.level_milestones(12, &trees, &[]).trees.is_empty());
}

#[test]
fn poe1_next_milestone_includes_unchecked_trees_paired_with_checked_skills() {
    let mut pob = xml::parse_xml(&fixture("fixed_build.xml"), &tree_pack()).unwrap();
    pob.specs.truncate(4);
    pob.skill_sets.truncate(2);
    pob.specs[1].title = "Tree {2}".into();
    pob.specs[3].title = "Tree {1,3}".into();
    pob.skill_sets[0].title = "Links {2,3}".into();
    pob.skill_sets[1].title = "Other".into();
    let hidden = [false; 4];
    let linked = [true, false];
    let later = [false, false, false, true];
    for (level, trees, skills, expected) in [
        (1, &hidden[..], &linked[..], Some(12)),
        (12, &hidden, &linked, Some(34)),
        (34, &hidden, &linked, None),
        (1, &hidden, &[false, true], None),
        (1, &later, &linked, Some(12)),
        (1, &later, &[false; 2], Some(34)),
        (1, &hidden, &[false], Some(12)),
        (1, &[false], &[false; 2], Some(12)),
        (1, &[], &[], Some(12)),
    ] {
        assert_eq!(
            pob.next_milestone_level(level, trees, skills),
            expected,
            "{level} {trees:?} {skills:?}"
        );
    }
}

#[test]
fn poe1_only_the_last_skill_set_is_checked_across_many_tree_stages() {
    let mut pob = xml::parse_xml(&fixture("fixed_build.xml"), &tree_pack()).unwrap();
    pob.specs.resize(99, pob.specs[0].clone());
    for (index, spec) in pob.specs.iter_mut().enumerate() {
        spec.start_level = Some(index as u32 + 1);
        spec.title = format!("Tree {{{index}}}").into();
    }
    pob.skill_sets.resize(128, pob.skill_sets[0].clone());
    let trees = [false; 99];
    let mut skills = [false; 128];
    skills[127] = true;
    pob.skill_sets[0].title = "Unchecked {1}".into();
    pob.skill_sets[127].title = "Unlinked".into();
    assert_eq!(pob.next_milestone_level(1, &trees, &skills), None);
    pob.skill_sets[127].title = "Links {98,54}".into();
    assert_eq!(pob.next_milestone_level(1, &trees, &skills), Some(55));
    assert_eq!(pob.next_milestone_level(55, &trees, &skills), Some(99));
}

#[test]
fn poe1_skill_sets_pair_with_trees_like_pob_loadouts() {
    let mut pob = xml::parse_xml(&fixture("fixed_build.xml"), &tree_pack()).unwrap();
    for (tree, set, start) in [
        ("Second", "Second", Some(12)),
        (" Second ", "Second", Some(12)),
        ("Second", "second", None),
        ("Second", "Level 40", None),
        ("", "Default", Some(12)),
        ("Tree {2}", "Links {2}", Some(12)),
        ("Tree {2,3}", "Links {3}", Some(12)),
        ("Tree {2,}", "Links {3,}", None),
        ("Tree {,2}", "Links {,3}", None),
        ("Tree {2,,3}", "Links {4,,5}", None),
        ("Tree {}", "Tree {}", Some(12)),
        ("Tree {}", "Links {}", None),
        ("Tree {,}", "Tree {,}", None),
        ("Tree {a,}", "Links {a}", Some(12)),
        ("Tree {a}", "Links {,a}", Some(12)),
        ("Tree {a,,b}", "Links {b}", Some(12)),
        ("Tree {2,2,3}", "Links {3,4}", Some(12)),
        ("Tree {2}", "Links {4}", None),
        ("Tree {2}", "Tree", None),
        ("Tree {a b}", "Tree {a b}", Some(12)),
    ] {
        pob.specs[1].title = tree.into();
        pob.skill_sets[0].title = set.into();
        let found = pob.skill_set_start_level(&pob.skill_sets[0]);
        assert_eq!(found, start, "{tree:?} / {set:?}");
    }
}

#[test]
fn poe1_level_notices_keep_set_order_and_use_hidden_trees_only_once() {
    let mut pob = xml::parse_xml(&fixture("fixed_build.xml"), &tree_pack()).unwrap();
    pob.specs.truncate(4);
    pob.skill_sets.truncate(3);
    pob.specs[1].title = "First {a}".into();
    pob.specs[2].title = "Variant {b}".into();
    pob.skill_sets[0].title = "Both {a,b}".into();
    pob.skill_sets[1].title = "Second {b}".into();
    pob.skill_sets[2].title = "First {a}".into();
    let hidden = [false; 4];
    assert_eq!(pob.skill_set_start_level(&pob.skill_sets[1]), None);
    let notices = pob.level_milestones(12, &hidden, &[]);
    assert!(notices.trees.is_empty());
    assert_eq!(notices.skill_sets, [(0, "Both {a,b}"), (2, "First {a}")]);

    pob.specs[2].start_level = Some(12);
    let all = pob.level_milestones(12, &hidden, &[false]);
    assert_eq!(
        all.skill_sets,
        [(0, "Both {a,b}"), (1, "Second {b}"), (2, "First {a}")]
    );
    let trees_only = pob.level_milestones(12, &[], &[false; 3]);
    assert_eq!(trees_only.trees, [(1, "First {a}"), (2, "Variant {b}")]);
    assert!(trees_only.skill_sets.is_empty());
}

#[test]
fn poe1_link_selection_uses_the_latest_reached_start_even_for_reused_sets() {
    let mut pob = xml::parse_xml(&fixture("fixed_build.xml"), &tree_pack()).unwrap();
    pob.specs.truncate(4);
    pob.skill_sets.truncate(2);
    pob.specs[1].title = "First {a}".into();
    pob.specs[3].title = "Later {b}".into();
    pob.skill_sets[0].title = "Both {a,b}".into();
    pob.skill_sets[1].title = "Also {a}".into();
    let set = &pob.skill_sets[0];
    assert_eq!(pob.skill_set_start_level(set), Some(12));
    assert_eq!(pob.skill_set_start_at(set, 1), Some(12));
    assert_eq!(pob.skill_set_start_at(set, 34), Some(34));
    assert_eq!(
        [1, 12, 33, 34].map(|level| pob.skill_set_for_level(level, &[])),
        [None, Some(1), Some(1), Some(0)]
    );
    assert_eq!(pob.skill_set_for_level(34, &[false, true]), Some(1));
    assert_eq!(pob.skill_set_for_level(34, &[false; 2]), None);
}

#[test]
fn poe1_without_tree_data_has_no_stages() {
    let pob = xml::parse_xml(&fixture("fixed_build.xml"), &pack()).unwrap();
    assert_eq!(pob.tree_for_level(50, &[]), None);
    assert_eq!(pob.skill_set_for_level(50, &[]), None);
    assert_eq!(pob.next_milestone_level(1, &[], &[]), None);
}

#[test]
fn main_socket_group_points_into_the_active_skill_set() {
    let pack = pack();
    let pob = xml::parse_xml(&fixture("fixed_build.xml"), &pack).unwrap();
    let active = pob.skill_sets.iter().position(|set| set.id == 1).unwrap();
    assert_eq!(
        pob.main_group,
        Some(MainGroup {
            set: active,
            group: 0,
            active_skill: 1,
        })
    );
    assert_eq!(
        pob.main_skill(&pack),
        Some(&GemId::from("Metadata/Items/Gems/SkillGemWinterOrb"))
    );
}

fn poe2_main_skill(
    pack: &DataPack,
    main: &str,
    groups: &str,
) -> (Option<(usize, usize, usize)>, Option<GemId>) {
    let pob = pob::parse(
        &format!(
            "<PathOfBuilding2><Build className='Witch' mainSocketGroup='{main}'/>\
             <Skills activeSkillSet='3'><SkillSet id='8'/><SkillSet id='3'>{groups}</SkillSet></Skills>\
             </PathOfBuilding2>"
        ),
        pack,
    )
    .unwrap();
    (
        pob.main_group
            .map(|main| (main.set, main.group, main.active_skill)),
        pob.main_skill(pack).cloned(),
    )
}

const SUPPORT: &str = "<Gem nameSpec='Added Lightning Damage' gemId='Metadata/Items/Gems/SupportGemAddedLightningDamage'/>";
const FIREBALL: &str = "<Gem nameSpec='Fireball' gemId='Metadata/Items/Gems/SkillGemFireball'/>";
const FLAME_WALL: &str =
    "<Gem nameSpec='Flame Wall' gemId='Metadata/Items/Gems/SkillGemFlameWall'/>";

#[test]
fn main_socket_group_counts_removed_groups_and_skips_supports() {
    let pack = poe2_pack();
    let off = "<Gem nameSpec='Flame Wall' gemId='Metadata/Items/Gems/SkillGemFlameWall' enabled='false'/>";
    let groups = format!(
        "<Skill removed='true'>{FIREBALL}</Skill><Skill>{SUPPORT}{off}{FIREBALL}</Skill><Skill>{SUPPORT}</Skill>"
    );
    assert_eq!(
        poe2_main_skill(&pack, "2", &groups),
        (
            Some((1, 0, 1)),
            Some(GemId::from("Metadata/Items/Gems/SkillGemFireball"))
        )
    );
    assert_eq!(
        poe2_main_skill(&pack, "3", &groups),
        (Some((1, 1, 1)), None)
    );
    for main in ["1", "4", "0", "x"] {
        assert_eq!(
            poe2_main_skill(&pack, main, &groups),
            (None, None),
            "{main}"
        );
    }
}

#[test]
fn main_active_skill_past_the_first_effect_has_no_known_gem() {
    let pack = poe2_pack();
    let group = |main_active: &str| {
        format!("<Skill mainActiveSkill='{main_active}'>{FIREBALL}{SUPPORT}{FLAME_WALL}</Skill>")
    };
    let fireball = Some(GemId::from("Metadata/Items/Gems/SkillGemFireball"));
    for main_active in ["1", "0", "x"] {
        assert_eq!(
            poe2_main_skill(&pack, "1", &group(main_active)).1,
            fireball,
            "{main_active}"
        );
    }
    // The second effect may belong to Fireball itself if it grants two, so no gem is named.
    assert_eq!(
        poe2_main_skill(&pack, "1", &group("2")),
        (Some((1, 0, 2)), None)
    );
    let unknown = "<Gem nameSpec='Unknown' gemId='Metadata/Items/Gems/SkillGemUnknown'/>";
    assert_eq!(
        poe2_main_skill(&pack, "1", &format!("<Skill>{unknown}{FIREBALL}</Skill>")).1,
        None,
        "an unknown gem may be the first active skill"
    );
}
