use super::harness::check;
use super::mini_pack;
use exile_core::datapack::{BaseEntry, DataPack, GemKind, NameEntry};
use exile_core::game::Game;
use exile_core::item_text::{self, GemItem, NotParsed, Rarity};
use exile_core::map_info::{self, MapInfoSettings, MapModOverrides, ModDanger};
use exile_core::map_regex::{MapRegexOptions, generate_avoid_regex};
use exile_core::search_strings::MAX_STRING_CHARS;
use exile_core::{anoints, essence, item_info};

#[test]
fn item_headers_survive_banners_line_endings_and_requirement_layouts() {
    let one = mini_pack(Game::Poe1);
    let two = mini_pack(Game::Poe2);
    check(0x3a01, |rng| {
        let pack = rng.pick(&[&one, &two]);
        let level = rng.next() as u32;
        let required = rng.below(100);
        let sockets = 1 + rng.below(6);
        let colors = ["R", "G", "B", "W", "A", "S"][..sockets].join("-");
        let name = format!("{}{}😀", rng.hangul(), rng.hangul());
        let header = "아이템 종류: 갑옷\n아이템 희귀도: 희귀";
        let requirements = rng.pick(&[
            "요구사항:\n레벨: ",
            "요구 사항: 레벨 ",
            "Requirements: Level ",
        ]);
        let body = format!(
            "{name}\n합성 갑옷\n--------\n{requirements}{required}\n--------\n홈: {colors}\n--------\n아이템 레벨: {level}"
        );
        let item = item_text::parse(&format!("{header}\n{body}"), pack).unwrap();
        assert_eq!(item.rarity, Some(Rarity::Rare));
        assert_eq!(item.name, name);
        assert_eq!(item.base.as_deref(), Some("합성 갑옷"));
        assert_eq!(item.item_level, Some(level));
        assert_eq!(item.required_level, Some(required as u32));
        assert_eq!(item.sockets as usize, sockets);
        let banner = rng.pick(&[
            "아이템 착용 불가. 아이템 효과 미적용",
            "You cannot use this item. Its stats will be ignored",
        ]);
        let unusable = format!("{header}\n{banner}\n--------\n{body}\n").replace('\n', "\r\n");
        assert_eq!(item_text::parse(&unusable, pack), Ok(item));
        let blank = rng.pick(&["", " ", "\t", "\u{3000}"]);
        assert_eq!(
            item_text::parse(&format!("{header}\n{blank}\n--------"), pack),
            Err(NotParsed::Unresolved)
        );
    });
}

fn uncut_pack() -> DataPack {
    let mut pack = mini_pack(Game::Poe2);
    pack.names.item_classes.insert(
        "UncutSkillGemStackable".into(),
        NameEntry {
            en: "Uncut Skill Gems".into(),
            ko: "원석".into(),
        },
    );
    pack
}

#[test]
fn uncut_rank_never_comes_from_the_required_character_level() {
    let pack = uncut_pack();
    check(0x3a02, |rng| {
        let level = 1 + rng.below(100) as u32;
        let heading = rng.pick(&["요구사항", "요구 사항", "Requirements"]);
        let label = rng.pick(&["Level", "레벨"]);
        let clip = format!(
            "아이템 종류: 원석\n아이템 희귀도: 화폐\n스킬 젬 원석\n--------\n{heading}:\n{label}: {level}"
        );
        let item = item_text::parse(&clip, &pack).unwrap();
        assert_eq!(item.required_level, Some(level));
        assert_eq!(
            item.gem,
            Some(GemItem::Uncut {
                kind: GemKind::Skill,
                level: None
            }),
            "{clip}"
        );
    });
}

