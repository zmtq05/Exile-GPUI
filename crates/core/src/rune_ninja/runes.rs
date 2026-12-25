//! 보상 줄의 룬 그림을 게임 그림과 견주어 어느 룬형태 조합인지 알아낸다. 글꼴과 언어를 타지 않는다.
use super::{Image, RuneshapeGeometry};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
};

/// 팩을 만들 때 게임 표에서 뽑은 조합.
pub const RUNESHAPES_FILE: &str = "game/runeshapes.json";

/// 룬 그림의 종류 이름. `tools/datapack/icons.toml`의 표 이름이자 팩의 `icons/` 파일 이름이다.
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
        let light = |x: usize, y: usize| {
            let at = (y.min(height - 1) * width + x.min(width - 1)) * 4;
            image.bgra[at..at + 3]
                .iter()
                .map(|&v| f32::from(v))
                .sum::<f32>()
        };
        // 칸마다 네 점을 이웃 픽셀 사이에서 읽는다.
        let point = |i: usize| {
            size * (BORDER + (1. - 2. * BORDER) * (i as f64 + 0.5) / (GRID * 2) as f64) - 0.5
        };
        let mut cells = [0.; GRID * GRID];
        for row in 0..GRID * 2 {
            let sy = (y + point(row)).max(0.);
            let fy = sy.fract() as f32;
            for column in 0..GRID * 2 {
                let sx = (x + point(column)).max(0.);
                let fx = sx.fract() as f32;
                let (px, py) = (sx as usize, sy as usize);
                cells[row / 2 * GRID + column / 2] +=
                    (light(px, py) * (1. - fx) + light(px + 1, py) * fx) * (1. - fy)
                        + (light(px, py + 1) * (1. - fx) + light(px + 1, py + 1) * fx) * fy;
            }
        }
        let mean = cells.iter().sum::<f32>() / cells.len() as f32;
        cells.iter_mut().for_each(|v| *v -= mean);
        let norm = cells.iter().map(|v| v * v).sum::<f32>().sqrt();
        let contrast = norm / (cells.len() as f32).sqrt() / mean.max(1.);
        cells.iter_mut().for_each(|v| *v /= norm.max(1.));
        Some((Self(cells), contrast))
    }
    fn likeness(&self, other: &Self) -> f32 {
        self.0.iter().zip(&other.0).map(|(a, b)| a * b).sum()
    }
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
            let path = pack_dir.join(format!("icons/{}.png", rune_icon_kind(rune)));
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
    pub(super) fn read(&self, captured: &Image, client_height: u32, top: f64) -> Option<&str> {
        if self.glyphs.is_empty() {
            return None;
        }
        let scaled = |px| RuneshapeGeometry::scaled(px, client_height);
        let y = top + scaled(TOP);
        let mut runes = Vec::new();
        // 첫 룬의 자리는 넉넉히 찾고, 그다음부터는 찾은 자리에서 잰다.
        let (mut x, mut reach) = (scaled(LEFT), scaled(24.));
        loop {
            if let Some((rune, found)) = self.find(captured, (x, y), reach, client_height) {
                runes.push(rune);
                (x, reach) = (found + scaled(STEP), scaled(4.));
            } else if Tile::new(captured, x, y, scaled(SIZE)).is_some_and(|(_, c)| c >= BLANK) {
                // 무언가 있는데 모르는 그림이다. 룬이 끝났다고 보면 다른 조합이 된다.
                return None;
            } else {
                break;
            }
        }
        self.rewards.get(&runes).map(String::as_str)
    }
    /// `(x, y)` 둘레에서 가장 닮은 룬과 그 왼쪽 변.
    fn find(
        &self,
        captured: &Image,
        (x, y): (f64, f64),
        reach: f64,
        client_height: u32,
    ) -> Option<(usize, f64)> {
        let scaled = |px| RuneshapeGeometry::scaled(px, client_height);
        let around = |reach: f64| {
            let steps = (reach / scaled(2.)).round() as i32;
            (-steps..=steps).map(move |step| f64::from(step) * scaled(2.))
        };
        let mut likeness = vec![(0_f32, 0.); self.glyphs.len()];
        for (dx, dy) in around(reach).flat_map(|dx| around(scaled(4.)).map(move |dy| (dx, dy))) {
            let Some((tile, contrast)) = Tile::new(captured, x + dx, y + dy, scaled(SIZE)) else {
                continue;
            };
            if contrast < BLANK {
                continue;
            }
            for (best, glyph) in likeness.iter_mut().zip(&self.glyphs) {
                let like = tile.likeness(glyph);
                if like > best.0 {
                    *best = (like, x + dx);
                }
            }
        }
        let (rune, &(best, left)) = likeness
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.0.total_cmp(&b.1.0))?;
        let next = likeness
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != rune)
            .fold(0_f32, |next, (_, (like, _))| next.max(*like));
        (best >= ALIKE && best - next >= APART).then_some((rune, left))
    }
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
        let (width, height) = (client_height / 2, client_height / 20);
        let pixels = [PAPER, PAPER, PAPER, 255].repeat((width * height) as usize);
        let mut row = Image::new(width, height, pixels).unwrap();
        draw(&mut row, client_height, 5. + moved, runes);
        book.read(&row, client_height, 5.).map(String::from)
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
