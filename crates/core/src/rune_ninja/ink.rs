//! 보상 한 줄의 그림에서 글자만 남겨 글자 인식이 잘 읽는 모양으로 다시 그린다.
use crate::detect::Image;

/// 이보다 진하면 글자가 지나간 자리로 본다.
const INKED: f32 = 0.4;

/// 가장 진한 곳이 종이보다 이만큼(비율)도 어둡지 않으면 글자가 없는 자리다. 종이의 얼룩은 0.1 안팎이다.
const FAINTEST: f32 = 0.2;
/// 진하기를 맞출 때 가장 진하다고 보는 자리.
const DARKEST: f64 = 0.995;

/// 글자의 진하기. 0은 종이, 1은 글자.
#[derive(Clone)]
pub(super) struct Ink {
    width: usize,
    height: usize,
    dark: Vec<f32>,
}

/// 다시 그리는 방법.
#[derive(Clone, Copy)]
pub(super) struct Shape {
    /// 원래 크기의 몇 배로 그리는지.
    pub scale: f64,
    /// 가로로 더 늘이는 정도.
    pub stretch: f64,
    /// 1보다 작으면 획이 굵어지고 크면 가늘어진다.
    pub gamma: f32,
}

impl Ink {
    const EMPTY: Self = Self {
        width: 0,
        height: 0,
        dark: Vec::new(),
    };
    pub fn new(image: &Image) -> Self {
        let (width, height) = (image.width as usize, image.height as usize);
        if width == 0 || height == 0 {
            return Self::EMPTY;
        }
        let light: Vec<f32> = image
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[b, g, r, _]| 0.114 * f32::from(b) + 0.587 * f32::from(g) + 0.299 * f32::from(r))
            .collect();
        // 종이에 얼룩이 있어 바탕의 밝기를 줄 높이만 한 칸마다 따로 잰다.
        let blocks = (width / height).max(1);
        let mut scratch = Vec::with_capacity(light.len());
        let paper: Vec<f32> = (0..blocks)
            .map(|block| {
                let columns = block * width / blocks..(block + 1) * width / blocks;
                scratch.clear();
                for line in light.chunks_exact(width) {
                    scratch.extend_from_slice(&line[columns.clone()]);
                }
                percentile(&mut scratch, 0.7).max(1.)
            })
            .collect();
        let paper_at = |x: usize| {
            let at = (x as f32 + 0.5) * blocks as f32 / width as f32 - 0.5;
            let at = at.clamp(0., blocks as f32 - 1.);
            let left = at as usize;
            let right = (left + 1).min(blocks - 1);
            paper[left] + (paper[right] - paper[left]) * (at - left as f32)
        };
        let background: Vec<_> = (0..width).map(paper_at).collect();
        let mut dark = light;
        for line in dark.chunks_exact_mut(width) {
            for (value, paper) in line.iter_mut().zip(&background) {
                *value = 1. - *value / paper;
            }
        }
        scratch.clear();
        scratch.extend_from_slice(&dark);
        // 가는 글꼴의 짧은 이름은 칸의 1%도 덮지 않는다. 99.5백분위가 흐릴 때만 99.8백분위까지 본다.
        let darkest = percentile(&mut scratch, DARKEST);
        if darkest < FAINTEST && percentile(&mut scratch, 0.998) < FAINTEST {
            return Self::EMPTY;
        }
        let darkest = darkest.max(FAINTEST);
        for dark in &mut dark {
            *dark = ((*dark / darkest - 0.15) / 0.8).clamp(0., 1.);
        }
        let mut ink = Self {
            width,
            height,
            dark,
        };
        ink.erase_borders();
        ink
    }

    /// 자리가 몇 픽셀 어긋나면 줄의 테두리가 함께 잘려 들어온다. 글자는 한 방향을 다 채우지 않는다.
    fn erase_borders(&mut self) {
        for y in 0..self.height {
            let line = &mut self.dark[y * self.width..][..self.width];
            if line.iter().filter(|dark| **dark > INKED).count() * 10 > self.width * 7 {
                line.fill(0.);
            }
        }
        for x in 0..self.width {
            let inked = self.column(x).filter(|dark| *dark > INKED).count();
            if inked * 10 > self.height * 9 {
                for y in 0..self.height {
                    self.dark[y * self.width + x] = 0.;
                }
            }
        }
    }

    fn column(&self, x: usize) -> impl Iterator<Item = f32> {
        self.dark.iter().skip(x).step_by(self.width.max(1)).copied()
    }
    fn is_blank(&self, x: usize) -> bool {
        self.column(x).all(|dark| dark <= INKED)
    }
    /// 세로줄 번호 순서대로 옮긴다. `None`은 빈 줄이다.
    fn columns(&self, columns: &[Option<usize>]) -> Self {
        let dark = (0..self.height)
            .flat_map(|y| {
                columns
                    .iter()
                    .map(move |x| x.map_or(0., |x| self.dark[y * self.width + x]))
            })
            .collect();
        Self {
            width: columns.len(),
            height: self.height,
            dark,
        }
    }

    /// 넓은 틈을 `gap`까지 좁힌다. Windows 글자 인식은 띄어 쓴 한 글자(`룬`)를 자주 버린다.
    pub fn close_gaps(&self, gap: usize) -> Self {
        let mut blank = gap;
        let columns: Vec<_> = (0..self.width)
            .filter(|x| {
                blank = if self.is_blank(*x) { blank + 1 } else { 0 };
                blank <= gap
            })
            .map(Some)
            .collect();
        self.columns(&columns)
    }

    pub fn is_empty(&self) -> bool {
        self.dark.is_empty()
    }

    /// 첫 낱말. 수량이 있는 줄이면 `3x`다.
    pub fn first_word(&self, gap: usize) -> Self {
        let Some(start) = (0..self.width).find(|x| !self.is_blank(*x)) else {
            return self.columns(&[]);
        };
        let mut end = start;
        for x in start..self.width {
            if !self.is_blank(x) {
                end = x + 1;
            } else if x + 1 - end >= gap {
                break;
            }
        }
        let columns: Vec<_> = (start..end).map(Some).collect();
        self.columns(&columns)
    }

    /// `12x`를 숫자와 `x`로 가른다. 획이 붙는 글꼴이 있어 `x`가 시작할 만한 곳에서 가장 옅은 자리를 고른다.
    pub fn split_multiplier(&self, em: f64) -> (Self, Self) {
        let from_end = |ems: f64| (self.width as f64 - ems * em).max(1.) as usize;
        let cut = (from_end(0.62)..=from_end(0.32))
            .min_by(|a, b| {
                let ink = |x| self.column(x).sum::<f32>();
                ink(*a).total_cmp(&ink(*b))
            })
            .unwrap_or(self.width / 2);
        let columns: Vec<_> = (0..self.width).map(Some).collect();
        let (digits, x) = columns.split_at(cut.min(self.width));
        (self.columns(digits), self.columns(x))
    }

    /// `gap`만큼 띄워 옆에 붙인다.
    pub fn beside(&self, other: &Self, gap: usize) -> Self {
        let width = self.width + gap + other.width;
        let mut dark = Vec::with_capacity(width * self.height);
        for y in 0..self.height {
            dark.extend(&self.dark[y * self.width..][..self.width]);
            dark.extend(std::iter::repeat_n(0., gap));
            dark.extend(&other.dark[y * other.width..][..other.width]);
        }
        Self {
            width,
            height: self.height,
            dark,
        }
    }
    /// 같은 것을 여러 번 늘어놓는다. 한두 글자만 있는 그림은 글자 인식이 글자로 보지 않는다.
    pub fn repeat(&self, times: usize, gap: usize) -> Self {
        (1..times).fold(self.clone(), |row, _| row.beside(self, gap))
    }

    /// 흰 바탕에 검은 글자로 그린다.
    pub fn draw(&self, shape: Shape) -> Image {
        const PAD: usize = 24;
        let (scale_x, scale_y) = (shape.scale * shape.stretch, shape.scale);
        let inner_width = (self.width as f64 * scale_x) as usize;
        let inner_height = (self.height as f64 * scale_y) as usize;
        let columns = Resample::new(self.width, inner_width, scale_x);
        let lines = Resample::new(self.height, inner_height, scale_y);
        let mut wide = Vec::with_capacity(inner_width * self.height);
        let mut white = vec![false; self.height];
        for (y, blank) in white.iter_mut().enumerate() {
            let line = &self.dark[y * self.width..][..self.width];
            // 획으로 보지 않는 옅은 점도 보간 결과에 영향을 준다. 진하기가 모두 0인 줄만 건너뛴다.
            if shape.gamma > 0. && line.iter().all(|&dark| dark == 0.) {
                *blank = true;
                wide.resize(wide.len() + inner_width, 0.);
                continue;
            }
            wide.extend(columns.0.iter().map(|&([a, b, c, d], [wa, wb, wc, wd])| {
                line[a] * wa + line[b] * wb + line[c] * wc + line[d] * wd
            }));
        }
        let (width, height) = (inner_width + 2 * PAD, inner_height + 2 * PAD);
        let mut bgra = vec![255; width * height * 4];
        for (y, &(from, [wa, wb, wc, wd])) in lines.0.iter().enumerate() {
            if from.iter().all(|&i| white[i]) {
                continue;
            }
            // 가로 위치가 달라도 세로로 섞는 네 줄과 가중치는 같다.
            let [a, b, c, d] = from.map(|i| &wide[i * inner_width..][..inner_width]);
            let line = &mut bgra[((y + PAD) * width + PAD) * 4..][..inner_width * 4];
            for (x, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let dark = (a[x] * wa + b[x] * wb + c[x] * wc + d[x] * wd).clamp(0., 1.);
                let dark = if shape.gamma == 1. {
                    dark
                } else {
                    dark.powf(shape.gamma)
                };
                let gray = 255 - (dark * 255.) as u8;
                *pixel = [gray, gray, gray, 255];
            }
        }
        Image {
            width: width as u32,
            height: height as u32,
            bgra,
        }
    }
}

