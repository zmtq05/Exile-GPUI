use std::{collections::BTreeMap, fs, io, path::Path};

use serde::Deserialize;

use crate::{datapack::DataPack, game::Game};

pub const VENDOR_PATH: &str = "vendor/anoints.json";
pub const STOCK_FILE: &str = "anoints_stock.json";

pub fn tiers(game: Game) -> &'static [&'static str] {
    match game {
        Game::Poe1 => &[
            "Clear",
            "Sepia",
            "Amber",
            "Verdant",
            "Teal",
            "Azure",
            "Indigo",
            "Violet",
            "Crimson",
            "Black",
            "Opalescent",
            "Silver",
            "Golden",
            "Prismatic",
        ],
        Game::Poe2 => &[
            "Ire",
            "Guilt",
            "Greed",
            "Paranoia",
            "Envy",
            "Disgust",
            "Despair",
            "Fear",
            "Suffering",
            "Isolation",
            "Melancholy",
            "Ferocity",
            "Contempt",
        ],
    }
}

/// Client names of the oils, read from the pack's base items (`Clear Oil` → `투명한 성유`).
/// PoE2 emotions use the last word of their base name (`희석된 액체 진노` → `진노`), since one
/// tier is one emotion. A tier the pack does not name keeps its English tier word.
pub fn tier_names(pack: &DataPack, game: Game) -> Vec<String> {
    tiers(game)
        .iter()
        .enumerate()
        .map(|(index, &tier)| {
            let ko = match game {
                Game::Poe1 => {
                    let en = format!("{tier} Oil");
                    pack.items
                        .bases
                        .values()
                        .find(|base| base.en == en)
                        .map(|base| base.ko.trim())
                }
                Game::Poe2 => pack
                    .items
                    .bases
                    .iter()
                    .find(|(id, _)| poe2_emotion_tier(id) == Some(index))
                    .and_then(|(_, base)| base.ko.split_whitespace().next_back()),
            };
            ko.filter(|ko| !ko.is_empty())
                .map_or_else(|| tier.to_owned(), str::to_owned)
        })
        .collect()
}

/// Amulet recipe title: the notable's client name with the English name its stats and wiki use,
/// or the English name alone when the pack does not name it.
pub fn notable_title(en: &str, pack: &DataPack) -> String {
    match pack.passive_names.get(en) {
        Some(ko) => format!("{ko} ({en})"),
        None => en.to_owned(),
    }
}

pub fn max_craftable_tier(game: Game) -> u8 {
    match game {
        Game::Poe1 => 13,
        Game::Poe2 => 10,
    }
}

#[derive(Debug, Clone)]
pub struct AnointRecipe {
    pub name: Option<String>,
    pub oils: Vec<u8>,
    pub stats: Vec<String>,
}

#[derive(Debug, Default)]
pub struct AnointDatabase {
    pub amulets: Vec<AnointRecipe>,
    pub rings: Vec<AnointRecipe>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LoadStatus {
    #[default]
    Missing,
    Invalid,
    Loaded(usize),
}

const EMPTY_MESSAGE: &str = "데이터 팩에 성유 / 감정 자료가 없습니다";

impl LoadStatus {
    pub fn label(self) -> String {
        match self {
            Self::Missing => format!("{EMPTY_MESSAGE} ({VENDOR_PATH})"),
            Self::Invalid => format!("성유 / 감정 자료를 읽을 수 없습니다 ({VENDOR_PATH})"),
            Self::Loaded(count) => format!("레시피 {count}개"),
        }
    }
}

#[derive(Deserialize)]
struct RawRecipe {
    recipe: String,
    stats: Vec<String>,
}

#[derive(Deserialize)]
struct Poe1Recipes {
    amulets: BTreeMap<String, serde_json::Value>,
    rings: Vec<RawRecipe>,
}

impl AnointDatabase {
    pub fn parse(game: Game, json: &str) -> Result<Self, serde_json::Error> {
        let (amulets, rings) = match game {
            Game::Poe1 => {
                let Poe1Recipes { amulets, rings } = serde_json::from_str(json)?;
                (amulets, rings)
            }
            Game::Poe2 => (serde_json::from_str(json)?, Vec::new()),
        };
        let convert = |name, raw: RawRecipe, count| {
            let invalid = || {
                <serde_json::Error as serde::de::Error>::custom(format!(
                    "Invalid anoint recipe: {}",
                    raw.recipe
                ))
            };
            let oils = raw
                .recipe
                .split(',')
                .map(|tier| tier.trim().parse::<u8>())
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| invalid())?;
            if oils.len() != count
                || oils
                    .iter()
                    .any(|&tier| tier == 0 || usize::from(tier) > tiers(game).len())
            {
                return Err(invalid());
            }
            Ok(AnointRecipe {
                name,
                oils,
                stats: raw.stats,
            })
        };
        Ok(Self {
            amulets: amulets
                .into_iter()
                .filter(|(name, _)| !name.starts_with('_'))
                .map(|(name, raw)| {
                    convert(
                        Some(name.trim().to_owned()),
                        serde_json::from_value(raw)?,
                        3,
                    )
                })
                .collect::<Result<_, _>>()?,
            rings: rings
                .into_iter()
                .map(|raw| convert(None, raw, 2))
                .collect::<Result<_, _>>()?,
        })
    }

