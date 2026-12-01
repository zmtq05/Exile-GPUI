use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use super::gems::Gems;
use super::items::{BaseEntry, Items};
use super::meta::{DATAPACK_FORMAT, Meta};
use super::names::Names;
use super::rewards::QuestRewards;
use super::tree_index::{Orbits, TreeChanges, TreeIndex};
use super::vendor::VendorRewards;
use crate::game::Game;
use crate::ids::{GemId, ItemClassId};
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
    #[error("데이터 팩의 게임이 설정과 다릅니다: {} (기대: {}, 팩: {})", file.display(), expected.label(), found.label())]
    GameMismatch {
        file: PathBuf,
        expected: Game,
        found: Game,
    },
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
    /// Item names and defences from format 3. The lookup indexes are built at load time.
    pub items: Items,
    base_id_by_ko: BTreeMap<String, String>,
    unique_index_by_ko: BTreeMap<String, usize>,
    /// Optional `game/regex_ko.json`; old packs without it use English names.
    pub regex_ko: BTreeSet<GemId>,
    pub vendor: Option<VendorRewards>,
    pub tree_index: Option<TreeIndex>,
    pub orbits: Option<Orbits>,
    /// Optional `tree/changes.json`; its `target` is always in `tree_index`.
    pub tree_changes: Option<TreeChanges>,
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
    pub fn load(dir: &Path, expected_game: Game) -> Result<Self, LoadError> {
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
        if meta.game != expected_game {
            return Err(LoadError::GameMismatch {
                file: meta_file,
                expected: expected_game,
                found: meta.game,
            });
        }

        let game = dir.join("game");
        let names = read_json(&game.join("names.json"))?;
        let quest_rewards = match meta.game {
            Game::Poe1 => read_json(&game.join("quest_rewards.json"))?,
            Game::Poe2 => QuestRewards::default(),
        };
        let gems = read_json(&game.join("gems.json"))?;
        let items: Items = if meta.format_version >= 3 {
            read_json(&game.join("items.json"))?
        } else {
            Items::default()
        };
        let base_id_by_ko = items
            .bases
            .iter()
            .filter(|(_, entry)| !entry.ko.is_empty())
            .map(|(id, entry)| (entry.ko.clone(), id.clone()))
            .collect();
        let unique_index_by_ko = items
            .uniques
            .iter()
            .enumerate()
            .filter(|(_, entry)| !entry.ko.is_empty())
            .map(|(index, entry)| (entry.ko.clone(), index))
            .collect();
        let regex_ko = read_optional(&game.join("regex_ko.json"))?.unwrap_or_default();

        let guide = dir.join("guide");
        if meta.game == Game::Poe1 && !guide.is_dir() {
            return Err(LoadError::Missing { file: guide });
        }

        let vendor_dir = dir.join("vendor");
        let vendor = if meta.game == Game::Poe1 && vendor_dir.is_dir() {
            Some(read_json(&vendor_dir.join("vendor_rewards.ko.json"))?)
        } else {
            None
        };

        let tree_dir = dir.join("tree");
        let (mut tree_index, mut orbits, mut tree_changes) = (None, None, None);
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
            let file = tree_dir.join("changes.json");
            tree_changes = read_optional::<TreeChanges>(&file)?;
            if let Some(changes) = &tree_changes {
                let versions = tree_index.as_ref().map(|index| &index.versions);
                let message = if !versions.is_some_and(|v| v.contains_key(&changes.target)) {
                    Some(format!(
                        "대상 트리 버전 {}이 트리 인덱스에 없습니다",
                        changes.target
                    ))
                } else {
                    changes
                        .versions
                        .keys()
                        .find(|version| versions.is_some_and(|v| v.contains_key(*version)))
                        .map(|version| format!("트리 버전 {version}은 트리 인덱스에도 있습니다"))
                };
                if let Some(message) = message {
                    return Err(LoadError::Invalid { file, message });
                }
            }
        }

        Ok(DataPack {
            dir: dir.to_owned(),
            meta,
            names,
            quest_rewards,
            gems,
            items,
            base_id_by_ko,
            unique_index_by_ko,
            regex_ko,
            vendor,
            tree_index,
            orbits,
            tree_changes,
        })
    }

    pub fn base_by_ko(&self, ko: &str) -> Option<&BaseEntry> {
        self.items.bases.get(self.base_id_by_ko.get(ko)?)
    }

    /// `name`에 들어 있는 `class` 종류의 베이스 가운데 한국어 이름이 가장 긴 것.
    pub fn longest_base_in(&self, name: &str, class: &ItemClassId) -> Option<&BaseEntry> {
        self.base_id_by_ko
            .iter()
            .filter(|(ko, _)| name.contains(ko.as_str()))
            .filter_map(|(_, id)| self.items.bases.get(id))
            .filter(|base| base.class == *class)
            .max_by_key(|base| base.ko.chars().count())
    }

    pub fn unique_en(&self, ko: &str) -> Option<&str> {
        let entry = self.items.uniques.get(*self.unique_index_by_ko.get(ko)?)?;
        Some(entry.en.as_str())
    }

    pub fn patch(&self) -> Result<PatchVersion, PatchError> {
        PatchVersion::parse(&self.meta.patch)
    }
}
