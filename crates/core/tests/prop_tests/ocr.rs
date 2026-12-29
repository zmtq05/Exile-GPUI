use super::harness::{Rng, check};
use super::mini_pack;
use exile_core::colored_text::ColoredText;
use exile_core::detect::{DetectError, Image, find, find_in};
use exile_core::game::Game;
use exile_core::geometry::{PhysicalPoint, PhysicalRect};
use exile_core::names;
use exile_core::number::decimal;
use exile_core::rune_ninja::{
    AutocorrectRule, OcrLanguage, ParsedStack, PriceIndex, RewardNames, RowHighlight, RowReward,
    RuneBook, RuneshapeGeometry, default_autocorrect_entries, evaluate_rewards, parse_hex_rgb,
    parse_reward_line, scan_rows,
};
use std::collections::BTreeMap;

fn rules() -> Vec<AutocorrectRule> {
    default_autocorrect_entries()
        .iter()
        .map(|s| AutocorrectRule::parse(s).unwrap())
        .collect()
}

#[test]
fn noisy_multiplier_and_item_spelling_keep_the_price_and_stack() {
    let pack = mini_pack(Game::Poe2);
    let index = PriceIndex::new(&BTreeMap::from([("Jeweller's Orb".to_owned(), 1.5)]), &pack);
    let rules = rules();
    check(0x5a01, |rng| {
        let count = 1 + rng.below(999) as u32;
        let mark = rng.pick(&["x", "X", "×", ")(", ">("]);
        let gap = rng.pick(&["", "  ", "\t", "\u{a0}"]);
        let spelling = rng.pick(&[
            "Jeweller's Orb",
            "Jeweller’s\u{a0}Orb",
            "JEWELLERSORB",
            "Jeweller ‘s Orb",
        ]);
        let raw = format!(" ', {count}{gap}{mark}{gap}{spelling} , ");
        let high = rng.below(2) == 0;
        let parsed = parse_reward_line(&raw, high, &rules);
        assert_eq!(parsed.raw, raw);
        assert_eq!(parsed.stack, ParsedStack::Count(count));
        assert_eq!(parsed.high_tier, high);
        assert!(index.recognizes(&raw, &rules));
        let rows = evaluate_rewards(std::iter::once(parsed), &index);
        assert_eq!(rows[0].total_price, Some(f64::from(count) * 1.5));
    });
}

#[test]
fn repeated_ocr_readings_recover_close_names_and_reject_ambiguous_ones() {
    let index = PriceIndex::new(&BTreeMap::new(), &mini_pack(Game::Poe2));
    let runes = RuneBook::default();
    let rules = rules();
    let names = RewardNames {
        runes: &runes,
        index: &index,
        rules: &rules,
    };
    let mut image = Image::new(160, 39, vec![255; 160 * 39 * 4]).unwrap();
    for y in 24..33 {
        for x in (86..145).step_by(4) {
            let at = (y * 160 + x) * 4;
            image.bgra[at..at + 4].fill(0);
        }
    }
    for (misread, expected) in [
        ("lx 상위 쥬일러 오브", Some("1x 상위 쥬얼러 오브")),
        ("3x 숙련공의 오부」", Some("3x 숙련공의 오브")),
        ("4)( 신 비학자의 식각기", Some("4x 신비학자의 식각기")),
        ("가 체와이", None),
        ("가 지/오,l이", None),
    ] {
        let scan = scan_rows(&image, 540, true, None, names, |_| {
            Ok::<_, ()>(format!("*\n{misread}"))
        })
        .unwrap();
        assert_eq!(scan.rows.len(), 1, "{misread}");
        let reward = expected.map_or(RowReward::Rejected, |name| RowReward::Resolved(name.into()));
        assert_eq!(scan.rows[0].reward, reward, "{misread}");
    }
    assert_eq!(
        scan_rows(&image, 540, true, None, names, |_| Err(7)).unwrap_err(),
        7
    );
}

