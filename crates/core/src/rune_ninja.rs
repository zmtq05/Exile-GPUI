pub use crate::search_strings::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID};
use crate::{
    datapack::{DataPack, Items},
    detect::Image,
    geometry::{PhysicalPoint, PhysicalRect, pillarbox_offset},
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    sync::LazyLock,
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
pub fn parse_hex_rgb(s: &str) -> Option<u32> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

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
pub fn default_autocorrect_entries() -> Vec<String> {
    [
        "ix ,lx =>1x ",
        "iox ,lox ,i0x ,l0x ,1ox =>10x ",
        "greatwolfs=>greatwolf's",
        "ofthe=>of the",
        // Warding Rune of Salvaging과 한국어 이름이 같지만 룬형태 조합은 이것만 준다.
        "분해의 수호하는 룬=>Warding Rune of Disintegration",
    ]
    .map(String::from)
    .into()
}

pub struct RuneshapeGeometry;
/// 가장 밝은 줄 대비 밝기(%)가 이 값 이하면 보상 줄이 아니다.
const GAP_LIGHT: u32 = 65;
impl RuneshapeGeometry {
    pub fn capture_rect((w, h): (u32, u32), controller_mode: bool) -> PhysicalRect {
        let scale = |n: f64, d: f64| (h as f64 * n / d).round() as u32;
        let (x, y, width) = if controller_mode {
            (scale(19., 120.), scale(23., 96.), scale(25., 72.))
        } else {
            (scale(1., 8.), scale(11., 80.), scale(17., 45.))
        };
        let x = (pillarbox_offset(w, h) as u32 + x).min(w);
        PhysicalRect {
            x: x as i32,
            y: y as i32,
            width: width.min(w - x),
            height: scale(52., 100.).min(h - y),
        }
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
    /// 캡처의 가로줄마다 가장 밝은 줄 대비 밝기(%).
    ///
    /// 재 보니 보상 줄은 66% 이상이고 틈은 16줄 모두 65% 이하다. 커서를 올린 줄은 금색 테두리의
    /// 빛이 번져 틈의 가장자리도 65%까지 밝아진다.
    fn line_light(captured: &Image) -> Vec<u32> {
        let width = captured.width as usize;
        if width == 0 {
            return Vec::new();
        }
        // 줄은 글자가 덮은 부분보다 바탕이 넓어서, 밝은 쪽 1/4 지점이 바탕의 밝기다.
        let lines = captured
            .bgra
            .chunks_exact(width * 4)
            .map(|line| {
                // 왼쪽에는 룬 그림이 있다.
                let mut light: Vec<u16> = line[width / 3 * 4..]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&[b, g, r, _]| u16::from(b) + u16::from(g) + u16::from(r))
                    .collect();
                let quarter = light.len() * 3 / 4;
                *light.select_nth_unstable(quarter).1
            })
            .collect::<Vec<_>>();
        let brightest = u32::from(lines.iter().max().copied().unwrap_or(0)).max(1);
        lines
            .iter()
            .map(|light| u32::from(*light) * 100 / brightest)
            .collect()
    }
    /// `from..to`(2160 기준)만큼 `top`에서 내려온 자리가 대부분 보상 줄인지.
    fn is_card(lines: &[u32], h: u32, top: f64, (from, to): (f64, f64)) -> bool {
        let at = |px| (top + Self::scaled(px, h)).round().max(0.) as usize;
        let lines = lines.get(at(from)..at(to)).unwrap_or(&[]);
        lines.iter().filter(|light| **light > GAP_LIGHT).count() * 2 > lines.len()
    }
    /// 글자까지 온전히 보이는 첫 줄의 윗변(캡처 이미지 기준). 스크롤한 목록은 줄 중간에서 멈춘다.
    pub fn first_row(captured: &Image, client_height: u32) -> Option<i32> {
        let h = client_height;
        let lines = Self::line_light(captured);
        let mut bottom = 0;
        for run in lines.chunk_by(|a, b| (*a > GAP_LIGHT) == (*b > GAP_LIGHT)) {
            // 두 줄짜리의 두 칸 사이에 있는 선도 어둡지만 세 줄을 넘지 않는다.
            let gap = run[0] <= GAP_LIGHT && run.len() as f64 >= Self::scaled(10., h);
            // 두 줄짜리의 글자 칸이 다 보이는 높이. 한 줄짜리도 이만큼 보이면 글자가 온전하다.
            if gap && bottom as f64 >= Self::scaled(67., h) {
                let bottom = bottom as f64;
                let (one_line, _) = Self::card(h, false);
                let (two_line, _) = Self::card(h, true);
                // 한 줄짜리면 윗변 바로 위가 틈이고, 두 줄짜리면 그 자리가 그림 칸이다.
                let above = bottom - one_line;
                let high_tier =
                    above >= Self::scaled(4., h) && Self::is_card(&lines, h, above, (-6., -1.));
                let height = if high_tier { two_line } else { one_line };
                return Some((bottom - height).round() as i32);
            }
            bottom += run.len();
        }
        None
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
        let y = match first_row {
            Some(top) => Self::capture_rect((client.width, h), controller_mode).y + top,
            None => (h as f64 * if controller_mode { 11. / 45. } else { 5. / 36. }).round() as i32,
        };
        PhysicalPoint {
            x: client
                .x
                .saturating_add(pillarbox_offset(client.width, h))
                .saturating_add(((h / 2) as f64 * 1.01).round() as i32),
            y: client.y.saturating_add(y),
        }
    }
}

pub fn upscale_2x(image: &Image) -> Image {
    // 픽셀 중심을 맞추면 두 이웃의 가중치는 항상 3:1이다.
    fn neighbor(i: usize, n: usize) -> usize {
        if i.is_multiple_of(2) {
            (i / 2).saturating_sub(1)
        } else {
            (i / 2 + 1).min(n - 1)
        }
    }
    let w = image.width as usize;
    let h = image.height as usize;
    let mut bgra = Vec::with_capacity(image.bgra.len() * 4);
    for y in 0..2 * h {
        let ny = neighbor(y, h);
        for x in 0..2 * w {
            let nx = neighbor(x, w);
            for c in 0..4 {
                let pixel = |x: usize, y: usize| u16::from(image.bgra[(y * w + x) * 4 + c]);
                let value = 9 * pixel(x / 2, y / 2)
                    + 3 * pixel(nx, y / 2)
                    + 3 * pixel(x / 2, ny)
                    + pixel(nx, ny);
                bgra.push(((value + 8) / 16) as u8);
            }
        }
    }
    Image {
        width: image.width * 2,
        height: image.height * 2,
        bgra,
    }
}
pub fn is_meaningful_ocr_line(text: &str) -> bool {
    text.chars().filter(|c| ('가'..='힣').contains(c)).count() >= 2
        || text.bytes().filter(u8::is_ascii_alphanumeric).count() >= 6
}
#[derive(Debug, Clone)]
pub struct ScannedRow {
    pub raw_text: String,
    pub high_tier: bool,
}

/// `known`은 읽은 글자가 아는 보상인지 답한다. 모르는 보상이면 자리를 옮겨 다시 읽어 본다.
pub fn scan_rows<E>(
    captured: &Image,
    client_height: u32,
    controller_mode: bool,
    first_row: Option<i32>,
    mut debug_strips: Option<&mut Vec<Image>>,
    known: impl Fn(&str) -> bool,
    mut recognize: impl FnMut(&Image) -> Result<String, E>,
) -> Result<Vec<ScannedRow>, E> {
    let image = upscale_2x(captured);
    let h = u64::from(client_height);
    let sub_x = (h * 13 / 120 * 2) as u32;
    let sub_w = (h * 43 / 160 * 2) as u32;
    let step = |n: u64, d: u64| (h as f64 * n as f64 / d as f64).round() as u32 * 2;
    let (standard, high) = (step(2, 45), step(3, 40));
    let mut rows = Vec::new();
    let margin = RuneshapeGeometry::first_row_margin(client_height);
    // 같은 글자도 자르는 자리에 따라 다르게 읽히므로, 이만큼 내려 잘라 한 번 더 읽는다.
    let nudge = (margin * 2.).round() as i32;
    let lines = first_row.map(|_| RuneshapeGeometry::line_light(captured));
    // 읽을 줄의 윗변. 간격을 반올림해 더하면 아래로 갈수록 게임 줄과 어긋난다.
    let mut top = first_row.map_or(margin, f64::from);
    if standard == 0 || image.width == 0 {
        return Ok(rows);
    }
    'rows: loop {
        let attempts: &[(bool, u32, i32)] = match &lines {
            _ if controller_mode => &[(true, high, 0)],
            None => &[(false, standard, 0), (true, high, 0)],
            Some(lines) => {
                let card = |span| RuneshapeGeometry::is_card(lines, client_height, top, span);
                // 한 줄짜리면 틈일 자리가 밝으면 두 줄짜리의 글자 칸이다.
                let two_line = card((80., 94.));
                let bottom = if two_line { 146. } else { 79. };
                // 아래가 잘린 줄은 글자가 없거나 그림만 보인다.
                if !card((bottom - 14., bottom - 5.)) {
                    break;
                }
                if two_line {
                    &[(true, high, 0), (true, high, nudge)]
                } else {
                    &[(false, standard, 0), (false, standard, nudge)]
                }
            }
        };
        let mut read = None;
        for &(high_tier, step, nudge) in attempts {
            let skip = if high_tier { step / 2 } else { 0 };
            // 위가 잘린 줄도 글자가 있는 자리는 캡처 안에 있다.
            let y = ((top - margin) * 2.).round() as i32 + nudge;
            let y = y.max(-(skip as i32));
            if y + step as i32 >= image.height as i32 {
                break;
            }
            let rect = PhysicalRect {
                x: 0,
                y: (y + skip as i32),
                width: image.width,
                height: step - skip,
            };
            let text_rect = if high_tier {
                rect
            } else {
                let width = sub_w.min(image.width.saturating_sub(sub_x));
                if width == 0 {
                    break 'rows;
                }
                PhysicalRect {
                    x: sub_x as i32,
                    width,
                    ..rect
                }
            };
            let text_image = image.crop(text_rect).expect("bounded text");
            let raw_text = clean_ocr_line(&recognize(&text_image)?);
            if !is_meaningful_ocr_line(&raw_text) {
                continue;
            }
            // 줄의 종류를 화면에서 정하지 못했으면 다음 시도는 같은 줄을 다시 읽는 것이 아니다.
            let settled = lines.is_none() || known(&raw_text);
            let strip = debug_strips.is_some().then(|| {
                if text_rect == rect {
                    text_image
                } else {
                    image.crop(rect).expect("bounded row")
                }
            });
            let row = ScannedRow {
                raw_text,
                high_tier,
            };
            if settled {
                read = Some((row, strip));
                break;
            }
            read.get_or_insert((row, strip));
        }
        let Some((row, strip)) = read else {
            break;
        };
        if let (Some(strips), Some(strip)) = (debug_strips.as_deref_mut(), strip) {
            strips.push(strip);
        }
        top += RuneshapeGeometry::card(client_height, row.high_tier).1;
        rows.push(row);
    }
    Ok(rows)
}

