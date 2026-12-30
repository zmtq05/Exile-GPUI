use super::harness::{Rng, check};
use exile_core::datapack::install::{
    InstallCancellation, InstallError, extract_and_install, validate_archive,
};
use exile_core::datapack::manifest::{Manifest, ManifestError, Pack};
use exile_core::datapack::{DATAPACK_FORMAT, DataPack, LoadError, Meta, Names};
use exile_core::game::Game;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Seek, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const MAX_BYTES: u64 = 1024 * 1024 * 1024;
const FIELDS: [&str; 7] = [
    "game",
    "format_version",
    "patch",
    "file",
    "size",
    "sha256",
    "meta_sha256",
];

fn pack_entry(game: Game, format: u32, id: u64) -> Value {
    json!({
        "game": game, "format_version": format, "patch": format!("3.{}", id as u32),
        "file": format!("pack-{}_{id}.zip", game.token()), "size": 1 + id % MAX_BYTES,
        "sha256": format!("{id:064x}"), "meta_sha256": format!("{id:064X}"),
    })
}

fn manifest(packs: &[Value]) -> Vec<u8> {
    serde_json::to_vec(&json!({"manifest_version": 1, "packs": packs})).unwrap()
}

#[test]
fn manifest_selects_the_highest_compatible_format_for_each_game() {
    check(0x6a01, |rng| {
        let packs = rng.sequence(6, |rng| {
            let version = 1 + rng.below(DATAPACK_FORMAT as usize + 2) as u32;
            pack_entry(rng.pick(&Game::ALL), version, rng.next())
        });
        let bytes = manifest(&packs);
        for game in Game::ALL {
            let versions: Vec<_> = packs
                .iter()
                .filter(|p| p["game"] == game.token())
                .map(|p| p["format_version"].as_u64().unwrap() as u32)
                .collect();
            let result = Manifest::parse(&bytes).unwrap().select(game);
            if versions.is_empty() {
                assert_eq!(result.unwrap_err(), ManifestError::Missing);
            } else if let Some(best) = versions.into_iter().filter(|&v| v <= DATAPACK_FORMAT).max()
            {
                let selected = result.unwrap();
                assert_eq!((selected.game, selected.format_version), (game, best));
                assert!(packs.iter().any(|p| p["file"] == selected.file
                    && p["game"] == game.token()
                    && p["format_version"] == best
                    && p["patch"] == selected.patch
                    && p["size"] == selected.size
                    && p["sha256"] == selected.sha256
                    && p["meta_sha256"] == selected.meta_sha256));
            } else {
                assert_eq!(result.unwrap_err(), ManifestError::NeedsNewerApp);
            }
        }
        let cut = rng.below(bytes.len());
        assert_eq!(
            Manifest::parse(&bytes[..cut]).unwrap_err(),
            ManifestError::Invalid
        );
    });
}

fn invalid_field(rng: &mut Rng, key: &str) -> Value {
    match key {
        "game" => json!(rng.pick(&["POE2", "", "poe3", "poe1 "])),
        "format_version" => json!(rng.pick(&[0_i64, -1, 4_294_967_296])),
        "patch" => json!(rng.pick(&["", ".", "1", "2.", ".2", "1..2", "2.-1", "3.4294967296"])),
        "file" => json!(format!(
            "a{}b.zip",
            rng.pick(&['/', '\\', '\0', ':', '?', ' ', '%', '한'])
        )),
        "size" => json!(rng.pick(&[0, MAX_BYTES + 1, u64::MAX])),
        "sha256" | "meta_sha256" => Value::String(match rng.below(4) {
            0 => "0".repeat(63),
            1 => "a".repeat(65),
            2 => "g".repeat(64),
            _ => "한".repeat(21) + "a",
        }),
        _ => unreachable!(),
    }
}

#[test]
fn malformed_pack_fields_are_invalid_even_when_another_entry_is_valid() {
    check(0x6a02, |rng| {
        let good = pack_entry(Game::Poe1, DATAPACK_FORMAT, rng.next());
        let mut bad = pack_entry(Game::Poe2, DATAPACK_FORMAT + 1, rng.next());
        let field = rng.pick(&FIELDS);
        match rng.below(4) {
            0 => {
                bad.as_object_mut().unwrap().remove(field);
            }
            1 => bad[field] = Value::Null,
            2 => bad[field] = invalid_field(rng, field),
            _ => bad["unknown"] = Value::Bool(true),
        }
        let bytes = manifest(&[good, bad]);
        assert_eq!(
            Manifest::parse(&bytes).unwrap_err(),
            ManifestError::Invalid,
            "{field}"
        );
    });
}

