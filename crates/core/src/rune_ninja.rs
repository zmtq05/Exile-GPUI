mod ink;
mod reading;
mod runes;

use self::{
    ink::{Ink, Shape},
    reading::{Candidate, Distances, Readings, Strokes},
};
pub use self::{
    reading::RewardNames,
    runes::{RUNESHAPES_FILE, RuneBook, Runeshape, rune_icon_kind},
};
pub use crate::search_strings::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID};
use crate::{
    datapack::{DataPack, Items, Names},
    detect::Image,
    geometry::{PhysicalPoint, PhysicalRect, pillarbox_offset},
    stash_ninja::{GroupId, valid_price},
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    sync::{Arc, LazyLock},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OcrLanguage {
    Auto,
    Korean,
    English,
}
impl OcrLanguage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Korean => "ko",
            Self::English => "en",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        [Self::Auto, Self::Korean, Self::English]
            .into_iter()
            .find(|l| l.as_str() == s)
    }
}
pub use crate::colored_text::parse_hex_rgb;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutocorrectRule {
    pub patterns: Vec<String>,
    pub replacement: String,
}
impl AutocorrectRule {
    pub fn parse(s: &str) -> Option<Self> {
        let (patterns, replacement) = s.split_once("=>").or_else(|| s.split_once('§'))?;
        let patterns: Vec<_> = patterns.split(',').map(String::from).collect();
        if patterns.iter().any(|s| s.trim().is_empty()) {
            return None;
        }
        Some(Self {
            patterns,
            replacement: replacement.into(),
        })
    }
}
impl fmt::Display for AutocorrectRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}=>{}", self.patterns.join(","), self.replacement)
    }
}

const WARDING_KO: &str = "분해의 수호하는 룬";
const DISINTEGRATION: &str = "Warding Rune of Disintegration";

pub fn default_autocorrect_entries() -> Vec<String> {
    vec![
        "ix ,lx =>1x ".into(),
        "iox ,lox ,i0x ,l0x ,1ox =>10x ".into(),
        "greatwolfs=>greatwolf's".into(),
        "ofthe=>of the".into(),
        // Warding Rune of Salvaging과 한국어 이름이 같지만 룬형태 조합은 이것만 준다.
        format!("{WARDING_KO}=>{DISINTEGRATION}"),
    ]
}

pub struct RuneshapeGeometry;
impl RuneshapeGeometry {
    pub fn capture_rect((w, h): (u32, u32), controller_mode: bool) -> PhysicalRect {
        let scale = |n: f64, d: f64| (h as f64 * n / d).round() as u32;
        let (text, y, width) = if controller_mode {
            (scale(19., 120.), scale(23., 96.), scale(25., 72.))
        } else {
            (scale(1., 8.), scale(11., 80.), scale(17., 45.))
        };
        // 룬 그림은 글자를 읽는 자리보다 왼쪽에서 시작한다.
        let runes = scale(1., 40.);
        let x = (pillarbox_offset(w, h) as u32 + runes).min(w);
        PhysicalRect {
            x: x as i32,
            y: y as i32,
            width: (text - runes + width).min(w - x),
            height: scale(52., 100.).min(h - y),
        }
    }
    /// 글자를 읽는 자리가 캡처의 왼쪽 변에서 떨어진 거리.
    fn text_left(h: u32, controller_mode: bool) -> f64 {
        Self::scaled(if controller_mode { 288. } else { 216. }, h)
    }
    /// 화면 높이 2160에서 잰 픽셀 수를 이 화면 높이에 맞춘다.
    fn scaled(px: f64, h: u32) -> f64 {
        px * f64::from(h) / 2160.
    }
    /// 줄의 높이와 다음 줄까지의 간격. 룬이 많은 보상은 그림 아래에 이름을 써서 두 줄이다.
    pub fn card(h: u32, two_line: bool) -> (f64, f64) {
        let height = if two_line { 146. } else { 79. };
        (Self::scaled(height, h), Self::scaled(height + 16., h))
    }
    /// 스크롤로 글자 칸 윗부분이 잘렸으면 아랫변은 그대로 두고 보이는 부분만 읽는다.
    fn text_cell(
        captured: &Image,
        h: u32,
        controller_mode: bool,
        top: f64,
        high_tier: bool,
    ) -> Option<Image> {
        let (height, _) = Self::card(h, high_tier);
        let y = (top + height - Self::scaled(75., h)).ceil();
        // 한 줄짜리는 왼쪽에 룬 그림이 있다.
        let left = Self::text_left(h, controller_mode);
        let x = left + Self::scaled(if high_tier { 8. } else { 234. }, h);
        let rect = PhysicalRect {
            x: x as i32,
            y: y.max(0.) as i32,
            // 컨트롤러 화면은 글자를 읽는 자리가 더 좁다.
            width: ((left + Self::scaled(800., h)).min(captured.width.into()) - x).max(0.) as u32,
            height: (Self::scaled(71., h) + y.min(0.)) as u32,
        };
        if rect.width == 0 || rect.height == 0 {
            return None;
        }
        captured.crop(rect).ok()
    }
    /// 스크롤하지 않은 첫 줄 위에 남는 캡처 여백.
    fn first_row_margin(h: u32) -> f64 {
        Self::scaled(9., h)
    }
    /// `first_row`는 캡처에서 찾은 첫 줄의 윗변이다. 못 찾았으면 스크롤하지 않은 목록의 자리를 쓴다.
    pub fn overlay_origin(
        client: PhysicalRect,
        controller_mode: bool,
        first_row: Option<i32>,
    ) -> PhysicalPoint {
        let h = client.height;
        let x =
            i64::from(pillarbox_offset(client.width, h)) + (f64::from(h / 2) * 1.01).round() as i64;
        let y = match first_row {
            Some(top) => {
                i64::from(Self::capture_rect((client.width, h), controller_mode).y) + i64::from(top)
            }
            None => (h as f64 * if controller_mode { 11. / 45. } else { 5. / 36. }).round() as i64,
        };
        let add = |origin: i32, offset: i64| {
            (i64::from(origin) + offset).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        };
        PhysicalPoint {
            x: add(client.x, x),
            y: add(client.y, y),
        }
    }
}

/// BGRA 픽셀의 세 색을 더한 밝기. 한 정수에서 꺼내야 컴파일러가 여러 픽셀을 한 번에 계산한다.
fn pixel_light(pixel: &[u8; 4]) -> u32 {
    let bgra = u32::from_le_bytes(*pixel);
    (bgra & 0xff) + (bgra >> 8 & 0xff) + (bgra >> 16 & 0xff)
}

/// 가장 밝은 줄 대비 밝기(%)가 이 값 이하면 보상 줄이 아니다.
const GAP_LIGHT: u32 = 65;

/// 캡처에서 보상 줄과 그 사이의 틈을 밝기로 가른다.
///
/// 재 보니 보상 줄은 66% 이상이고 틈은 16줄 모두 65% 이하다. 커서를 올린 줄은 금색 테두리의
/// 빛이 번져 틈의 가장자리도 65%까지 밝아진다.
struct ListLines<'a> {
    pixels: &'a [[u8; 4]],
    width: usize,
    height: usize,
    /// 룬 그림이 끝나는 자리. 여기부터 오른쪽만 본다.
    left: usize,
    client_height: u32,
    /// 보상 줄로 보는 가장 어두운 밝기.
    least: u32,
}
impl<'a> ListLines<'a> {
    fn new(captured: &'a Image, client_height: u32) -> Self {
        let width = captured.width as usize;
        let left = RuneshapeGeometry::text_left(client_height, false)
            + RuneshapeGeometry::scaled(272., client_height);
        let mut lines = Self {
            pixels: captured.bgra.as_chunks().0,
            width,
            height: if width == 0 {
                0
            } else {
                captured.height as usize
            },
            left: (left as usize).min(width.saturating_sub(1)),
            client_height,
            least: 0,
        };
        let brightest = (0..lines.height).fold(1, |brightest, y| {
            if lines.reaches(y, brightest + 1) {
                let mut line: Vec<_> = lines.line(y).iter().map(pixel_light).collect();
                *line.select_nth_unstable(lines.quarter()).1
            } else {
                brightest
            }
        });
        lines.least = ((GAP_LIGHT + 1) * brightest).div_ceil(100);
        lines
    }
    fn line(&self, y: usize) -> &'a [[u8; 4]] {
        &self.pixels[y * self.width..][self.left..self.width]
    }
    /// 줄은 글자가 덮은 부분보다 바탕이 넓어서, 밝은 쪽 1/4 지점이 바탕의 밝기다.
    fn quarter(&self) -> usize {
        (self.width - self.left) * 3 / 4
    }
    /// 바탕이 `least` 이상으로 밝은지. 정렬하지 않고 그보다 어두운 픽셀만 세면 알 수 있다.
    fn reaches(&self, y: usize, least: u32) -> bool {
        let darker = |pixel| u32::from(pixel_light(pixel) < least);
        self.line(y).iter().map(darker).sum::<u32>() as usize <= self.quarter()
    }
    fn is_lit(&self, y: usize) -> bool {
        self.reaches(y, self.least)
    }
    /// `from..to`(2160 기준)만큼 `top`에서 내려온 자리가 대부분 보상 줄인지.
    fn is_card(&self, top: f64, (from, to): (f64, f64)) -> bool {
        let scaled = |px| RuneshapeGeometry::scaled(px, self.client_height);
        let at = |px| (top + scaled(px)).round().max(0.) as usize;
        let (from, to) = (at(from), at(to));
        to <= self.height && (from..to).filter(|y| self.is_lit(*y)).count() * 2 > to - from
    }
    /// 글자까지 온전히 보이는 첫 줄의 윗변(캡처 이미지 기준). 스크롤한 목록은 줄 중간에서 멈춘다.
    fn first_row(&self) -> Option<i32> {
        let scaled = |px| RuneshapeGeometry::scaled(px, self.client_height);
        let mut bottom = 0;
        while bottom < self.height {
            let lit = self.is_lit(bottom);
            let end = (bottom + 1..self.height)
                .find(|y| self.is_lit(*y) != lit)
                .unwrap_or(self.height);
            // 두 줄짜리의 두 칸 사이에 있는 선도 어둡지만 세 줄을 넘지 않는다.
            let gap = !lit && (end - bottom) as f64 >= scaled(10.);
            // 두 줄짜리의 글자 칸이 다 보이는 높이. 한 줄짜리도 이만큼 보이면 글자가 온전하다.
            if gap && bottom as f64 >= scaled(67.) {
                let bottom = bottom as f64;
                let (one_line, _) = RuneshapeGeometry::card(self.client_height, false);
                let (two_line, _) = RuneshapeGeometry::card(self.client_height, true);
                // 한 줄짜리면 윗변 바로 위가 틈이고, 두 줄짜리면 그 자리가 그림 칸이다.
                let above = bottom - one_line;
                let high_tier = above >= scaled(4.) && self.is_card(above, (-6., -1.));
                let height = if high_tier { two_line } else { one_line };
                return Some((bottom - height).round() as i32);
            }
            bottom = end;
        }
        None
    }
}

