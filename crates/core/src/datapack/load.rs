use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use super::gems::Gems;
use super::meta::{DATAPACK_FORMAT, Meta};
use super::names::Names;
use super::rewards::QuestRewards;
use super::tree_index::{Orbits, TreeIndex};
use super::vendor::VendorRewards;
use crate::ids::GemId;
use crate::patch::{PatchError, PatchVersion};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    #[error("데이터 팩 파일이 없습니다: {}", file.display())]
    Missing { file: PathBuf },
    #[error("데이터 팩 파일을 읽을 수 없습니다: {} ({message})", file.display())]
    Io { file: PathBuf, message: String },
    #[error("데이터 팩 JSON이 깨졌습니다: {}:{line}:{column} ({message})", file.display())]
    Parse {
        file: PathBuf,
        line: u32,
        column: u32,
        message: String,
    },
    #[error("데이터 팩 형식 {found}은 이 프로그램이 읽을 수 있는 {supported}보다 새롭습니다")]
    NewerFormat { found: u32, supported: u32 },
    #[error("데이터 팩 내용이 올바르지 않습니다: {} ({message})", file.display())]
    Invalid { file: PathBuf, message: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DataPack {
    pub dir: PathBuf,
    pub meta: Meta,
    pub names: Names,
    pub quest_rewards: QuestRewards,
    pub gems: Gems,
    /// Optional `game/regex_ko.json`; old packs without it use English names.
    pub regex_ko: BTreeSet<GemId>,
    pub vendor: Option<VendorRewards>,
    pub tree_index: Option<TreeIndex>,
    pub orbits: Option<Orbits>,
}

fn read_text(file: &Path) -> Result<String, LoadError> {
    fs::read_to_string(file).map_err(|e| match e.kind() {
        ErrorKind::NotFound => LoadError::Missing {
            file: file.to_owned(),
        },
        _ => LoadError::Io {
            file: file.to_owned(),
            message: e.to_string(),
        },
    })
}

fn parse<T: DeserializeOwned>(file: &Path, text: &str) -> Result<T, LoadError> {
    serde_json::from_str(text).map_err(|e| LoadError::Parse {
        file: file.to_owned(),
        line: e.line() as u32,
        column: e.column() as u32,
        message: e.to_string(),
    })
}

fn read_json<T: DeserializeOwned>(file: &Path) -> Result<T, LoadError> {
    parse(file, &read_text(file)?)
}

/// 파일이 없으면 `None`, 있으면 읽는다(깨졌으면 오류).
fn read_optional<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, LoadError> {
    match fs::metadata(file) {
        Ok(_) => read_json(file).map(Some),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(LoadError::Io {
            file: file.to_owned(),
            message: e.to_string(),
        }),
    }
}

impl DataPack {
    pub fn load(dir: &Path) -> Result<DataPack, LoadError> {
        let meta_file = dir.join("meta.json");
        let meta_text = read_text(&meta_file)?;
        // 새 형식은 필드가 달라 읽기 오류가 날 수 있으므로 번호부터 본다.
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&meta_text)
            && let Some(found) = v.get("format_version").and_then(|n| n.as_u64())
            && found > u64::from(DATAPACK_FORMAT)
        {
            return Err(LoadError::NewerFormat {
                found: u32::try_from(found).unwrap_or(u32::MAX),
                supported: DATAPACK_FORMAT,
            });
        }
        let meta: Meta = parse(&meta_file, &meta_text)?;
        if meta.format_version == 0 {
            return Err(LoadError::Invalid {
                file: meta_file,
                message: "데이터 팩 형식 0은 지원하지 않습니다".into(),
            });
        }

        let game = dir.join("game");
        let names = read_json(&game.join("names.json"))?;
        let quest_rewards = read_json(&game.join("quest_rewards.json"))?;
        let gems = read_json(&game.join("gems.json"))?;
        let regex_ko = read_optional(&game.join("regex_ko.json"))?.unwrap_or_default();

        let guide = dir.join("guide");
        if !guide.is_dir() {
            return Err(LoadError::Missing { file: guide });
        }

        let vendor_dir = dir.join("vendor");
        let vendor = if vendor_dir.is_dir() {
            Some(read_json(&vendor_dir.join("vendor_rewards.ko.json"))?)
        } else {
            None
        };

        let tree_dir = dir.join("tree");
        let (mut tree_index, mut orbits) = (None, None);
        if tree_dir.is_dir() {
            let index_file = tree_dir.join("index.json");
            tree_index = read_optional::<TreeIndex>(&index_file)?;
            if let Some(index) = &tree_index
                && let Some((version, entry)) = index
                    .versions
                    .iter()
                    .find(|(_, entry)| !entry.has_relative_file())
            {
                return Err(LoadError::Invalid {
                    file: index_file,
                    message: format!(
                        "트리 버전 {version}의 파일 경로가 올바르지 않습니다: {}",
                        entry.file
                    ),
                });
            }
            let file = tree_dir.join("orbits.json");
            orbits = read_optional::<Orbits>(&file)?;
            if let Some(o) = &orbits {
                for (key, want, got) in [("16", 16, o.o16.len()), ("40", 40, o.o40.len())] {
                    if got != want {
                        return Err(LoadError::Invalid {
                            file,
                            message: format!(
                                "\"{key}\" 배열 길이는 {want}이어야 하는데 {got}입니다"
                            ),
                        });
                    }
                }
            }
        }

        Ok(DataPack {
            dir: dir.to_owned(),
            meta,
            names,
            quest_rewards,
            gems,
            regex_ko,
            vendor,
            tree_index,
            orbits,
        })
    }

    pub fn patch(&self) -> Result<PatchVersion, PatchError> {
        PatchVersion::parse(&self.meta.patch)
    }
}
