//! 룬형성 시세의 글자 인식률을 잰다.
//!
//! 보상 목록 화면을 글꼴·화면 높이별로 그려 앱과 같은 코드로 읽고, 그린 보상과 견준다.
//!
//! `cargo run --release -p exile-platform --example ocr_eval -- <PoE2 팩 폴더> [옵션]`
#![cfg(windows)]

use exile_core::{datapack::DataPack, detect::Image, game::Game, rune_ninja::*};
use exile_platform::ocr::OcrEngineCache;
use std::{collections::BTreeMap, path::PathBuf, sync::atomic::Ordering::Relaxed, time::Instant};
use windows::{
    Win32::{Foundation::SIZE, Graphics::Gdi::*},
    core::HSTRING,
};

/// 고치는 동안 보는 글꼴.
const TUNE_FONTS: &[&str] = &[
    "맑은 고딕",
    "Noto Serif KR",
    "굴림",
    "궁서",
    "HY견고딕",
    "휴먼옛체",
    "휴먼매직체",
    "HY엽서M",
];
/// 고치는 동안 보지 않고 마지막에만 재는 글꼴.
const HELD_OUT_FONTS: &[&str] = &[
    "Pretendard JP",
    "Noto Sans CJK TC",
    "바탕",
    "돋움",
    "HY견명조",
    "HY헤드라인M",
    "휴먼편지체",
    "휴먼모음T",
];
const COUNTS: [u32; 16] = [1, 1, 1, 2, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 15, 20];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// 글자가 덮은 정도(0~255). `width * height`개.
fn coverage(text: &str, font: &str, px: i32, width: i32, height: i32) -> Vec<u8> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let text: Vec<_> = text.encode_utf16().collect();
    let mut bits = std::ptr::null_mut();
    // SAFETY: DC와 선택한 객체는 이 함수 안에서만 쓰고, DIB 포인터는 비트맵을 지우기 전에 복사한다.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        assert!(!dc.is_invalid() && !bits.is_null());
        let font_handle = CreateFontW(
            -px,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            &HSTRING::from(font),
        );
        let old_bitmap = SelectObject(dc, bitmap.into());
        let old_font = SelectObject(dc, font_handle.into());
        let mut face = [0u16; 64];
        let len = GetTextFaceW(dc, Some(&mut face)) as usize;
        let face = String::from_utf16_lossy(&face[..len.saturating_sub(1)]);
        assert_eq!(face, font, "글꼴이 설치되어 있지 않다");
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, windows::Win32::Foundation::COLORREF(0xff_ffff));
        let mut size = SIZE::default();
        assert!(GetTextExtentPoint32W(dc, &text, &mut size).as_bool());
        assert!(TextOutW(dc, 0, (height - size.cy) / 2, &text).as_bool());
        GdiFlush().ok().unwrap();
        let out = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (width * height) as usize)
            .iter()
            .map(|p| p[1])
            .collect();
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        let _ = DeleteObject(font_handle.into());
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        out
    }
}