#[test]
fn ocr_settings_and_rgb_labels_round_trip() {
    check(0x5a02, |rng| {
        let lang = rng.pick(&[OcrLanguage::Auto, OcrLanguage::English, OcrLanguage::Korean]);
        assert_eq!(OcrLanguage::parse(lang.as_str()), Some(lang));
        let rule = AutocorrectRule {
            patterns: vec![format!("{}x ", rng.hangul()), "lx ".into()],
            replacement: rng.poe_text(6),
        };
        assert_eq!(AutocorrectRule::parse(&rule.to_string()), Some(rule));
        let rgb = rng.next() as u32 & 0xffffff;
        assert_eq!(parse_hex_rgb(&format!("#{rgb:06x}")), Some(rgb));
        assert_eq!(parse_hex_rgb(&format!("{rgb:06X}")), Some(rgb));
        assert_eq!(parse_hex_rgb(&format!("#+{rgb:06X}")), None);
        let n = rng.next() as i32;
        let number = f64::from(n) / 100.;
        let text = decimal(number, 2 + rng.below(6));
        assert_eq!(text.parse::<f64>(), Ok(number));
        assert!(!text.contains('.') || !text.ends_with('0'));
    });
}

#[test]
fn decimal_precision_beyond_the_last_possible_binary_fraction_is_redundant() {
    for value in [0.0, -0.0, 12.5, f64::from_bits(1), f64::MAX] {
        assert_eq!(decimal(value, 65_536), decimal(value, 1074));
    }
}

pub(super) fn characters(text: &ColoredText) -> Vec<(char, Option<u32>)> {
    text.runs()
        .flat_map(|(s, color)| s.chars().map(move |c| (c, color)))
        .collect()
}

#[test]
fn colored_edits_serialize_as_canonical_unicode_runs() {
    check(0x5a03, |rng| {
        let mut text = ColoredText::default();
        let mut model = Vec::new();
        for _ in 0..1 + rng.below(5) {
            let s = rng.poe_text(4);
            let color = color(rng);
            text.push_str(&s, color);
            model.extend(s.chars().map(|c| {
                (
                    c,
                    if matches!(c, '\n' | '\r') {
                        None
                    } else {
                        color
                    },
                )
            }));
        }
        let start = rng.below(model.len() + 1);
        let end = start + rng.below(model.len() + 1 - start);
        let byte = |i| {
            text.text()
                .char_indices()
                .nth(i)
                .map_or(text.text().len(), |(offset, _)| offset)
        };
        let range = byte(start)..byte(end);
        assert_eq!(characters(&text.slice(range.clone())), &model[start..end]);
        let paint = color(rng);
        text.set_color(range, paint);
        for (c, rgb) in &mut model[start..end] {
            if !matches!(c, '\n' | '\r') {
                *rgb = paint;
            }
        }
        assert_eq!(characters(&text), model);
        let bytes = serde_json::to_vec(&text).unwrap();
        assert_eq!(serde_json::from_slice::<ColoredText>(&bytes).unwrap(), text);
        let max = rng.below(21);
        let flat: Vec<_> = model
            .into_iter()
            .filter(|(c, _)| !matches!(c, '\r' | '\n'))
            .take(max)
            .collect();
        assert_eq!(characters(&text.single_line(max)), flat);
        for pair in text.colors().windows(2) {
            assert!(pair[0].0.end <= pair[1].0.start);
            if pair[0].0.end == pair[1].0.start {
                assert_ne!(pair[0].1, pair[1].1);
            }
        }
    });
}

fn color(rng: &mut Rng) -> Option<u32> {
    let rgb = rng.next() as u32 & 0xffffff;
    rng.pick(&[None, Some(0), Some(0xffffff), Some(rgb)])
}

#[test]
fn game_feature_names_survive_coloring_and_rgb_serialization() {
    for game in Game::ALL {
        let mut label = ColoredText::default();
        label.push_str(names::anoints(game), Some(u32::MAX));
        assert_eq!(label.colors(), &[(0..label.text().len(), 0xffffff)]);
        assert_eq!(
            serde_json::from_str::<ColoredText>(&serde_json::to_string(&label).unwrap()).unwrap(),
            label
        );
    }
}