#[test]
fn bilingual_weapon_properties_agree_on_dps_and_ignore_mods() {
    let one = mini_pack(Game::Poe1);
    let two = mini_pack(Game::Poe2);
    check(0x3a03, |rng| {
        let pack = rng.pick(&[&one, &two]);
        let min = rng.below(10_000);
        let max = min + rng.below(10_000);
        let speed = 1 + rng.below(5);
        let ko = format!(
            "합성\n--------\n물리 피해: {min}-{max}\n초당 공격 횟수: {speed}.50\n--------\n방어도: 100"
        );
        let en = format!(
            "Synthetic\r\n--------\r\nPhysical Damage: {min} or {max}\r\nAttacks per Second: {speed}.50 (augmented)\r\n--------\r\nArmour: 100"
        );
        let stats = item_info::parse(&ko, pack).unwrap();
        assert_eq!(item_info::parse(&en, pack), Some(stats.clone()));
        assert_eq!(stats.armour, None);
        assert_eq!(
            stats.total_dps(),
            Some((min + max) as f32 * (2 * speed + 1) as f32 / 4.0)
        );
    });
}

#[test]
fn integral_stats_are_exact_until_u32_overflow() {
    let pack = mini_pack(Game::Poe1);
    check(0x3a04, |rng| {
        let random = rng.next() >> 32;
        let n = rng.pick(&[0, 16_777_217, 4_294_967_295, 4_294_967_296, random]);
        let field = rng.pick(&["Armour", "방어도"]);
        let clip = format!("x\n--------\n{field}: +{n} (augmented)");
        let parsed = item_info::parse(&clip, &pack).and_then(|s| s.armour);
        assert_eq!(parsed, u32::try_from(n).ok(), "{clip}");
    });
}

#[test]
fn map_and_waystone_rolls_use_the_same_signed_values_in_both_languages() {
    let pack = mini_pack(Game::Poe1);
    let settings = MapInfoSettings::default();
    let item = item_text::parse(
        "아이템 종류: 지도\n아이템 희귀도: 희귀\n합성 지도\n--------",
        &pack,
    )
    .unwrap();
    check(0x3a05, |rng| {
        let game = rng.pick(&Game::ALL);
        let tier = 1 + rng.below(17) as u32;
        let qty = rng.next() as i32;
        let rarity = rng.next() as i32;
        let size = rng.next() as i32;
        let mut item = item.clone();
        let parse = match game {
            Game::Poe1 => map_info::parse_map,
            Game::Poe2 => map_info::parse_waystone,
        };
        let ko = format!(
            "아이템 종류: 지도\n--------\n아이템 수량: {qty:+}%\n아이템 희귀도: {rarity:+}%\n무리 규모: {size:+}%\n--------\n타락"
        );
        let en = format!(
            "Item Class: Maps\r\n--------\r\nItem Quantity: {qty:+}%\r\nItem Rarity: {rarity:+}%\r\nPack Size: {size:+}%\r\n--------\r\nCorrupted"
        );
        item.base = Some(format!("경로석 ({tier}등급)"));
        let report = parse(&item, &ko, &settings).unwrap();
        assert_eq!(report.tier, Some(tier));
        assert_eq!(
            (report.quantity, report.rarity, report.pack_size),
            (Some(qty), Some(rarity), Some(size))
        );
        assert!(report.corrupted);
        assert_eq!(report.waystone.is_some(), game == Game::Poe2);
        item.base = Some(format!("Waystone (Tier {tier})"));
        assert_eq!(parse(&item, &en, &settings).unwrap(), report);
        item.base = Some(format!("Waystone (Tier -{tier})"));
        assert_eq!(parse(&item, &en, &settings).unwrap().tier, None);
    });
}

#[test]
fn map_regex_wrappers_fit_and_account_for_each_selected_rule() {
    check(0x3a06, |rng| {
        let game = rng.pick(&Game::ALL);
        let rules = map_info::rules(game);
        let rule = &rules[rng.below(rules.len())];
        let mut overrides = MapModOverrides::new();
        overrides.insert(rule.id.into(), ModDanger::Critical);
        let max_chars = rng.below(270);
        let options = MapRegexOptions {
            max_chars,
            ..Default::default()
        };
        let out = generate_avoid_regex(game, &overrides, options);
        let mut ids = out.included_ids;
        ids.extend(out.skipped_ids);
        ids.sort_unstable();
        let mut expected: Vec<_> = rules
            .iter()
            .filter(|r| r.default_danger == ModDanger::Critical || r.id == rule.id)
            .map(|r| r.id)
            .collect();
        expected.sort_unstable();
        assert_eq!(ids, expected);
        for pattern in out.patterns {
            assert!(pattern.chars().count() <= max_chars.min(MAX_STRING_CHARS));
            let body = pattern
                .strip_prefix("!\"")
                .unwrap()
                .strip_suffix('"')
                .unwrap();
            assert!(!body.is_empty() && !body.contains('"'));
        }
    });
}

