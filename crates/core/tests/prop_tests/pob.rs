use super::harness::{Rng, check};
use super::mini_pack;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use exile_core::game::Game;
use exile_core::pob::{self, PobError, PobbinRef, decode::decode, gems, link, notes, xml};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use std::io::Write;

fn compressed(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn code_round_trips_and_rejects_corrupt_payloads() {
    check(0x2a01, |rng| {
        let bytes = rng.sequence(80, |rng| rng.next() as u8);
        let mut zlib = compressed(&bytes);
        let engine = rng.pick(&[&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD]);
        let code = engine.encode(&zlib);
        assert_eq!(decode(&format!(" \t{code}\r\n")), Ok(bytes));
        let at = rng.below(code.len() - 2);
        let mut bad = code;
        bad.replace_range(at..=at, "!");
        assert_eq!(
            decode(&format!(" \t{bad}")),
            Err(PobError::Base64 { offset: at + 2 })
        );
        let cut = 1 + rng.below(zlib.len() - 1);
        assert_eq!(decode(&engine.encode(&zlib[..cut])), Err(PobError::Zlib));
        *zlib.last_mut().unwrap() ^= 1;
        assert_eq!(decode(&engine.encode(&zlib)), Err(PobError::Zlib));
        *zlib.last_mut().unwrap() ^= 1;
        zlib.push(rng.next() as u8);
        assert_eq!(decode(&engine.encode(&zlib)), Err(PobError::Zlib));
    });
}

fn build(root: &str, id: u32, level: u32, label: &str) -> String {
    format!(
        "<{root}><Build className='Witch' mainSocketGroup='1'/>\
        <Skills activeSkillSet='{id}'><SkillSet id='{id}' title='^2Level {level}^7'>\
        <Skill enabled='true' label='{label}'><Gem nameSpec='Added Cold Damage'/>\
        <Gem nameSpec='Fireball' level='{level}'/></Skill></SkillSet></Skills>\
        <Notes>Level {level}\r\n{label}</Notes></{root}>"
    )
}

#[test]
fn raw_and_encoded_builds_keep_ids_escapes_gems_and_levels() {
    let one = mini_pack(Game::Poe1);
    let two = mini_pack(Game::Poe2);
    check(0x2a02, |rng| {
        let (root, pack) = rng.pick(&[("PathOfBuilding", &one), ("PathOfBuilding2", &two)]);
        let id = rng.next() as u32;
        let level = 1 + rng.below(100) as u32;
        let c = rng.hangul();
        let label = format!("{c}&<'😀");
        let xml = build(root, id, level, &format!("{c}&amp;&lt;&apos;&#x1F600;"));
        let code = URL_SAFE_NO_PAD.encode(compressed(xml.as_bytes()));
        let raw = pob::parse(&xml, pack).unwrap();
        assert_eq!(pob::parse(&code, pack).unwrap(), raw);
        assert_eq!(raw.active_skill_set, Some(id));
        assert_eq!(raw.skill_sets.len(), 1);
        let set = &raw.skill_sets[0];
        assert_eq!(set.id, id);
        assert_eq!(set.title.as_str(), format!("Level {level}"));
        assert_eq!(set.groups[0].label, label);
        assert_eq!(set.groups[0].gems[1].level, Some(level));
        assert!(raw.warnings.is_empty());
        assert_eq!(
            raw.main_skill(pack).unwrap().as_str(),
            "Metadata/Items/Gems/SkillGemFireball"
        );
        assert_eq!(
            gems::resolve("Added Cold Damage Support", pack).as_ref(),
            set.groups[0].gems[0].gem.as_ref()
        );
        let notes = notes::notes_from_raw(&code).unwrap();
        assert_eq!(notes.current_section(1, Some(level - 1)), None);
        assert_eq!(notes.current_section(1, Some(level)), Some(0));
        assert_eq!(notes.sections[0].lines[1][0].text, label);
        if pack.meta.game == Game::Poe2 {
            assert_eq!(raw.skill_set_start_level(set), Some(level));
            assert_eq!(
                raw.next_milestone_level(level - 1, &[], &[true]),
                Some(level)
            );
            assert_eq!(raw.skill_set_for_level(level, &[true]), Some(0));
            assert!(raw.level_milestones(level, &[], &[false]).is_empty());
        }
    });
}

#[test]
fn incomplete_documents_and_missing_required_elements_return_typed_errors() {
    let pack = mini_pack(Game::Poe1);
    check(0x2a03, |rng| {
        let label = rng.hangul().to_string();
        let doc = build("PathOfBuilding", rng.next() as u32, 1, &label);
        let prefix = &doc.as_bytes()[..rng.below(doc.len())];
        let err = xml::parse_xml(prefix, &pack).unwrap_err();
        assert!(matches!(
            err,
            PobError::Xml {
                line: 1..,
                column: 1..,
                ..
            }
        ));
        let skills = format!("<Skills><SkillSet id='{}'/></Skills>", rng.next() as u32);
        let missing = format!("<PathOfBuilding>{skills}</PathOfBuilding>");
        assert!(matches!(
            pob::parse(&missing, &pack),
            Err(PobError::Xml { .. })
        ));
        let bad = rng.pick(&["", "-1", "4294967296", "１", "+1", "&unknown;"]);
        let doc = format!(
            "<PathOfBuilding><Build className='Witch'/>\
            <Skills><SkillSet id='{bad}' title='{label}'/></Skills></PathOfBuilding>"
        );
        assert!(matches!(pob::parse(&doc, &pack), Err(PobError::Xml { .. })));
    });
    let old = "<PathOfBuilding><Build className='Witch'/><Skills/></PathOfBuilding>";
    assert_eq!(pob::parse(old, &pack), Err(PobError::NoSkillSet));
}

#[test]
fn a_truncated_notes_element_never_exposes_partial_text() {
    check(0x2a04, |rng| {
        let c = rng.hangul();
        let doc = format!("<PathOfBuilding><Notes>^2{c} &amp; end</Notes></PathOfBuilding>");
        let prefix = &doc.as_bytes()[..rng.below(doc.len())];
        assert!(notes::notes_text(prefix).is_none(), "{prefix:?}");
        assert_eq!(
            notes::notes_text(doc.as_bytes()),
            Some(format!("^2{c} & end"))
        );
    });
}

fn safe_user(rng: &mut Rng) -> String {
    let mut user = format!("{} ", rng.hangul());
    user.extend(
        rng.poe_text(6)
            .chars()
            .filter(|c| !c.is_control() && !"/\\?#%".contains(*c)),
    );
    user
}

#[test]
fn browser_links_preserve_one_username_and_one_id() {
    check(0x2a05, |rng| {
        let reference = PobbinRef {
            user: (rng.below(3) != 0).then(|| safe_user(rng)),
            id: format!("A-_{}", rng.next()),
        };
        let raw = link::raw_url(&reference);
        assert!(raw.is_ascii());
        let browser = raw.strip_suffix("/raw").unwrap();
        assert_eq!(link::parse_pobbin_url(browser), Some(reference.clone()));
        let escape = rng.pick(&[
            "%2f", "%5c", "%2E%2e", "%00", "%25", "%3F", "%FF", "%23", "%",
        ]);
        let invalid = format!("https://pobb.in/u/{escape}/{}", reference.id);
        assert!(link::parse_pobbin_url(&invalid).is_none());
        assert!(link::parse_pobbin(&format!("{browser}?")).is_none());
    });
}

#[test]
fn a_code_contains_exactly_one_zlib_stream() {
    let mut bytes = compressed(b"");
    assert_eq!(decode(&STANDARD.encode(&bytes)), Ok(Vec::new()));
    bytes.push(0);
    assert_eq!(decode(&STANDARD.encode(bytes)), Err(PobError::Zlib));
}

#[test]
fn notes_require_a_complete_element_and_its_enclosing_document() {
    for xml in [
        "<PathOfBuilding/>",
        "<PathOfBuilding><Notes>x",
        "<PathOfBuilding><Notes>x</Notes>",
    ] {
        assert_eq!(notes::notes_text(xml.as_bytes()), None);
    }
    assert_eq!(
        notes::notes_text(b"<PathOfBuilding><Notes/></PathOfBuilding>"),
        Some(String::new())
    );
}

#[test]
fn note_limit_counts_decoded_characters_and_still_checks_the_end() {
    let prefix = "한".repeat(notes::MAX_NOTE_CHARS - 2);
    let start = format!("<PathOfBuilding><Notes>{prefix}&amp;<![CDATA[😀x]]>");
    assert!(notes::notes_text(start.as_bytes()).is_none());
    let complete = format!("{start}</Notes></PathOfBuilding>");
    assert_eq!(
        notes::notes_text(complete.as_bytes()),
        Some(format!("{prefix}&😀"))
    );
}