pub(super) fn rect(rng: &mut Rng, image: &Image) -> PhysicalRect {
    let x = rng.below(image.width as usize) as u32;
    let y = rng.below(image.height as usize) as u32;
    PhysicalRect {
        x: x as i32,
        y: y as i32,
        width: 1 + rng.below((image.width - x) as usize) as u32,
        height: 1 + rng.below((image.height - y) as usize) as u32,
    }
}

fn first_match(frame: &Image, tile: &Image, tolerance: u8) -> Option<PhysicalPoint> {
    for y in 0..=frame.height - tile.height {
        for x in 0..=frame.width - tile.width {
            let candidate = frame
                .crop(PhysicalRect {
                    x: x as i32,
                    y: y as i32,
                    width: tile.width,
                    height: tile.height,
                })
                .unwrap();
            if candidate
                .bgra
                .iter()
                .zip(&tile.bgra)
                .enumerate()
                .all(|(i, (&a, &b))| i % 4 == 3 || a.abs_diff(b) <= tolerance)
            {
                return Some(PhysicalPoint {
                    x: x as i32,
                    y: y as i32,
                });
            }
        }
    }
    None
}

#[test]
fn cropped_detection_matches_a_row_major_bgr_scan() {
    check(0x5a04, |rng| {
        let w = 1 + rng.below(12) as u32;
        let h = 1 + rng.below(9) as u32;
        let pixels = (0..w * h * 4).map(|_| rng.next() as u8).collect();
        let image = Image::new(w, h, pixels).unwrap();
        assert_eq!(image.resize_nearest(w, h).unwrap(), image);
        let region = rect(rng, &image);
        let frame = image.crop(region).unwrap();
        let mut tile = frame.crop(rect(rng, &frame)).unwrap();
        tile.bgra[3] ^= 255;
        tile.bgra[2] ^= rng.next() as u8;
        let tolerance = rng.next() as u8;
        let expected = first_match(&frame, &tile, tolerance);
        assert_eq!(find(&tile, &frame, tolerance), expected);
        assert_eq!(find_in(&tile, &image, region, tolerance).unwrap(), expected);
        assert!(matches!(
            image.crop(PhysicalRect { x: -1, ..region }),
            Err(DetectError::OutOfBounds)
        ));
        assert!(matches!(
            Image::new(w, h, vec![0; (w * h * 4 - 1) as usize]),
            Err(DetectError::Size)
        ));
    });
}

#[test]
fn inconsistent_image_dimensions_never_enter_a_pixel_scan() {
    let frame = Image::new(1, 1, vec![0; 4]).unwrap();
    let rect = PhysicalRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };
    for invalid in [
        Image {
            width: 1,
            height: 1,
            bgra: vec![],
        },
        Image {
            width: 1,
            height: 1,
            bgra: vec![0; 5],
        },
        Image {
            width: u32::MAX,
            height: u32::MAX,
            bgra: vec![0; 4],
        },
    ] {
        assert!(matches!(
            invalid.resize_nearest(1, 1),
            Err(DetectError::Size)
        ));
        assert!(matches!(invalid.crop(rect), Err(DetectError::Size)));
        for (template, source) in [(&invalid, &frame), (&frame, &invalid)] {
            assert!(matches!(
                find_in(template, source, rect, 0),
                Err(DetectError::Size)
            ));
            assert_eq!(find(template, source, 0), None);
        }
    }
}