#[derive(Clone)]
struct Reward {
    text: String,
    two_line: bool,
    /// 조합표에 있는 보상의 룬. 비어 있으면 룬 자리에 아무 획이나 그린다.
    runes: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Scene {
    List,
    /// 셋째 줄에 커서를 올려 금색 테두리의 빛이 번진다.
    Hover,
    /// 모든 보상이 두 줄이고 캡처가 좁다.
    Controller,
}

/// 화면 높이 2160에서 잰 배치로 목록을 그린다. 들어간 보상 수를 함께 돌려준다.
fn draw_list(
    rewards: &[Reward],
    icons: &BTreeMap<String, image::RgbaImage>,
    font: &str,
    h: u32,
    seed: u64,
    scene: Scene,
) -> (Image, usize) {
    let s = |px: f64| px * f64::from(h) / 2160.;
    let rect = RuneshapeGeometry::capture_rect((h * 16 / 9, h), scene == Scene::Controller);
    let (w, height) = (rect.width as usize, rect.height as usize);
    let mut rng = Rng(seed | 1);
    // 종이의 큰 얼룩과 잔무늬.
    let cell = s(40.).max(4.) as usize;
    let grid: Vec<f64> = (0..(w / cell + 2) * (height / cell + 2))
        .map(|_| rng.below(1000) as f64 / 1000. - 0.5)
        .collect();
    let stain = |x: usize, y: usize| {
        let (gx, gy) = (x / cell, y / cell);
        let (fx, fy) = (
            (x % cell) as f64 / cell as f64,
            (y % cell) as f64 / cell as f64,
        );
        let at = |x: usize, y: usize| grid[y * (w / cell + 2) + x];
        (at(gx, gy) * (1. - fx) + at(gx + 1, gy) * fx) * (1. - fy)
            + (at(gx, gy + 1) * (1. - fx) + at(gx + 1, gy + 1) * fx) * fy
    };
    let mut light = vec![0.32; w * height];
    let mut ink = vec![0u8; w * height];
    let mut tiles = Vec::new();
    let mut top = s(9.);
    let mut drawn = 0;
    for reward in rewards {
        let (card, step) = RuneshapeGeometry::card(h, reward.two_line);
        if top + card + s(8.) > height as f64 {
            break;
        }
        let (y0, y1) = (top.round() as usize, (top + card).round() as usize);
        // 실제 목록 캡처에서 잰 줄의 왼쪽과 오른쪽 변.
        let (x0, x1) = (s(39.) as usize, (s(1028.) as usize).min(w - 2));
        let border = s(2.).round().max(1.) as usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let edge =
                    x < x0 + border || x + border >= x1 || y < y0 + border || y + border >= y1;
                light[y * w + x] = if edge { 0.62 } else { 1. };
            }
        }
        if scene == Scene::Hover && drawn == 2 {
            let glow = s(7.) as usize;
            for y in y0.saturating_sub(glow)..(y1 + glow).min(height) {
                for x in 0..w {
                    let inside = (y0 + border..y1 - border).contains(&y)
                        && (x0 + border..x1 - border).contains(&x);
                    let on_edge = (y0..y1).contains(&y) && (x0..x1).contains(&x);
                    if !inside {
                        light[y * w + x] = if on_edge { 1.25 } else { 0.6 };
                    }
                }
            }
        }
        // 글자 칸은 두 줄짜리면 아래 칸이다.
        let cell_top = (top + card - s(79.)).round() as usize;
        let cell_height = s(79.) as usize;
        // 이름은 줄의 오른쪽 끝에 맞춘다.
        let room = x1 - x0;
        let px = s(34.).round() as i32;
        let text = coverage(&reward.text, font, px, room as i32, cell_height as i32);
        let used = (0..room)
            .rposition(|x| (0..cell_height).any(|y| text[y * room + x] > 0))
            .map_or(0, |last| last + 1);
        let x = (x1 - s(14.) as usize).saturating_sub(used).max(x0);
        for (row, line) in text.chunks_exact(room).enumerate() {
            let used = used.min(x1 - x);
            ink[(cell_top + row) * w + x..][..used].copy_from_slice(&line[..used]);
        }
        // 룬 그림 자리.
        for (i, rune) in reward.runes.iter().enumerate() {
            let left = s(48. + 82. * i as f64).round() as u32;
            tiles.push((left, (top + s(5.5)).round() as u32, &icons[rune]));
        }
        let scribbles = match (reward.runes.is_empty(), reward.two_line) {
            (false, _) => 0,
            (true, true) => 8,
            (true, false) => 3,
        };
        for rune in 0..scribbles {
            let size = s(56.) as usize;
            let left = x0 + s(10.) as usize + rune * s(66.) as usize;
            for _ in 0..5 {
                let (ax, ay) = (rng.below(size), rng.below(size));
                let (bx, by) = (rng.below(size), rng.below(size));
                for t in 0..=size {
                    let px = left + (ax * (size - t) + bx * t) / size;
                    let py = y0 + s(8.) as usize + (ay * (size - t) + by * t) / size;
                    for d in 0..border {
                        ink[py * w + px + d] = 230;
                    }
                }
            }
        }
        top += step;
        drawn += 1;
    }
    let mut bgra = Vec::with_capacity(w * height * 4);
    for y in 0..height {
        for x in 0..w {
            let i = y * w + x;
            let grain = rng.below(1000) as f64 / 1000. - 0.5;
            let paper = light[i] * (1. + 0.16 * stain(x, y) + 0.07 * grain);
            let a = f64::from(ink[i]) / 255. * 0.9;
            for (base, text) in [(150., 34.), (178., 44.), (196., 58.)] {
                let v = base * paper * (1. - a) + text * a;
                bgra.push(v.clamp(0., 255.) as u8);
            }
            bgra.push(255);
        }
    }
    let size = s(68.).round() as u32;
    for (left, top, icon) in tiles {
        let icon = image::imageops::resize(icon, size, size, image::imageops::FilterType::Triangle);
        for (x, y, p) in icon.enumerate_pixels() {
            let at = ((top + y) as usize * w + (left + x) as usize) * 4;
            let edge = x < 2 || y < 2 || x + 2 >= size || y + 2 >= size;
            let grain = rng.below(17) as f64 - 8.;
            let a = f64::from(p.0[3]) / 255.;
            for (channel, paper) in [(0, 150.), (1, 185.), (2, 205.)] {
                let paper = if edge { paper * 0.4 } else { paper + grain };
                let v = paper * (1. - a) + f64::from(p.0[2 - channel]) * a;
                bgra[at + channel] = v.clamp(0., 255.) as u8;
            }
        }
    }
    (Image::new(w as u32, height as u32, bgra).unwrap(), drawn)
}