#[test]
fn manifest_requires_named_fields_at_both_levels() {
    let pack = pack_entry(Game::Poe1, 1, 1);
    let positional: Vec<_> = FIELDS.iter().map(|k| &pack[*k]).collect();
    let repeated_key = String::from_utf8(manifest(std::slice::from_ref(&pack)))
        .unwrap()
        .replace("\"size\":2", "\"size\":2,\"size\":2");
    for bytes in [
        b"[1,[]]".to_vec(),
        manifest(&[json!(positional)]),
        repeated_key.into_bytes(),
        br#"{"manifest_version":1,"manifest_version":1,"packs":[]}"#.to_vec(),
        br#"{"manifest_version":1}"#.to_vec(),
        br#"{"packs":[]}"#.to_vec(),
        br#"{"manifest_version":2,"packs":[]}"#.to_vec(),
        br#"{"manifest_version":1,"packs":null}"#.to_vec(),
    ] {
        assert_eq!(
            Manifest::parse(&bytes).unwrap_err(),
            ManifestError::Invalid,
            "{bytes:?}"
        );
    }
}

fn metadata() -> Meta {
    serde_json::from_str(include_str!("../fixtures/datapack-mini/meta.json")).unwrap()
}

#[test]
fn metadata_round_trips_unicode_and_requires_all_non_legacy_fields() {
    let fixture = metadata();
    check(0x6a03, |rng| {
        let mut meta = fixture.clone();
        meta.game = rng.pick(&Game::ALL);
        meta.tool_version = rng.poe_text(9);
        meta.guide_source.exile_leveling = (rng.below(2) == 0).then(|| rng.poe_text(3));
        meta.tree_tags = rng.sequence(4, |rng| rng.poe_text(3));
        let bytes = serde_json::to_vec(&meta).unwrap();
        assert_eq!(serde_json::from_slice::<Meta>(&bytes).unwrap(), meta);
        assert!(serde_json::from_slice::<Meta>(&bytes[..rng.below(bytes.len())]).is_err());
        let mut value = serde_json::to_value(&meta).unwrap();
        let key = rng.pick(&[
            "format_version",
            "game",
            "patch",
            "tool_version",
            "extractor",
            "schema_hash",
            "index_hash",
            "wiki_fetched_at",
            "tree_tags",
            "guide_source",
            "files",
        ]);
        value.as_object_mut().unwrap().remove(key).unwrap();
        match key {
            "game" => meta.game = Game::Poe1,
            "wiki_fetched_at" => meta.wiki_fetched_at = None,
            _ => {
                assert!(serde_json::from_value::<Meta>(value).is_err(), "{key}");
                return;
            }
        }
        assert_eq!(serde_json::from_value::<Meta>(value).unwrap(), meta);
    });
}

pub(super) fn hash(bytes: &[u8]) -> String {
    let mut digest = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(digest, "{byte:02x}").unwrap();
    }
    digest
}

pub(super) fn members() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([
        (
            "game/names.json",
            serde_json::to_vec(&Names::default()).unwrap(),
        ),
        ("game/gems.json", b"{}".to_vec()),
        ("extra/자료.txt", b"fixture".to_vec()),
    ])
}

pub(super) fn inventory(entries: &BTreeMap<&str, Vec<u8>>) -> Meta {
    Meta {
        game: Game::Poe2,
        format_version: 1,
        files: entries
            .iter()
            .map(|(name, data)| (name.to_string(), format!("sha256:{}", hash(data))))
            .collect(),
        ..metadata()
    }
}