/// 디버그용 그림을 두 배로 키운다. 원본이 손상됐거나 크기를 표현할 수 없으면 빈 그림을 돌려준다.
pub fn upscale_2x(image: &Image) -> Image {
    try_upscale_2x(image).unwrap_or_else(|| Image {
        width: 0,
        height: 0,
        bgra: Vec::new(),
    })
}

fn try_upscale_2x(image: &Image) -> Option<Image> {
    // 픽셀 중심을 맞추면 두 이웃의 가중치는 항상 3:1이다.
    fn neighbor(i: usize, n: usize) -> usize {
        if i.is_multiple_of(2) {
            (i / 2).saturating_sub(1)
        } else {
            (i / 2 + 1).min(n - 1)
        }
    }

    fn pack_bgra_u16_lanes([b, g, r, a]: [u8; 4]) -> u64 {
        u64::from_le_bytes([b, 0, g, 0, r, 0, a, 0])
    }

    fn round_bgra_div16(sum: u64) -> [u8; 4] {
        const HALF_DIVISOR_PER_LANE: u64 = 0x0008_0008_0008_0008;
        let [b, _, g, _, r, _, a, _] = ((sum + HALF_DIVISOR_PER_LANE) >> 4).to_le_bytes();
        [b, g, r, a]
    }

    image.check_size().ok()?;
    let mut scaled = Image {
        width: image.width.checked_mul(2)?,
        height: image.height.checked_mul(2)?,
        bgra: Vec::new(),
    };
    if image.bgra.is_empty() {
        return Some(scaled);
    }
    scaled
        .bgra
        .try_reserve_exact(image.bgra.len().checked_mul(4)?)
        .ok()?;
    let w = image.width as usize;
    let h = image.height as usize;
    let pixels = image.bgra.as_chunks::<4>().0;
    let row = |y: usize| &pixels[y * w..][..w];
    for y in 0..2 * h {
        let mut vertical = row(y / 2)
            .iter()
            .zip(row(neighbor(y, h)))
            .map(|(&a, &b)| 3 * pack_bgra_u16_lanes(a) + pack_bgra_u16_lanes(b));
        let mut left = vertical.next()?;
        scaled.bgra.extend_from_slice(&round_bgra_div16(4 * left));
        for right in vertical {
            scaled
                .bgra
                .extend_from_slice(&round_bgra_div16(3 * left + right));
            scaled
                .bgra
                .extend_from_slice(&round_bgra_div16(left + 3 * right));
            left = right;
        }
        scaled.bgra.extend_from_slice(&round_bgra_div16(4 * left));
    }
    Some(scaled)
}

pub fn is_meaningful_ocr_line(text: &str) -> bool {
    text.chars().filter(|c| ('가'..='힣').contains(c)).count() >= 2
        || text.bytes().filter(u8::is_ascii_alphanumeric).count() >= 6
}
#[derive(Debug, Clone)]
pub struct ScannedRow {
    /// 처음 읽은 글자.
    pub raw_text: String,
    pub reward: RowReward,
    pub high_tier: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowReward {
    /// 룬 그림이나 여러 번의 글자 인식으로 확정한 보상.
    Resolved(String),
    /// 판독에 실패한 줄의 원문은 문제 해결 창에만 쓴다.
    Rejected,
}

impl ScannedRow {
    fn from_ocr(raw_text: String, mut readings: Readings<'_>, high_tier: bool) -> Self {
        Self {
            raw_text,
            reward: readings
                .reward()
                .map_or(RowReward::Rejected, RowReward::Resolved),
            high_tier,
        }
    }
}

/// 글자의 크기(em)를 이만큼으로 맞춰 다시 그린다.
fn shape(em: f64, stretch: f64, gamma: f32) -> impl Fn(f64) -> Shape {
    move |text_em| Shape {
        scale: em / text_em,
        stretch,
        gamma,
    }
}

/// 보상 한 줄을 모양을 바꿔 가며 읽는다. 같은 답이 두 번 나오면 멈춘다.
///
/// 글자 인식은 글꼴마다 잘 읽는 크기와 굵기가 다르다. 모양마다 틀리는 곳이 달라 견주면 답이 드러난다.
fn read_row<'a, E>(
    cell: &Image,
    client_height: u32,
    names: RewardNames<'a>,
    distances: &'a mut Distances,
    recognize: &mut impl FnMut(&Image) -> Result<String, E>,
) -> Result<(String, Readings<'a>), E> {
    let scaled = |px| RuneshapeGeometry::scaled(px, client_height);
    let gap = |px| (scaled(px).round() as usize).max(2);
    let em = scaled(34.);
    let ink = Ink::new(cell);
    let close = ink.close_gaps(gap(8.));
    let mut readings = Readings::new(names, distances);
    let mut first = String::new();
    if close.is_empty() {
        return Ok((first, readings));
    }
    for (ink, shape) in [
        (&close, shape(60., 1., 1.)(em)),
        (&close, shape(44., 0.85, 1.)(em)),
        (&close, shape(80., 1., 1.)(em)),
        (&close, shape(44., 1., 2.)(em)),
        (&close, shape(32., 1., 1.)(em)),
        (&close, shape(44., 1., 0.5)(em)),
        (&ink, shape(60., 1., 1.)(em)),
        (&close, shape(60., 0.7, 1.)(em)),
    ] {
        let text = clean_ocr_line(&recognize(&ink.draw(shape))?);
        let settled = readings.add(&text);
        if first.is_empty() {
            first = text;
        }
        if settled {
            break;
        }
    }
    if readings.needs_count() {
        let count = ink.first_word((scaled(8.5).ceil() as usize).max(2));
        let (digits, x) = count.split_multiplier(em);
        for (ink, has_multiplier) in [
            (digits.repeat(4, gap(20.)), false),
            (digits.beside(&x, gap(4.)).repeat(3, gap(24.)), true),
            (count.repeat(3, gap(20.)), true),
        ] {
            let text = recognize(&ink.draw(shape(70., 1., 1.)(em)))?;
            readings.add_count(&text, has_multiplier);
        }
    }
    Ok((first, readings))
}

/// 캡처에서 읽은 보상 목록.
#[derive(Debug)]
pub struct ScannedList {
    /// 첫 줄의 윗변(캡처 이미지 기준). 컨트롤러 화면이거나 줄을 못 찾았으면 없다.
    pub first_row: Option<i32>,
    pub rows: Vec<ScannedRow>,
}