fn write_bmp(path: &std::path::Path, image: &Image) {
    let size = image.bgra.len() as u32;
    let mut out = b"BM".to_vec();
    for v in [
        54 + size,
        0,
        54,
        40,
        image.width,
        image.height.wrapping_neg(),
    ] {
        out.extend(v.to_le_bytes());
    }
    out.extend([1, 0, 32, 0]);
    for v in [0, size, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(&image.bgra);
    std::fs::write(path, out).unwrap();
}

#[derive(Default, Clone)]
struct Tally {
    rows: u32,
    /// 다른 보상이나 다른 수량으로 보여 준 줄.
    wrong: u32,
    /// 이름은 맞지만 수량을 못 읽어 앱이 다른 색으로 표시하는 줄.
    no_count: u32,
    /// `???`이거나 줄을 찾지 못한 것.
    unread: u32,
}
impl Tally {
    fn add(&mut self, other: &Tally) {
        self.rows += other.rows;
        self.wrong += other.wrong;
        self.no_count += other.no_count;
        self.unread += other.unread;
    }
}
impl std::fmt::Display for Tally {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let errors = self.wrong + self.no_count + self.unread;
        write!(
            f,
            "줄 {:5}  틀림 {:4}  수량 모름 {:4}  못 읽음 {:4}  오류율 {:6.2}%",
            self.rows,
            self.wrong,
            self.no_count,
            self.unread,
            f64::from(errors) * 100. / f64::from(self.rows.max(1))
        )
    }
}

