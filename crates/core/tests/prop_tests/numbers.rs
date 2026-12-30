use super::harness::check;
use super::mini_pack;
use exile_core::anoints::{self, AnointDatabase, AnointRecipe};
use exile_core::game::Game;
use exile_core::item_text;
use exile_core::map_info::{MapInfoSettings, parse_map, parse_waystone};
use exile_core::{item_info, number};

fn grouped(n: u32) -> String {
    let digits = n.to_string();
    let mut result = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(c);
    }
    result
}

#[test]
fn grouped_game_numbers_preserve_the_entire_signed_or_unsigned_value() {
    let one = mini_pack(Game::Poe1);
    let two = mini_pack(Game::Poe2);
    let item = item_text::parse("아이템 종류: 지도\n아이템 희귀도: 희귀\n지도", &one).unwrap();
    let settings = MapInfoSettings::default();
    check(0x8d01, |rng| {
        let (pack, name) = rng.pick(&[(&one, "Clear Oil"), (&two, "Distilled Ire")]);
        let parse = match pack.meta.game {
            Game::Poe1 => parse_map,
            Game::Poe2 => parse_waystone,
        };
        let random = rng.next() as u32;
        let n = rng.pick(&[0, 999, 1000, 1_000_000, random, i32::MAX as u32, u32::MAX]);
        let unsigned = grouped(n);
        let label = rng.pick(&["Armour", "방어도"]);
        let clip =
            format!("{name}\n--------\n{label}: {unsigned} (augmented)\nStack Size: {unsigned}/10");
        let armour = item_info::parse(&clip, pack).unwrap();
        assert_eq!(armour.armour, Some(n), "{clip}");
        assert_eq!(
            anoints::clipboard_stock(&clip, pack),
            Some((0, Some(n))),
            "{clip}"
        );
        let value = n as i32;
        let sign = if value < 0 { "-" } else { "+" };
        let label = rng.pick(&["Item Quantity", "아이템 수량"]);
        let map = format!(
            "{label}: {sign}{}% (augmented)",
            grouped(value.unsigned_abs())
        );
        let report = parse(&item, &map, &settings).unwrap();
        assert_eq!(report.quantity, Some(value), "{map}");
        assert_eq!(number::decimal(n, rng.below(12)), n.to_string());
    });
}

#[test]
fn malformed_thousands_groups_are_not_guessed_or_truncated() {
    let pack = mini_pack(Game::Poe1);
    let item = item_text::parse("아이템 종류: 지도\n아이템 희귀도: 희귀\n지도", &pack).unwrap();
    let settings = MapInfoSettings::default();
    for invalid in [
        ",1",
        "1,",
        "1,2",
        "1,,234",
        "1,23,456",
        "1,2345",
        "1234,567",
        "4,294,967,296",
    ] {
        let clip = format!("Clear Oil\n--------\n방어도: {invalid}\n중첩 개수: {invalid}/10");
        assert_eq!(
            anoints::clipboard_stock(&clip, &pack),
            Some((0, None)),
            "{invalid}"
        );
        assert_eq!(item_info::parse(&clip, &pack), None, "{invalid}");
        let map = format!("Item Quantity: +{invalid}%");
        assert_eq!(
            parse_map(&item, &map, &settings).unwrap().quantity,
            None,
            "{map}"
        );
    }
    for invalid in ["1.2,345", "1,234.56,789"] {
        assert_eq!(
            item_info::parse(&format!("x\n--------\n초당 공격 횟수: {invalid}"), &pack),
            None
        );
    }
    for invalid in ["1.2,345", "1,234.56,789", "12.5", "1,234.5"] {
        let map = format!("아이템 수량: +{invalid}%");
        assert_eq!(
            parse_map(&item, &map, &settings).unwrap().quantity,
            None,
            "{map}"
        );
    }
    let speed = item_info::parse("x\n--------\n초당 공격 횟수: 1,234.5", &pack).unwrap();
    assert_eq!(speed.attacks_per_second, Some(1234.5));
    for value in ["+1,234", "-1,234"] {
        let map = format!("아이템 수량: {value}%");
        assert_eq!(
            parse_map(&item, &map, &settings).unwrap().quantity,
            value.replace(',', "").parse().ok()
        );
    }
}