/// 빈 캡처나 픽셀 수가 맞지 않는 캡처는 건너뛴다. 인식기의 오류는 그대로 반환한다.
pub fn scan_rows<E>(
    captured: &Image,
    client_height: u32,
    controller_mode: bool,
    mut debug_strips: Option<&mut Vec<Image>>,
    names: RewardNames<'_>,
    mut recognize: impl FnMut(&Image) -> Result<String, E>,
) -> Result<ScannedList, E> {
    let mut rows: Vec<ScannedRow> = Vec::new();
    if client_height == 0 || captured.bgra.is_empty() || captured.check_size().is_err() {
        return Ok(ScannedList {
            first_row: None,
            rows,
        });
    }
    let lines = (!controller_mode).then(|| ListLines::new(captured, client_height));
    let first_row = lines.as_ref().and_then(ListLines::first_row);
    let lines = lines.filter(|_| first_row.is_some());
    // 읽을 줄의 윗변. 간격을 반올림해 더하면 아래로 갈수록 게임 줄과 어긋난다.
    let mut top = first_row.map_or(
        RuneshapeGeometry::first_row_margin(client_height),
        f64::from,
    );
    let mut drop = 0.;
    let mut distances = Distances::default();
    loop {
        // 화면에서 줄의 종류를 정하지 못했으면 한 줄짜리부터 읽어 본다.
        let kinds: &[bool] = match &lines {
            _ if controller_mode => &[true],
            None => &[false, true],
            Some(lines) => {
                let card = |span| lines.is_card(top, span);
                // 한 줄짜리면 틈일 자리가 밝으면 두 줄짜리의 글자 칸이다.
                let two_line = card((80., 94.));
                let bottom = if two_line { 146. } else { 79. };
                // 아래가 잘린 줄은 글자가 없거나 그림만 보인다.
                if !card((bottom - 14., bottom - 5.)) {
                    break;
                }
                if two_line { &[true] } else { &[false] }
            }
        };
        let mut read: Option<ScannedRow> = None;
        // 줄의 종류를 알아야 다음 줄로 넘어갈 수 있다.
        if let &[high_tier] = kinds
            && let Some(reward) = names.runes.read(captured, client_height, top, &mut drop)
        {
            read = Some(ScannedRow {
                raw_text: reward.to_owned(),
                reward: RowReward::Resolved(reward.to_owned()),
                high_tier,
            });
        }
        let kinds = if read.is_some() { &[] } else { kinds };
        for &high_tier in kinds {
            let Some(cell) = RuneshapeGeometry::text_cell(
                captured,
                client_height,
                controller_mode,
                top,
                high_tier,
            ) else {
                break;
            };
            let (raw_text, readings) =
                read_row(&cell, client_height, names, &mut distances, &mut recognize)?;
            let row = ScannedRow::from_ocr(raw_text, readings, high_tier);
            let found = matches!(row.reward, RowReward::Resolved(_));
            // 줄이 있는 것을 화면에서 봤으면 못 읽었어도 자리를 지켜 아래 줄을 마저 읽는다.
            if found || lines.is_some() || (read.is_none() && is_meaningful_ocr_line(&row.raw_text))
            {
                read = Some(row);
            }
            if found {
                break;
            }
        }
        let Some(row) = read else {
            break;
        };
        let (height, step) = RuneshapeGeometry::card(client_height, row.high_tier);
        if let Some(strips) = debug_strips.as_deref_mut() {
            // 두 줄짜리는 룬 그림 아래의 글자 칸만 보여 준다.
            let (cell, _) = RuneshapeGeometry::card(client_height, false);
            let strip = PhysicalRect {
                x: 0,
                y: (top + height - cell).round().max(0.) as i32,
                width: captured.width,
                height: cell as u32,
            };
            strips.extend(captured.crop(strip).ok().map(|strip| upscale_2x(&strip)));
        }
        top += step;
        rows.push(row);
    }
    if rows.iter().all(|row| row.raw_text.is_empty()) {
        rows.clear();
    }
    Ok(ScannedList { first_row, rows })
}

/// 줄의 테두리나 얼룩이 따로 한 줄로 읽히면 글자가 가장 많은 줄이 보상이다.
fn clean_ocr_line(text: &str) -> String {
    let line = text
        .lines()
        .max_by_key(|line| line.chars().filter(|c| c.is_alphanumeric()).count())
        .unwrap_or_default();
    spaces(line.trim_matches(|c: char| c.is_whitespace() || c == '*'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedStack {
    Count(u32),
    Missing,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedReward {
    pub raw: String,
    pub corrected: String,
    pub stack: ParsedStack,
    pub item_name: String,
    pub high_tier: bool,
}
fn spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
pub fn parse_reward_line(raw: &str, high_tier: bool, rules: &[AutocorrectRule]) -> ParsedReward {
    // 글자 인식이 수량 뒤의 `x`를 `)(`나 `>(`로 자주 읽는다.
    #[cfg_attr(not(test), expect(clippy::expect_used, reason = "고정 정규식 리터럴"))]
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?x)^(?:
                ([0-9]{1,3})\s*(?:[xX×]|[)>]\()(\s+.+|[가-힣A-Za-z].+)
                |(?:[xX×]|[)>]\()(\s+.+|[가-힣].+)
            )$",
        )
        .expect("고정 정규식 리터럴")
    });
    // 한국어 이름은 한글이나 `)`로 끝난다. 그 뒤의 한두 글자는 줄의 오른쪽 테두리를 읽은 것이다.
    #[cfg_attr(not(test), expect(clippy::expect_used, reason = "고정 정규식 리터럴"))]
    static EDGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"([가-힣)])\s*[^가-힣()\s]{1,2}$").expect("고정 정규식 리터럴")
    });
    let mut corrected =
        spaces(raw.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\'' | ',')));
    corrected = EDGE.replace(&corrected, "$1").into_owned();
    // `1x`가 로마 숫자 한 글자로 읽히기도 한다.
    if let Some(rest) = corrected.strip_prefix(['ⅸ', 'Ⅸ']) {
        corrected = format!("1x{rest}");
    }
    for rule in rules {
        for pattern in &rule.patterns {
            if let Some((i, _)) = corrected.char_indices().find(|(i, _)| {
                corrected
                    .get(*i..*i + pattern.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(pattern))
            }) {
                corrected.replace_range(i..i + pattern.len(), &rule.replacement);
            }
        }
    }
    let (stack, item_name) = if let Some(c) = PREFIX.captures(&corrected) {
        let name = c
            .get(2)
            .or_else(|| c.get(3))
            .map_or("", |m| m.as_str())
            .trim_start()
            .to_owned();
        let stack = c
            .get(1)
            .and_then(|n| n.as_str().parse().ok())
            .filter(|&n| n > 0)
            .map_or(ParsedStack::Missing, ParsedStack::Count);
        (stack, name)
    } else {
        (ParsedStack::Missing, corrected.clone())
    };
    ParsedReward {
        raw: raw.into(),
        corrected,
        stack,
        item_name,
        high_tier,
    }
}
/// 룬형태 조합이 주는 보상 이름.
pub fn listed_rewards() -> impl Iterator<Item = &'static str> {
    include_str!("../../../tools/datapack/rune-rewards-poe2.txt")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
}
/// 룬형성 보상의 시세를 찾는 창고 시세 묶음.
pub const PRICE_GROUPS: &[GroupId] = &[
    GroupId::Currency,
    GroupId::Runes,
    GroupId::SoulCores,
    GroupId::Idols,
    GroupId::Expedition,
    GroupId::Essences,
    GroupId::Delirium,
    GroupId::Ritual,
    GroupId::Abyss,
    GroupId::UncutGems,
];
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NinjaLeague {
    pub name: String,
    pub display_name: String,
}
pub fn parse_index_state_leagues(json: &str) -> Result<Vec<NinjaLeague>, serde_json::Error> {
    #[derive(Deserialize)]
    struct State {
        #[serde(
            rename = "economyLeagues",
            deserialize_with = "crate::datapack::named_rows"
        )]
        leagues: Vec<NinjaLeague>,
    }
    Ok(crate::datapack::parse_object::<State>(json)?.leagues)
}
fn normalize(name: &str) -> String {
    spaces(name).to_lowercase().replace(['’', '‘'], "'")
}
fn compact(name: &str) -> String {
    name.replace([' ', '\''], "")
}

/// 탐험 시세를 처음 볼 때 만든다. 리그와 시세가 바뀌어도 팩의 이름은 같다.
#[derive(Debug)]
pub(crate) struct PriceNames {
    known: Arc<HashSet<String>>,
    aliases: HashMap<String, Vec<String>>,
}

impl PriceNames {
    fn for_pack(pack: &DataPack) -> &Self {
        pack.indexes()
            .rune_names
            .get_or_init(|| Arc::new(Self::build(&pack.items, &pack.names)))
    }

    fn build(items: &Items, names: &Names) -> Self {
        let count = items.bases.len() + items.uniques.len();
        let mut known = HashSet::with_capacity(2 * (count + names.gems.len()) + 1);
        let mut aliases = HashMap::with_capacity(count);
        let mut record = |name: &str| {
            let name = normalize(name);
            let key = compact(&name);
            if !key.is_empty() {
                known.insert(key);
            }
            name
        };
        for (en, ko) in items
            .bases
            .values()
            .map(|i| (&i.en, &i.ko))
            .chain(items.uniques.iter().map(|i| (&i.en, &i.ko)))
        {
            let en = record(en);
            let ko = record(ko);
            if !ko.is_empty() {
                aliases
                    .entry(en)
                    .or_insert_with(|| Vec::with_capacity(1))
                    .push(ko);
            }
        }
        // 젬은 이름만 등록한다. 영어 시세를 한국어 이름에 연결하는 건 아이템뿐이다.
        for gem in names.gems.values() {
            record(&gem.en);
            record(&gem.ko);
        }
        record(DISINTEGRATION);
        Self {
            known: Arc::new(known),
            aliases,
        }
    }
}

