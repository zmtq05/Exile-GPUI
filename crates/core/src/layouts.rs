use std::collections::HashSet;
use std::path::{Path, PathBuf};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZoneFile {
    pub variant: String,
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
    pub fn rotated(self, clockwise: bool) -> Self {
        let step = if clockwise { 1 } else { 3 };
        Self {
            quarter_turns: (self.quarter_turns + step) % 4,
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
    turns: Vec<(String, Orientation)>,
}

const CLUES_PER_PAGE: usize = 2;
const MAX_KEY: usize = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownLayout {
    /// `zone_files` 목록의 위치.
    pub file: usize,
    /// 이 그림을 고르는 숫자 키.
    pub key: Option<u8>,
    pub extra: bool,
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
    /// 받을 숫자 키 수. 키는 `1`부터 이어진다.
    pub fn key_count(&self) -> u8 {
        self.shown
            .iter()
            .filter_map(|shown| shown.key)
            .chain(self.next_key)
            .max()
            .unwrap_or(0)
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

    /// 그림의 방향. 따로 돌리지 않았으면 고른 단서의 방향을 물려받는다.
    pub fn orientation(&self, variant: &str) -> Orientation {
        let mut current = Some(variant);
        while let Some(variant) = current {
            if let Some((_, turn)) = self.turns.iter().find(|(name, _)| name == variant) {
                return *turn;
            }
            current = parent(variant);
        }
        Orientation::default()
    }

    pub fn turn(&mut self, variant: &str, change: impl FnOnce(Orientation) -> Orientation) {
        let turned = change(self.orientation(variant));
        self.turns.retain(|(name, _)| name != variant);
        self.turns.push((variant.to_owned(), turned));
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
                orientation: Orientation::default(),
            });
        let shown = |index: usize, key: Option<u8>| ShownLayout {
            file: index,
            key,
            extra: false,
            orientation: self.orientation(&files[index].variant),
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

    /// 숫자 키를 누른다. 바뀐 것이 없으면 `false`다.
    pub fn press(&mut self, files: &[ZoneFile], key: u8) -> bool {
        if self.chosen.is_some() || key == 0 {
            return false;
        }
        let view = self.view(files);
        if view.next_key == Some(key) {
            self.page += CLUES_PER_PAGE;
            return true;
        }
        let Some(shown) = view.shown.iter().find(|shown| shown.key == Some(key)) else {
            return false;
        };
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