fn clean_ocr_line(text: &str) -> String {
    let trimmed = text.trim_matches(|c: char| matches!(c, '\n' | '\r' | '\t' | '*' | ' '));
    trimmed
        .lines()
        .rev()
        .map(|line| line.trim_matches(|c: char| matches!(c, '\t' | '*' | ' ')))
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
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
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?x)^(?:
                ([0-9]{1,3})\s*(?:[xX×]|[)>]\()(\s+.+|[가-힣A-Za-z].+)
                |(?:[xX×]|[)>]\()(\s+.+|[가-힣].+)
            )$",
        )
        .unwrap()
    });
    // 한국어 이름은 한글이나 `)`로 끝난다. 그 뒤의 한두 글자는 줄의 오른쪽 테두리를 읽은 것이다.
    static EDGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"([가-힣)])\s*[^가-힣()\s]{1,2}$").unwrap());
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
            .unwrap()
            .as_str()
            .trim_start()
            .to_owned();
        (
            c.get(1).map_or(ParsedStack::Missing, |n| {
                ParsedStack::Count(n.as_str().parse().unwrap())
            }),
            name,
        )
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
pub const POE2_EXCHANGE_CATEGORIES: &[&str] = &[
    "Currency",
    "Runes",
    "SoulCores",
    "Idols",
    "Expedition",
    "Verisium",
    "UncutGems",
    "Essences",
    "Delirium",
    "Ritual",
    "Fragments",
    "Abyss",
];
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NinjaLeague {
    pub name: String,
    pub display_name: String,
}
pub fn parse_index_state_leagues(json: &str) -> Result<Vec<NinjaLeague>, serde_json::Error> {
    #[derive(Deserialize)]
    struct State {
        #[serde(rename = "economyLeagues")]
        leagues: Vec<NinjaLeague>,
    }
    Ok(serde_json::from_str::<State>(json)?.leagues)
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PriceSnapshot {
    pub league: String,
    pub fetched_unix_secs: u64,
    pub items: BTreeMap<String, f64>,
}
pub fn parse_exchange_overview(json: &str) -> Result<Vec<(String, f64)>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Overview {
        core: Core,
        items: Vec<Item>,
        lines: Vec<Line>,
    }
    #[derive(Deserialize)]
    struct Core {
        primary: String,
        #[serde(default)]
        rates: BTreeMap<String, f64>,
    }
    #[derive(Deserialize)]
    struct Item {
        id: String,
        name: String,
    }
    #[derive(Deserialize)]
    struct Line {
        id: String,
        #[serde(rename = "primaryValue")]
        value: f64,
    }
    let Overview { core, items, lines } = serde_json::from_str(json)?;
    let rate = if core.primary == "exalted" {
        1.
    } else {
        *core
            .rates
            .get("exalted")
            .ok_or_else(|| <serde_json::Error as serde::de::Error>::missing_field("exalted"))?
    };
    if !rate.is_finite() || rate <= 0. {
        return Err(<serde_json::Error as serde::de::Error>::custom(
            "invalid exalted rate",
        ));
    }
    let names: BTreeMap<_, _> = items.into_iter().map(|i| (i.id, i.name)).collect();
    let mut prices = Vec::new();
    for line in lines {
        if line.value.is_finite()
            && line.value >= 0.
            && (line.value * rate).is_finite()
            && line.id != "exalted"
            && let Some(name) = names.get(&line.id)
        {
            prices.push((name.clone(), line.value * rate));
        }
    }
    if !prices.is_empty() && names.contains_key("exalted") {
        prices.push(("Exalted Orb".into(), 1.));
    }
    Ok(prices)
}

