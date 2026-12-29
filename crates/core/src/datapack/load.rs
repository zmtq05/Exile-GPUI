use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, btree_map::Entry};
use std::fmt::Write;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::thread;

use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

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
use crate::tree::{data::TreeData, points::free_nodes, version::TreeRef};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    #[error("데이터 팩 파일이 없습니다: {}", file.display())]
    Missing { file: PathBuf },
    #[error("데이터 팩 파일을 읽을 수 없습니다: {} ({message})", file.display())]
    Io {
        file: PathBuf,
        kind: ErrorKind,
        message: String,
    },
    #[error("데이터 팩 JSON을 읽을 수 없습니다: {}:{line}:{column} ({message})", file.display())]
    Parse {
        file: PathBuf,
        line: u32,
        column: u32,
        message: String,
    },
    #[error("데이터 팩 형식이 앱의 지원 형식보다 새롭습니다 (팩 {found}, 앱 {supported})")]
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

impl LoadError {
    /// UTF-8 오류는 손상이다. Windows 공유 위반은 Uncategorized로도 보고된다.
    pub fn read_blocked(&self) -> bool {
        matches!(self, Self::Io { kind, .. } if *kind != ErrorKind::InvalidData)
    }

    pub fn is_damaged(&self) -> bool {
        match self {
            Self::Missing { .. } | Self::Parse { .. } | Self::Invalid { .. } => true,
            Self::Io { .. } => !self.read_blocked(),
            Self::NewerFormat { .. } | Self::GameMismatch { .. } => false,
        }
    }
}

/// 트리 버전 → [`free_nodes`] 결과. 노드 수백 개 때문에 앱이 큰 트리 자료를 읽지 않게 한다.
pub const FREE_NODES_FILE: &str = "tree/free_nodes.json";

type FreeNodeCache = BTreeMap<String, OnceLock<BTreeSet<u32>>>;

/// 파일에서 읽은 값과 그 값에서 만든 검색 인덱스를 함께 소유한다.
#[derive(Debug, Clone)]
pub struct DataPack {
    pub dir: PathBuf,
    pub meta: Meta,
    /// Optional `game/regex_ko.json`; old packs without it use English names.
    pub regex_ko: BTreeSet<GemId>,
    /// PoE2 세공 등급. 0은 세공할 수 없고 옛 팩은 요구 레벨로 추정한다.
    pub(crate) gem_tiers: BTreeMap<GemId, u32>,
    /// Optional `game/passives.json`: English notable name to its client name.
    pub passive_names: BTreeMap<String, String>,
    pub tree_index: Option<TreeIndex>,
    pub orbits: Option<Orbits>,
    /// Optional `tree/changes.json`; its `target` is always in `tree_index`.
    pub tree_changes: Option<TreeChanges>,
    /// 옛 팩은 읽기에 성공한 트리만 버전별로 저장한다.
    free_nodes: OnceLock<FreeNodeCache>,
    data: PackCatalog,
    indexes: OnceLock<Indexes>,
}

impl PartialEq for DataPack {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            dir,
            meta,
            regex_ko,
            gem_tiers,
            passive_names,
            tree_index,
            orbits,
            tree_changes,
            free_nodes: _,
            data,
            indexes: _,
        } = self;
        dir == &other.dir
            && meta == &other.meta
            && regex_ko == &other.regex_ko
            && gem_tiers == &other.gem_tiers
            && passive_names == &other.passive_names
            && tree_index == &other.tree_index
            && orbits == &other.orbits
            && tree_changes == &other.tree_changes
            && data == &other.data
    }
}

impl std::ops::Deref for DataPack {
    type Target = PackCatalog;

    fn deref(&self) -> &PackCatalog {
        &self.data
    }
}

