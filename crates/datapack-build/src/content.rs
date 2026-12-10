use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::{Component, Path};

use anyhow::{Context, ensure};
use exile_core::guide::sources::file_hash;
use serde::Deserialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::staging::check_file;

pub(crate) const VENDOR_JSON: &str = "vendor/vendor_rewards.ko.json";
pub(crate) const VENDOR_NOTICE: &str = "vendor/LICENSE-vendor-data";
pub(crate) const POB_NOTICE: &str = "NOTICE-PathOfBuilding.txt";
const ID_DIFF_FILES: [&str; 2] = ["game/names.json", "game/gems.json"];
const ID_DIFF_SAMPLES: usize = 10;

pub(crate) struct ContentHashes<'a> {
    files: &'a BTreeMap<String, String>,
    vendor_hash: Option<String>,
}

impl<'a> ContentHashes<'a> {
    pub(crate) fn read(root: &Path, files: &'a BTreeMap<String, String>) -> anyhow::Result<Self> {
        let vendor_hash = files
            .contains_key(VENDOR_JSON)
            .then(|| {
                let path = root.join(VENDOR_JSON);
                let read = || normalize_vendor_hash(&fs::read(&path)?);
                read().with_context(|| format!("상인 자료 읽기 실패: {}", path.display()))
            })
            .transpose()?;
        Ok(Self { files, vendor_hash })
    }

    fn read_verified(root: &Path, files: &'a BTreeMap<String, String>) -> anyhow::Result<Self> {
        let mut vendor_json = None;
        for (relative, expected) in files {
            ensure!(
                Path::new(relative)
                    .components()
                    .all(|part| matches!(part, Component::Normal(_))),
                "잘못된 팩 파일 경로: {} / {relative}",
                root.display()
            );
            let path = root.join(relative);
            let read_error = || format!("팩 파일 읽기 실패: {}", path.display());
            check_file(&path).with_context(read_error)?;
            let matches = if relative == VENDOR_JSON {
                let bytes = fs::read(&path).with_context(read_error)?;
                let matches = hash_bytes(&bytes) == *expected;
                vendor_json = Some(bytes);
                matches
            } else {
                let hex = file_hash(&path).with_context(read_error)?;
                expected.strip_prefix("sha256:") == Some(hex.as_str())
            };
            ensure!(matches, "팩 파일 해시 불일치: {}", path.display());
        }
        let vendor_hash = vendor_json
            .as_deref()
            .map(normalize_vendor_hash)
            .transpose()
            .with_context(|| {
                format!("상인 자료 검사 실패: {}", root.join(VENDOR_JSON).display())
            })?;
        Ok(Self { files, vendor_hash })
    }

    fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files.iter().filter_map(|(path, hash)| {
            let path = path.as_str();
            let hash = match path {
                "meta.json"
                | "NOTICE-GGG.txt"
                | "NOTICE-exile-leveling.txt"
                | POB_NOTICE
                | VENDOR_NOTICE => return None,
                VENDOR_JSON => self.vendor_hash.as_deref()?,
                _ => hash.as_str(),
            };
            Some((path, hash))
        })
    }

    pub(crate) fn id(&self) -> String {
        let mut digest = Sha256::new();
        for (path, hash) in self.iter() {
            digest.update(path.as_bytes());
            digest.update(b"\t");
            digest.update(hash.as_bytes());
            digest.update(b"\n");
        }
        let digest = digest.finalize();
        format!(
            "{:02x}{:02x}{:02x}{:02x}",
            digest[0], digest[1], digest[2], digest[3]
        )
    }
}

fn normalize_vendor_hash(bytes: &[u8]) -> anyhow::Result<String> {
    let mut value: serde_json::Value = serde_json::from_slice(bytes)?;
    value
        .as_object_mut()
        .context("상인 자료가 JSON 객체가 아닙니다")?
        .remove("fetched_at");
    value.sort_all_objects();
    Ok(hash_bytes(&serde_json::to_vec(&value)?))
}

fn hash_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hash = String::with_capacity(7 + 2 * digest.len());
    hash.push_str("sha256:");
    for byte in digest {
        write!(hash, "{byte:02x}").expect("문자열 쓰기는 실패하지 않습니다");
    }
    hash
}

#[derive(Deserialize)]
struct DiffMeta {
    patch: String,
    files: BTreeMap<String, String>,
}