fn normalize(name: &str) -> String {
    spaces(name).to_lowercase().replace(['’', '‘'], "'")
}
fn compact(name: &str) -> String {
    name.replace([' ', '\''], "")
}
/// 한글 음절의 초성·중성·종성 번호.
fn jamo(c: char) -> Option<[u32; 3]> {
    ('가'..='힣').contains(&c).then(|| {
        let n = u32::from(c) - u32::from('가');
        [n / 588, n / 28 % 21, n % 28]
    })
}
fn one_jamo_apart(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.chars(), b.chars());
    let mut found = false;
    loop {
        match (a.next(), b.next()) {
            (None, None) => return found,
            (Some(x), Some(y)) if x == y => {}
            (Some(x), Some(y)) if !found => {
                let (Some(x), Some(y)) = (jamo(x), jamo(y)) else {
                    return false;
                };
                if x.iter().zip(y).filter(|(x, y)| **x != *y).count() != 1 {
                    return false;
                }
                found = true;
            }
            _ => return false,
        }
    }
}
#[derive(Default)]
pub struct PriceIndex {
    exact: BTreeMap<String, f64>,
    compact: BTreeMap<String, Option<String>>,
    /// 시세가 없어도 게임 데이터에 있는 이름.
    known: HashSet<String>,
}
impl PriceIndex {
    pub fn new(snapshot: Option<&PriceSnapshot>, pack: &DataPack) -> Self {
        let mut index = Self::from_items(snapshot, &pack.items);
        for gem in pack.names.gems.values() {
            index.know(&gem.en);
            index.know(&gem.ko);
        }
        index
    }
    fn know(&mut self, name: &str) {
        if !name.trim().is_empty() {
            self.known.insert(compact(&normalize(name)));
        }
    }
    pub fn knows(&self, name: &str) -> bool {
        self.known.contains(&compact(&normalize(name)))
    }
    /// 글자 인식이 자모 하나를 틀린 이름(`쥬얼러` → `쥬일러`)에 맞는 아이템. 후보가 둘이면 고르지 않는다.
    fn misread(&self, name: &str) -> Option<&str> {
        let name = compact(&normalize(name));
        // 두세 글자 이름은 `나락`과 `타락`처럼 다른 아이템끼리도 자모 하나만 다르다.
        if name.chars().filter(|c| jamo(*c).is_some()).count() < 4 {
            return None;
        }
        let mut near = self
            .known
            .iter()
            .filter(|known| one_jamo_apart(&name, known));
        let found = near.next()?;
        near.next().is_none().then_some(found)
    }
    fn from_items(snapshot: Option<&PriceSnapshot>, items: &Items) -> Self {
        let mut index = Self::default();
        let mut aliases: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (en, ko) in items
            .bases
            .values()
            .map(|i| (&i.en, &i.ko))
            .chain(items.uniques.iter().map(|i| (&i.en, &i.ko)))
        {
            index.know(en);
            index.know(ko);
            if !ko.trim().is_empty() {
                aliases
                    .entry(normalize(en))
                    .or_default()
                    .push(normalize(ko));
            }
        }
        for (name, price) in snapshot.into_iter().flat_map(|s| &s.items) {
            let en = normalize(name);
            for key in std::iter::once(&en).chain(aliases.get(&en).into_iter().flatten()) {
                index.exact.insert(key.clone(), *price);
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
        index
    }
    /// 읽은 이름이 아는 보상이면 시세를 돌려준다. 안쪽이 `None`이면 시세가 없는 보상이다.
    fn resolve(&self, name: &str) -> Option<Option<f64>> {
        let price = self.lookup(name);
        if price.is_some() || self.knows(name) || never_priced(name) {
            return Some(price);
        }
        self.misread(name).map(|name| self.lookup(name))
    }
    pub fn recognizes(&self, raw: &str, rules: &[AutocorrectRule]) -> bool {
        self.resolve(&parse_reward_line(raw, false, rules).item_name)
            .is_some()
    }
    pub fn lookup(&self, name: &str) -> Option<f64> {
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
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:(?:스킬(?: 레벨 [0-9]+)?|보조) ?:",
            r"|(?:(?:아주 )?희귀한 (?:고유 )?아이템|고유 [가-힣 ]+|무작위 화폐(?: [0-9]+개)?",
            r"|베리시움 더미|크릴슨의 만 열쇠|(?:메드베드|우트레드|보라나|올로스)의 은혜",
            r"|미가공 [^(]+ 젬)$)",
        ))
        .unwrap()
    });
    LABEL.is_match(name)
}