impl std::ops::DerefMut for DataPack {
    fn deref_mut(&mut self) -> &mut PackCatalog {
        // 가변 참조로 이름이나 보상 하나만 바꿔도 검색 결과가 달라진다.
        self.indexes.take();
        &mut self.data
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PackCatalog {
    pub names: Names,
    pub quest_rewards: QuestRewards,
    pub gems: Gems,
    pub items: Items,
    pub vendor: Option<VendorRewards>,
}

#[derive(Debug, Clone, PartialEq)]
struct IndexedBase {
    ko: String,
    char_len: usize,
    id: String,
}

/// 한국어 이름 하나로 찾은 베이스.
#[derive(Debug, Clone)]
struct KoBase {
    id: String,
    /// 영어 이름이 다른 베이스가 이 한국어 이름을 함께 쓴다. 이때 `id`는 ID가 앞선 쪽이다.
    ambiguous: bool,
}

type ClassBases = HashMap<char, Vec<IndexedBase>>;

#[derive(Debug, Clone)]
pub(crate) struct Indexes {
    base_by_ko: BTreeMap<String, KoBase>,
    /// 소문자로 바꾼 영어 이름 → 한국어 이름. 같은 이름이 여럿이면 ID가 앞선 것이다.
    /// 창고 시세만 쓰므로 처음 찾을 때 만든다.
    ko_by_en: OnceLock<HashMap<String, String>>,
    pub(crate) rune_names: OnceLock<Arc<crate::rune_ninja::PriceNames>>,
    bases_by_class: HashMap<ItemClassId, ClassBases>,
    pub(crate) emotion_tier_by_en: BTreeMap<String, usize>,
    pub(crate) oil_names: OnceLock<Vec<String>>,
    pub(crate) emotion_names: OnceLock<Vec<String>>,
    unique_index_by_ko: BTreeMap<String, usize>,
    pub(crate) en_exact: HashMap<String, GemId>,
    pub(crate) en_support: HashMap<String, GemId>,
    pub(crate) ko_exact: HashMap<String, Vec<GemId>>,
    pub(crate) vendor_gems: OnceLock<HashSet<GemId>>,
}

impl Indexes {
    fn build(data: &PackCatalog) -> Self {
        let items = &data.items;
        let mut base_by_ko = BTreeMap::<String, KoBase>::new();
        let mut bases_by_class = HashMap::<ItemClassId, ClassBases>::new();
        let mut emotion_tier_by_en = BTreeMap::new();
        for (id, base) in &items.bases {
            if let Some(tier) = crate::anoints::poe2_emotion_tier(id) {
                emotion_tier_by_en.entry(base.en.clone()).or_insert(tier);
            }
            let Some(first) = base.ko.chars().next() else {
                continue;
            };
            // 종류를 모르는 보상 이름은 서로 다른 영문 문서 중 하나를 임의로 고르지 않는다.
            match base_by_ko.entry(base.ko.clone()) {
                Entry::Vacant(entry) => {
                    entry.insert(KoBase {
                        id: id.clone(),
                        ambiguous: false,
                    });
                }
                Entry::Occupied(mut entry) => {
                    let known = entry.get_mut();
                    if items.bases[&known.id].en != base.en {
                        known.ambiguous = true;
                    } else if !known.ambiguous {
                        known.id.clone_from(id);
                    }
                }
            }
            bases_by_class
                .entry(base.class.clone())
                .or_default()
                .entry(first)
                .or_default()
                .push(IndexedBase {
                    ko: base.ko.clone(),
                    char_len: base.ko.chars().count(),
                    id: id.clone(),
                });
        }
        let unique_index_by_ko = items
            .uniques
            .iter()
            .enumerate()
            .filter(|(_, entry)| !entry.ko.is_empty())
            .map(|(index, entry)| (entry.ko.clone(), index))
            .collect();

        let obtainable: HashSet<_> = data
            .quest_rewards
            .offers
            .values()
            .flat_map(|offer| offer.choices.iter().map(|choice| &choice.gem))
            .chain(
                data.vendor
                    .iter()
                    .flat_map(|vendor| vendor.rewards.iter().map(|reward| &reward.gem)),
            )
            .collect();
        // PoE2에는 획득 목록이 없고, 고유 장비가 주는 동명 스킬이 일반 젬보다 요구 레벨이 낮다.
        let rank = |id: &GemId| {
            (
                !obtainable.contains(id),
                id.as_str().contains("Unique"),
                data.gems[id].required_level,
            )
        };
        let mut en_exact = HashMap::new();
        let mut ko_exact: HashMap<String, Vec<GemId>> = HashMap::new();
        for (id, name) in &data.names.gems {
            if id.as_str().contains("Royale") || !data.gems.contains_key(id) {
                continue;
            }
            en_exact
                .entry(name.en.clone())
                .and_modify(|best: &mut GemId| {
                    if rank(id) < rank(best) {
                        best.clone_from(id);
                    }
                })
                .or_insert_with(|| id.clone());
            ko_exact
                .entry(name.ko.clone())
                .or_default()
                .push(id.clone());
        }
        // 복사한 젬의 종류를 알 때까지 후보를 보존한다. 동순위는 BTreeMap의 ID 순이다.
        for ids in ko_exact.values_mut() {
            ids.sort_by_key(rank);
        }
        let en_support = en_exact
            .iter()
            .filter_map(|(name, id)| Some((name.strip_suffix(" Support")?.to_owned(), id.clone())))
            .collect();
        Self {
            base_by_ko,
            ko_by_en: OnceLock::new(),
            rune_names: OnceLock::new(),
            bases_by_class,
            emotion_tier_by_en,
            oil_names: OnceLock::new(),
            emotion_names: OnceLock::new(),
            unique_index_by_ko,
            en_exact,
            en_support,
            ko_exact,
            vendor_gems: OnceLock::new(),
        }
    }
}

fn read_error(file: &Path, e: std::io::Error) -> LoadError {
    let file = file.to_owned();
    if e.kind() == ErrorKind::NotFound {
        LoadError::Missing { file }
    } else {
        LoadError::Io {
            file,
            kind: e.kind(),
            message: e.to_string(),
        }
    }
}

fn read_text(file: &Path) -> Result<String, LoadError> {
    fs::read_to_string(file).map_err(|e| read_error(file, e))
}

fn parse<T: DeserializeOwned>(file: &Path, text: &str) -> Result<T, LoadError> {
    serde_json::from_str(text).map_err(|e| LoadError::Parse {
        file: file.to_owned(),
        line: e.line() as u32,
        column: e.column() as u32,
        message: e.to_string(),
    })
}

fn read_json<T: DeserializeOwned>(dir: &Path, meta: &Meta, relative: &str) -> Result<T, LoadError> {
    let file = dir.join(relative);
    let text = read_text(&file)?;
    if let Some(expected) = meta.files.get(relative) {
        let mut actual = String::with_capacity(64);
        for byte in Sha256::digest(text.as_bytes()) {
            write!(actual, "{byte:02x}").expect("문자열 쓰기는 실패하지 않습니다");
        }
        if !super::meta::hash_matches(expected, &actual) {
            return Err(LoadError::Invalid {
                file,
                message: "SHA-256 해시가 일치하지 않습니다".into(),
            });
        }
    }
    parse(&file, &text)
}

fn read_object<T: DeserializeOwned>(
    dir: &Path,
    meta: &Meta,
    relative: &str,
) -> Result<T, LoadError> {
    read_json::<super::JsonObject<T>>(dir, meta, relative).map(|object| object.0)
}

fn read_optional<T: DeserializeOwned>(
    dir: &Path,
    meta: &Meta,
    relative: &str,
) -> Result<Option<T>, LoadError> {
    match read_json(dir, meta, relative) {
        Ok(value) => Ok(Some(value)),
        Err(LoadError::Missing { .. }) if !meta.files.contains_key(relative) => Ok(None),
        Err(error) => Err(error),
    }
}

impl Meta {
    pub(super) fn load(dir: &Path, expected_game: Game) -> Result<Self, LoadError> {
        let meta_file = dir.join("meta.json");
        let meta_text = read_text(&meta_file)?;
        let meta = parse::<super::JsonObject<Meta>>(&meta_file, &meta_text).map(|object| object.0);
        // 엄격한 역직렬화에 실패해도 다른 게임이나 새 형식의 팩을 손상으로 간주하지 않는다.
        let (version, game) = match &meta {
            Ok(meta) => (Some(u64::from(meta.format_version)), Some(meta.game)),
            Err(_) => {
                let fields =
                    serde_json::from_str::<serde_json::Value>(&meta_text).unwrap_or_default();
                (
                    fields["format_version"].as_u64(),
                    fields["game"].as_str().and_then(Game::from_token),
                )
            }
        };
        if let Some(found) = version.filter(|&version| version > u64::from(DATAPACK_FORMAT)) {
            return Err(LoadError::NewerFormat {
                found: u32::try_from(found).unwrap_or(u32::MAX),
                supported: DATAPACK_FORMAT,
            });
        }
        if let Some(found) = game.filter(|&game| game != expected_game) {
            return Err(LoadError::GameMismatch {
                file: meta_file,
                expected: expected_game,
                found,
            });
        }
        let meta = meta?;
        if meta.format_version == 0 {
            return Err(LoadError::Invalid {
                file: meta_file,
                message: "데이터 팩 형식 0은 지원하지 않습니다".into(),
            });
        }
        Ok(meta)
    }
}

impl DataPack {
    pub fn load(dir: &Path, expected_game: Game) -> Result<Self, LoadError> {
        let meta = Meta::load(dir, expected_game)?;
        PatchVersion::parse(&meta.patch).map_err(|error| LoadError::Invalid {
            file: dir.join("meta.json"),
            message: error.to_string(),
        })?;
        let (names, quest_rewards, gems, items): (Names, _, Gems, Items) =
            thread::scope(|scope| {
                let load_items = || read_object(dir, &meta, "game/items.json");
                let items_task = (meta.game == Game::Poe2
                    && meta.format_version >= 3
                    && thread::available_parallelism().is_ok_and(|cpus| cpus.get() > 1))
                .then(|| thread::Builder::new().spawn_scoped(scope, load_items).ok())
                .flatten();
                let names = read_object(dir, &meta, "game/names.json")?;
                let quest_rewards = match meta.game {
                    Game::Poe1 => read_object(dir, &meta, "game/quest_rewards.json")?,
                    Game::Poe2 => QuestRewards::default(),
                };
                #[derive(serde::Deserialize)]
                #[serde(transparent)]
                struct GemTable(#[serde(deserialize_with = "super::named_table")] Gems);
                let GemTable(gems) = read_json(dir, &meta, "game/gems.json")?;
                let items = match items_task {
                    Some(task) => task
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?,
                    None if meta.format_version >= 3 => load_items()?,
                    None => Items::default(),
                };
                Ok::<_, LoadError>((names, quest_rewards, gems, items))
            })?;
        let regex_ko = read_optional(dir, &meta, "game/regex_ko.json")?.unwrap_or_default();
        let gem_tiers = if meta.game == Game::Poe2 && meta.files.contains_key("game/gem_tiers.json")
        {
            read_json(dir, &meta, "game/gem_tiers.json")?
        } else {
            BTreeMap::new()
        };
        let passive_names = read_optional(dir, &meta, "game/passives.json")?.unwrap_or_default();

        if meta.game == Game::Poe1 {
            let guide = dir.join("guide");
            let metadata = fs::metadata(&guide).map_err(|e| read_error(&guide, e))?;
            if !metadata.is_dir() {
                return Err(LoadError::Missing { file: guide });
            }
        }

        let vendor = if meta.game == Game::Poe1 {
            read_optional(dir, &meta, "vendor/vendor_rewards.ko.json")?
        } else {
            None
        };

        let index_path = "tree/index.json";
        let tree_index = read_optional::<TreeIndex>(dir, &meta, index_path)?;
        if let Some(index) = &tree_index
            && let Some((version, entry)) = index
                .versions
                .iter()
                .find(|(_, entry)| !entry.has_relative_file())
        {
            return Err(LoadError::Invalid {
                file: dir.join(index_path),
                message: format!(
                    "트리 버전 {version}의 파일 경로가 올바르지 않습니다: {}",
                    entry.file
                ),
            });
        }
        let orbits_path = "tree/orbits.json";
        let orbits = read_optional::<Orbits>(dir, &meta, orbits_path)?;
        if let Some(o) = &orbits {
            for (key, want, got) in [("16", 16, o.o16.len()), ("40", 40, o.o40.len())] {
                if got != want {
                    return Err(LoadError::Invalid {
                        file: dir.join(orbits_path),
                        message: format!("\"{key}\" 배열 길이는 {want}이어야 하는데 {got}입니다"),
                    });
                }
            }
        }
        let changes_path = "tree/changes.json";
        let tree_changes = read_optional::<TreeChanges>(dir, &meta, changes_path)?;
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
                return Err(LoadError::Invalid {
                    file: dir.join(changes_path),
                    message,
                });
            }
        }
        // 옛 팩을 덮어쓴 폴더에 남은 파일이나 일부 버전만 있는 목록은 쓰지 않고 트리 자료를 읽는다.
        let free_nodes = if meta.files.contains_key(FREE_NODES_FILE) {
            Some(read_json::<BTreeMap<String, BTreeSet<u32>>>(
                dir,
                &meta,
                FREE_NODES_FILE,
            )?)
        } else {
            None
        }
        .filter(|free| {
            tree_index
                .as_ref()
                .is_some_and(|index| index.versions.keys().eq(free.keys()))
        })
        .map(|free| {
            free.into_iter()
                .map(|(version, nodes)| (version, OnceLock::from(nodes)))
                .collect::<FreeNodeCache>()
        })
        .map_or_else(OnceLock::new, OnceLock::from);

        let data = PackCatalog {
            names,
            quest_rewards,
            gems,
            items,
            vendor,
        };
        Ok(Self {
            dir: dir.to_owned(),
            meta,
            regex_ko,
            gem_tiers,
            passive_names,
            tree_index,
            orbits,
            tree_changes,
            free_nodes,
            indexes: OnceLock::from(Indexes::build(&data)),
            data,
        })
    }

    /// 읽지 못한 트리 버전은 빠진다. 그 오류는 트리 도식을 열 때 알린다.
    pub(crate) fn free_nodes(&self, tree: &TreeRef) -> Option<&BTreeSet<u32>> {
        let nodes = self
            .free_nodes
            .get_or_init(|| {
                self.tree_index
                    .iter()
                    .flat_map(|index| index.versions.keys())
                    .map(|version| (version.clone(), OnceLock::new()))
                    .collect()
            })
            .get(&tree.version)?;
        if let Some(cached) = nodes.get() {
            return Some(cached);
        }
        let data = TreeData::load(&tree.path).ok()?;
        Some(nodes.get_or_init(|| free_nodes(&data)))
    }

    pub(crate) fn indexes(&self) -> &Indexes {
        self.indexes.get_or_init(|| Indexes::build(&self.data))
    }

    pub fn base_by_ko(&self, ko: &str) -> Option<&BaseEntry> {
        self.items.bases.get(self.base_id_by_ko(ko)?)
    }

    pub(crate) fn base_id_by_ko(&self, name: &str) -> Option<&str> {
        let base = self.indexes().base_by_ko.get(name)?;
        (!base.ambiguous).then_some(&*base.id)
    }

    /// 한국어 이름의 영어 이름. 여러 베이스가 이름을 함께 쓰면 ID가 앞선 것이다.
    pub(crate) fn base_en_by_ko(&self, ko: &str) -> Option<&str> {
        let base = self.indexes().base_by_ko.get(ko)?;
        Some(&self.items.bases[&base.id].en)
    }

    /// 영어 이름의 한국어 이름. 대소문자를 가리지 않는다.
    pub(crate) fn base_ko_by_en(&self, en: &str) -> Option<&str> {
        let names = self.indexes().ko_by_en.get_or_init(|| {
            let mut names = HashMap::new();
            for base in self.items.bases.values().filter(|b| !b.ko.is_empty()) {
                names
                    .entry(base.en.to_ascii_lowercase())
                    .or_insert_with(|| base.ko.clone());
            }
            names
        });
        names.get(&en.to_ascii_lowercase()).map(String::as_str)
    }

    pub(crate) fn base_in_class(&self, name: &str, class: &ItemClassId) -> Option<&BaseEntry> {
        self.items.bases.get(self.base_id_in_class(name, class)?)
    }

    pub(crate) fn base_id_in_class(&self, name: &str, class: &ItemClassId) -> Option<&str> {
        let group = self.indexes().bases_by_class.get(class)?;
        let base = group
            .get(&name.chars().next()?)?
            .iter()
            .rev()
            .find(|base| base.ko == name)?;
        Some(&base.id)
    }

    /// `name`에 들어 있는 `class` 종류의 베이스 가운데 한국어 이름이 가장 긴 것.
    pub fn longest_base_in(&self, name: &str, class: &ItemClassId) -> Option<&BaseEntry> {
        let group = self.indexes().bases_by_class.get(class)?;
        let best = name
            .char_indices()
            .flat_map(|(offset, first)| {
                group
                    .get(&first)
                    .into_iter()
                    .flatten()
                    .filter(move |base| name[offset..].starts_with(&base.ko))
            })
            .max_by_key(|base| (base.char_len, &base.ko))?;
        self.items.bases.get(&best.id)
    }

    pub fn unique_en(&self, ko: &str) -> Option<&str> {
        let entry = self
            .items
            .uniques
            .get(*self.indexes().unique_index_by_ko.get(ko)?)?;
        Some(entry.en.as_str())
    }

    pub fn patch(&self) -> Result<PatchVersion, PatchError> {
        PatchVersion::parse(&self.meta.patch)
    }
}