pub(super) fn archive(entries: &BTreeMap<&str, Vec<u8>>, method: CompressionMethod) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(method);
    for (name, data) in entries {
        writer
            .start_file(format!("datapack-poe2/{name}"), options)
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn zip_metadata_and_contents_are_checked_independently() {
    use InstallError::{Archive, Integrity, InvalidPack, NewerFormat};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("pack.zip");
    let valid = members();
    let meta = inventory(&valid);
    let bytes = serde_json::to_vec(&meta).unwrap();
    let digest = hash(&bytes);
    for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
        let mut entries = valid.clone();
        entries.insert("meta.json", bytes.clone());
        let zip = archive(&entries, method);
        fs::write(&path, &zip).unwrap();
        assert_eq!(
            validate_archive(&path, &meta, &digest.to_ascii_uppercase()),
            Ok(())
        );
        assert_eq!(
            validate_archive(&path, &meta, &"0".repeat(64)),
            Err(Integrity)
        );
        let mut other = meta.clone();
        other.patch.push_str(".1");
        assert_eq!(validate_archive(&path, &other, &digest), Err(Integrity));

        for cut in [0, 1, zip.len() / 2, zip.len() - 1] {
            fs::write(&path, &zip[..cut]).unwrap();
            assert_eq!(validate_archive(&path, &meta, &digest), Err(Archive));
        }

        for (key, reason) in [
            ("meta.json", Integrity),
            ("game/names.json", InvalidPack),
            ("game/gems.json", InvalidPack),
            ("extra/자료.txt", Integrity),
        ] {
            let mut changed = entries.clone();
            changed.remove(key).unwrap();
            fs::write(&path, archive(&changed, method)).unwrap();
            assert_eq!(
                validate_archive(&path, &meta, &digest).as_ref(),
                Err(&reason),
                "missing {key}"
            );
            changed.insert(key, vec![0xff]);
            fs::write(&path, archive(&changed, method)).unwrap();
            assert_eq!(
                validate_archive(&path, &meta, &digest),
                Err(reason),
                "damaged {key}"
            );
        }

        for (key, value, reason) in [
            ("format_version", json!(0), InvalidPack),
            ("format_version", json!(DATAPACK_FORMAT + 1), NewerFormat),
            ("files", json!({}), Integrity),
            ("patch", json!("1."), InvalidPack),
            ("guide_source", Value::Null, InvalidPack),
        ] {
            let mut json = serde_json::to_value(&meta).unwrap();
            json[key] = value;
            let encoded = serde_json::to_vec(&json).unwrap();
            let expected = hash(&encoded);
            entries.insert("meta.json", encoded);
            fs::write(&path, archive(&entries, method)).unwrap();
            assert_eq!(
                validate_archive(&path, &meta, &expected),
                Err(reason),
                "{key}"
            );
        }
    }
}

#[test]
fn member_hash_digits_have_the_same_case_rules_as_the_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("pack.zip");
    let entries = members();
    for name in entries.keys() {
        let mut meta = inventory(&entries);
        meta.files.insert(
            name.to_string(),
            format!("sha256:{}", hash(&entries[name]).to_uppercase()),
        );
        let encoded = serde_json::to_vec(&meta).unwrap();
        let mut contents = entries.clone();
        contents.insert("meta.json", encoded.clone());
        fs::write(&path, archive(&contents, CompressionMethod::Stored)).unwrap();
        assert_eq!(
            validate_archive(&path, &meta, &hash(&encoded)),
            Ok(()),
            "{name}"
        );
        let untagged = hash(&entries[name]);
        meta.files.insert(name.to_string(), untagged);
        let encoded = serde_json::to_vec(&meta).unwrap();
        contents.insert("meta.json", encoded.clone());
        fs::write(&path, archive(&contents, CompressionMethod::Stored)).unwrap();
        assert!(
            validate_archive(&path, &meta, &hash(&encoded)).is_err(),
            "{name}"
        );
    }
}

#[test]
fn cancellation_and_metadata_disagreement_never_replace_the_live_pack() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("pack.zip");
    let live = tmp.path().join("datapack-poe2");
    let mut entries = members();
    let meta = inventory(&entries);
    let raw = serde_json::to_vec(&meta).unwrap();
    entries.insert("meta.json", raw.clone());
    let bytes = archive(&entries, CompressionMethod::Stored);
    let mut pack = Pack {
        game: meta.game,
        format_version: meta.format_version,
        patch: meta.patch.clone(),
        file: "pack.zip".into(),
        size: bytes.len() as u64,
        sha256: hash(&bytes),
        meta_sha256: hash(&raw),
    };
    fs::write(&path, bytes).unwrap();
    let install = |pack: &Pack, cancel: &InstallCancellation| {
        extract_and_install(tmp.path(), &path, pack, cancel)
    };
    let committed = InstallCancellation::default();
    install(&pack, &committed).unwrap();
    assert!(committed.is_committing());
    assert!(!committed.request_cancel());
    assert_eq!(DataPack::load(&live, Game::Poe2).unwrap().meta, meta);
    let marker = live.join("marker");
    fs::write(&marker, b"existing").unwrap();
    let cancelled = InstallCancellation::default();
    assert!(cancelled.request_cancel());
    assert_eq!(install(&pack, &cancelled), Err(InstallError::Cancelled));
    assert!(cancelled.is_cancelled());
    assert_eq!(fs::read(&marker).unwrap(), b"existing");
    pack.patch.push_str(".1");
    let rejected = InstallCancellation::default();
    assert_eq!(install(&pack, &rejected), Err(InstallError::Integrity));
    assert!(!rejected.is_committing());
    assert_eq!(fs::read(&marker).unwrap(), b"existing");
    assert_eq!(DataPack::load(&live, Game::Poe2).unwrap().meta, meta);
}

