//! 보상 줄의 룬 그림을 게임 그림과 견주어 어느 룬형태 조합인지 알아낸다. 글꼴과 언어를 타지 않는다.
use super::{Image, RuneshapeGeometry, pixel_light};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
};

/// 팩을 만들 때 게임 표에서 뽑은 조합.
pub const RUNESHAPES_FILE: &str = "game/runeshapes.json";

/// 룬 그림의 종류 이름. `tools/extract/src/icons.ts`의 키이자 팩의 `icons/` 파일 이름이다.
pub fn rune_icon_kind(rune: &str) -> String {
    format!("rune_{}", rune.to_lowercase())
}

/// 룬을 놓은 순서와 그 보상. 순서가 같은데 보상이 다른 조합은 팩에 없다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runeshape {
    pub runes: Vec<String>,
    pub count: u32,
    pub reward: String,
}

/// 그림을 견주는 격자의 한 변.
const GRID: usize = 16;
/// 룬 그림에서 테두리를 뺀 안쪽만 견준다. 고른 룬은 테두리에 파란 장식이 붙는다.
const BORDER: f64 = 0.14;
/// 같은 룬으로 보는 최소 상관과, 두 번째로 닮은 룬과의 차이.
const ALIKE: f32 = 0.6;
const APART: f32 = 0.15;
/// 한 자리에서 이만큼 닮고 이만큼 차이가 나면 둘레를 더 찾지 않는다.
const CLEARLY_ALIKE: f32 = 0.8;
const CLEARLY_APART: f32 = 0.3;
/// 밝기의 표준편차가 평균의 이만큼도 안 되면 그림이 없는 종이다.
const BLANK: f32 = 0.08;

/// 화면 높이 2160에서 잰 룬 그림의 크기, 다음 그림까지의 간격, 줄 안의 자리.
const SIZE: f64 = 68.;
const STEP: f64 = 82.;
const LEFT: f64 = 48.;
const TOP: f64 = 5.5;

/// 평균을 0, 크기를 1로 맞춘 밝기.
struct Tile([f32; GRID * GRID]);
impl Tile {
    /// `image`의 `(x, y)`에서 한 변이 `size`인 칸. 두 번째 값은 평균 대비 표준편차다.
    fn new(image: &Image, x: f64, y: f64, size: f64) -> Option<(Self, f32)> {
        let (width, height) = (image.width as usize, image.height as usize);
        if x < 0. || y < 0. || x + size > width as f64 || y + size > height as f64 {
            return None;
        }
        // 칸마다 네 점을 이웃 픽셀 사이에서 읽는다.
        let point = |i: usize| {
            size * (BORDER + (1. - 2. * BORDER) * (i as f64 + 0.5) / (GRID * 2) as f64) - 0.5
        };
        let columns: [_; GRID * 2] = std::array::from_fn(|column| {
            let sx = (x + point(column)).max(0.);
            (sx as usize, sx.fract() as f32)
        });
        // 가로로 먼저 섞은 줄은 아래위 점이 함께 쓴다.
        let (first, last) = (columns[0].0, columns[GRID * 2 - 1].0);
        let mut light = vec![0.; last - first + 2];
        let mut blend = |y: usize| {
            let line = &image.bgra.as_chunks::<4>().0[y.min(height - 1) * width..][..width];
            for (light, pixel) in light.iter_mut().zip(&line[first..]) {
                *light = pixel_light(pixel) as f32;
            }
            // 오른쪽 끝에 닿은 칸은 마지막 픽셀을 되풀이한다.
            if last + 1 == width {
                light[last + 1 - first] = light[last - first];
            }
            let mut blended = [0.; GRID];
            for (cell, points) in blended.iter_mut().zip(columns.as_chunks::<2>().0) {
                let at = |(px, fx): (usize, f32)| {
                    let [left, right] = light[px - first..][..2] else {
                        return 0.;
                    };
                    left + (right - left) * fx
                };
                *cell = at(points[0]) + at(points[1]);
            }
            blended
        };
        let mut cells = [0.; GRID * GRID];
        let mut pair = (usize::MAX, [0.; GRID], [0.; GRID]);
        for row in 0..GRID * 2 {
            let sy = (y + point(row)).max(0.);
            let (py, fy) = (sy as usize, sy.fract() as f32);
            if pair.0 != py {
                let above = if pair.0.wrapping_add(1) == py {
                    pair.2
                } else {
                    blend(py)
                };
                pair = (py, above, blend(py + 1));
            }
            let cells = &mut cells[row / 2 * GRID..][..GRID];
            for ((cell, above), below) in cells.iter_mut().zip(&pair.1).zip(&pair.2) {
                *cell += above * (1. - fy) + below * fy;
            }
        }
        let count = cells.len() as f32;
        let mean = total(&cells, |v, _| v) / count;
        cells.iter_mut().for_each(|v| *v -= mean);
        let norm = total(&cells, |v, _| v * v).sqrt();
        let contrast = norm / count.sqrt() / mean.max(1.);
        cells.iter_mut().for_each(|v| *v /= norm.max(1.));
        Some((Self(cells), contrast))
    }
    fn likeness(&self, other: &Self) -> f32 {
        total(&self.0, |v, i| v * other.0[i])
    }
}
/// 칸마다 `value`를 더한다. 여덟 갈래로 나눠 더해야 컴파일러가 여러 칸을 한 번에 계산한다.
fn total(cells: &[f32; GRID * GRID], value: impl Fn(f32, usize) -> f32) -> f32 {
    let mut sums = [0.; 8];
    for i in (0..cells.len()).step_by(8) {
        for (lane, sum) in sums.iter_mut().enumerate() {
            *sum += value(cells[i + lane], i + lane);
        }
    }
    sums.iter().sum()
}