fn read_meta(root: &Path) -> anyhow::Result<DiffMeta> {
    let path = root.join("meta.json");
    let read = || -> anyhow::Result<DiffMeta> {
        check_file(&path)?;
        Ok(serde_json::from_slice(&fs::read(&path)?)?)
    };
    read().with_context(|| format!("팩 메타데이터 읽기 실패: {}", path.display()))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct IdChanges {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

fn id_groups<'a>(
    file: &str,
    value: &'a Value,
) -> anyhow::Result<BTreeMap<&'a str, &'a Map<String, Value>>> {
    let object = value
        .as_object()
        .context("최상위 값이 JSON 객체가 아닙니다")?;
    if file == "game/gems.json" {
        return Ok(BTreeMap::from([("gems", object)]));
    }
    object
        .iter()
        .map(|(group, value)| {
            let entries = value
                .as_object()
                .with_context(|| format!("{group} 묶음이 JSON 객체가 아닙니다"))?;
            Ok((group.as_str(), entries))
        })
        .collect()
}

/// names.json은 최상위 키(WorldAreas 등)별로, gems.json은 "gems" 한 묶음으로 Id를 비교한다.
/// 형식 구조체(`Names`, deny_unknown_fields) 대신 JSON 값으로 읽어 팩 형식이 달라도 비교한다.
pub(crate) fn id_changes(
    file: &str,
    old: &Value,
    new: &Value,
) -> anyhow::Result<BTreeMap<String, IdChanges>> {
    let old = id_groups(file, old).with_context(|| format!("이전 팩 파일 구조 오류: {file}"))?;
    let new = id_groups(file, new).with_context(|| format!("새 팩 파일 구조 오류: {file}"))?;
    let empty = Map::new();
    let mut differences = BTreeMap::new();

    for group in old
        .keys()
        .chain(new.keys().filter(|key| !old.contains_key(*key)))
    {
        let before = old.get(group).copied().unwrap_or(&empty);
        let after = new.get(group).copied().unwrap_or(&empty);
        let mut changes = IdChanges::default();
        for (id, value) in before {
            match after.get(id) {
                None => changes.removed.push(id.clone()),
                Some(new_value) if value != new_value => changes.changed.push(id.clone()),
                Some(_) => {}
            }
        }
        changes
            .added
            .extend(after.keys().filter(|id| !before.contains_key(*id)).cloned());
        if changes != IdChanges::default() {
            changes.added.sort_unstable();
            changes.removed.sort_unstable();
            changes.changed.sort_unstable();
            differences.insert((*group).to_owned(), changes);
        }
    }
    Ok(differences)
}

fn read_id_json(path: &Path, expected: &str) -> anyhow::Result<Value> {
    let read_error = || format!("팩 JSON 읽기 실패: {}", path.display());
    check_file(path).with_context(read_error)?;
    let bytes = fs::read(path).with_context(read_error)?;
    ensure!(
        hash_bytes(&bytes) == expected,
        "팩 파일 해시 불일치: {}",
        path.display()
    );
    serde_json::from_slice(&bytes).with_context(read_error)
}

fn print_id_changes(group: &str, changes: &IdChanges) {
    println!(
        "  {group}: 추가 {}, 삭제 {}, 변경 {}",
        changes.added.len(),
        changes.removed.len(),
        changes.changed.len(),
    );
    for (label, ids) in [
        ("추가", &changes.added),
        ("삭제", &changes.removed),
        ("변경", &changes.changed),
    ] {
        if ids.is_empty() {
            continue;
        }
        let sample_count = ids.len().min(ID_DIFF_SAMPLES);
        let samples = ids[..sample_count].join(", ");
        if ids.len() > sample_count {
            println!(
                "    {label}: {samples}, … 외 {}개",
                ids.len() - sample_count
            );
        } else {
            println!("    {label}: {samples}");
        }
    }
}

pub fn diff(old: &Path, new: &Path) -> anyhow::Result<()> {
    let old_meta = read_meta(old)?;
    let new_meta = read_meta(new)?;
    let old_hashes = ContentHashes::read_verified(old, &old_meta.files)?;
    let new_hashes = ContentHashes::read_verified(new, &new_meta.files)?;
    println!("자료 패치: {} → {}", old_meta.patch, new_meta.patch);

    let mut changed = 0;
    let mut new_files = new_hashes.iter().peekable();
    for (path, old_hash) in old_hashes.iter() {
        while let Some((new_path, _)) = new_files.next_if(|(new_path, _)| *new_path < path) {
            println!("추가: {new_path}");
            changed += 1;
        }
        let new_hash = new_files
            .next_if(|(new_path, _)| *new_path == path)
            .map(|(_, hash)| hash);
        let change = match new_hash {
            None => "삭제",
            Some(hash) if hash != old_hash => "변경",
            Some(_) => continue,
        };
        println!("{change}: {path}");
        if let Some(new_hash) = new_hash
            && ID_DIFF_FILES.contains(&path)
        {
            let old_json = read_id_json(&old.join(path), old_hash)?;
            let new_json = read_id_json(&new.join(path), new_hash)?;
            for (group, changes) in id_changes(path, &old_json, &new_json)? {
                print_id_changes(&group, &changes);
            }
        }
        changed += 1;
    }
    for (path, _) in new_files {
        println!("추가: {path}");
        changed += 1;
    }

    let old_id = old_hashes.id();
    if changed == 0 {
        println!("내용 같음 ({old_id})");
    } else {
        println!("바뀐 파일 {changed}개 ({old_id} → {})", new_hashes.id());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_json_rejects_file_changed_after_manifest_verification() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("game")).unwrap();
        for relative in ID_DIFF_FILES {
            let path = root.path().join(relative);
            let original = b"{}";
            fs::write(&path, original).unwrap();
            let files = BTreeMap::from([(relative.to_owned(), hash_bytes(original))]);
            let hashes = ContentHashes::read_verified(root.path(), &files).unwrap();
            let expected = &hashes.files[relative];
            assert_eq!(
                read_id_json(&path, expected).unwrap(),
                serde_json::json!({})
            );

            fs::write(&path, br#"{"changed":{}}"#).unwrap();
            let error = read_id_json(&path, expected).unwrap_err().to_string();
            assert!(error.contains("팩 파일 해시 불일치"), "{error}");
            assert!(error.contains(&path.display().to_string()), "{error}");
        }
    }
}