#[test]
fn partial_metadata_distinguishes_other_games_new_formats_and_damaged_files() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("meta.json");
    for (bytes, damaged) in [
        (&b"{"[..], true),
        (&b"\xff"[..], true),
        (&b"{}"[..], true),
        (br#"{"game":"poe1","format_version":1}"#, false),
        (br#"{"game":"poe2","format_version":4294967296}"#, false),
    ] {
        fs::write(&path, bytes).unwrap();
        let err = DataPack::load(tmp.path(), Game::Poe2).unwrap_err();
        assert_eq!(err.is_damaged(), damaged, "{err}");
        if !damaged {
            assert!(matches!(
                err,
                LoadError::GameMismatch { .. } | LoadError::NewerFormat { .. }
            ));
        }
    }
}

#[test]
fn positional_metadata_is_not_a_named_data_pack() {
    let tmp = tempfile::tempdir().unwrap();
    let entries = members();
    let meta = inventory(&entries);
    for (member, contents) in entries {
        let path = tmp.path().join(member);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let path = tmp.path().join("meta.json");
    fs::write(&path, serde_json::to_vec(&meta).unwrap()).unwrap();
    assert_eq!(DataPack::load(tmp.path(), Game::Poe2).unwrap().meta, meta);
    let mut nested = serde_json::to_value(&meta).unwrap();
    nested["guide_source"] = json!([meta.guide_source.exile_leveling, meta.guide_source.repo]);
    let positional = json!([
        meta.format_version,
        meta.game,
        meta.patch,
        meta.tool_version,
        meta.extractor,
        meta.schema_hash,
        meta.index_hash,
        meta.wiki_fetched_at,
        meta.tree_tags,
        meta.guide_source,
        meta.files
    ]);
    for value in [positional, nested] {
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(matches!(DataPack::load(tmp.path(), Game::Poe2),
            Err(LoadError::Parse {file, ..}) if file == path));
    }
}

#[test]
fn zip_validation_distinguishes_truncation_bad_inventory_and_invalid_json() {
    use InstallError::{Archive, Integrity, InvalidPack};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sample.zip");
    let mut sample = fs::File::create(&path).unwrap();
    let template = members();
    let original = inventory(&template);
    check(0x6a04, |rng| {
        let mut entries = template.clone();
        let extra = "extra/자료.txt";
        let data = rng.poe_text(8).into_bytes();
        let mut meta = original.clone();
        meta.files
            .insert(extra.into(), format!("sha256:{}", hash(&data)));
        entries.insert(extra, data);
        meta.patch = format!("1.{}", rng.next() as u32);
        meta.tool_version = rng.poe_text(5);
        let mut document = serde_json::to_value(&meta).unwrap();
        let mutation = rng.below(6);
        let expected = match mutation {
            0 => Err(Archive),
            1 => {
                let key = rng.pick(&[
                    "tool_version",
                    "patch",
                    "guide_source",
                    "tree_tags",
                    "files",
                ]);
                document.as_object_mut().unwrap().remove(key);
                Err(InvalidPack)
            }
            2 => {
                let file = entries.get_mut(extra).unwrap();
                file.push(0);
                Err(Integrity)
            }
            3 => {
                document["files"].as_object_mut().unwrap().remove(extra);
                Err(Integrity)
            }
            4 => {
                entries.remove(extra);
                Err(Integrity)
            }
            _ => Ok(()),
        };
        let encoded = serde_json::to_vec(&document).unwrap();
        let digest = hash(&encoded);
        entries.insert("meta.json", encoded);
        let mut bytes = archive(&entries, CompressionMethod::Stored);
        if mutation == 0 {
            bytes.truncate(rng.below(bytes.len()));
        }
        sample.rewind().unwrap();
        sample.write_all(&bytes).unwrap();
        sample.set_len(bytes.len() as u64).unwrap();
        assert_eq!(
            validate_archive(&path, &meta, &digest),
            expected,
            "mutation {mutation}"
        );
    });
}