/// 룬 그림과 조합표. 팩에 자료가 없으면 비어 있고, 그때는 글자만 읽는다.
#[derive(Default)]
pub struct RuneBook {
    glyphs: Vec<Tile>,
    /// `glyphs`의 자리 번호로 적은 룬 순서와 `3x 이름` 꼴의 보상.
    rewards: BTreeMap<Vec<usize>, String>,
}
impl RuneBook {
    pub fn load(pack_dir: &Path) -> io::Result<Self> {
        let shapes = match std::fs::read(pack_dir.join(RUNESHAPES_FILE)) {
            Ok(json) => serde_json::from_slice::<Vec<Runeshape>>(&json)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        Self::new(&shapes, |rune| {
            let path = pack_dir.join(crate::datapack::icon_path(&rune_icon_kind(rune)));
            let icon = match image::open(path) {
                Ok(icon) => icon.into_rgba8(),
                Err(image::ImageError::IoError(error))
                    if error.kind() == io::ErrorKind::NotFound =>
                {
                    return Ok(None);
                }
                Err(error) => return Err(io::Error::other(error)),
            };
            let (width, height) = icon.dimensions();
            // 배경이 투명한 그림을 룬이 놓인 종이 색 위에 얹는다.
            let bgra = icon.pixels().flat_map(|p| {
                let [r, g, b, a] = p.0.map(u32::from);
                let over = |ink: u32, paper: u32| ((ink * a + paper * (255 - a)) / 255) as u8;
                [over(b, 170), over(g, 200), over(r, 215), 255]
            });
            Ok(Image::new(width, height, bgra.collect()).ok())
        })
    }
    /// 그림이 없는 룬이 든 조합은 뺀다. 그 줄은 글자로 읽는다.
    fn new(
        shapes: &[Runeshape],
        mut glyph: impl FnMut(&str) -> io::Result<Option<Image>>,
    ) -> io::Result<Self> {
        let mut book = Self::default();
        let mut known: HashMap<&str, Option<usize>> = HashMap::new();
        for rune in shapes.iter().flat_map(|shape| &shape.runes) {
            if known.contains_key(rune.as_str()) {
                continue;
            }
            let tile = glyph(rune)?
                .and_then(|image| Tile::new(&image, 0., 0., image.width.min(image.height).into()));
            known.insert(rune, tile.is_some().then_some(book.glyphs.len()));
            book.glyphs.extend(tile.map(|(tile, _)| tile));
        }
        for shape in shapes {
            let runes = shape.runes.iter().map(|rune| known[rune.as_str()]);
            if let Some(runes) = runes.collect::<Option<Vec<_>>>() {
                book.rewards
                    .insert(runes, format!("{}x {}", shape.count, shape.reward));
            }
        }
        Ok(book)
    }
    /// 윗변이 `top`인 줄의 보상. 룬을 하나라도 못 알아보거나 조합표에 없으면 `None`이다.
    ///
    /// `drop`은 룬이 `top`에서 잰 자리보다 내려온 정도다. 앞 줄에서 찾은 값부터 보고 이 줄의 값으로 바꾼다.
    pub(super) fn read(
        &self,
        captured: &Image,
        client_height: u32,
        top: f64,
        drop: &mut f64,
    ) -> Option<&str> {
        if self.glyphs.is_empty() {
            return None;
        }
        let scaled = |px| RuneshapeGeometry::scaled(px, client_height);
        // 첫 룬의 자리는 넉넉히 찾고, 그다음부터는 찾은 자리에서 잰다.
        let mut spot = Spot {
            x: scaled(LEFT),
            y: top + scaled(TOP),
            drop: *drop,
        };
        let mut reach = scaled(24.);
        let mut runes = Vec::new();
        loop {
            match self.search(captured, spot, reach, client_height) {
                Some((rune, found)) => {
                    runes.push(rune);
                    *drop = found.drop;
                    spot = Spot {
                        x: found.x + scaled(STEP),
                        ..found
                    };
                    reach = scaled(4.);
                }
                None if Tile::new(captured, spot.x, spot.y + spot.drop, scaled(SIZE))
                    .is_some_and(|(_, contrast)| contrast < BLANK) =>
                {
                    break;
                }
                // 무언가 있는데 모르는 그림이다. 룬이 끝났다고 보면 다른 조합이 된다.
                None => return None,
            }
        }
        self.rewards.get(&runes).map(String::as_str)
    }
    /// 둘레를 더 찾지 않아도 될 만큼 분명한 룬.
    fn clearly(&self, tile: &Tile) -> Option<usize> {
        let likeness = self.glyphs.iter().map(|glyph| tile.likeness(glyph));
        stands_out(likeness, CLEARLY_ALIKE, CLEARLY_APART)
    }
    /// `spot` 둘레에서 가장 닮은 룬과 그 자리.
    fn search(
        &self,
        captured: &Image,
        spot: Spot,
        reach: f64,
        client_height: u32,
    ) -> Option<(usize, Spot)> {
        let scaled = |px| RuneshapeGeometry::scaled(px, client_height);
        // `from`에 가까운 자리부터 본다.
        let around = |reach: f64, from: f64| {
            let steps = (reach / scaled(2.)).round() as i32;
            let mut moves: Vec<_> = (-steps..=steps)
                .map(|i| f64::from(i) * scaled(2.))
                .collect();
            moves.sort_by(|a, b| (a - from).abs().total_cmp(&(b - from).abs()));
            moves
        };
        let drops = around(scaled(4.), spot.drop);
        let mut nearest = vec![(0_f32, spot); self.glyphs.len()];
        for dx in around(reach, 0.) {
            for &drop in &drops {
                let here = Spot {
                    x: spot.x + dx,
                    drop,
                    ..spot
                };
                let tile = Tile::new(captured, here.x, here.y + drop, scaled(SIZE));
                let Some((tile, _)) = tile.filter(|(_, contrast)| *contrast >= BLANK) else {
                    continue;
                };
                if let Some(rune) = self.clearly(&tile) {
                    return Some((rune, here));
                }
                for (best, glyph) in nearest.iter_mut().zip(&self.glyphs) {
                    let like = tile.likeness(glyph);
                    if like > best.0 {
                        *best = (like, here);
                    }
                }
            }
        }
        let rune = stands_out(nearest.iter().map(|(like, _)| *like), ALIKE, APART)?;
        Some((rune, nearest[rune].1))
    }
}

/// 룬 그림을 찾는 자리.
#[derive(Clone, Copy)]
struct Spot {
    x: f64,
    y: f64,
    /// 줄에서 잰 자리 `y`보다 내려온 정도. 같은 줄의 룬은 모두 같다.
    drop: f64,
}

/// 룬마다 닮은 정도에서, 충분히 닮고 두 번째보다 뚜렷이 앞선 룬.
fn stands_out(likeness: impl Iterator<Item = f32>, alike: f32, apart: f32) -> Option<usize> {
    let (mut best, mut most, mut next) = (None, 0_f32, 0_f32);
    for (rune, like) in likeness.enumerate() {
        if like > most {
            (best, most, next) = (Some(rune), like, most);
        } else {
            next = next.max(like);
        }
    }
    best.filter(|_| most >= alike && most - next >= apart)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const PAPER: u8 = 200;
    const RUNES: [&str; 5] = ["Fire", "Cold", "Moon", "Soul", "Bait"];

    /// 룬마다 획의 자리가 다른 50픽셀짜리 그림.
    fn icon(rune: usize) -> Image {
        let mut seed = rune as u32 * 7919 + 17;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as i32 % 30 + 10
        };
        let mut light = vec![PAPER; 50 * 50];
        for _ in 0..5 {
            let (ax, ay, bx, by) = (next(), next(), next(), next());
            for t in 0..=60 {
                let (x, y) = ((ax * (60 - t) + bx * t) / 60, (ay * (60 - t) + by * t) / 60);
                for (x, y) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                    light[(y * 50 + x) as usize] = 40;
                }
            }
        }
        let bgra = light.iter().flat_map(|&v| [v, v, v, 255]).collect();
        Image::new(50, 50, bgra).unwrap()
    }
    pub fn book(shapes: &[(&[usize], u32, &str)]) -> RuneBook {
        let shapes: Vec<_> = shapes
            .iter()
            .map(|(runes, count, reward)| Runeshape {
                runes: runes.iter().map(|&rune| RUNES[rune].into()).collect(),
                count: *count,
                reward: (*reward).into(),
            })
            .collect();
        // `Bait`는 그림이 없다.
        RuneBook::new(&shapes, |name| {
            let rune = RUNES.iter().position(|rune| *rune == name).unwrap();
            Ok((name != "Bait").then(|| icon(rune)))
        })
        .unwrap()
    }
    /// 윗변이 `top`인 줄에 룬 그림을 화면 높이에 맞는 크기로 놓는다.
    pub fn draw(list: &mut Image, client_height: u32, top: f64, runes: &[usize]) {
        let scaled = |px| RuneshapeGeometry::scaled(px, client_height);
        let size = scaled(SIZE).round() as usize;
        for (i, &rune) in runes.iter().enumerate() {
            let icon = icon(rune);
            let left = scaled(LEFT + STEP * i as f64).round() as usize;
            let top = (top + scaled(TOP)).round() as usize;
            for y in 0..size {
                for x in 0..size {
                    let from = (y * 50 / size * 50 + x * 50 / size) * 4;
                    let to = ((top + y) * list.width as usize + left + x) * 4;
                    list.bgra[to..to + 4].copy_from_slice(&icon.bgra[from..from + 4]);
                }
            }
        }
    }
    fn read(book: &RuneBook, client_height: u32, moved: f64, runes: &[usize]) -> Option<String> {
        read_from(book, client_height, moved, runes, &mut 0.)
    }
    fn read_from(
        book: &RuneBook,
        client_height: u32,
        moved: f64,
        runes: &[usize],
        drop: &mut f64,
    ) -> Option<String> {
        let (width, height) = (client_height / 2, client_height / 20);
        let pixels = [PAPER, PAPER, PAPER, 255].repeat((width * height) as usize);
        let mut row = Image::new(width, height, pixels).unwrap();
        draw(&mut row, client_height, 5. + moved, runes);
        book.read(&row, client_height, 5., drop).map(String::from)
    }

    #[test]
    fn clipped_rune_is_not_a_blank_end_of_recipe() {
        let long = &[1, 2, 0, 3, 1, 2];
        let book = book(&[(&[1, 2], 1, "철 룬"), (long, 1, "돌 룬")]);
        let mut list =
            Image::new(1080, 108, [PAPER, PAPER, PAPER, 255].repeat(1080 * 108)).unwrap();
        draw(&mut list, 2160, 9., long);
        let clipped = Image::new(1080, 91, list.bgra[17 * 1080 * 4..].to_vec()).unwrap();
        assert_eq!(book.read(&clipped, 2160, -8., &mut 0.), None);
        assert_eq!(read(&book, 2160, 0., &[1, 2]).as_deref(), Some("1x 철 룬"));
    }

    #[test]
    fn a_row_is_told_by_the_order_of_its_runes_at_any_screen_size() {
        let book = book(&[
            (&[0, 1], 2, "철 룬"),
            (&[0, 1, 2], 3, "철 룬"),
            (&[1, 0], 1, "돌 룬"),
        ]);
        for height in [900, 1080, 1440, 1562, 2160] {
            for moved in [-1., 0., 1.] {
                let read = |runes: &[usize]| read(&book, height, moved, runes);
                assert_eq!(read(&[0, 1]).as_deref(), Some("2x 철 룬"), "{height}");
                assert_eq!(read(&[0, 1, 2]).as_deref(), Some("3x 철 룬"), "{height}");
                assert_eq!(read(&[1, 0]).as_deref(), Some("1x 돌 룬"), "{height}");
                assert_eq!(read(&[2, 0]), None, "{height}: 조합표에 없다");
                assert_eq!(read(&[]), None, "{height}: 룬이 없다");
            }
        }
    }
    /// 앞 줄에서 찾은 높이는 먼저 볼 자리일 뿐이라, 이 줄의 높이가 달라도 찾는다.
    #[test]
    fn the_height_found_in_the_row_above_is_only_a_hint() {
        let book = book(&[(&[0, 1, 2], 3, "철 룬")]);
        for (moved, above) in [(4., -4.), (-4., 4.), (0., 4.), (4., 4.)] {
            let mut drop = above;
            let read = read_from(&book, 2160, moved, &[0, 1, 2], &mut drop);
            assert_eq!(read.as_deref(), Some("3x 철 룬"), "{moved} {above}");
            assert!((drop - moved).abs() <= 2., "{moved} {above}: {drop}");
        }
    }
    /// 68픽셀 칸에 `strokes`의 세로획만 `ink` 밝기로 그린 룬.
    fn striped(strokes: &[(usize, usize)], ink: u8) -> Image {
        let bgra = (0..68 * 68).flat_map(|i| {
            let inked = strokes
                .iter()
                .any(|(from, to)| (*from..*to).contains(&(i % 68)));
            let light = if inked { ink } else { PAPER };
            [light, light, light, 255]
        });
        Image::new(68, 68, bgra.collect()).unwrap()
    }
    /// 화면 높이 2160의 한 줄에 그림마다 적힌 왼쪽 자리에 놓고 읽는다.
    fn read_striped(book: &RuneBook, runes: &[(Image, usize)]) -> Option<String> {
        let mut row = Image::new(1080, 108, [PAPER, PAPER, PAPER, 255].repeat(1080 * 108)).unwrap();
        for (rune, left) in runes {
            for (y, line) in rune.bgra.as_chunks::<{ 68 * 4 }>().0.iter().enumerate() {
                let at = ((y + TOP as usize) * 1080 + left) * 4;
                row.bgra[at..at + line.len()].copy_from_slice(line);
            }
        }
        book.read(&row, 2160, 0., &mut 0.).map(String::from)
    }
    /// 획이 오른쪽 끝에만 있는 룬이 조금 밀리면 제자리는 빈 종이로 보인다.
    #[test]
    fn a_moved_last_rune_is_not_taken_for_the_end_of_the_row() {
        let shapes = [(&["Fire"][..], "철 룬"), (&["Fire", "Moon"], "돌 룬")];
        let shapes = shapes.map(|(runes, reward)| Runeshape {
            runes: runes.iter().map(|rune| (*rune).into()).collect(),
            count: 1,
            reward: reward.into(),
        });
        let (fire, moon) = (striped(&[(14, 20), (30, 36)], 40), striped(&[(55, 58)], 40));
        let book = RuneBook::new(&shapes, |rune| {
            Ok(Some(if rune == "Fire" { &fire } else { &moon }.clone()))
        })
        .unwrap();
        let left = LEFT as usize;
        let next = left + STEP as usize;
        let read = |runes: &[(Image, usize)]| read_striped(&book, runes);
        assert_eq!(read(&[(fire.clone(), left)]).as_deref(), Some("1x 철 룬"));
        for moved in [0, 2, 4] {
            let runes = [(fire.clone(), left), (moon.clone(), next + moved)];
            assert_eq!(read(&runes).as_deref(), Some("1x 돌 룬"), "{moved}");
        }
    }
    /// 모양이 같아도 종이의 얼룩만큼 옅으면 룬이 아니다.
    #[test]
    fn a_faint_stain_shaped_like_a_rune_is_not_a_rune() {
        let shapes = [Runeshape {
            runes: vec!["Fire".into()],
            count: 1,
            reward: "철 룬".into(),
        }];
        let rune = |ink| striped(&[(14, 20), (30, 36)], ink);
        let book = RuneBook::new(&shapes, |_| Ok(Some(rune(40)))).unwrap();
        let read = |ink| read_striped(&book, &[(rune(ink), LEFT as usize)]);
        assert_eq!(read(40).as_deref(), Some("1x 철 룬"));
        assert_eq!(read(190), None);
    }
    /// 뒤에 모르는 룬이 더 있으면 앞의 룬만으로 짧은 조합이라고 하지 않는다.
    #[test]
    fn an_unknown_rune_is_not_taken_for_the_end_of_the_row() {
        let book = book(&[(&[0, 1], 2, "철 룬"), (&[0, 1, 4], 3, "철 룬")]);
        assert_eq!(read(&book, 1080, 0., &[0, 1]).as_deref(), Some("2x 철 룬"));
        for unknown in [&[0, 1, 4][..], &[0, 1, 3], &[4, 0, 1]] {
            assert_eq!(read(&book, 1080, 0., unknown), None, "{unknown:?}");
        }
    }
    #[test]
    fn a_pack_without_rune_recipes_leaves_every_row_to_the_text() {
        let dir = tempfile::tempdir().unwrap();
        let book = RuneBook::load(dir.path()).unwrap();
        assert_eq!(read(&book, 1080, 0., &[0, 1]), None);

        // 그림을 못 뽑은 룬이 있어도 다른 조합은 쓴다.
        std::fs::create_dir_all(dir.path().join("game")).unwrap();
        let shapes = r#"[{"runes":["Fire"],"count":1,"reward":"철 룬"}]"#;
        std::fs::write(dir.path().join(RUNESHAPES_FILE), shapes).unwrap();
        assert!(RuneBook::load(dir.path()).unwrap().rewards.is_empty());
        std::fs::write(dir.path().join(RUNESHAPES_FILE), "{").unwrap();
        assert!(RuneBook::load(dir.path()).is_err());
    }
}