    pub fn load(game: Game, pack_dir: &Path) -> (Self, LoadStatus) {
        let path = pack_dir.join(VENDOR_PATH);
        match fs::read_to_string(&path) {
            Ok(json) => match Self::parse(game, &json) {
                Ok(db) => {
                    let status = LoadStatus::Loaded(db.amulets.len() + db.rings.len());
                    (db, status)
                }
                Err(_) => (Self::default(), LoadStatus::Invalid),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                (Self::default(), LoadStatus::Missing)
            }
            Err(_) => (Self::default(), LoadStatus::Invalid),
        }
    }
}

#[derive(Debug, Clone)]
pub enum StockLoadStatus {
    Loaded,
    Missing,
    Corrupt { backup_saved: bool, error: String },
    ReadError(String),
}

impl StockLoadStatus {
    pub fn save(&self, path: &Path, stock: &[u32]) -> Result<(), crate::state::store::StoreError> {
        use crate::state::store::{StoreError, save_atomic};

        if matches!(
            self,
            Self::ReadError(_)
                | Self::Corrupt {
                    backup_saved: false,
                    ..
                }
        ) {
            return Err(StoreError::NotWritable(path.to_owned()));
        }
        save_atomic(path, &stock)
    }
}

pub fn load_stock(game: Game, path: &Path) -> (Vec<u32>, StockLoadStatus) {
    let (mut stock, status) = match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(stock) => (stock, StockLoadStatus::Loaded),
            Err(error) => {
                let mut backup = path.as_os_str().to_owned();
                backup.push(".corrupt");
                let backup_saved = backup_corrupt_stock(path, Path::new(&backup), &bytes).is_ok();
                (
                    Vec::new(),
                    StockLoadStatus::Corrupt {
                        backup_saved,
                        error: error.to_string(),
                    },
                )
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            (Vec::new(), StockLoadStatus::Missing)
        }
        Err(error) => (Vec::new(), StockLoadStatus::ReadError(error.to_string())),
    };
    stock.resize(tiers(game).len(), 0);
    (stock, status)
}

fn backup_corrupt_stock(path: &Path, backup: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;

    if fs::read(backup).is_ok_and(|saved| saved == bytes) {
        return Ok(());
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let mut temp = tempfile::NamedTempFile::new_in(parent.unwrap_or(Path::new(".")))?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(backup)
        .map_err(|error| error.error)?;
    Ok(())
}

pub fn can_craft(oils: &[u8], stock: &[u32], reforge: bool, max_craftable_tier: u8) -> bool {
    let max_tier = match max_craftable_tier {
        13 => tiers(Game::Poe1).len(),
        10 => tiers(Game::Poe2).len(),
        _ => stock
            .len()
            .max(usize::from(max_craftable_tier))
            .min(usize::from(u8::MAX)),
    };
    if oils.is_empty()
        || oils
            .iter()
            .any(|&tier| tier == 0 || usize::from(tier) > max_tier)
    {
        return false;
    }
    let mut need = [0u64; 256];
    for &tier in oils {
        need[usize::from(tier)] += 1;
    }
    for tier in (1..=max_tier).rev() {
        let deficit =
            need[tier].saturating_sub(u64::from(stock.get(tier - 1).copied().unwrap_or(0)));
        if deficit > 0 {
            if !reforge || tier < 2 || tier > usize::from(max_craftable_tier) {
                return false;
            }
            need[tier - 1] = need[tier - 1].saturating_add(deficit.saturating_mul(3));
        }
    }
    true
}

/// Which oils of a recipe the stock does not cover, in recipe order. Upgrades are not counted,
/// so a marked oil is one to buy or upgrade.
pub fn missing_oils(oils: &[u8], stock: &[u32]) -> Vec<bool> {
    let mut left = stock.to_vec();
    oils.iter()
        .map(|&tier| {
            match usize::from(tier)
                .checked_sub(1)
                .and_then(|index| left.get_mut(index))
            {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    false
                }
                _ => true,
            }
        })
        .collect()
}

pub fn recipe_cost(oils: &[u8]) -> u64 {
    oils.iter()
        .filter(|&&tier| tier > 0)
        .fold(0u64, |sum, &tier| {
            sum.saturating_add(3u64.saturating_pow(u32::from(tier - 1)))
        })
}

