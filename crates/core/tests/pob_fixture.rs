use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use flate2::read::ZlibDecoder;
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn fixture(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pob")
            .join(name),
    )
    .unwrap_or_else(|error| panic!("fixture {name}: {error}"))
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
            _ => {}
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
fn fixture_is_witch_elementalist_92_with_nine_sets_and_specs() {
    let elements = elements();
    let build = &elements.iter().find(|(name, _)| name == "Build").unwrap().1;
    assert_eq!(build["className"], "Witch");
    assert_eq!(build["ascendClassName"], "Elementalist");
    assert_eq!(build["level"], "92");
    assert_eq!(
        elements
            .iter()
            .filter(|(name, _)| name == "SkillSet")
            .count(),
        9
    );
    assert_eq!(
        elements.iter().filter(|(name, _)| name == "Spec").count(),
        9
    );
}

#[test]
fn fixture_ids_and_active_id_are_hand_checked() {
    let elements = elements();
    let ids: Vec<_> = elements
        .iter()
        .filter(|(name, _)| name == "SkillSet")
        .map(|(_, attributes)| attributes["id"].as_str())
        .collect();
    assert_eq!(ids, ["6", "7", "8", "4", "5", "1", "3", "2", "9"]);
    let skills = &elements
        .iter()
        .find(|(name, _)| name == "Skills")
        .unwrap()
        .1;
    assert_eq!(skills["activeSkillSet"], "1");
    let manifest: Value = serde_json::from_slice(&fixture("manifest.json")).unwrap();
    assert_eq!(
        manifest["skill_set_ids"],
        serde_json::json!([6, 7, 8, 4, 5, 1, 3, 2, 9])
    );
    assert_eq!(manifest["active_skill_set"], 1);
    assert_eq!(manifest["spec_count"], 9);
    assert_eq!(manifest["class"], "Witch");
    assert_eq!(manifest["ascendancy"], "Elementalist");
    assert_eq!(manifest["level"], 92);
    assert_eq!(manifest["source_id"], "6vplBhXTp6SQ");
    assert_eq!(
        elements.iter().filter(|(name, _)| name == "Skill").count(),
        58
    );
    assert_eq!(
        elements.iter().filter(|(name, _)| name == "Gem").count(),
        170
    );
    assert_eq!(
        elements
            .iter()
            .filter(|(name, attributes)| name == "Gem" && attributes["enabled"] == "false")
            .count(),
        6
    );
}

#[test]
fn all_four_encodings_have_identical_xml_bytes() {
    let xml = fixture("fixed_build.xml");
    for (name, engine) in [
        ("urlsafe_padded.txt", URL_SAFE),
        ("urlsafe_unpadded.txt", URL_SAFE_NO_PAD),
        ("standard_padded.txt", STANDARD),
        ("standard_unpadded.txt", STANDARD_NO_PAD),
    ] {
        let encoded = fixture(name);
        let compressed = engine.decode(&encoded).unwrap();
        assert_eq!(engine.encode(&compressed).as_bytes(), encoded);
        assert_eq!(encoded.ends_with(b"="), name.ends_with("_padded.txt"));
        let mut decoded = Vec::new();
        ZlibDecoder::new(compressed.as_slice())
            .read_to_end(&mut decoded)
            .unwrap();
        assert!(decoded == xml, "{name}: decoded XML bytes differ");
    }
}

#[test]
fn whitespace_variant_changes_only_outer_ascii_space() {
    let bytes = fixture("with_whitespace.txt");
    let plain = fixture("urlsafe_unpadded.txt");
    assert_eq!(
        bytes
            .strip_prefix(b" \r\n\t")
            .unwrap()
            .strip_suffix(b"\t\r\n ")
            .unwrap(),
        plain
    );
    assert_eq!(bytes.trim_ascii(), plain);
}

#[test]
fn fixture_hash_matches_sanitized_bytes() {
    let manifest: Value = serde_json::from_slice(&fixture("manifest.json")).unwrap();
    let hash: String = Sha256::digest(fixture("fixed_build.xml"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(manifest["sanitized_sha256"], hash);
    assert_ne!(
        hash,
        "4ba63828eec897dc8ea1dcced28b91fade58ed719bc3086a021b4fa778e53bf6"
    );
}

#[test]
fn corrupt_variants_fail_at_distinct_layers() {
    let corrupt = fixture("corrupt_base64.txt");
    assert_eq!(corrupt[8], b'!');
    assert!(URL_SAFE_NO_PAD.decode(&corrupt).is_err());
    let compressed = URL_SAFE_NO_PAD.decode(fixture("corrupt_zlib.txt")).unwrap();
    assert!(
        ZlibDecoder::new(compressed.as_slice())
            .read_to_end(&mut Vec::new())
            .is_err()
    );
}

#[test]
fn approved_links_are_offline_syntax_fixtures() {
    let links = String::from_utf8(fixture("pobbin_links.txt")).unwrap();
    assert_eq!(
        links.lines().collect::<Vec<_>>(),
        [
            "https://pobb.in/L2ZCWSyaCPpa",
            "https://pobb.in/6vplBhXTp6SQ",
        ]
    );
}
