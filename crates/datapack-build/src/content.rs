use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::{Component, Path};

use anyhow::{Context, ensure};
use exile_core::guide::sources::file_hash;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub(crate) const VENDOR_JSON: &str = "vendor/vendor_rewards.ko.json";
pub(crate) const VENDOR_NOTICE: &str = "vendor/LICENSE-vendor-data";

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
            // 배포 자료가 그대로라면 패치 번호·도구 판·받은 시각은 내용 비교에서 뺀다.
            let hash = match path {
                "meta.json" | "NOTICE-GGG.txt" | "NOTICE-exile-leveling.txt" | VENDOR_NOTICE => {
                    return None;
                }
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
    let read = || -> anyhow::Result<DiffMeta> { Ok(serde_json::from_slice(&fs::read(&path)?)?) };
    read().with_context(|| format!("팩 메타데이터 읽기 실패: {}", path.display()))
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
        let change = match new_files.next_if(|(new_path, _)| *new_path == path) {
            None => "삭제",
            Some((_, hash)) if hash != old_hash => "변경",
            Some(_) => continue,
        };
        println!("{change}: {path}");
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