pub fn evaluate_rows(
    rows: &[ScannedRow],
    rules: &[AutocorrectRule],
    index: &PriceIndex,
) -> Vec<PricedRow> {
    evaluate_rewards(
        rows.iter()
            .map(|row| parse_reward_line(&row.raw_text, row.high_tier, rules)),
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
            let found = index.resolve(&parsed.item_name);
            let unit_price = found.flatten();
            let count = match parsed.stack {
                ParsedStack::Count(n) => n,
                ParsedStack::Missing => 1,
            };
            let exact = unit_price.map(|p| p * f64::from(count));
            let total_price = exact.map(|p| (p * 10.0).round() / 10.0);
            let display_price = match total_price.zip(exact) {
                None if found.is_some() => NO_PRICE.into(),
                None => "???".into(),
                Some((p, _)) if p >= 1000. => p.round().to_string(),
                // 싼 보상이 0.0으로 보이지 않게 창고 시세처럼 작은 자리까지 적는다.
                Some((0., exact)) if exact > 0. => crate::stash_ninja::price_text(exact),
                Some((p, _)) => format!("{p:.1}"),
            };
            max_price = max_price.max(total_price.unwrap_or_default());
            let highlight = match (total_price, parsed.stack) {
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
                    x: 135 + offset,
                    y: 149,
                    width: 408,
                    height: 562
                }
            );
            assert_eq!(
                g((width, 1080), true),
                PhysicalRect {
                    x: 171 + offset,
                    y: 259,
                    width: 375,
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
        assert_eq!(g((100, 1080), false).width, 0);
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
        let mut lines = vec![50; 1123];
        let mut put = |y: i32, light: u32| {
            if (2..1080).contains(&y) {
                lines[y as usize] = light;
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
                put(top - 16 + i, light);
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
                put(top + i, light);
            }
            for (i, light) in (0..).zip(gap(Some(row), row + 1)) {
                put(top + height + i, light);
            }
            top += height + 16;
        }
        let pixels = lines
            .into_iter()
            .flat_map(|light| {
                let level = (light * 185 / 100) as u8;
                // 줄마다 글자가 덮는 부분은 어둡다.
                (0..816).flat_map(move |x| {
                    [if light == 100 && x % 9 == 0 {
                        20
                    } else {
                        level
                    }; 4]
                })
            })
            .collect();
        Image::new(816, 1123, pixels).unwrap()
    }
    #[test]
    fn scrolled_rows_are_read_where_they_are() {
        let offset = |scroll, rows| {
            RuneshapeGeometry::first_row(&reward_list(scroll, &vec![false; rows]), 2160)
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
        assert_eq!(RuneshapeGeometry::first_row(&half, 1080), Some(40));

        // 보이는 줄이 없거나 화면이 고르면 원래 자리에서 읽는다.
        assert_eq!(offset(0, 0), None);

        let list = reward_list(59, &[false; 16]);
        let mut strips = Vec::new();
        let rows = scan_rows(
            &list,
            2160,
            false,
            RuneshapeGeometry::first_row(&list, 2160),
            Some(&mut strips),
            |_| true,
            |_| Ok::<_, ()>("1x 철 룬".into()),
        )
        .unwrap();
        // 위아래에 잘려 보이는 줄은 읽지 않는다.
        assert_eq!(rows.len(), 11);
        // 빈 결과가 나오거나 모르는 이름으로 읽힌 줄은 자리를 조금 옮겨 한 번 더 읽는다.
        for (first, second, expected) in [
            ("", "1x 철 룬", "1x 철 룬"),
            ("가 체와이", "1x 철 룬", "1x 철 룬"),
            // 다시 읽어도 모르는 이름이면 처음 읽은 것을 보여 준다.
            ("1x 새 룬", "1x 세 룬", "1x 새 룬"),
        ] {
            let mut calls = 0;
            let known = |text: &str| text == "1x 철 룬";
            let retried = scan_rows(&list, 2160, false, Some(45), None, known, |_| {
                calls += 1;
                Ok::<_, ()>(if calls % 2 == 1 { first } else { second }.into())
            })
            .unwrap();
            assert_eq!(retried.len(), 11, "{first}");
            assert!(retried.iter().all(|r| r.raw_text == expected), "{first}");
        }
        let bright = |image: &Image, y: u32| image.bgra[((y * image.width + 4) * 4) as usize] > 150;
        for (i, strip) in strips.iter().enumerate() {
            let middle = strip.height / 2;
            assert!(
                (middle - 50..middle + 50).all(|y| bright(strip, y)),
                "{i}번째 줄이 두 줄에 걸쳤다"
            );
        }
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
            let first = RuneshapeGeometry::first_row(&list, 2160);
            assert_eq!(first, Some(top), "{scroll}");
            let mut strips = Vec::new();
            let rows = scan_rows(
                &list,
                2160,
                false,
                first,
                Some(&mut strips),
                |_| true,
                |_| Ok::<_, ()>("1x 철 룬".into()),
            )
            .unwrap();
            let read: Vec<_> = rows.iter().map(|r| r.high_tier).collect();
            assert!(read.len() >= 6, "{scroll}: {read:?}");
            assert_eq!(read, kinds[skipped..][..read.len()], "{scroll}");
            for (i, strip) in strips.iter().enumerate() {
                let middle = strip.height / 2;
                let bright = |y: u32| strip.bgra[((y * strip.width + 4) * 4) as usize] > 150;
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
        let read = |list: &Image| {
            let first = RuneshapeGeometry::first_row(list, 2160);
            let text = |_: &Image| Ok::<_, ()>("1x 철 룬".into());
            let rows = scan_rows(list, 2160, false, first, None, |_| true, text).unwrap();
            let kinds: Vec<_> = rows.iter().map(|row| row.high_tier).collect();
            (first.unwrap(), kinds)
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
        let pixels = (0..562)
            .flat_map(|y| (0..408).flat_map(move |x| [y as u8, x as u8, (y ^ x) as u8, 211]))
            .collect();
        let image = Image::new(408, 562, pixels).unwrap();
        let scaled = upscale_2x(&image);
        let crop = |x, y, width, height| {
            scaled
                .crop(PhysicalRect {
                    x,
                    y,
                    width,
                    height,
                })
                .unwrap()
        };
        for debug in [false, true] {
            let mut strips = Vec::new();
            let mut calls = [
                (234, 0, 580, 96, "3x Regal Orb"),
                (234, 95, 580, 96, "!"),
                (0, 176, 816, 81, "2x Golden Idol"),
                (234, 257, 580, 96, "1x 철 룬"),
                (234, 352, 580, 96, ""),
                (0, 433, 816, 81, ""),
            ]
            .into_iter();
            let rows = scan_rows(
                &image,
                1080,
                false,
                None,
                debug.then_some(&mut strips),
                |_| true,
                |img| {
                    let (x, y, w, h, t) = calls.next().unwrap();
                    assert!(img == &crop(x, y, w, h), "OCR rect ({x}, {y}, {w}, {h})");
                    Ok::<_, ()>(t.into())
                },
            )
            .unwrap();
            assert!(calls.next().is_none());
            assert_eq!(
                rows.iter()
                    .map(|r| (r.raw_text.as_str(), r.high_tier))
                    .collect::<Vec<_>>(),
                [
                    ("3x Regal Orb", false),
                    ("2x Golden Idol", true),
                    ("1x 철 룬", false)
                ]
            );
            if debug {
                assert!(
                    strips
                        == [
                            crop(0, 0, 816, 96),
                            crop(0, 176, 816, 81),
                            crop(0, 257, 816, 96)
                        ],
                    "accepted row previews"
                );
            }
        }
        assert_eq!(
            scan_rows(
                &image,
                1080,
                true,
                None,
                None,
                |_| true,
                |img| {
                    assert!(img == &crop(0, 81, 816, 81), "controller OCR rect");
                    Err(1)
                }
            )
            .unwrap_err(),
            1
        );
        let multiline = scan_rows(
            &image,
            1080,
            false,
            None,
            None,
            |_| true,
            |img| {
                if img.width == 580 && img.bgra[0] == 0 {
                    Ok::<_, ()>("* noise\n3x 완벽한 제왕의 오브 *".into())
                } else {
                    Ok(String::new())
                }
            },
        )
        .unwrap();
        assert_eq!(multiline.len(), 1);
        assert_eq!(multiline[0].raw_text, "3x 완벽한 제왕의 오브");
    }
    #[test]
    fn rune_ninja_multiple_patterns() {
        let rule = AutocorrectRule::parse("bad,typo=>good").unwrap();
        assert_eq!(
            parse_reward_line("bad typo bad", false, &[rule]).corrected,
            "good good bad"
        );
    }
    #[test]
    fn rune_ninja_invalid_prices() {
        let parse = |rate: &str, lines: &str| {
            parse_exchange_overview(&r#"{"core":{"primary":"divine","rates":{"exalted":RATE}},"items":[{"id":"a","name":"Rune"},{"id":"exalted","name":"Exalted Orb"}],"lines":[LINES]}"#.replace("RATE",rate).replace("LINES",lines))
        };
        for rate in ["0.0", "-5.0"] {
            assert!(parse(rate, "").is_err());
        }
        for lines in [
            "",
            r#"{"id":"a","primaryValue":-1}"#,
            r#"{"id":"a","primaryValue":1e308}"#,
        ] {
            assert!(parse("100", lines).unwrap().is_empty());
        }
    }
    #[test]
    fn reward() {
        let rules = default_autocorrect_entries()
            .iter()
            .map(|s| AutocorrectRule::parse(s).unwrap())
            .collect::<Vec<_>>();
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
        let snapshot = PriceSnapshot {
            league: "a".into(),
            fetched_unix_secs: 1,
            items: [("Iron Rune".into(), 12.)].into(),
        };
        let index = PriceIndex::from_items(Some(&snapshot), &Items::default());
        let rows = ["2xIron Rune", "2×Iron Rune", "2x Iron Rune"].map(|text| ScannedRow {
            raw_text: text.into(),
            high_tier: false,
        });
        for row in evaluate_rows(&rows, &[], &index) {
            assert_eq!(
                row.parsed.stack,
                ParsedStack::Count(2),
                "{}",
                row.parsed.raw
            );
            assert_eq!(row.display_price, "24.0", "{}", row.parsed.raw);
        }
    }
    #[test]
    fn unpriced_and_misread_rewards_are_told_apart_from_unknown_ones() {
        let snapshot = PriceSnapshot {
            league: "a".into(),
            fetched_unix_secs: 1,
            items: [("Greater Jeweller's Orb".into(), 166.)].into(),
        };
        let index = PriceIndex::from_items(
            Some(&snapshot),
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
        for (text, expected) in [
            ("1x 하위 쥬일러 오브", NO_PRICE),
            ("1x 하위 쥬얼리 오브", NO_PRICE),
            ("1x 상위 쥬일러 오브", "166.0"),
            // 자모 둘이 다르면 다른 아이템일 수 있다.
            ("1x 하위 쥬일리 오브", "???"),
            ("1x 하위 쥬온러 오브", "???"),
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
            ("2)( 상위 쥬얼러 오브", "332.0"),
            // `1x`가 로마 숫자 한 글자로, `x`가 `>(`로 읽힌다.
            ("ⅸ 상위 쥬일러 오브", "166.0"),
            ("3>( 상위 쥬얼러 오브", "498.0"),
            // 줄의 오른쪽 테두리가 글자로 읽힌다.
            ("2x 상위 쥬얼러 오브 I", "332.0"),
            ("2x 상위 쥬얼러 오브 4", "332.0"),
            ("2x 상위 쥬얼러 오브」", "332.0"),
            ("1x 마석학 유동체 (19레벨) I", NO_PRICE),
            ("1x 마석학 유동체 (18레벨)", "???"),
        ] {
            let row = ScannedRow {
                raw_text: text.into(),
                high_tier: false,
            };
            assert_eq!(
                evaluate_rows(&[row], &[], &index)[0].display_price,
                expected,
                "{text}"
            );
        }
        // 한국어 이름이 같은 룬이 둘이지만 룬형태 조합은 그중 하나만 준다.
        let rules: Vec<_> = default_autocorrect_entries()
            .iter()
            .filter_map(|entry| AutocorrectRule::parse(entry))
            .collect();
        let rune = parse_reward_line("lx 분해의 수호하는 룬", false, &rules);
        assert_eq!(rune.item_name, "Warding Rune of Disintegration");
        assert_eq!(rune.stack, ParsedStack::Count(1));
    }
    /// 실제 화면에서 나온 OCR 결과는 화면에 있던 보상과 똑같이 값을 매긴다.
    #[test]
    fn real_ocr_readings_are_priced_as_the_reward_on_screen() {
        let lines = |text: &'static str| text.lines().filter(|line| !line.starts_with('#'));
        let names: Vec<_> = lines(include_str!(
            "../../../tools/datapack/rune-rewards-poe2.txt"
        ))
        .filter(|name| !never_priced(name))
        .collect();
        let snapshot = PriceSnapshot {
            league: "a".into(),
            fetched_unix_secs: 1,
            // 보상마다 값이 달라야 다른 보상으로 착각한 것이 드러난다.
            items: (1..)
                .zip(&names)
                .map(|(price, name)| (name.to_string(), f64::from(price)))
                .collect(),
        };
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
        let index = PriceIndex::from_items(Some(&snapshot), &items);
        let rules: Vec<_> = default_autocorrect_entries()
            .iter()
            .filter_map(|entry| AutocorrectRule::parse(entry))
            .collect();
        let price = |text: &str| {
            let row = ScannedRow {
                raw_text: text.into(),
                high_tier: false,
            };
            evaluate_rows(&[row], &rules, &index)[0]
                .display_price
                .clone()
        };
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
            index.exact.insert(normalize(name), price);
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
    #[test]
    fn prices() {
        assert_eq!(
            parse_index_state_leagues(r#"{"economyLeagues":[{"name":"a","displayName":"A"}]}"#)
                .unwrap()[0]
                .display_name,
            "A"
        );
        let items = parse_exchange_overview(
            r#"{
            "core":{"primary":"divine","rates":{"exalted":100}},
            "items":[{"id":"a","name":"Iron Rune"},{"id":"exalted","name":"Exalted Orb"}],
            "lines":[{"id":"a","primaryValue":5.003},{"id":"exalted","primaryValue":0}]
        }"#,
        )
        .unwrap();
        let mut snap = PriceSnapshot {
            league: "a".into(),
            fetched_unix_secs: 1,
            items: items.into_iter().collect(),
        };
        assert_eq!(snap.items["Exalted Orb"], 1.);
        for name in ["A Bc", "Ab C", "Wolf's"] {
            snap.items.insert(name.into(), 2.);
        }
        let index = PriceIndex::from_items(
            Some(&snap),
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
            high_tier: false,
        });
        let result = evaluate_rows(&rows, &[], &index);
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