fn percentile(values: &mut [f32], at: f64) -> f32 {
    let index = (values.len() as f64 * at) as usize;
    *values.select_nth_unstable_by(index, f32::total_cmp).1
}

/// 이웃 네 픽셀을 섞어 늘인다(Catmull-Rom).
struct Resample(Vec<([usize; 4], [f32; 4])>);
impl Resample {
    fn new(from: usize, to: usize, scale: f64) -> Self {
        let last = from as i64 - 1;
        let mix = |i: usize| {
            let at = (i as f64 + 0.5) / scale - 0.5;
            let t = (at - at.floor()) as f32;
            let first = at.floor() as i64 - 1;
            (
                [0, 1, 2, 3].map(|n| (first + n).clamp(0, last) as usize),
                [
                    ((-0.5 * t + 1.) * t - 0.5) * t,
                    (1.5 * t - 2.5) * t * t + 1.,
                    ((-1.5 * t + 2.) * t + 0.5) * t,
                    (0.5 * t - 0.5) * t * t,
                ],
            )
        };
        Self((0..to).map(mix).collect())
    }
    #[cfg(test)]
    fn at(&self, i: usize, value: impl Fn(usize) -> f32) -> f32 {
        let (from, weight) = &self.0[i];
        from.iter().zip(weight).map(|(i, w)| value(*i) * w).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `#`은 글자, `.`은 종이.
    fn ink(lines: &[&str]) -> Ink {
        Ink {
            width: lines[0].len(),
            height: lines.len(),
            dark: lines
                .iter()
                .flat_map(|line| line.bytes().map(|c| f32::from(u8::from(c == b'#'))))
                .collect(),
        }
    }
    fn text(ink: &Ink) -> Vec<String> {
        ink.dark
            .chunks(ink.width.max(1))
            .map(|line| {
                line.iter()
                    .map(|d| if *d > INKED { '#' } else { '.' })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn wide_gaps_are_narrowed_and_narrow_ones_kept() {
        let word = ink(&["..#.#.....##...", "..#.......#...."]);
        assert_eq!(text(&word.close_gaps(2)), ["#.#..##..", "#....#..."]);
        assert_eq!(text(&word.first_word(3)), ["#.#", "#.."]);
        assert!(text(&ink(&["...."]).first_word(2)).is_empty());
    }
    #[test]
    fn the_multiplier_is_split_from_the_digits_at_the_thinnest_column() {
        // 숫자와 `x`가 아래에서 붙어 있다.
        let (digits, x) = ink(&["####..#.#", "####..#.#", "#########"]).split_multiplier(10.);
        assert_eq!(text(&digits), ["####", "####", "####"]);
        assert_eq!(x.width, 5);
        assert_eq!(text(&ink(&["#"]).repeat(3, 2)), ["#..#..#"]);
    }
    #[test]
    fn stained_paper_and_the_border_of_the_row_are_not_ink() {
        let (width, height) = (120, 40);
        let bgra = (0..height)
            .flat_map(|y| {
                (0..width).flat_map(move |x| {
                    let paper = 120 + x;
                    let letter = (50..54).contains(&x) && (10..30).contains(&y);
                    let border = y == 1 || x == 117;
                    [if letter || border { 30 } else { paper as u8 }; 4]
                })
            })
            .collect();
        let ink = Ink::new(&Image::new(width, height, bgra).unwrap());
        let inked: Vec<_> = (0..ink.width).filter(|x| !ink.is_blank(*x)).collect();
        assert_eq!(inked, [50, 51, 52, 53]);
    }
    #[test]
    fn stains_without_letters_are_an_empty_cell() {
        let bgra = (0..120 * 40).flat_map(|i| [150 + (i * 7 % 13) as u8; 4]);
        let blank = Ink::new(&Image::new(120, 40, bgra.collect()).unwrap());
        assert!(blank.is_empty() && blank.close_gaps(3).is_empty());
    }
    #[test]
    fn drawing_keeps_the_letters_in_place_on_white() {
        let shape = Shape {
            scale: 4.,
            stretch: 1.,
            gamma: 1.,
        };
        let image = ink(&["....", ".#..", "...."]).draw(shape);
        assert_eq!((image.width, image.height), (16 + 48, 12 + 48));
        let at = |x: u32, y: u32| image.bgra[((y * image.width + x) * 4) as usize];
        assert_eq!(at(0, 0), 255);
        assert!(at(24 + 6, 24 + 6) < 60);
        assert!(at(24 + 14, 24 + 6) > 240);
    }

    #[test]
    fn drawing_matches_separate_horizontal_and_vertical_samples() {
        let mut word = ink(&[".#...#.", "..###..", "#..##..", "..#..##"]);
        word.dark[9] = 0.27;
        word.dark[16] = 0.83;
        assert_draw_matches_samples(&word);
    }

    #[test]
    fn blank_rows_keep_faint_strokes_and_their_interpolated_edges() {
        let mut word = ink(&["....."; 19]);
        assert_draw_matches_samples(&word);
        word.dark[4 * 5 + 1] = 0.03;
        word.dark[13 * 5 + 4] = 1.;
        assert_draw_matches_samples(&word);
    }

    fn assert_draw_matches_samples(word: &Ink) {
        for (scale, stretch, gamma) in [(3.5, 0.7, 1.), (1.3, 1., 0.5), (0.9, 1., 2.)] {
            let image = word.draw(Shape {
                scale,
                stretch,
                gamma,
            });
            let width = (word.width as f64 * (scale * stretch)) as usize;
            let height = (word.height as f64 * scale) as usize;
            assert_eq!(image.width as usize, width + 48);
            assert_eq!(image.height as usize, height + 48);
            let columns = Resample::new(word.width, width, scale * stretch);
            let lines = Resample::new(word.height, height, scale);
            let mut expected = vec![255; (width + 48) * (height + 48) * 4];
            for y in 0..height {
                for x in 0..width {
                    let dark = lines.at(y, |row| {
                        columns.at(x, |col| word.dark[row * word.width + col])
                    });
                    let gray = 255 - (dark.clamp(0., 1.).powf(gamma) * 255.) as u8;
                    let i = ((y + 24) * (width + 48) + x + 24) * 4;
                    expected[i..i + 4].copy_from_slice(&[gray, gray, gray, 255]);
                }
            }
            assert_eq!(image.bgra, expected);
        }
    }
}