#[test]
fn stack_sizes_and_reforging_conserve_oils() {
    let one = mini_pack(Game::Poe1);
    let two = mini_pack(Game::Poe2);
    check(0x3a07, |rng| {
        let pack = rng.pick(&[&one, &two]);
        let game = pack.meta.game;
        let tiers = anoints::tiers(game);
        let i = rng.below(tiers.len());
        let name = match game {
            Game::Poe1 => format!("{} Oil", tiers[i]),
            Game::Poe2 => format!("Distilled {}", tiers[i]),
        };
        let count = 1000 + rng.below(999_000) as u32;
        let label = rng.pick(&["Stack Size", "중첩 개수", "중첩 크기"]);
        let clip = format!(
            "{name}\n--------\n{label}: {},{:03}/10",
            count / 1000,
            count % 1000
        );
        assert_eq!(
            anoints::clipboard_stock(&clip, pack),
            Some((i, Some(count)))
        );
        let stock: Vec<_> = (0..tiers.len()).map(|_| rng.below(9) as u32).collect();
        let recipe = rng.sequence(5, |rng| 1 + rng.below(tiers.len()) as u8);
        let limit = anoints::max_craftable_tier(game);
        let mut carry = 0;
        let mut possible = !recipe.is_empty();
        for (index, &available) in stock.iter().enumerate() {
            let have = available + carry;
            let need = recipe
                .iter()
                .filter(|&&tier| tier as usize == index + 1)
                .count() as u32;
            if have < need {
                possible = false;
                break;
            }
            carry = if index + 1 < limit as usize {
                (have - need) / 3
            } else {
                0
            };
        }
        assert_eq!(anoints::can_craft(&recipe, &stock, true, limit), possible);
        let missing = anoints::missing_oils(&recipe, &stock);
        assert_eq!(
            anoints::can_craft(&recipe, &stock, false, limit),
            !recipe.is_empty() && !missing.contains(&true)
        );
    });
}

#[test]
fn poe2_essence_aliases_resolve_by_game_class_and_english_name() {
    let mut pack = mini_pack(Game::Poe2);
    let aliases = [
        ("하위 육신의 에센스", "Lesser Essence of the Body"),
        ("하위 화염의 에센스", "Lesser Essence of Flames"),
        ("정신의 에센스", "Essence of the Mind"),
    ];
    for (i, (_, english)) in aliases.iter().enumerate() {
        pack.items.bases.insert(
            format!("alias-{i}"),
            BaseEntry {
                en: english.to_ascii_uppercase(),
                ko: format!("시험 에센스 {i}"),
                class: "Currency".into(),
                armour: false,
                evasion: false,
                energy_shield: false,
            },
        );
    }
    let item = item_text::parse("아이템 종류: 지도\n아이템 희귀도: 화폐\n합성", &pack).unwrap();
    check(0x3a08, |rng| {
        let i = rng.below(aliases.len());
        let ws = rng.pick(&["", " ", "\t", "\u{3000}"]);
        let mut item = item.clone();
        item.name = aliases[i].0.to_owned();
        assert!(essence::notes(&item, &pack).is_empty());
        item.class = "Currency".into();
        let expected = essence::notes(&item, &pack);
        assert!(!expected.is_empty());
        item.name = format!("{ws}시험 에센스 {i}{ws}");
        assert_eq!(essence::notes(&item, &pack), expected);
    });
}