#[test]
fn invalid_quotes_and_overflow_cannot_win_the_price_comparison() {
    let pack = mini_pack(Game::Poe2);
    let prices = BTreeMap::from([
        ("Gold".to_owned(), f64::MAX),
        ("Wood".to_owned(), 0.5),
        ("Rock".to_owned(), f64::INFINITY),
        ("Iron".to_owned(), f64::NAN),
        ("Sand".to_owned(), -1.0),
    ]);
    let index = PriceIndex::new(&prices, &pack);
    for invalid in ["Rock", "Iron", "Sand"] {
        assert_eq!(index.lookup(invalid), None, "{invalid}");
    }
    let evaluate = |count| {
        let gold = format!("{count}x Gold");
        let names = [gold.as_str(), "2x Wood"];
        evaluate_rewards(
            names.into_iter().map(|s| parse_reward_line(s, false, &[])),
            &index,
        )
    };
    let single = evaluate(1);
    assert_eq!(single[0].total_price, Some(f64::MAX));
    let overflow = evaluate(2);
    assert_eq!(overflow[0].total_price, None);
    assert_eq!(overflow[0].highlight, RowHighlight::Unknown);
    assert_eq!(overflow[1].highlight, RowHighlight::High);
}

#[test]
fn ocr_capture_stays_inside_the_client_and_overlay_positions_saturate() {
    check(0x5a05, |rng| {
        let w = rng.next() as u32;
        let h = rng.next() as u32;
        let controller = rng.below(2) == 0;
        let rect = RuneshapeGeometry::capture_rect((w, h), controller);
        assert!(rect.x >= 0 && rect.y >= 0);
        assert!(u64::from(rect.x as u32) + u64::from(rect.width) <= u64::from(w));
        assert!(u64::from(rect.y as u32) + u64::from(rect.height) <= u64::from(h));
        let y = rng.next() as i32;
        let offset = rng.next() as i32;
        let client = PhysicalRect {
            x: rng.next() as i32,
            y,
            width: w,
            height: h,
        };
        let actual = RuneshapeGeometry::overlay_origin(client, controller, Some(offset));
        if w < h {
            let x = i64::from(client.x) + (f64::from(h / 2) * 1.01).round() as i64;
            assert_eq!(
                actual.x,
                x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
            );
        }
        let expected = i64::from(y) + i64::from(rect.y) + i64::from(offset);
        assert_eq!(
            actual.y,
            expected.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        );
    });
}

#[test]
fn both_bytes_of_crlf_stay_unpainted_across_edits() {
    let mut line = ColoredText::default();
    line.push_str("A\r", Some(5));
    line.push_str("\nB\rC", Some(0xff00_0005));
    line.set_color(0..line.text().len(), Some(5));
    assert_eq!(line.colors(), &[(0..1, 5), (3..4, 5), (5..6, 5)]);
    assert_eq!(line.single_line(3).colors(), &[(0..3, 5)]);
}

#[test]
fn negative_origins_can_cancel_large_offsets_before_clamping() {
    let client = PhysicalRect {
        x: 0,
        y: -2,
        width: 10,
        height: 8,
    };
    let origin = RuneshapeGeometry::overlay_origin(client, false, Some(i32::MAX));
    assert_eq!(origin.y, i32::MAX - 1);
    let client = PhysicalRect {
        x: i32::MIN,
        height: u32::MAX,
        ..client
    };
    let origin = RuneshapeGeometry::overlay_origin(client, false, None);
    assert_eq!(origin.x, 21_474_835);
}

#[test]
fn korean_stack_counts_need_a_positive_one_to_three_digit_multiplier() {
    let rules = rules();
    check(0x5a06, |rng| {
        let random = rng.below(1_100) as u32;
        let count = rng.pick(&[0, 1, 999, 1000, random]);
        let mark = rng.pick(&["x", "X", "×", ")(", ">("]);
        let name = rng.pick(&["상위 쥬얼러 오브", "신비학자의 식각기", "숙련공의 오브"]);
        let suffix = rng.pick(&["", "」", " ,", "||"]);
        let line = format!("{count}{mark}{name}{suffix}");
        let reward = parse_reward_line(&line, false, &rules);
        if (1..=999).contains(&count) {
            assert_eq!(reward.stack, ParsedStack::Count(count));
            assert_eq!(reward.item_name, name);
        } else {
            assert_eq!(reward.stack, ParsedStack::Missing);
        }
    });
}