#[derive(Default)]
pub struct PriceIndex {
    exact: BTreeMap<String, (f64, bool)>,
    compact: BTreeMap<String, Option<String>>,
    /// 시세가 없어도 게임 데이터에 있는 이름.
    known: Arc<HashSet<String>>,
    /// 잘못 읽은 글자와 견줄 이름.
    candidates: Vec<Candidate>,
}
impl PriceIndex {
    /// `prices`는 영어 이름마다 엑잘티드 오브로 적은 시세다.
    pub fn new(prices: &BTreeMap<String, f64>, pack: &DataPack) -> Self {
        Self::build(
            prices.iter().map(|(name, value)| (name, *value, false)),
            PriceNames::for_pack(pack),
        )
    }

    pub fn from_quotes(
        prices: &BTreeMap<String, crate::stash_ninja::RuneQuote>,
        pack: &DataPack,
        now: u64,
    ) -> Self {
        Self::build(
            prices
                .iter()
                .map(|(name, q)| (name, q.value, now >= q.expires)),
            PriceNames::for_pack(pack),
        )
    }

    pub fn knows(&self, name: &str) -> bool {
        self.known.contains(&compact(&normalize(name)))
    }
    #[cfg(test)]
    fn from_items(prices: &BTreeMap<String, f64>, items: &Items) -> Self {
        Self::build(
            prices.iter().map(|(name, value)| (name, *value, false)),
            &PriceNames::build(items, &Names::default()),
        )
    }
    fn build<'a>(
        prices: impl Iterator<Item = (&'a String, f64, bool)>,
        names: &PriceNames,
    ) -> Self {
        let mut index = Self {
            known: Arc::clone(&names.known),
            ..Self::default()
        };
        for (name, price, stale) in prices {
            if !valid_price(price) {
                continue;
            }
            let en = normalize(name);
            for key in std::iter::once(&en).chain(names.aliases.get(&en).into_iter().flatten()) {
                index.exact.insert(key.clone(), (price, stale));
                index
                    .compact
                    .entry(compact(key))
                    .and_modify(|old| {
                        if old.as_ref() != Some(&en) {
                            *old = None
                        }
                    })
                    .or_insert_with(|| Some(en.clone()));
            }
        }
        // 목록의 이름이 먼저 오므로 같은 이름은 목록의 것이 남는다.
        let mut seen = HashSet::with_capacity(index.exact.len());
        index.candidates = listed_rewards()
            // 이름이 겹쳐 교정 규칙으로 알아보는 보상이라 목록에는 없다.
            .chain([WARDING_KO])
            .map(|name| (name, true))
            .chain(index.exact.keys().map(|name| (name.as_str(), false)))
            .filter_map(|(name, listed)| {
                let key = if listed {
                    compact(&normalize(name))
                } else {
                    compact(name)
                };
                if !seen.insert(key.clone()) {
                    return None;
                }
                Some(Candidate {
                    name: name.to_owned(),
                    key,
                    strokes: Strokes::new(name),
                    listed,
                })
            })
            .collect();
        index
    }
    /// 시세나 게임 데이터에 있거나, 거래소에 없는 줄 아는 보상.
    fn is_known(&self, name: &str) -> bool {
        self.lookup(name).is_some() || self.knows(name) || never_priced(name)
    }
    pub fn recognizes(&self, raw: &str, rules: &[AutocorrectRule]) -> bool {
        self.is_known(&parse_reward_line(raw, false, rules).item_name)
    }
    pub fn lookup(&self, name: &str) -> Option<f64> {
        self.quote(name).map(|(price, _)| price)
    }
    fn quote(&self, name: &str) -> Option<(f64, bool)> {
        // 판독에 실패한 줄은 이름이 없으므로 시세와 대조하지 않는다.
        if name.is_empty() {
            return None;
        }
        let key = normalize(name);
        self.exact
            .get(&key)
            .or_else(|| self.exact.get(self.compact.get(&compact(&key))?.as_ref()?))
            .copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowHighlight {
    High,
    StackIssue,
    Unknown,
    Normal,
}
#[derive(Debug, Clone, PartialEq)]
pub struct PricedRow {
    pub parsed: ParsedReward,
    pub unit_price: Option<f64>,
    pub total_price: Option<f64>,
    pub display_price: String,
    pub highlight: RowHighlight,
}
/// 이름은 알아봤지만 이 리그에 시세가 없는 보상. 이름을 못 알아본 `???`와 구분한다.
pub const NO_PRICE: &str = "시세 없음";
/// 거래소에 없는 보상. 젬은 이름 앞에 종류가 붙고, 고유 아이템은 부위만, 미가공 젬은 레벨 없이 나올 때가 있다.
fn never_priced(name: &str) -> bool {
    #[cfg_attr(not(test), expect(clippy::expect_used, reason = "고정 정규식 리터럴"))]
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:(?:스킬(?: 레벨 [0-9]+)?|보조) ?:",
            r"|(?:(?:아주 )?희귀한 (?:고유 )?아이템|고유 [가-힣 ]+|무작위 화폐(?: [0-9]+개)?",
            r"|베리시움 더미|크릴슨의 만 열쇠|(?:메드베드|우트레드|보라나|올로스)의 은혜",
            r"|미가공 [^(]+ 젬)$)",
        ))
        .expect("고정 정규식 리터럴")
    });
    LABEL.is_match(name)
}

pub fn evaluate_rows(rows: &[ScannedRow], index: &PriceIndex) -> Vec<PricedRow> {
    evaluate_rewards(
        rows.iter().map(|row| {
            let text = match &row.reward {
                RowReward::Resolved(text) => text.as_str(),
                RowReward::Rejected => "",
            };
            ParsedReward {
                raw: row.raw_text.clone(),
                ..parse_reward_line(text, row.high_tier, &[])
            }
        }),
        index,
    )
}