#[test]
fn essence_table_next_column_matches_the_next_tier() {
    let tiers = [
        "Whispering",
        "Muttering",
        "Weeping",
        "Wailing",
        "Screaming",
        "Shrieking",
        "Deafening",
    ];
    for family in ["Anger", "Hatred", "Greed", "Woe"] {
        let mut previous = None;
        for (index, tier) in tiers.iter().enumerate() {
            let name = format!("{tier} Essence of {family}");
            let table = essence::poe1_table_for(&name).unwrap();
            assert_eq!(table.tier as usize, index + 1);
            assert_eq!(
                Some(&table),
                essence::poe1_table_for(&format!("  {} ", name.to_ascii_uppercase())).as_ref()
            );
            let effects = |next: bool| {
                table
                    .rows
                    .iter()
                    .filter_map(|r| {
                        let effect = if next { &r.next } else { &r.current };
                        effect.as_ref().map(|e| (r.label.clone(), e.clone()))
                    })
                    .collect::<std::collections::BTreeMap<_, _>>()
            };
            if let Some(prior) = previous {
                assert_eq!(prior, effects(false), "{name}");
            }
            previous = Some(effects(true));
        }
        assert!(previous.unwrap().is_empty());
    }
}

#[test]
fn malformed_numbers_cannot_produce_infinite_stats_or_dps() {
    let pack = mini_pack(Game::Poe1);
    let huge = "9".repeat(40);
    let clip = format!("x\n--------\nAttacks per Second: {huge}\nPhysical Damage: 1-2");
    let stats = item_info::parse(&clip, &pack).unwrap();
    assert_eq!(stats.attacks_per_second, None);
    assert_eq!(stats.total_dps(), None);
    for invalid in ["++1", "4294967296", &huge] {
        let clip = format!("x\n--------\nArmour: {invalid}");
        assert!(item_info::parse(&clip, &pack).is_none(), "{invalid}");
    }
}

#[test]
fn integer_stats_keep_all_digits_in_the_display() {
    let pack = mini_pack(Game::Poe1);
    let stats = item_info::parse("x\n--------\n방어도: 16,777,217", &pack).unwrap();
    assert_eq!(item_info::lines(&stats, None)[0].value, "16777217");
}

#[test]
fn dps_only_rejects_overflow_in_the_final_result() {
    let pack = mini_pack(Game::Poe1);
    let speed = format!("1{}", "0".repeat(37));
    for (damage, expected) in [("1-1", Some(1e37)), ("100-100", None)] {
        let clip = format!("x\n--------\nPhysical Damage: {damage}\nAttacks per Second: {speed}");
        let stats = item_info::parse(&clip, &pack).unwrap();
        assert_eq!(stats.total_dps(), expected);
    }
}

#[test]
fn empty_names_and_malformed_tier_labels_do_not_create_item_data() {
    let pack = mini_pack(Game::Poe1);
    let header = "아이템 종류: 지도\n아이템 희귀도: 희귀\n";
    assert_eq!(
        item_text::parse(&format!("{header}\n--------"), &pack),
        Err(NotParsed::Unresolved)
    );
    let mut item = item_text::parse(&format!("{header}지도"), &pack).unwrap();
    for base in [
        "지도 (-1등급)",
        "지도 (1등급",
        "Map (Tier -1)",
        "Map (Tier 1z)",
        "Map (Level 1)",
    ] {
        item.base = Some(base.into());
        let report = map_info::parse_map(&item, "", &MapInfoSettings::default()).unwrap();
        assert_eq!(report.tier, None, "{base}");
    }
}

#[test]
fn an_uncut_gem_does_not_inherit_the_requirements_level() {
    let mut pack = uncut_pack();
    pack.names.client_strings.insert(
        "ItemPopupRequirements".into(),
        NameEntry {
            en: "Requires: {0}".into(),
            ko: "필요 조건: {0}".into(),
        },
    );
    for heading in ["요구사항", "필요 조건", "Requires"] {
        let clip =
            format!("아이템 종류: 원석\n아이템 희귀도: 화폐\n원석\n--------\n{heading}:\n레벨: 1");
        let item = item_text::parse(&clip, &pack).unwrap();
        assert_eq!(item.required_level, Some(1));
        assert_eq!(
            item.gem,
            Some(GemItem::Uncut {
                kind: GemKind::Skill,
                level: None
            })
        );
    }
}
