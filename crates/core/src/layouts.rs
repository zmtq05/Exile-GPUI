use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::input::scene::DigitRow;

pub const DIR: &str = "layouts";
pub const NOTICE: &str = "NOTICE-Exile-UI-layouts.txt";
const EXTENSION: &str = ".jpg";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutFile<'a> {
    pub zone: &'a str,
    pub variant: &'a str,
}

/// `<지역 ID> <변형>.jpg`. 지역 ID는 영문·숫자·`_`, 변형은 `_`로 이은 숫자 또는 `x`다.
pub fn parse_file_name(file: &str) -> Option<LayoutFile<'_>> {
    let (zone, variant) = file.strip_suffix(EXTENSION)?.split_once(' ')?;
    let zone_ok = !zone.is_empty() && zone.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let variant_ok = variant
        .split('_')
        .all(|part| part == "x" || (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())));
    (zone_ok && variant_ok).then_some(LayoutFile { zone, variant })
}

/// 게임에서 배치도가 나오는 방향. 정해진 방향으로만 나오면 돌릴 필요가 없다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Turning {
    Fixed,
    Rotates,
    Free,
}

impl Turning {
    /// Exile-UI `act-decoder.ahk`의 `rota_whitelist`와 `rota_block`을 따른다.
    fn of(file: LayoutFile<'_>) -> Self {
        let zone = file.zone.to_ascii_lowercase();
        // PoE1 지역 ID는 숫자로 시작한다.
        if zone.starts_with(|first: char| first.is_ascii_digit()) {
            return if zone == "1_1_2a" {
                Self::Rotates
            } else {
                Self::Fixed
            };
        }
        match (zone.as_str(), file.variant) {
            (
                "g1_2" | "g1_4" | "g1_7" | "g1_11" | "g1_12" | "g1_14" | "g1_15" | "g2_2" | "g2_6"
                | "g3_11" | "g3_16",
                _,
            )
            | ("g1_8", "1")
            | ("g2_4_3", "1" | "2" | "3" | "4") => Self::Fixed,
            _ => Self::Free,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZoneFile {
    pub variant: String,
    pub turning: Turning,
    pub path: PathBuf,
}

fn variant_order(variant: &str) -> Vec<(bool, u32)> {
    variant
        .split('_')
        .map(|part| (part == "x", part.parse().unwrap_or(0)))
        .collect()
}

/// `dir`에서 지역의 그림을 하위 그림까지 모두 모은다. 같은 깊이에서는 `1, 2, …, x` 순서다.
pub fn zone_files(dir: &Path, zone: &str) -> Vec<ZoneFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<ZoneFile> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            let file = parse_file_name(name.to_str()?)?;
            file.zone.eq_ignore_ascii_case(zone).then(|| ZoneFile {
                variant: file.variant.to_owned(),
                turning: Turning::of(file),
                path: entry.path(),
            })
        })
        .collect();
    found.sort_by_cached_key(|file| variant_order(&file.variant));
    found
}

/// 처음 열 때 보여 줄 배치도가 있는 지역 ID(소문자).
pub fn zones(dir: &Path) -> HashSet<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return HashSet::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name();
            parse_file_name(name.to_str()?)
                .filter(|file| parent(file.variant).is_none())
                .map(|file| file.zone.to_ascii_lowercase())
        })
        .collect()
}

/// 그림을 돌리고 뒤집은 상태. 원본을 좌우로 뒤집은(`mirrored`) 다음 시계 방향으로
/// 90도씩 `quarter_turns`번 돌린 것을 보여 준다.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Orientation {
    pub quarter_turns: u8,
    pub mirrored: bool,
}

impl Orientation {
    /// 시계 방향으로 90도 돌린다.
    pub fn rotated(self) -> Self {
        Self {
            quarter_turns: (self.quarter_turns + 1) % 4,
            ..self
        }
    }

    /// 지금 보이는 그림을 좌우로 뒤집는다.
    pub fn mirrored(self) -> Self {
        Self {
            quarter_turns: (4 - self.quarter_turns) % 4,
            mirrored: !self.mirrored,
        }
    }

    pub fn is_identity(self) -> bool {
        self == Self::default()
    }
}

/// 한 지역 인스턴스에서 고른 단서. 단서 그림(`1`)의 하위 그림(`1_1`)이 그 단서로 정해지는
/// 전체 배치도다. 하위 그림이 또 하위 그림을 가지면 다음 층이나 다음 단서로 다시 고른다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayoutPick {
    level: Option<String>,
    page: usize,
    chosen: Option<String>,
    orientation: Orientation,
}