fn main() {
    let mut pack = None;
    let mut fonts: Vec<String> = Vec::new();
    let mut heights = vec![1080, 1440, 2160];
    let mut lang = OcrLanguage::Korean;
    let mut dump: Option<PathBuf> = None;
    let mut errors = false;
    let mut scene = Scene::List;
    let mut threads = 6;
    let mut draw_runes = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().expect("값이 필요하다");
        match arg.as_str() {
            "--held-out" => fonts.extend(HELD_OUT_FONTS.iter().map(|s| s.to_string())),
            "--fonts" => fonts.extend(value().split(',').map(String::from)),
            "--heights" => heights = value().split(',').map(|h| h.parse().unwrap()).collect(),
            "--lang" => lang = OcrLanguage::parse(&value()).expect("ko 또는 en"),
            "--dump" => dump = Some(value().into()),
            "--scene" => {
                scene = match value().as_str() {
                    "hover" => Scene::Hover,
                    "controller" => Scene::Controller,
                    _ => Scene::List,
                }
            }
            "--errors" => errors = true,
            "--runes" => draw_runes = true,
            "--threads" => threads = value().parse().unwrap(),
            _ => pack = Some(PathBuf::from(arg)),
        }
    }
    if fonts.is_empty() {
        fonts.extend(TUNE_FONTS.iter().map(|s| s.to_string()));
    }
    let pack = DataPack::load(&pack.expect("PoE2 팩 폴더가 필요하다"), Game::Poe2).unwrap();
    let runes = RuneBook::load(&pack.dir).unwrap();
    let shapes: Vec<Runeshape> = if draw_runes {
        serde_json::from_slice(&std::fs::read(pack.dir.join(RUNESHAPES_FILE)).unwrap()).unwrap()
    } else {
        Vec::new()
    };
    let icons: BTreeMap<String, image::RgbaImage> = shapes
        .iter()
        .flat_map(|shape| &shape.runes)
        .map(|rune| {
            let path = format!("icons/{}.png", rune_icon_kind(rune));
            let icon = image::open(pack.dir.join(path)).unwrap();
            (rune.clone(), icon.into_rgba8())
        })
        .collect();
    let mut names: Vec<String> = include_str!("../../../tools/datapack/rune-rewards-poe2.txt")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(String::from)
        // 목록에 없지만 교정 규칙이 알아보는 보상.
        .chain(["분해의 수호하는 룬".to_owned()])
        .collect();
    let gems = pack.names.gems.values().filter(|gem| !gem.ko.is_empty());
    let labels = ["스킬: ", "보조: ", "스킬 레벨 20: "];
    names.extend(
        gems.step_by(40)
            .take(24)
            .zip(labels.iter().cycle())
            .map(|(gem, label)| format!("{label}{}", gem.ko)),
    );
    if lang == OcrLanguage::English {
        let english: BTreeMap<_, _> = pack
            .items
            .bases
            .values()
            .map(|i| (&i.ko, &i.en))
            .chain(pack.items.uniques.iter().map(|i| (&i.ko, &i.en)))
            .collect();
        names = names
            .iter()
            .filter_map(|name| english.get(name).map(|en| en.to_string()))
            .collect();
    }
    // 거래소에 없는 보상. 은혜 말고는 화면에 수량도 붙지 않는다.
    let unpriced = |name: &str| {
        [
            "고유 ",
            "아주 희귀한 ",
            "희귀한 ",
            "무작위 화폐",
            "베리시움 더미",
        ]
        .iter()
        .any(|label| name.starts_with(label))
            || name.ends_with("은혜")
            || name.contains(": ")
    };
    // 보상마다 값이 달라야 다른 보상으로 착각한 것이 드러난다.
    let prices: BTreeMap<String, f64> = (1..)
        .zip(&names)
        .filter(|(_, name)| !unpriced(name))
        .map(|(i, name)| (name.clone(), 1000. + 7. * f64::from(i)))
        .collect();
    let index = PriceIndex::new(&prices, &pack);
    let rules: Vec<_> = default_autocorrect_entries()
        .iter()
        .filter_map(|s| AutocorrectRule::parse(s))
        .collect();
    let judge = |text: &str| {
        let row = ScannedRow {
            raw_text: text.into(),
            reward: None,
            high_tier: false,
        };
        let row = evaluate_rows(&[row], &rules, &index).remove(0);
        (row.parsed.stack, row.unit_price, row.display_price)
    };
    let mut rng = Rng(0x5eed);
    let mut rewards: Vec<Reward> = names
        .iter()
        .map(|name| {
            let plain = Reward {
                text: name.clone(),
                two_line: rng.below(5) == 0 || scene == Scene::Controller,
                runes: Vec::new(),
            };
            let counted = format!("{}x {name}", COUNTS[rng.below(COUNTS.len())]);
            if unpriced(name) && !name.ends_with("은혜") {
                plain
            } else {
                Reward {
                    text: counted,
                    ..plain
                }
            }
        })
        .collect();
    if draw_runes {
        // 조합표에 있는 보상은 룬도 수량도 표대로 그린다.
        rewards.retain(|reward| {
            let name = reward
                .text
                .split_once("x ")
                .map_or(&*reward.text, |(_, n)| n);
            !shapes.iter().any(|shape| shape.reward == name)
        });
        rewards.extend(shapes.iter().map(|shape| Reward {
            text: if unpriced(&shape.reward) && !shape.reward.ends_with("은혜") {
                shape.reward.clone()
            } else {
                format!("{}x {}", shape.count, shape.reward)
            },
            two_line: shape.runes.len() > 5 || scene == Scene::Controller,
            runes: shape.runes.clone(),
        }));
    }
    for i in (1..rewards.len()).rev() {
        rewards.swap(i, rng.below(i + 1));
    }
    let run = |font: &str, h: u32| {
        let ocr = OcrEngineCache::new();
        let mut times = Vec::new();
        let mut tally = Tally::default();
        let mut rest = &rewards[..];
        while !rest.is_empty() {
            let (image, drawn) = draw_list(rest, &icons, font, h, rest.len() as u64 * 7919, scene);
            if let Some(dir) = &dump
                && rest.len() == rewards.len()
            {
                write_bmp(&dir.join(format!("{font}-{h}.bmp")), &image);
            }
            let started = Instant::now();
            let controller = scene == Scene::Controller;
            let first = (!controller)
                .then(|| RuneshapeGeometry::first_row(&image, h))
                .flatten();
            let rows = ocr
                .with_engine(lang, |engine| {
                    scan_rows(
                        &image,
                        h,
                        controller,
                        first,
                        None,
                        RewardNames {
                            runes: &runes,
                            index: &index,
                            rules: &rules,
                        },
                        |image| engine.recognize(image),
                    )
                })
                .unwrap();
            times.push(started.elapsed().as_secs_f64() * 1000.);
            for (i, reward) in rest[..drawn].iter().enumerate() {
                tally.rows += 1;
                let expected = judge(&reward.text);
                let Some(row) = rows.get(i) else {
                    tally.unread += 1;
                    if errors {
                        println!("{font}\t{h}\t{}\t(줄 없음)", reward.text);
                    }
                    continue;
                };
                let read = judge(row.reward.as_ref().unwrap_or(&row.raw_text));
                if read == expected {
                    continue;
                }
                if read.2 == "???" {
                    tally.unread += 1;
                } else if read.0 == ParsedStack::Missing && read.1 == expected.1 {
                    tally.no_count += 1;
                } else {
                    tally.wrong += 1;
                }
                if errors {
                    println!(
                        "{font}\t{h}\t{}\t{}\t{:?}",
                        reward.text, row.raw_text, row.reward
                    );
                }
            }
            rest = &rest[drawn..];
        }
        (tally, times)
    };
    // 엔진 하나는 한 번에 한 장만 읽으므로 스레드마다 따로 만든다.
    let jobs: Vec<_> = fonts
        .iter()
        .flat_map(|font| heights.iter().map(move |h| (font.as_str(), *h)))
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut done = std::thread::scope(|scope| {
        let worker = || {
            let mut done = Vec::new();
            while let Some(&(font, h)) = jobs.get(next.fetch_add(1, Relaxed)) {
                done.push((font, h, run(font, h)));
            }
            done
        };
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(worker)).collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect::<Vec<_>>()
    });
    done.sort_by_key(|(font, h, _)| jobs.iter().position(|job| job == &(*font, *h)));
    let mut total = Tally::default();
    let mut times = Vec::new();
    for (font, h, (tally, took)) in done {
        println!("{tally}  {font} {h}");
        total.add(&tally);
        times.extend(took);
    }
    times.sort_by(f64::total_cmp);
    println!("{total}  합계");
    println!(
        "목록 하나를 읽는 시간: 중앙값 {:.0}ms, 최댓값 {:.0}ms ({}번)",
        times[times.len() / 2],
        times[times.len() - 1],
        times.len()
    );
}
