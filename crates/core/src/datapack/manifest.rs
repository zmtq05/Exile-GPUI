//! The release manifest only names assets in the fixed data-pack release.

use serde::Deserialize;

use super::{DATAPACK_FORMAT, JsonObject};
use crate::{game::Game, patch::PatchVersion};

const MANIFEST_VERSION: u32 = 1;
const MAX_ZIP_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    manifest_version: u32,
    packs: Vec<JsonObject<Pack>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    pub game: Game,
    pub format_version: u32,
    pub patch: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    pub meta_sha256: String,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("데이터 팩 목록 형식이 올바르지 않습니다")]
    Invalid,
    #[error("선택한 게임의 데이터 팩이 없습니다")]
    Missing,
    #[error("새 데이터 팩을 사용하려면 앱을 업데이트하세요")]
    NeedsNewerApp,
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, ManifestError> {
        let JsonObject(manifest): JsonObject<Self> =
            serde_json::from_slice(bytes).map_err(|_| ManifestError::Invalid)?;
        if manifest.manifest_version != MANIFEST_VERSION
            || !manifest.packs.iter().all(|JsonObject(pack)| pack.valid())
        {
            return Err(ManifestError::Invalid);
        }
        Ok(manifest)
    }

    pub fn select(self, game: Game) -> Result<Pack, ManifestError> {
        let mut packs = self
            .packs
            .into_iter()
            .map(|JsonObject(pack)| pack)
            .filter(|pack| pack.game == game)
            .peekable();
        if packs.peek().is_none() {
            return Err(ManifestError::Missing);
        }
        packs
            .filter(|pack| pack.format_version <= DATAPACK_FORMAT)
            .max_by_key(|pack| pack.format_version)
            .ok_or(ManifestError::NeedsNewerApp)
    }
}

impl Pack {
    fn valid(&self) -> bool {
        self.format_version > 0
            && PatchVersion::parse(&self.patch).is_ok()
            && valid_file(&self.file)
            && (1..=MAX_ZIP_BYTES).contains(&self.size)
            && valid_hash(&self.sha256)
            && valid_hash(&self.meta_sha256)
    }
}

pub(crate) fn valid_file(file: &str) -> bool {
    !file.is_empty()
        && file != "."
        && !file.starts_with("..")
        && file
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

pub(crate) fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn pack(game: &str, format: u32) -> Value {
        json!({
            "game": game,
            "format_version": format,
            "patch": "3.30.0.4.3",
            "file": "datapack-poe1-f3-3.30.0.4.3-1a2b3c4d.zip",
            "size": 10,
            "sha256": "a".repeat(64),
            "meta_sha256": "a".repeat(64)
        })
    }

    fn manifest(packs: &[Value]) -> Result<Manifest, ManifestError> {
        Manifest::parse(
            &serde_json::to_vec(&json!({
                "manifest_version": 1,
                "packs": packs,
            }))
            .unwrap(),
        )
    }

    #[test]
    fn selects_highest_supported_format_for_game() {
        let manifest = manifest(&[
            pack("poe1", DATAPACK_FORMAT - 1),
            pack("poe1", DATAPACK_FORMAT + 1),
            pack("poe1", DATAPACK_FORMAT),
            pack("poe2", DATAPACK_FORMAT),
        ])
        .unwrap();
        let selected = manifest.select(Game::Poe1).unwrap();
        assert_eq!(selected.game, Game::Poe1);
        assert_eq!(selected.format_version, DATAPACK_FORMAT);
    }

    #[test]
    fn distinguishes_missing_game_from_newer_format() {
        let packs = [pack("poe2", DATAPACK_FORMAT + 1)];
        assert_eq!(
            manifest(&packs).unwrap().select(Game::Poe1).unwrap_err(),
            ManifestError::Missing
        );
        assert_eq!(
            manifest(&packs).unwrap().select(Game::Poe2).unwrap_err(),
            ManifestError::NeedsNewerApp
        );
    }

    #[test]
    fn rejects_unknown_fields_invalid_sizes_and_unsafe_names() {
        let mut entry = pack("poe1", DATAPACK_FORMAT);
        entry["url"] = json!("https://example.invalid/pack.zip");
        assert_eq!(manifest(&[entry]).unwrap_err(), ManifestError::Invalid);
        for size in [0, MAX_ZIP_BYTES + 1] {
            let mut entry = pack("poe1", DATAPACK_FORMAT);
            entry["size"] = json!(size);
            assert_eq!(manifest(&[entry]).unwrap_err(), ManifestError::Invalid);
        }
        for file in [
            "",
            ".",
            "..",
            "..pack.zip",
            "foo/bar.zip",
            "foo\\bar.zip",
            "a:b.zip",
            "a%.zip",
            "a?.zip",
            "a b.zip",
        ] {
            assert!(!valid_file(file), "{file}");
        }
        assert!(valid_file("datapack-poe1_f3.1.zip"));
    }
}