const CLUES_PER_PAGE: usize = 2;
/// 그림을 고르는 키는 `1`부터 여기까지다.
const MAX_KEY: usize = 3;
/// 보이는 배치도를 함께 바꾸는 키. `Tab`을 누른 왼손이 닿고 플라스크 키를 피한다.
pub const MIRROR_KEY: u8 = DigitRow::E;
pub const ROTATE_KEY: u8 = DigitRow::R;
/// Exile-UI처럼 `Q`로 처음 상태로 되돌린다.
pub const RESET_KEY: u8 = DigitRow::Q;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownLayout {
    /// `zone_files` 목록의 위치.
    pub file: usize,
    /// 이 그림을 고르는 숫자 키.
    pub key: Option<u8>,
    pub extra: bool,
    pub turning: Turning,
    pub orientation: Orientation,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayoutView {
    pub shown: Vec<ShownLayout>,
    /// 다음 키로 넘겨 볼 단서들.
    pub next: Vec<ShownLayout>,
    pub next_key: Option<u8>,
    /// 처음 상태가 아니어서 되돌릴 것이 있다.
    pub changed: bool,
}

impl LayoutView {
    /// 지금 눌러서 바뀌는 키.
    pub fn keys(&self) -> DigitRow {
        let picks = self
            .shown
            .iter()
            .filter_map(|shown| shown.key)
            .chain(self.next_key);
        let turning = self.shown.iter().map(|shown| shown.turning).max();
        let turns = match turning {
            None | Some(Turning::Fixed) => &[][..],
            Some(Turning::Rotates) => &[ROTATE_KEY],
            Some(Turning::Free) => &[MIRROR_KEY, ROTATE_KEY],
        };
        let reset = self.changed.then_some(RESET_KEY);
        picks.chain(turns.iter().copied()).chain(reset).collect()
    }
}

fn parent(variant: &str) -> Option<&str> {
    variant.rsplit_once('_').map(|(parent, _)| parent)
}

fn is_extra(variant: &str) -> bool {
    variant.split('_').all(|part| part == "x")
}

fn depth(variant: &str) -> usize {
    variant.split('_').count()
}

impl LayoutPick {
    fn level_depth(&self) -> usize {
        self.level.as_deref().map_or(0, depth)
    }

    fn candidates(&self, files: &[ZoneFile]) -> Vec<usize> {
        files
            .iter()
            .enumerate()
            .filter(|(_, file)| {
                !is_extra(&file.variant) && parent(&file.variant) == self.level.as_deref()
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn has_children(files: &[ZoneFile], variant: &str) -> bool {
        files
            .iter()
            .any(|file| parent(&file.variant) == Some(variant))
    }

    fn page(&self, files: &[ZoneFile]) -> (Vec<usize>, Vec<usize>, bool) {
        let candidates = self.candidates(files);
        let clues = candidates
            .iter()
            .any(|&index| Self::has_children(files, &files[index].variant));
        if !clues {
            return (candidates, Vec::new(), false);
        }
        let rest = candidates
            .get(self.page.min(candidates.len())..)
            .unwrap_or(&[]);
        let split = rest.len().min(CLUES_PER_PAGE);
        (rest[..split].to_vec(), rest[split..].to_vec(), true)
    }

    pub fn view(&self, files: &[ZoneFile]) -> LayoutView {
        let extras = files
            .iter()
            .enumerate()
            .filter(|(_, file)| {
                is_extra(&file.variant) && depth(&file.variant) == self.level_depth() + 1
            })
            .map(|(index, _)| ShownLayout {
                file: index,
                key: None,
                extra: true,
                turning: Turning::Fixed,
                orientation: Orientation::default(),
            });
        let shown = |index: usize, key: Option<u8>| ShownLayout {
            file: index,
            key,
            extra: false,
            turning: files[index].turning,
            orientation: match files[index].turning {
                Turning::Fixed => Orientation::default(),
                Turning::Rotates | Turning::Free => self.orientation,
            },
        };
        let changed = *self != Self::default();
        if let Some(chosen) = &self.chosen {
            return LayoutView {
                shown: files
                    .iter()
                    .position(|file| &file.variant == chosen)
                    .map(|index| shown(index, None))
                    .into_iter()
                    .chain(extras)
                    .collect(),
                next: Vec::new(),
                next_key: None,
                changed,
            };
        }
        let (front, next, clues) = self.page(files);
        let keyed = clues || front.len() > 1;
        LayoutView {
            shown: front
                .iter()
                .enumerate()
                .map(|(position, &index)| {
                    shown(
                        index,
                        (keyed && position < MAX_KEY).then_some(position as u8 + 1),
                    )
                })
                .chain(extras)
                .collect(),
            next_key: (!next.is_empty()).then_some(CLUES_PER_PAGE as u8 + 1),
            next: next.into_iter().map(|index| shown(index, None)).collect(),
            changed,
        }
    }

    /// 키를 누른다. 지금 받지 않는 키면 `false`다.
    pub fn press(&mut self, files: &[ZoneFile], key: u8) -> bool {
        let view = self.view(files);
        if !view.keys().contains(key) {
            return false;
        }
        match key {
            ROTATE_KEY => {
                self.orientation = self.orientation.rotated();
                return true;
            }
            MIRROR_KEY => {
                self.orientation = self.orientation.mirrored();
                return true;
            }
            RESET_KEY => {
                *self = Self::default();
                return true;
            }
            _ => {}
        }
        if view.next_key == Some(key) {
            self.page += CLUES_PER_PAGE;
            return true;
        }
        let Some(shown) = view.shown.iter().find(|shown| shown.key == Some(key)) else {
            return false;
        };
        if shown.turning == Turning::Fixed {
            // 다른 단서에 맞춘 방향을 돌지 않는 단서의 배치도에 물려주지 않는다.
            self.orientation = Orientation::default();
        }
        let variant = files[shown.file].variant.clone();
        if Self::has_children(files, &variant) {
            self.level = Some(variant);
            self.page = 0;
        } else {
            self.chosen = Some(variant);
        }
        true
    }
}