pub fn evaluate_rewards(
    rewards: impl Iterator<Item = ParsedReward>,
    index: &PriceIndex,
) -> Vec<PricedRow> {
    let mut max_price = 0_f64;
    let mut priced = rewards
        .map(|parsed| {
            let quote = index.quote(&parsed.item_name);
            let unit_price = quote.map(|(value, _)| value);
            let stale = quote.is_some_and(|(_, stale)| stale);
            let count = match parsed.stack {
                ParsedStack::Count(n) => n,
                ParsedStack::Missing => 1,
            };
            let exact = unit_price
                .map(|p| p * f64::from(count))
                .filter(|p| p.is_finite());
            let total_price = exact.map(|p| {
                let tenths = p * 10.;
                if tenths.is_finite() {
                    tenths.round() / 10.
                } else {
                    p
                }
            });
            let display_price = match total_price.zip(exact) {
                None if index.is_known(&parsed.item_name) => NO_PRICE.into(),
                None => "???".into(),
                Some((p, _)) if p >= 1000. => crate::number::decimal(p.round(), 0),
                // 최고가 판정과 같은 합계를 표시하되, 0으로 반올림되는 소액은 원래 값을 쓴다.
                Some((p, exact)) => crate::stash_ninja::price_text(if p == 0. { exact } else { p }),
            };
            let display_price = if stale {
                format!("이전 {display_price}")
            } else {
                max_price = max_price.max(total_price.unwrap_or_default());
                display_price
            };
            let highlight = match (total_price, parsed.stack) {
                (Some(_), _) if stale => RowHighlight::Unknown,
                (None, _) => RowHighlight::Unknown,
                (Some(_), ParsedStack::Missing) => RowHighlight::StackIssue,
                (Some(_), ParsedStack::Count(_)) => RowHighlight::Normal,
            };
            PricedRow {
                parsed,
                unit_price,
                total_price,
                display_price,
                highlight,
            }
        })
        .collect::<Vec<_>>();
    for row in &mut priced {
        if row.highlight == RowHighlight::Normal
            && max_price > 0.
            && row.total_price == Some(max_price)
        {
            row.highlight = RowHighlight::High
        }
    }
    priced
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{DEFAULT_SETTINGS_TOML, Settings, changed_edits, save_edits};
    #[test]
    fn geometry() {
        let g = RuneshapeGeometry::capture_rect;
        for (width, offset) in [(1920, 0), (2520, 0), (3840, 624)] {
            let rect = g((width, 1080), false);
            assert_eq!(
                rect,
                PhysicalRect {
                    x: 27 + offset,
                    y: 149,
                    width: 516,
                    height: 562
                }
            );
            assert_eq!(
                g((width, 1080), true),
                PhysicalRect {
                    x: 27 + offset,
                    y: 259,
                    width: 519,
                    height: 562
                }
            );
            let client = PhysicalRect {
                x: -20,
                y: 10,
                width,
                height: 1080,
            };
            for (controller, y) in [(false, 160), (true, 274)] {
                assert_eq!(
                    RuneshapeGeometry::overlay_origin(client, controller, None),
                    PhysicalPoint { x: 525 + offset, y }
                );
            }
        }
        // 창이 좁아도 창 밖은 찍지 않는다.
        for (width, captured) in [(20, 0), (100, 73)] {
            assert_eq!(g((width, 1080), false).width, captured);
        }
        // 첫 줄을 찾았으면 배지는 그 줄의 윗변에서 시작한다.
        let client = PhysicalRect {
            x: 0,
            y: 10,
            width: 3840,
            height: 2160,
        };
        assert_eq!(
            RuneshapeGeometry::overlay_origin(client, false, Some(45)).y,
            10 + 297 + 45
        );
    }
    /// 화면 높이 2160에서 잰 값: 줄 간격 95, 줄 높이 79, 스크롤하지 않은 첫 줄은 9에서 시작한다.
    fn reward_list(scroll: i32, two_line: &[bool]) -> Image {
        hovered_list(scroll, two_line, None)
    }
    /// 커서를 올린 줄은 금색 테두리의 빛이 위아래 틈에 번진다.
    fn hovered_list(scroll: i32, two_line: &[bool], hovered: Option<usize>) -> Image {
        // 화면 높이 2160에서 잰 틈의 밝기(줄 바탕의 %). 가운데는 줄만큼은 아니어도 꽤 밝다.
        const GAP: [u32; 16] = [
            29, 38, 44, 48, 52, 56, 58, 61, 63, 63, 62, 60, 58, 55, 49, 53,
        ];
        const ABOVE_HOVERED: [u32; 16] = [
            30, 35, 39, 43, 47, 51, 53, 55, 55, 53, 53, 54, 58, 65, 64, 100,
        ];
        const BELOW_HOVERED: [u32; 16] = [
            88, 61, 63, 54, 50, 50, 52, 55, 56, 57, 56, 55, 53, 51, 46, 55,
        ];
        let mut lines = vec![(50, false); 1123];
        let mut put = |y: i32, light: u32, text: bool| {
            if (2..1080).contains(&y) {
                lines[y as usize] = (light, text);
            }
        };
        let mut top = 9 - scroll;
        let gap = |above: Option<usize>, below| match hovered {
            Some(row) if Some(row) == above => BELOW_HOVERED,
            Some(row) if row == below => ABOVE_HOVERED,
            _ => GAP,
        };
        for (i, light) in (0..).zip(gap(None, 0)) {
            if !two_line.is_empty() {
                put(top - 16 + i, light, false);
            }
        }
        for (row, &two_line) in two_line.iter().enumerate() {
            // 두 줄짜리는 그림 칸의 아래쪽과, 그림 칸과 글자 칸 사이에 옅은 선이 있다.
            let height = if two_line { 146 } else { 79 };
            for i in 0..height {
                let light = match i {
                    70 | 71 if two_line => 64,
                    79 if two_line => 54,
                    _ => 100,
                };
                put(top + i, light, (height - 55..height - 25).contains(&i));
            }
            for (i, light) in (0..).zip(gap(Some(row), row + 1)) {
                put(top + height + i, light, false);
            }
            top += height + 16;
        }
        let pixels = lines
            .into_iter()
            .flat_map(|(light, text)| {
                let level = (light * 185 / 100) as u8;
                // 줄마다 룬 그림 자리의 오른쪽은 글자가 덮어 어둡다.
                (0..1032).flat_map(move |x| {
                    let ink = text && x >= 450 && x % 9 < 3;
                    [if ink { 20 } else { level }; 4]
                })
            })
            .collect();
        Image::new(1032, 1123, pixels).unwrap()
    }
    /// 시세 없이 룬형태 조합 보상 이름만 아는 목록.
    fn rewards() -> PriceIndex {
        PriceIndex::from_items(&BTreeMap::new(), &Items::default())
    }
    fn names(index: &PriceIndex) -> RewardNames<'_> {
        static NO_RUNES: LazyLock<RuneBook> = LazyLock::new(RuneBook::default);
        RewardNames {
            runes: &NO_RUNES,
            index,
            rules: &[],
        }
    }
    #[test]
    fn clipped_first_row_keeps_the_rewards_below_it() {
        let list = reward_list(20, &[false; 16]);
        let scan = scan_rows(&list, 2160, false, None, names(&rewards()), |_| {
            Ok::<_, ()>("1x 철 룬".into())
        })
        .unwrap();
        assert_eq!(scan.first_row, Some(-11));
        let cell = RuneshapeGeometry::text_cell(&list, 2160, false, -11., false).unwrap();
        assert_eq!(cell.height, 64);
        assert_eq!(scan.rows.len(), 11);
        for row in scan.rows {
            assert_eq!(row.reward, RowReward::Resolved("1x 철 룬".into()));
        }
    }
    #[test]
    fn scrolled_rows_are_read_where_they_are() {
        let offset = |scroll, rows| {
            ListLines::new(&reward_list(scroll, &vec![false; rows]), 2160).first_row()
        };
        for rows in [1, 4, 11] {
            assert_eq!(offset(0, rows), Some(9), "{rows}줄");
        }
        for scroll in [22, 47, 59, 85, 94, 95 + 59] {
            assert_eq!(offset(scroll, 16), Some(9 + 95 - scroll % 95), "{scroll}");
        }
        // 위가 살짝 잘린 줄은 글자가 온전하므로 그 줄부터 읽는다.
        assert_eq!(offset(12, 16), Some(-3));
        // 화면 높이 1080에서 잰 틈(%)은 끝에도 어두운 선이 두 줄 있다. 그 선은 틈의 시작이 아니다.
        let gap = [35, 42, 50, 54, 56, 55, 50, 50];
        let lines = [
            &[30],
            &[100; 31][..],
            &gap,
            &[100; 39],
            &gap,
            &[100; 39],
            &gap,
        ]
        .concat();
        let pixels = lines.iter().flat_map(|v| [*v; 4].repeat(3)).collect();
        let half = Image::new(3, lines.len() as u32, pixels).unwrap();
        assert_eq!(ListLines::new(&half, 1080).first_row(), Some(40));

        // 보이는 줄이 없거나 화면이 고르면 원래 자리에서 읽는다.
        assert_eq!(offset(0, 0), None);

        let list = reward_list(59, &[false; 16]);
        let mut strips = Vec::new();
        let rows = scan_rows(
            &list,
            2160,
            false,
            Some(&mut strips),
            names(&rewards()),
            |_| Ok::<_, ()>("1x 철 룬".into()),
        )
        .unwrap()
        .rows;
        // 위아래에 잘려 보이는 줄은 읽지 않는다.
        assert_eq!(rows.len(), 11);
        let bright =
            |image: &Image, y: u32| image.bgra[((y * image.width + 10) * 4) as usize] > 150;
        for (i, strip) in strips.iter().enumerate() {
            let middle = strip.height / 2;
            assert!(
                (middle - 50..middle + 50).all(|y| bright(strip, y)),
                "{i}번째 줄이 두 줄에 걸쳤다"
            );
        }
    }

    #[test]
    fn quantity_retry_keeps_both_digits_at_1080p() {
        // 12x의 두 숫자는 네 칸, 이름은 다섯 칸 떨어져 있다. x와 맞닿은 획은 한 픽셀이다.
        let mut cell = Image::new(80, 32, [255; 4].repeat(80 * 32)).unwrap();
        for x in (0..2).chain(6..21).chain(26..38) {
            for y in 8..if x == 15 { 9 } else { 24 } {
                let at = (y * 80 + x + 5) * 4;
                cell.bgra[at..at + 3].fill(0);
            }
        }
        let mut widths = Vec::new();
        read_row(
            &cell,
            1080,
            names(&rewards()),
            &mut Distances::default(),
            &mut |image| {
                widths.push(image.width);
                Ok::<_, ()>("엑잘티드 오브".into())
            },
        )
        .unwrap();
        let width = |span: u32| span * 70 / 17 + 48;
        assert_eq!(widths[widths.len() - 3], width(4 * 15 + 3 * 10));
        assert_eq!(widths.last(), Some(&width(3 * 21 + 2 * 10)));
    }

    /// 줄은 가장 밝은 줄의 66%부터이고 65%는 틈이다. 글자가 바탕의 3/4까지 덮어도 바탕의 밝기로 본다.
    #[test]
    fn a_line_is_lit_by_its_background_from_66_percent() {
        // (바탕의 밝기, 100픽셀 가운데 글자가 덮은 픽셀 수)
        let lines = [(200, 0), (130, 0), (132, 0), (200, 75), (200, 76), (0, 0)];
        let pixels = lines.iter().flat_map(|&(light, ink)| {
            (0..100).flat_map(move |x| [if x < ink { 10 } else { light }; 4])
        });
        let image = Image::new(100, lines.len() as u32, pixels.collect()).unwrap();
        // 화면 높이가 1이면 왼쪽의 룬 그림 자리가 없어 줄 전체를 본다.
        let list = ListLines::new(&image, 1);
        let lit: Vec<_> = (0..lines.len()).map(|y| list.is_lit(y)).collect();
        assert_eq!(lit, [true, false, true, true, false, false]);
    }
    /// 두 줄짜리는 룬 그림 칸 아래에 글자 칸이 있다. 룬 그림이 글자로 읽혀도 한 줄짜리로 보지 않는다.
    #[test]
    fn two_line_rows_are_told_apart_by_the_gaps_between_rows() {
        let kinds = [
            true, false, true, false, false, true, true, false, false, true, false, false, true,
        ];
        // 두 줄짜리의 그림 칸만 잘렸으면 글자가 온전하므로 그 줄부터 읽는다.
        for (scroll, top, skipped) in [(0, 9, 0), (61, -52, 0), (120, 51, 1), (257, 9, 2)] {
            let list = reward_list(scroll, &kinds);
            let first = ListLines::new(&list, 2160).first_row();
            assert_eq!(first, Some(top), "{scroll}");
            let mut strips = Vec::new();
            let rows = scan_rows(
                &list,
                2160,
                false,
                Some(&mut strips),
                names(&rewards()),
                |_| Ok::<_, ()>("1x 철 룬".into()),
            )
            .unwrap()
            .rows;
            let read: Vec<_> = rows.iter().map(|r| r.high_tier).collect();
            assert!(read.len() >= 6, "{scroll}: {read:?}");
            assert_eq!(read, kinds[skipped..][..read.len()], "{scroll}");
            for (i, strip) in strips.iter().enumerate() {
                let middle = strip.height / 2;
                let bright = |y: u32| strip.bgra[((y * strip.width + 10) * 4) as usize] > 150;
                assert!(
                    (middle - 50..middle + 50).all(bright),
                    "{scroll}: {i}번째 줄"
                );
            }
        }
    }
    /// 커서를 어느 줄에 올려도 줄의 자리와 종류는 그대로다.
    #[test]
    fn hovering_a_row_does_not_change_how_the_list_is_read() {
        // 한 줄짜리와 두 줄짜리가 이웃하는 네 가지 경우가 모두 있다.
        let kinds = [true, false, true, true, false, false, true, false, false];
        let index = rewards();
        let read = |list: &Image| {
            let text = |_: &Image| Ok::<_, ()>("1x 철 룬".into());
            let ScannedList { first_row, rows } =
                scan_rows(list, 2160, false, None, names(&index), text).unwrap();
            let kinds: Vec<_> = rows.iter().map(|row| row.high_tier).collect();
            (first_row.unwrap(), kinds)
        };
        for (scroll, hovered) in [(0, 0..3), (120, 1..2)] {
            let (top, expected) = read(&reward_list(scroll, &kinds));
            for hovered in hovered {
                let (moved, rows) = read(&hovered_list(scroll, &kinds, Some(hovered)));
                // 금색 테두리는 줄보다 한 픽셀 아래까지 내려온다.
                assert!(
                    (top..=top + 1).contains(&moved),
                    "{scroll} {hovered}: {moved}"
                );
                assert_eq!(rows, expected, "{scroll} {hovered}");
            }
        }
    }
    #[test]
    fn scan() {
        let small = Image::new(2, 1, [0, 200].into_iter().flat_map(|v| [v; 4]).collect()).unwrap();
        assert_eq!(
            upscale_2x(&small)
                .bgra
                .as_chunks::<4>()
                .0
                .iter()
                .map(|x| x[0])
                .collect::<Vec<_>>(),
            [0, 50, 150, 200, 0, 50, 150, 200]
        );
    }
    /// 못 읽은 줄이 있어도 아래 줄의 시세가 밀리거나 사라지지 않는다.
    #[test]
    fn an_unreadable_row_keeps_its_place() {
        let list = reward_list(0, &[false, true, false]);
        let mut calls = 0;
        let read = scan_rows(&list, 2160, false, None, names(&rewards()), |_| {
            calls += 1;
            // 첫 줄은 두 번 똑같이 읽히면 끝난다. 둘째 줄은 끝까지 안 읽힌다.
            Ok::<_, ()>(match calls {
                1 | 2 => "1x 철 룬".into(),
                3..=10 => String::new(),
                _ => "3x 상위 돌 룬".into(),
            })
        })
        .unwrap()
        .rows;
        let rows: Vec<_> = read
            .into_iter()
            .map(|row| (row.reward, row.high_tier))
            .collect();
        assert_eq!(
            rows,
            [
                (RowReward::Resolved("1x 철 룬".into()), false),
                (RowReward::Rejected, true),
                (RowReward::Resolved("3x 상위 돌 룬".into()), false)
            ]
        );
        let failed = scan_rows(&list, 2160, false, None, names(&rewards()), |_| {
            Err::<String, _>(1)
        });
        assert_eq!(failed.unwrap_err(), 1);
    }
    /// 컨트롤러 화면은 글자 칸이 더 좁고 모든 보상이 두 줄이다.
    #[test]
    fn controller_rows_are_read_until_the_list_ends() {
        let list = reward_list(0, &[true, true, true]);
        let index = rewards();
        let rows = scan_rows(&list, 2160, true, None, names(&index), |_| {
            Ok::<_, ()>("2x 철 룬".into())
        })
        .unwrap()
        .rows;
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| row.high_tier));
    }
    /// 룬이 조합표에 있는 줄은 글자를 읽지 않고, 나머지 줄만 글자로 읽는다.
    #[test]
    fn rows_are_read_by_their_runes_and_only_the_rest_by_text() {
        let mut list = reward_list(0, &[false, true, false]);
        // 조합표의 순서를 뒤집은 가운데 줄은 다른 조합이다.
        for (top, row) in [(9., &[0, 1][..]), (104., &[1, 0]), (266., &[0, 1, 2])] {
            runes::tests::draw(&mut list, 2160, top, row);
        }
        let index = rewards();
        let runes = runes::tests::book(&[(&[0, 1], 2, "철 룬"), (&[0, 1, 2], 3, "상위 돌 룬")]);
        let names = RewardNames {
            runes: &runes,
            ..names(&index)
        };
        let mut texts = 0;
        let rows = scan_rows(&list, 2160, false, None, names, |_| {
            texts += 1;
            Ok::<_, ()>("1x 폭풍 룬".into())
        })
        .unwrap()
        .rows;
        let rows: Vec<_> = rows
            .into_iter()
            .map(|row| (row.reward, row.high_tier))
            .collect();
        assert_eq!(
            rows,
            [
                (RowReward::Resolved("2x 철 룬".into()), false),
                (RowReward::Resolved("1x 폭풍 룬".into()), true),
                (RowReward::Resolved("3x 상위 돌 룬".into()), false)
            ]
        );
        assert_eq!(texts, 2, "가운데 줄만 두 번 읽는다");
    }
    #[test]
    fn rune_ninja_multiple_patterns() {
        let rule = AutocorrectRule::parse("bad,typo=>good").unwrap();
        assert_eq!(
            parse_reward_line("bad typo bad", false, &[rule]).corrected,
            "good good bad"
        );
    }
    fn default_rules() -> Vec<AutocorrectRule> {
        default_autocorrect_entries()
            .iter()
            .map(|s| AutocorrectRule::parse(s).unwrap())
            .collect()
    }
    #[test]
    fn reward() {
        let rules = default_rules();
        let r = parse_reward_line(" 'IOX   GREATWOLFS ofthe  Sun\r", true, &rules);
        assert_eq!(r.stack, ParsedStack::Count(10));
        assert_eq!(r.item_name, "greatwolf's of the Sun");
        assert_eq!(
            parse_reward_line("3 × 불 룬", false, &[]).stack,
            ParsedStack::Count(3)
        );
        let compact_ko = parse_reward_line("3x완벽한 제왕의 오브", false, &[]);
        assert_eq!(compact_ko.stack, ParsedStack::Count(3));
        assert_eq!(compact_ko.item_name, "완벽한 제왕의 오브");
        let xoph = parse_reward_line("Xoph's Heart", false, &[]);
        assert_eq!(xoph.stack, ParsedStack::Missing);
        assert_eq!(xoph.item_name, "Xoph's Heart");
        assert_eq!(parse_reward_line("X 철 룬", false, &[]).item_name, "철 룬");
    }
    #[test]
    fn english_rewards_are_priced_with_or_without_a_space_after_the_multiplier() {
        let prices = [("Iron Rune".into(), 12.)].into();
        let index = PriceIndex::from_items(&prices, &Items::default());
        let rows = ["2xIron Rune", "2×Iron Rune", "2x Iron Rune"].map(|text| ScannedRow {
            raw_text: text.into(),
            reward: RowReward::Resolved(text.into()),
            high_tier: false,
        });
        for row in evaluate_rows(&rows, &index) {
            assert_eq!(
                row.parsed.stack,
                ParsedStack::Count(2),
                "{}",
                row.parsed.raw
            );
            assert_eq!(row.display_price, "24", "{}", row.parsed.raw);
        }
    }
    /// 한 줄을 여러 번 읽은 글자에 표시할 시세.
    fn read_price(texts: &[&str], rules: &[AutocorrectRule], index: &PriceIndex) -> String {
        let mut distances = Distances::default();
        let mut readings = Readings::new(
            RewardNames {
                index,
                rules,
                ..names(index)
            },
            &mut distances,
        );
        for text in texts {
            readings.add(&clean_ocr_line(text));
        }
        let row = ScannedRow::from_ocr(texts[0].into(), readings, false);
        evaluate_rows(&[row], index).remove(0).display_price
    }
    #[test]
    fn conflicting_readings_stay_unknown_after_price_refresh() {
        let items = Items {
            uniques: [
                ("Greater Jeweller's Orb", "상위 쥬얼러 오브"),
                ("Lesser Jeweller's Orb", "하위 쥬얼러 오브"),
            ]
            .map(|(en, ko)| crate::datapack::NameEntry {
                en: en.into(),
                ko: ko.into(),
            })
            .into(),
            ..Default::default()
        };
        let prices = BTreeMap::from([
            ("Greater Jeweller's Orb".into(), 166.),
            ("Lesser Jeweller's Orb".into(), 2.),
        ]);
        let index = PriceIndex::from_items(&prices, &items);
        let refreshed = PriceIndex::from_items(&BTreeMap::new(), &items);
        let mut only_greater = prices;
        only_greater.remove("Lesser Jeweller's Orb");
        let english = PriceIndex::from_items(&only_greater, &items);
        let list = reward_list(0, &[false]);
        let greater = "1x 상위 쥬얼러 오브";
        let lesser = "1x 하위 쥬얼러 오브";
        let en = ["1x Greater Jeweller's Orb", "1x Lesser Jeweller's Orb"];
        for (index, texts, expected, after) in [
            (&index, [greater, lesser], "???", "???"),
            (&index, [lesser, greater], "???", "???"),
            (&index, [greater; 2], "166", NO_PRICE),
            (&english, en, "???", "???"),
            (&english, [en[1], en[0]], "???", "???"),
        ] {
            let mut lines = texts.into_iter();
            let rows = scan_rows(&list, 2160, false, None, names(index), |_| {
                Ok::<_, ()>(lines.next().unwrap_or_default().to_owned())
            })
            .unwrap()
            .rows;
            let priced = evaluate_rows(&rows, index).remove(0);
            assert_eq!(priced.parsed.raw, texts[0]);
            assert_eq!(priced.display_price, expected);
            assert_eq!(evaluate_rows(&rows, &refreshed)[0].display_price, after);
            // 문제 해결 창은 원문을 다시 읽지 않고 보관한 판독 결과로 시세만 갱신한다.
            let debug = evaluate_rewards(std::iter::once(priced.parsed), &refreshed);
            assert_eq!(debug[0].display_price, after);
        }
    }
    #[test]
    fn zero_count_is_read_again_before_pricing() {
        let text = "0x 정신 룬";
        let parsed = parse_reward_line(text, false, &[]);
        assert_eq!(parsed.stack, ParsedStack::Missing);
        assert_eq!(parsed.item_name, "정신 룬");

        let prices = [("정신 룬".into(), 12.)].into();
        let index = PriceIndex::from_items(&prices, &Items::default());
        let list = reward_list(0, &[false]);
        let mut lines = [text, text, "2 2 2 2", "2x 2x 2x", ""].into_iter();
        let scan = scan_rows(&list, 2160, false, None, names(&index), |_| {
            Ok::<_, ()>(lines.next().unwrap().into())
        })
        .unwrap();
        let rows = evaluate_rows(&scan.rows, &index);
        assert_eq!(rows[0].display_price, "24");
    }
    #[test]
    fn resolved_rewards_are_corrected_only_once() {
        let prices = [
            ("수호 룬".into(), 12.),
            ("분해의 수호하는 룬".into(), 20.),
            ("Warding Rune of Disintegration".into(), 30.),
            ("Warding Rune of Salvaging".into(), 50.),
        ]
        .into();
        let index = PriceIndex::from_items(&prices, &Items::default());
        let mut rules = default_rules();
        rules.push(AutocorrectRule::parse("1x 수호=>1x 수호 룬").unwrap());
        assert_eq!(read_price(&["1x 수호"; 2], &rules, &index), "12");
        let rule = AutocorrectRule::parse("X 수호 룬=>1x 수호 룬").unwrap();
        assert_eq!(read_price(&["X 수호 룬"; 2], &[rule], &index), "12");
        let raw = parse_reward_line("1x 수호", false, &rules);
        assert_eq!(
            evaluate_rewards(std::iter::once(raw), &index)[0].display_price,
            "12"
        );
        for text in [
            "1x 분해의 수호하는 룬",
            "1x 분해의수호하는룬",
            "1x 분해의 수호하는 른",
        ] {
            assert_eq!(read_price(&[text; 2], &rules, &index), "30", "{text}");
        }
        let custom =
            AutocorrectRule::parse("분해의 수호하는 룬=>Warding Rune of Salvaging").unwrap();
        assert_eq!(
            read_price(&["1x 분해의수호하는룬"; 2], &[custom], &index),
            "50"
        );
        let suffix = AutocorrectRule::parse("분해의 수호하는 룬=>분해의 수호하는 룬 룬").unwrap();
        assert_eq!(
            read_price(&["1x 분해의 수호하는 룬"; 2], &[suffix], &index),
            "20"
        );
    }
    #[test]
    fn unpriced_and_misread_rewards_are_told_apart_from_unknown_ones() {
        let prices = [("Greater Jeweller's Orb".into(), 166.)].into();
        let index = PriceIndex::from_items(
            &prices,
            &Items {
                uniques: [
                    ("Lesser Jeweller's Orb", "하위 쥬얼러 오브"),
                    ("Greater Jeweller's Orb", "상위 쥬얼러 오브"),
                    ("Orb of Conflict", "갈등의 오브"),
                    ("Demotion Orb", "강등의 오브"),
                    ("Corruption", "타락"),
                    ("Gemcutter's Fluid (Level 19)", "마석학 유동체 (19레벨)"),
                ]
                .map(|(en, ko)| crate::datapack::NameEntry {
                    en: en.into(),
                    ko: ko.into(),
                })
                .into(),
                ..Default::default()
            },
        );
        let variants = ["1x Lesser Jeweller's Orb", "1x lesser jeweller’s orb"];
        assert_eq!(read_price(&variants, &[], &index), NO_PRICE);
        let [a, b] = variants;
        let fuzzy = "1x Greatar Jeweller's Orb";
        assert_eq!(read_price(&[a, b, a, fuzzy, fuzzy], &[], &index), NO_PRICE);
        for (text, expected) in [
            ("1x Lesser Jeweller's Orb", NO_PRICE),
            ("1x 하위 쥬일러 오브", NO_PRICE),
            ("1x 하위 쥬얼리 오브", NO_PRICE),
            ("1x 상위 쥬일러 오브", "166"),
            ("1x 하위 쥬일리 오브", NO_PRICE),
            ("1x 하위 쥬온러 오브", NO_PRICE),
            // 앞이나 뒤가 빠져 여러 보상에 들어맞는다.
            ("1x 쥬얼러 오브", "???"),
            ("2x 합금", "???"),
            // 두 이름과 똑같이 가깝다.
            ("1x 간등의 오브", "???"),
            // 짧은 이름은 다른 아이템과 쉽게 겹친다.
            ("1x 나락", "???"),
            ("스킬 레벨 20: 베리시움 현신", NO_PRICE),
            ("스킬: 원통한 망자", NO_PRICE),
            ("보조: 룬벼림 칼날", NO_PRICE),
            ("베리시움 더미 ,", NO_PRICE),
            ("희귀한 고유 아이템", NO_PRICE),
            ("희귀한 아이템", NO_PRICE),
            ("아주 희귀한 고유 아이템", NO_PRICE),
            ("고유 양손 철퇴", NO_PRICE),
            ("5x 무작위 화폐", NO_PRICE),
            ("무작위 화폐 5개", NO_PRICE),
            ("크릴슨의 만 열쇠", NO_PRICE),
            ("1x 보라나의 은혜", NO_PRICE),
            ("1x 보라나의 영웅담", "???"),
            ("미가공 정신력 젬", NO_PRICE),
            ("2)( 상위 쥬얼러 오브", "332"),
            // `1x`가 로마 숫자 한 글자로, `x`가 `>(`로 읽힌다.
            ("ⅸ 상위 쥬일러 오브", "166"),
            ("3>( 상위 쥬얼러 오브", "498"),
            // 줄의 오른쪽 테두리가 글자로 읽힌다.
            ("2x 상위 쥬얼러 오브 I", "332"),
            ("2x 상위 쥬얼러 오브 4", "332"),
            ("2x 상위 쥬얼러 오브」", "332"),
            ("1x 마석학 유동체 (19레벨) I", NO_PRICE),
            ("1x 마석학 유동체 (18레벨)", "???"),
        ] {
            assert_eq!(read_price(&[text; 8], &[], &index), expected, "{text}");
        }
        // 한국어 이름이 같은 룬이 둘이지만 룬형태 조합은 그중 하나만 준다.
        let rules = default_rules();
        let rune = parse_reward_line("lx 분해의 수호하는 룬", false, &rules);
        assert_eq!(rune.item_name, "Warding Rune of Disintegration");
        assert_eq!(rune.stack, ParsedStack::Count(1));
        let prices = [
            ("Warding Rune of Salvaging".into(), 50.),
            ("Exalted Orb".into(), 1.),
        ]
        .into();
        let index = PriceIndex::from_items(&prices, &Items::default());
        let text = "1x 분해의 수호하는 룬";
        assert_eq!(read_price(&[text; 2], &rules, &index), NO_PRICE);
    }
    /// 실제 화면에서 나온 OCR 결과는 화면에 있던 보상과 똑같이 값을 매긴다.
    #[test]
    fn real_ocr_readings_are_priced_as_the_reward_on_screen() {
        let lines = |text: &'static str| text.lines().filter(|line| !line.starts_with('#'));
        let names: Vec<_> = listed_rewards()
            .filter(|name| !never_priced(name))
            .collect();
        // 보상마다 값이 달라야 다른 보상으로 착각한 것이 드러난다.
        let prices = (1..)
            .zip(&names)
            .map(|(price, name)| (name.to_string(), f64::from(price)))
            .collect();
        let items = Items {
            uniques: names
                .iter()
                .map(|name| crate::datapack::NameEntry {
                    en: name.to_string(),
                    ko: name.to_string(),
                })
                .collect(),
            ..Default::default()
        };
        let index = PriceIndex::from_items(&prices, &items);
        let rules = default_rules();
        let price = |text: &str| read_price(&[text; 8], &rules, &index);
        let mut wrong = Vec::new();
        for line in lines(include_str!("../tests/fixtures/rune-ocr-poe2.tsv")) {
            let (read, reward) = line.split_once('\t').unwrap();
            let expected = if reward == "?" {
                "???".to_owned()
            } else {
                price(reward)
            };
            assert!(
                reward == "?" || expected != "???",
                "자료에 없는 보상: {reward}"
            );
            if price(read) != expected {
                wrong.push((read, reward, price(read)));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
    #[test]
    fn prices_omit_fractional_zeros_for_totals_and_previous_unit_prices() {
        let mut index = PriceIndex::default();
        for (name, price, stale) in [
            ("Iron Rune", 12.5, false),
            ("Ice Rune", 8., true),
            ("Fire Rune", 0.0004, false),
        ] {
            index.exact.insert(normalize(name), (price, stale));
        }
        let rewards = ["2x Iron Rune", "Iron Rune", "Ice Rune", "1x Fire Rune"]
            .into_iter()
            .map(|text| parse_reward_line(text, false, &[]));
        let rows = evaluate_rewards(rewards, &index);
        assert_eq!(rows[0].display_price, "25");
        assert_eq!(rows[0].total_price, Some(25.));
        assert_eq!(rows[0].highlight, RowHighlight::High);
        assert_eq!(rows[1].display_price, "12.5");
        assert_eq!(rows[2].display_price, "이전 8");
        assert_eq!(rows[3].display_price, "<0.001");
    }

    #[test]
    fn rounded_totals_determine_display_and_highlights() {
        use RowHighlight::{High, Normal, StackIssue};

        let mut index = PriceIndex::default();
        for (name, price) in [
            ("Iron Rune", 10.25),
            ("Greater Iron Rune", 10.26),
            ("Fire Rune", 0.1),
            ("Greater Fire Rune", 0.3),
            ("Ice Rune", 0.004),
            ("Storm Rune", 1000.5),
        ] {
            index.exact.insert(normalize(name), (price, false));
        }
        for (lines, expected) in [
            (
                ["1x Iron Rune", "1x Greater Iron Rune"],
                [("10.3", High), ("10.3", High)],
            ),
            (
                ["3x Fire Rune", "1x Greater Fire Rune"],
                [("0.3", High), ("0.3", High)],
            ),
            (
                ["4x Fire Rune", "1x Greater Fire Rune"],
                [("0.4", High), ("0.3", Normal)],
            ),
            (
                ["1x Ice Rune", "9x Ice Rune"],
                [("0.004", Normal), ("0.036", Normal)],
            ),
            (
                ["1x Storm Rune", "Storm Rune"],
                [("1001", High), ("1001", StackIssue)],
            ),
        ] {
            let rewards = lines
                .into_iter()
                .map(|line| parse_reward_line(line, false, &[]));
            let rows = evaluate_rewards(rewards, &index);
            for (row, expected) in rows.iter().zip(expected) {
                assert_eq!((row.display_price.as_str(), row.highlight), expected);
            }
        }
    }
    fn price_pack(items: &[(&str, &str)]) -> DataPack {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini");
        let mut pack = DataPack::load(&dir, crate::game::Game::Poe1).unwrap();
        pack.items.uniques = items
            .iter()
            .map(|&(en, ko)| crate::datapack::NameEntry {
                en: en.into(),
                ko: ko.into(),
            })
            .collect();
        pack
    }

    #[test]
    fn changing_the_pack_rebuilds_reward_names_but_expiry_only_changes_prices() {
        let pack = price_pack(&[("Wolf’s\tRune", "시험  룬")]);
        let quote = crate::stash_ninja::RuneQuote {
            value: 2.,
            expires: 10,
        };
        let quotes = [("Wolf's Rune".into(), quote)].into();
        let fresh = PriceIndex::from_quotes(&quotes, &pack, 9);
        let expired = PriceIndex::from_quotes(&quotes, &pack, 10);
        assert!(Arc::ptr_eq(&fresh.known, &expired.known));
        assert_eq!(fresh.quote("시험룬"), Some((2., false)));
        assert_eq!(expired.quote("시험 룬"), Some((2., true)));
        assert!(fresh.knows("화염구"));

        let mut edited = pack.clone();
        edited.items.uniques[0].ko = "새 이름".into();
        edited.names.gems.clear();
        let rebuilt = PriceIndex::new(&[("Wolf's Rune".into(), 5.)].into(), &edited);
        assert_eq!(rebuilt.lookup("새 이름"), Some(5.));
        assert_eq!(rebuilt.lookup("시험룬"), None);
        assert!(!rebuilt.knows("화염구"));
        let original = PriceIndex::from_quotes(&quotes, &pack, 9);
        assert_eq!(original.lookup("시험룬"), Some(2.));
        assert!(!original.knows("새 이름"));
    }

    #[test]
    fn zero_is_a_quote_but_negative_and_nonfinite_prices_are_not() {
        let prices = BTreeMap::from([
            ("Zero".into(), 0.),
            ("Negative".into(), -1.),
            ("Infinite".into(), f64::INFINITY),
            ("Missing".into(), f64::NAN),
        ]);
        let index = PriceIndex::from_items(&prices, &Items::default());
        assert_eq!(index.lookup("Zero"), Some(0.));
        for name in ["Negative", "Infinite", "Missing"] {
            assert_eq!(index.lookup(name), None);
        }
    }

    #[test]
    fn compact_alias_collisions_depend_on_the_current_quotes() {
        let pack = price_pack(&[
            ("First", "시험용 룬"),
            ("First", "다른 이름"),
            ("Second", "시험 용룬"),
        ]);
        let mut prices = BTreeMap::from([("First".to_owned(), 1.), ("Second".to_owned(), 2.)]);
        let both = PriceIndex::new(&prices, &pack);
        assert_eq!(both.lookup("시험용 룬"), Some(1.));
        assert_eq!(both.lookup("다른 이름"), Some(1.));
        assert_eq!(both.lookup("시험 용룬"), Some(2.));
        assert_eq!(both.lookup("시험용룬"), None);
        prices.remove("Second");
        let first = PriceIndex::new(&prices, &pack);
        assert_eq!(first.lookup("시험용룬"), Some(1.));
        assert!(first.knows("Second"));
        assert_eq!(first.lookup("Second"), None);
    }
    #[test]
    fn prices() {
        assert_eq!(
            parse_index_state_leagues(r#"{"economyLeagues":[{"name":"a","displayName":"A"}]}"#)
                .unwrap()[0]
                .display_name,
            "A"
        );
        let mut prices = BTreeMap::from([("Iron Rune".to_owned(), 500.3)]);
        for name in ["A Bc", "Ab C", "Wolf's"] {
            prices.insert(name.into(), 2.);
        }
        let index = PriceIndex::from_items(
            &prices,
            &Items {
                uniques: [("Iron Rune", "철 룬"), ("Lost Omen", "잃어버린 징조")]
                    .map(|(en, ko)| crate::datapack::NameEntry {
                        en: en.into(),
                        ko: ko.into(),
                    })
                    .into(),
                ..Default::default()
            },
        );
        assert_eq!(index.lookup("abc"), None);
        assert_eq!(read_price(&["1x abc"; 2], &[], &index), "???");
        assert_eq!(read_price(&["1x Ab C"; 2], &[], &index), "2");
        assert_eq!(index.lookup("Wolf’s"), Some(2.));
        let rows = [
            "2x 철룬",
            "Iron Rune",
            "1x ???",
            "1x IRON  RUNE",
            "2x Iron Rune",
            "1x 잃어버린징조",
            "1x Lost Omen",
        ]
        .map(|s| ScannedRow {
            raw_text: s.into(),
            reward: RowReward::Resolved(s.into()),
            high_tier: false,
        });
        let result = evaluate_rows(&rows, &index);
        use RowHighlight::*;
        assert_eq!(
            result
                .iter()
                .map(|r| (r.highlight, r.display_price.as_str()))
                .collect::<Vec<_>>(),
            [
                (High, "1001"),
                (StackIssue, "500.3"),
                (Unknown, "???"),
                (Normal, "500.3"),
                (High, "1001"),
                (Unknown, NO_PRICE),
                (Unknown, NO_PRICE),
            ]
        );
    }
    #[test]
    fn settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let base = Settings::parse(&path, DEFAULT_SETTINGS_TOML).unwrap();
        assert_eq!(base.rune_ninja, Settings::default().rune_ninja);
        for bad in [
            "font_size=9",
            "font_size=49",
            "ocr_language='fr'",
            "color_stack='zzzzzz'",
            "color_high='123'",
        ] {
            assert!(Settings::parse(&path, &format!("[rune_ninja]\n{bad}")).is_err());
        }
        let next=Settings::parse(&path,"[rune_ninja]\nenabled=true\nocr_language='ko'\nfont_size=48\ncolor_high='#aabbcc'\nautocorrect=['a,b§c']").unwrap();
        assert_eq!(next.rune_ninja.autocorrect, ["a,b=>c"]);
        assert_eq!(
            save_edits(&path, &changed_edits(&base, &next))
                .unwrap()
                .rune_ninja,
            next.rune_ninja
        );
    }
}