#[test]
fn anoint_json_preserves_oil_order_and_rejects_wrong_game_tiers_or_lengths() {
    check(0x8d02, |rng| {
        let game = rng.pick(&Game::ALL);
        let count = anoints::tiers(game).len() as u8;
        let ring = rng.below(2) == 0;
        let size = if ring { 2 } else { 3 };
        let oils = (0..size)
            .map(|_| 1 + rng.below(count as usize) as u8)
            .collect::<Vec<_>>();
        let mut db = AnointDatabase::default();
        let recipe = AnointRecipe {
            name: (!ring).then(|| rng.poe_text(4)),
            oils: oils.clone(),
            stats: rng.sequence(3, |rng| rng.poe_text(6)),
        };
        if ring {
            db.rings.push(recipe);
        } else {
            db.amulets.push(recipe);
        }
        let json = serde_json::to_string(&db).unwrap();
        assert_eq!(AnointDatabase::parse(game, &json).unwrap(), db);
        let cost = oils
            .iter()
            .map(|&n| 3u64.pow(u32::from(n) - 1))
            .sum::<u64>();
        assert_eq!(anoints::recipe_cost(&oils), cost);
        let mut stock = vec![0; usize::from(count)];
        for &tier in &oils {
            stock[usize::from(tier) - 1] += 1;
        }
        let limit = anoints::max_craftable_tier(game);
        assert!(anoints::can_craft(&oils, &stock, false, limit));
        let broken = if ring { &mut db.rings } else { &mut db.amulets };
        let values = &mut broken[0].oils;
        match rng.below(3) {
            0 => {
                values.pop();
            }
            1 => values.push(1),
            _ => values[rng.below(size)] = rng.pick(&[0, count + 1, u8::MAX]),
        }
        assert!(AnointDatabase::parse(game, &serde_json::to_string(&db).unwrap()).is_err());
    });
}

fn hundredths(value: i32) -> String {
    let sign = if value < 0 { "-" } else { "+" };
    let magnitude = value.unsigned_abs();
    format!("{sign}{}.{:02}", grouped(magnitude / 100), magnitude % 100)
}

#[test]
fn plain_and_detailed_mods_agree_on_signed_grouped_decimal_ranges() {
    check(0x8d03, |rng| {
        let start = rng.below(2_000_001) as i32 - 1_000_000;
        let span = 1 + rng.below(50_000);
        let offset = rng.below(span + 1);
        let low = hundredths(start);
        let high = hundredths(start + span as i32);
        let value = hundredths(start + offset as i32);
        let separator = rng.pick(&["-", "~", "–"]);
        let line = format!("저항 {value}({low}{separator}{high})%");
        let clip = format!("{{ Unique Modifier }}\r\n{line}\r\n--------");
        let detail = item_info::mods(&clip, true);
        let plain = item_info::mods(&clip, false);
        let percent = (offset * 200 + span) / (2 * span);
        let shown = format!("저항 {value}%");
        assert_eq!(
            detail[0].lines,
            [
                shown.clone(),
                format!("{value} ({low}~{high}), 범위 내 위치 {percent}%")
            ]
        );
        assert_eq!(plain[0].lines, [shown], "{line}");
    });
}

#[test]
fn only_complete_numeric_rolls_are_removed_from_plain_mods() {
    for (line, expected) in [
        ("갑옷 1,050(1,000-1,100)", "갑옷 1,050"),
        ("Adds 6(3–7)-11(10~14)", "Adds 6-11"),
        ("3(2-)", "3(2-)"),
        ("5(3(1-5)-9)", "5(3(1-5)-9)"),
        ("1,50(0-100)", "1,50(0-100)"),
        ("3(3-3)", "3"),
    ] {
        let clip = format!("{{ Prefix Modifier }}\n{line}");
        let plain = item_info::mods(&clip, false);
        assert_eq!(plain[0].lines, [expected], "{line}");
    }
}