#[derive(Debug)]
pub struct Keyword {
    pub label: &'static str,
    terms: &'static [&'static str],
}

pub static KEYWORDS: &[Keyword] = &[
    Keyword {
        label: "생명력",
        terms: &["life"],
    },
    Keyword {
        label: "방어도",
        terms: &["armour"],
    },
    Keyword {
        label: "회피",
        terms: &["evasion"],
    },
    Keyword {
        label: "에너지 보호막",
        terms: &["energy shield", "energy-shield"],
    },
    Keyword {
        label: "마나",
        terms: &["mana"],
    },
    Keyword {
        label: "저항",
        terms: &["resist"],
    },
    Keyword {
        label: "치명타",
        terms: &["critical", "crit-"],
    },
    Keyword {
        label: "공격 속도",
        terms: &["attack speed"],
    },
    Keyword {
        label: "시전 속도",
        terms: &["cast speed", "casting speed"],
    },
    Keyword {
        label: "이동 속도",
        terms: &["movement speed"],
    },
    Keyword {
        label: "화염",
        // 투사체 발사도 "Fire"로 표기되므로 화염 효과를 나타내는 표현만 찾는다.
        terms: &[
            "fire damage",
            "fire resistance",
            "fire skill",
            "fire spell",
            "fire infusion",
            "fire enemies",
            "fireball",
        ],
    },
    Keyword {
        label: "냉기",
        terms: &["cold"],
    },
    Keyword {
        label: "번개",
        terms: &["lightning"],
    },
    Keyword {
        label: "카오스",
        terms: &["chaos"],
    },
    Keyword {
        label: "물리",
        terms: &["physical"],
    },
    Keyword {
        label: "소환수",
        terms: &["minion"],
    },
    Keyword {
        label: "지속 피해",
        terms: &["damage over time", "damage-over-time"],
    },
    Keyword {
        label: "효과 범위",
        terms: &["area of effect", "area-of-effect"],
    },
    Keyword {
        label: "투사체",
        terms: &["projectile"],
    },
    Keyword {
        label: "막기",
        terms: &["block"],
    },
    Keyword {
        label: "플라스크",
        terms: &["flask"],
    },
    Keyword {
        label: "토템",
        terms: &["totem"],
    },
    Keyword {
        label: "함성",
        terms: &["warcry", "warcries"],
    },
    Keyword {
        label: "타워",
        terms: &["tower"],
    },
];

impl Keyword {
    fn matches(&self, stats: &[String]) -> bool {
        stats.iter().any(|stat| {
            let stat = stat.to_ascii_lowercase();
            self.terms.iter().any(|term| {
                stat.match_indices(term).any(|(start, _)| {
                    start == 0 || !stat.as_bytes()[start - 1].is_ascii_alphabetic()
                })
            })
        })
    }
}

pub fn available_keywords(recipes: &[AnointRecipe]) -> Vec<usize> {
    KEYWORDS
        .iter()
        .enumerate()
        .filter_map(|(index, keyword)| {
            recipes
                .iter()
                .any(|recipe| keyword.matches(&recipe.stats))
                .then_some(index)
        })
        .collect()
}

pub fn matches_keywords(recipe: &AnointRecipe, include: &[usize], exclude: &[usize]) -> bool {
    let matches = |index: &usize| {
        KEYWORDS
            .get(*index)
            .is_some_and(|keyword| keyword.matches(&recipe.stats))
    };
    include.iter().all(matches) && !exclude.iter().any(matches)
}

/// Returns the zero-based tier of a regular PoE2 emotion base.
pub fn poe2_emotion_tier(id: &str) -> Option<usize> {
    let leaf = id.strip_prefix("Metadata/Items/Currency/").unwrap_or(id);
    let (number, max, offset) = if let Some(number) = leaf.strip_prefix("DistilledEmotion") {
        (number, 10, 0)
    } else {
        (leaf.strip_prefix("EndgameDistilledEmotion")?, 3, 10)
    };
    let tier = number.parse::<usize>().ok()?;
    (tier > 0 && tier <= max && tier.to_string() == number).then(|| offset + tier - 1)
}

/// 복사한 성유나 감정의 등급과 중첩 개수. 개수 줄을 읽지 못하면 개수가 `None`이다.
pub fn clipboard_stock(clip: &str, pack: &DataPack) -> Option<(usize, Option<u32>)> {
    let game = pack.meta.game;
    let mut header = clip
        .lines()
        .map(str::trim)
        .take_while(|line| *line != "--------");
    let tier = header.find_map(|name| {
        if game == Game::Poe2 {
            let tier = poe2_emotion_tier(pack.base_id_by_ko(name).unwrap_or(name))
                .or_else(|| pack.indexes().emotion_tier_by_en.get(name).copied());
            if tier.is_some() {
                return tier;
            }
        }
        let en = pack
            .base_by_ko(name)
            .map_or(name, |entry| entry.en.as_str());
        let tier = match game {
            Game::Poe1 => en.strip_suffix(" Oil")?,
            Game::Poe2 => [
                "Diluted Liquid ",
                "Liquid ",
                "Potent Liquid ",
                "Concentrated Liquid ",
                "Distilled ",
            ]
            .into_iter()
            .find_map(|prefix| en.strip_prefix(prefix))?,
        };
        tiers(game)
            .iter()
            .position(|&candidate| candidate.eq_ignore_ascii_case(tier))
    })?;

    let strings = &pack.names.client_strings;
    let labels = ["ItemDisplayStackSize", "ItemDisplayStackSizeValue"]
        .into_iter()
        .filter_map(|key| strings.get(key))
        .flat_map(|entry| [entry.ko.as_str(), entry.en.as_str()])
        .chain(["중첩 개수", "중첩 크기", "Stack Size"]);
    let count = labels
        .filter_map(|label| {
            let label = label
                .split("{0}")
                .next()?
                .trim_end()
                .trim_end_matches(':')
                .trim_end();
            if label.is_empty() {
                return None;
            }
            clip.lines().find_map(|line| {
                let value = line
                    .trim()
                    .strip_prefix(label)?
                    .trim_start()
                    .strip_prefix(':')?
                    .trim();
                let (numerator, _) = value.split_once('/')?;
                numerator.trim().replace(',', "").parse().ok()
            })
        })
        .next();
    Some((tier, count))
}

/// Wrapper words around the notable name on an anointed amulet line (`멸망의 속삭임 할당 (enchant)`).
const ALLOCATES: [&str; 2] = ["할당", "allocates"];

/// The recipes of the notables an amulet is anointed with, one per enchant line
/// (`{notable} 할당 (enchant)`, or `Allocates {notable} (enchant)` in English), in line order.
/// Some uniques allocate several notables. A notable is matched by the pack's client name or its
/// English name, and the rest of the line must be the `할당` wrapper alone, so a longer notable that
/// is not in the recipes never matches a shorter one.
pub fn anointed_amulet<'db>(
    item: &crate::item_text::ItemText,
    clip: &str,
    pack: &DataPack,
    db: &'db AnointDatabase,
) -> Vec<&'db AnointRecipe> {
    if item.class.as_str() != "Amulet" {
        return Vec::new();
    }
    let mut found: Vec<&AnointRecipe> = Vec::new();
    let lines = clip.lines().filter_map(|line| {
        let line = line.trim();
        line.strip_suffix("(enchant)")
            .or_else(|| line.strip_suffix("(인챈트)"))
            .map(str::trim)
    });
    for line in lines {
        let recipe = db.amulets.iter().find(|recipe| {
            let Some(en) = recipe.name.as_deref() else {
                return false;
            };
            pack.passive_names
                .get(en)
                .map(String::as_str)
                .into_iter()
                .chain([en])
                .filter(|name| !name.is_empty())
                .any(|name| {
                    line.split_once(name).is_some_and(|(before, after)| {
                        let rest = format!("{}{}", before.trim(), after.trim());
                        ALLOCATES.iter().any(|word| rest.eq_ignore_ascii_case(word))
                    })
                })
        });
        if let Some(recipe) = recipe
            && !found.iter().any(|seen| std::ptr::eq(*seen, recipe))
        {
            found.push(recipe);
        }
    }
    found
}

/// Item menu notes for an anointed amulet, in the recipes' oil order. One notable reads
/// `성유: 황금, 황금, 황금` (PoE2 `감정: 진노, 죄책감, 탐욕`); several notables each lead with the
/// notable's client name instead (`멸망의 속삭임: 황금, 황금, 황금`), so a missing one shows.
pub fn anoint_notes(recipes: &[&AnointRecipe], pack: &DataPack) -> Vec<String> {
    if recipes.is_empty() {
        return Vec::new();
    }
    let game = pack.meta.game;
    let names = tier_names(pack, game);
    let label = match game {
        Game::Poe1 => "성유",
        Game::Poe2 => "감정",
    };
    recipes
        .iter()
        .map(|recipe| {
            let oils = recipe
                .oils
                .iter()
                .filter_map(|&tier| names.get(usize::from(tier).checked_sub(1)?))
                .map(|name| match name.strip_suffix(" 성유") {
                    Some(short) if !short.is_empty() => short,
                    _ => name.as_str(),
                })
                .collect::<Vec<_>>()
                .join(", ");
            let title = match (recipes.len(), recipe.name.as_deref()) {
                (1, _) | (_, None) => label,
                (_, Some(en)) => pack
                    .passive_names
                    .get(en)
                    .map(String::as_str)
                    .filter(|ko| !ko.is_empty())
                    .unwrap_or(en),
            };
            format!("{title}: {oils}")
        })
        .collect()
}
