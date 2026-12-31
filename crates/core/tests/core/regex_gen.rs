use std::collections::BTreeSet;
use std::path::PathBuf;

use exile_core::{
    acquire,
    datapack::{DataPack, GemColor, GemEntry, GemKind, NameEntry},
    game::Game,
    gem_cut,
    ids::GemId,
    item_text::{self, GemItem},
    pob::{self, Pob, PobGem, SkillGroup, SkillSet},
    regex::{RegexError, vendor_regex},
    state::{GemChoice, SlotState},
};
use regex::{Regex, RegexBuilder};

fn pack() -> DataPack {
    DataPack::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini"),
        Game::Poe1,
    )
    .unwrap()
}

#[test]
fn poe2_does_not_generate_vendor_regexes() {
    let mut pack = pack();
    let gem = pack.gems.keys().next().unwrap().clone();
    pack.meta.game = Game::Poe2;
    assert_eq!(
        vendor_regex(&[gem], &pack),
        Err(RegexError::UnsupportedGame)
    );
}

fn first_set(pack: &DataPack) -> (SlotState, Pob) {
    let pob = pob::parse(include_str!("../fixtures/pob/fixed_build.xml"), pack).unwrap();
    let slot = SlotState {
        skill_set_selection: vec![true, false, false, false, false, false, false, false, false],
        ..SlotState::default()
    };
    (slot, pob)
}

fn matchers(patterns: &[String]) -> Vec<Regex> {
    patterns
        .iter()
        .map(|pattern| {
            RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .unwrap()
        })
        .collect()
}

fn matches(patterns: &[Regex], name: &str) -> bool {
    patterns.iter().any(|pattern| pattern.is_match(name))
}

fn add(pack: &mut DataPack, id: &str, en: &str, ko: &str, support: bool) -> GemId {
    let id = GemId::from(id);
    pack.names.gems.insert(
        id.clone(),
        NameEntry {
            en: en.into(),
            ko: ko.into(),
        },
    );
    pack.gems.insert(
        id.clone(),
        GemEntry {
            support,
            vaal: false,
            required_level: 1,
            color: GemColor::White,
            kind: None,
        },
    );
    id
}

#[test]
fn fixed_first_act_vendor_names_all_match() {
    let pack = pack();
    let (slot, pob) = first_set(&pack);
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.gems.len(), 11);
    let targets = build.vendor_targets(1);
    let names: BTreeSet<_> = targets
        .iter()
        .map(|id| pack.names.gems[id].en.as_str())
        .collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "Added Cold Damage Support",
            "Faster Attacks Support",
            "Holy Flame Totem",
            "Precision",
            "Shield Charge",
        ])
    );
    let patterns = matchers(&vendor_regex(&targets, &pack).unwrap());
    for name in names {
        assert!(matches(&patterns, name), "missing {name}");
        assert!(
            matches(&patterns, &name.to_uppercase()),
            "case mismatch {name}"
        );
    }
}

#[test]
fn vendor_regex_matches_carry_only_where_it_is_sold() {
    use exile_core::datapack::{Classes, VendorReward};

    let mut pack = pack();
    let (slot, pob) = first_set(&pack);
    let rewards = &mut pack.vendor.as_mut().unwrap().rewards;
    rewards.retain(|row| row.act != 3);
    rewards.push(VendorReward {
        gem: "Metadata/Items/Gems/SkillGemPrecision".into(),
        quest: "a3q1".into(),
        npc: "Metadata/NPC/Act3/Clarissa".into(),
        act: 3,
        classes: Classes::All,
    });

    let targets = acquire::plan(&slot, &pob, &pack).vendor_targets(3);
    let patterns = matchers(&vendor_regex(&targets, &pack).unwrap());
    assert!(matches(&patterns, "Precision"));
    assert!(!matches(&patterns, "Shield Charge"));
}

#[test]
fn other_datapack_gem_names_never_match() {
    let pack = pack();
    let (slot, pob) = first_set(&pack);
    let targets = acquire::plan(&slot, &pob, &pack).vendor_targets(1);
    let target_names: BTreeSet<_> = targets.iter().map(|id| &pack.names.gems[id].en).collect();
    let patterns = matchers(&vendor_regex(&targets, &pack).unwrap());
    let mut checked = 0;
    for name in pack.names.gems.values().map(|entry| &entry.en) {
        if !target_names.contains(name) {
            assert!(!matches(&patterns, name), "false positive {name}");
            checked += 1;
        }
    }
    assert!(checked > 90);
}

#[test]
fn vendor_targets_exclude_skip_acquired_and_disabled_gems() {
    let pack = pack();
    let (mut slot, mut pob) = first_set(&pack);
    let skip = GemId::from("Metadata/Items/Gems/SkillGemPrecision");
    let acquired = GemId::from("Metadata/Items/Gems/SkillGemShieldCharge");
    let disabled = GemId::from("Metadata/Items/Gems/SupportGemFasterAttack");
    slot.gem_choices.insert(skip.clone(), GemChoice::Skip);
    slot.acquired.push(acquired.clone());
    for gem in pob.skill_sets[0]
        .groups
        .iter_mut()
        .flat_map(|group| &mut group.gems)
    {
        if gem.gem.as_ref() == Some(&disabled) {
            gem.enabled = false;
        }
    }
    let targets = acquire::plan(&slot, &pob, &pack).vendor_targets(1);
    assert_eq!(targets.len(), 2);
    let patterns = matchers(&vendor_regex(&targets, &pack).unwrap());
    for id in [skip, acquired, disabled] {
        assert!(!targets.contains(&id));
        assert!(!matches(&patterns, &pack.names.gems[&id].en));
    }
    for id in targets {
        assert!(matches(&patterns, &pack.names.gems[&id].en));
    }
}

#[test]
fn support_suffix_is_case_insensitive() {
    let mut pack = pack();
    for suffix in [" Support", " support", " SUPPORT", " sUpPoRt"] {
        let id = add(
            &mut pack,
            "mixed",
            &format!("Cold Damage{suffix}"),
            "냉기",
            true,
        );
        assert_eq!(vendor_regex(&[id], &pack).unwrap(), ["^(Cold.Damage.*t)$"]);
    }
    let id = add(
        &mut pack,
        "middle",
        "Support Beam Support Extra",
        "합성",
        true,
    );
    assert_eq!(
        vendor_regex(&[id], &pack).unwrap(),
        ["^(Support.Beam.Support.Extra)$"]
    );
}

#[test]
fn trap_support_does_not_match_trap_and_mine_damage_support() {
    let mut pack = pack();
    let trap = add(&mut pack, "trap", "Trap Support", "덫 보조", true);
    let patterns = vendor_regex(&[trap], &pack).unwrap();
    assert_eq!(patterns, ["^(Trap.Support)$"]);
    let compiled = matchers(&patterns);
    assert!(matches(&compiled, "Trap Support"));
    assert!(!matches(&compiled, "Trap and Mine Damage Support"));
}

#[test]
fn special_characters_are_escaped_before_replacement() {
    let mut pack = pack();
    let name = "A+B (C).[D]? {E}^$|\\ Support";
    let id = add(&mut pack, "special", name, "합성", true);
    let patterns = vendor_regex(&[id], &pack).unwrap();
    assert_eq!(patterns, [r"^(A\+B.\(C\)\.\[D\]\?.\{E\}\^\$\|\\.*t)$"]);
    let compiled = matchers(&patterns);
    assert!(matches(&compiled, name));
    assert!(!matches(&compiled, "AAB CxD E Support"));
}

#[test]
fn patterns_split_before_246_and_stay_under_250() {
    let mut pack = pack();
    let a = add(&mut pack, "a", &"a".repeat(122), "가", false);
    let b = add(&mut pack, "b", &"b".repeat(123), "나", false);
    let c = add(&mut pack, "c", "c", "다", false);
    let patterns = vendor_regex(&[c, b, a], &pack).unwrap();
    assert_eq!(patterns.len(), 2);
    assert_eq!(
        patterns[0],
        format!("^({}|{})$", "a".repeat(122), "b".repeat(123))
    );
    assert_eq!(patterns[0].chars().count(), 250);
    assert_eq!(patterns[1], "^(c)$");
    let compiled = matchers(&patterns);
    for name in ["a".repeat(122), "b".repeat(123), "c".into()] {
        assert!(matches(&compiled, &name));
    }
    assert!(
        patterns
            .iter()
            .all(|pattern| pattern.chars().count() <= 250)
    );
}

#[test]
fn korean_limits_count_characters_not_utf8_bytes() {
    let mut pack = pack();
    let a = add(&mut pack, "a", "Alpha", &"가".repeat(122), false);
    let b = add(&mut pack, "b", "Beta", &"나".repeat(123), false);
    let c = add(&mut pack, "c", "Gamma", &"다".repeat(246), false);
    pack.regex_ko.extend([a.clone(), b.clone(), c.clone()]);
    let patterns = vendor_regex(&[c, b, a], &pack).unwrap();
    assert_eq!(patterns.len(), 2);
    assert!(
        patterns
            .iter()
            .all(|pattern| pattern.chars().count() == 250)
    );
    let compiled = matchers(&patterns);
    for name in ["가".repeat(122), "나".repeat(123), "다".repeat(246)] {
        assert!(matches(&compiled, &name));
    }
}

#[test]
fn single_name_too_long_errors() {
    let mut pack = pack();
    let id = add(&mut pack, "long", &"x".repeat(247), "합성", false);
    assert_eq!(
        vendor_regex(std::slice::from_ref(&id), &pack),
        Err(RegexError::NameTooLong(id.clone()))
    );
    add(&mut pack, "long", &"+".repeat(124), "합성", false);
    assert_eq!(
        vendor_regex(std::slice::from_ref(&id), &pack),
        Err(RegexError::NameTooLong(id.clone()))
    );
    add(&mut pack, "long", "Short", &"가".repeat(247), false);
    pack.regex_ko.insert(id.clone());
    assert_eq!(
        vendor_regex(std::slice::from_ref(&id), &pack),
        Err(RegexError::NameTooLong(id))
    );
}

#[test]
fn active_before_support_and_casefolded_name_order() {
    let mut pack = pack();
    let z = add(&mut pack, "z", "zeta", "제타", false);
    let b = add(&mut pack, "b", "Beta", "베타", false);
    let tie_z = add(&mut pack, "tie-z", "alpha", "알파", false);
    let tie_a = add(&mut pack, "tie-a", "ALPHA", "알파", false);
    let support_z = add(&mut pack, "support-z", "zeta Support", "제타 보조", true);
    let support_a = add(&mut pack, "support-a", "Alpha Support", "알파 보조", true);
    assert_eq!(
        vendor_regex(&[support_z, z, tie_z, support_a, b, tie_a], &pack).unwrap(),
        ["^(ALPHA|alpha|Beta|zeta|Alpha.*t|zeta.*t)$"]
    );
}

#[test]
fn same_id_and_same_english_name_are_deduplicated() {
    let mut pack = pack();
    let b = add(&mut pack, "same-b", "Same Name", "두 번째", false);
    let a = add(&mut pack, "same-a", "Same Name", "첫 번째", false);
    pack.regex_ko.extend([a.clone(), b.clone()]);
    assert_eq!(
        vendor_regex(&[b.clone(), a.clone(), b, a], &pack).unwrap(),
        ["^(첫 번째)$"]
    );
    let ids = [
        GemId::from("Metadata/Items/Gems/SkillGemPhaseRun"),
        GemId::from("Metadata/Items/Gems/SkillGemNewPhaseRun"),
    ];
    assert_eq!(vendor_regex(&ids, &pack).unwrap(), ["^(Phase.Run)$"]);
}

#[test]
fn korean_override_preserves_spaces_without_support_abbreviation() {
    let mut pack = pack();
    let name = "한글 (젬)+ Support";
    let id = add(&mut pack, "ko", "English Support", name, true);
    pack.regex_ko.insert(id.clone());
    let patterns = vendor_regex(&[id], &pack).unwrap();
    assert_eq!(patterns, [r"^(한글 \(젬\)\+ Support)$"]);
    let compiled = matchers(&patterns);
    assert!(matches(&compiled, name));
    assert!(!matches(&compiled, "한글X(젬)+ Support"));
    assert!(!matches(&compiled, "English Support"));
}

#[test]
fn empty_input_returns_no_patterns_and_unknown_ids_error() {
    let mut pack = pack();
    assert!(vendor_regex(&[], &pack).unwrap().is_empty());
    let missing = GemId::from("missing");
    assert_eq!(
        vendor_regex(std::slice::from_ref(&missing), &pack),
        Err(RegexError::MissingGem(missing))
    );
    let id = add(&mut pack, "incomplete", "Incomplete", "불완전", false);
    pack.gems.remove(&id);
    assert_eq!(
        vendor_regex(std::slice::from_ref(&id), &pack),
        Err(RegexError::MissingGem(id))
    );
}

fn cut_group(label: &str, gems: &[&GemId]) -> SkillGroup {
    SkillGroup {
        enabled: true,
        label: label.into(),
        slot: None,
        gems: gems
            .iter()
            .map(|&id| PobGem {
                level: None,
                name_spec: id.to_string(),
                xml_gem_id: None,
                gem: Some(id.clone()),
                enabled: true,
            })
            .collect(),
    }
}

#[test]
fn gem_cut_filters_groups_and_only_searches_matching_korean_gems() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    let skill = add(&mut pack, "skill", "Sample Skill", "기술 (견본)", false);
    let second_skill = add(
        &mut pack,
        "second-skill",
        "Second Skill",
        "추가 기술",
        false,
    );
    let spirit = add(&mut pack, "spirit", "Sample Spirit", "정신력 젬", false);
    let support = add(&mut pack, "support", "Sample Support", "강화 보조", true);
    let disabled = add(
        &mut pack,
        "disabled",
        "Disabled Support",
        "비활성 보조",
        true,
    );
    pack.gems.get_mut(&skill).unwrap().kind = Some(GemKind::Skill);
    pack.gems.get_mut(&second_skill).unwrap().kind = Some(GemKind::Skill);
    pack.gems.get_mut(&spirit).unwrap().kind = Some(GemKind::Spirit);
    pack.gems.get_mut(&support).unwrap().color = GemColor::Dex;
    let mut set = SkillSet {
        id: 7,
        title: "견본".into(),
        groups: vec![
            cut_group("스킬", &[&skill, &support, &disabled]),
            cut_group("정신력", &[&spirit, &support, &skill]),
            cut_group("단일 보조", &[&support]),
            cut_group("비활성", &[&skill]),
            cut_group("역순", &[&skill, &spirit]),
            cut_group("보조가 먼저", &[&support, &second_skill]),
        ],
    };
    set.groups[0].gems[2].enabled = false;
    set.groups[3].enabled = false;
    let skill_set = gem_cut::for_set(&set, GemKind::Skill, &pack, &[], None, false).unwrap();
    assert_eq!(
        skill_set.groups.iter().map(|g| g.label).collect::<Vec<_>>(),
        ["스킬", "정신력", "역순", "보조가 먼저"]
    );
    assert_eq!(skill_set.all_patterns, [r"^(기술.\(견본\)|추가.기술)$"]);
    for group in &skill_set.groups[..3] {
        assert_eq!(group.patterns, [r"^(기술.\(견본\))$"]);
    }
    assert_eq!(skill_set.groups[3].patterns, ["^(추가.기술)$"]);
    assert_eq!(skill_set.groups[0].gems[1].name, "강화 보조");
    assert_eq!(skill_set.groups[0].gems[1].color, GemColor::Dex);

    let spirit_set = gem_cut::for_set(&set, GemKind::Spirit, &pack, &[], None, false).unwrap();
    assert_eq!(
        spirit_set
            .groups
            .iter()
            .map(|g| g.label)
            .collect::<Vec<_>>(),
        ["정신력", "역순"]
    );
    assert_eq!(spirit_set.all_patterns, ["^(정신력.젬)$"]);
    assert_eq!(spirit_set.groups[0].patterns, spirit_set.all_patterns);

    let support_set = gem_cut::for_set(&set, GemKind::Support, &pack, &[], None, false).unwrap();
    assert_eq!(
        support_set
            .groups
            .iter()
            .map(|g| g.label)
            .collect::<Vec<_>>(),
        ["스킬", "정신력", "단일 보조", "보조가 먼저"]
    );
    assert_eq!(support_set.all_patterns, ["^(강화.보조)$"]);
    for group in support_set.groups {
        assert_eq!(group.patterns, support_set.all_patterns);
    }
}

#[test]
fn gem_cut_labels_support_search_by_the_parent_even_when_filtered_out() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    let skill = add(&mut pack, "skill", "Sample Skill", "예시 스킬", false);
    let spirit = add(&mut pack, "spirit", "Sample Spirit", "예시 정신력", false);
    let support = add(&mut pack, "support", "Sample Support", "강화 보조", true);
    pack.gems.get_mut(&spirit).unwrap().kind = Some(GemKind::Spirit);
    let mut first = cut_group("", &[&spirit, &support, &skill]);
    first.gems[0].enabled = false;
    let set = SkillSet {
        id: 1,
        title: Default::default(),
        groups: vec![first, cut_group("  ", &[&spirit, &support])],
    };
    let acquired = [skill, spirit];
    for filtered in [false, true] {
        let cut =
            gem_cut::for_set(&set, GemKind::Support, &pack, &acquired, Some(1), filtered).unwrap();
        assert_eq!(
            cut.groups
                .iter()
                .map(|group| group.label)
                .collect::<Vec<_>>(),
            ["예시 스킬", "예시 정신력"]
        );
        assert_eq!(cut.all_patterns, ["^(강화.보조)$"]);
        for group in cut.groups {
            assert_eq!(group.patterns, cut.all_patterns);
            if filtered {
                assert_eq!(group.gems.len(), 1);
                assert_eq!(group.gems[0].id, Some(&support));
            }
        }
    }
}

#[test]
fn gem_cut_labels_keep_custom_titles_and_do_not_call_a_support_the_parent() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    let skill = add(&mut pack, "skill", "Sample Skill", "", false);
    let support = add(&mut pack, "support", "Sample Support", "강화 보조", true);
    let mut unnamed = cut_group("", &[&skill, &support]);
    unnamed.gems[0].name_spec = "Sample Skill".into();
    let set = SkillSet {
        id: 1,
        title: Default::default(),
        groups: vec![
            unnamed,
            cut_group(" 보스용 ", &[&skill, &support]),
            cut_group("", &[&support]),
        ],
    };
    let cut = gem_cut::for_set(&set, GemKind::Support, &pack, &[], None, true).unwrap();
    assert_eq!(
        cut.groups
            .iter()
            .map(|group| group.label)
            .collect::<Vec<_>>(),
        ["Sample Skill", " 보스용 ", "보조 젬"]
    );
}

#[test]
fn gem_cut_labels_skip_blank_parent_names_before_using_the_fallback() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    let blank = add(&mut pack, "blank", "Sample Skill", "", false);
    let spirit = add(&mut pack, "spirit", "Sample Spirit", "예시 정신력", false);
    pack.gems.get_mut(&spirit).unwrap().kind = Some(GemKind::Spirit);
    let support = add(&mut pack, "support", "Sample Support", "강화 보조", true);
    let mut later = cut_group("", &[&blank, &spirit, &support]);
    later.gems[0].name_spec = " \u{3000}".into();
    let mut unnamed = cut_group("", &[&blank, &support]);
    unnamed.gems[0].name_spec.clear();
    let space = add(&mut pack, "space", "Sample Skill", "\t", false);
    let mut fallback = cut_group("", &[&space, &support]);
    fallback.gems[0].name_spec = "Sample Skill".into();
    let set = SkillSet {
        id: 1,
        title: Default::default(),
        groups: vec![later, unnamed, fallback],
    };
    let cut = gem_cut::for_set(&set, GemKind::Support, &pack, &[], None, true).unwrap();
    assert_eq!(
        cut.groups
            .iter()
            .map(|group| group.label)
            .collect::<Vec<_>>(),
        ["예시 정신력", "보조 젬", "Sample Skill"]
    );
}

#[test]
fn gem_cut_keeps_matching_groups_without_a_korean_search_name() {
    let mut pack = pack();
    let gem = add(&mut pack, "sample-gem", "Sample Gem", "", false);
    pack.gems.get_mut(&gem).unwrap().kind = Some(GemKind::Skill);
    let set = SkillSet {
        id: 1,
        title: "견본".into(),
        groups: vec![cut_group("번역 없음", &[&gem, &gem])],
    };
    for only_eligible in [false, true] {
        let cut = gem_cut::for_set(&set, GemKind::Skill, &pack, &[], None, only_eligible).unwrap();
        assert_eq!(cut.groups[0].gems.len(), 2);
        assert_eq!(cut.groups[0].gems[0].name, "sample-gem");
        assert!(cut.groups[0].patterns.is_empty());
        assert!(cut.all_patterns.is_empty());
    }
}

#[test]
fn gem_cut_preserves_every_name_when_the_search_spans_pages() {
    let mut pack = pack();
    let first_name = format!("{} A", "가".repeat(124));
    let second_name = format!("{} B", "나".repeat(124));
    let first = add(&mut pack, "first", "First", &first_name, false);
    let second = add(&mut pack, "second", "Second", &second_name, false);
    let set = SkillSet {
        id: 1,
        title: "견본".into(),
        groups: vec![cut_group("긴 검색", &[&first, &second])],
    };
    let cut = gem_cut::for_set(&set, GemKind::Skill, &pack, &[], None, false).unwrap();
    assert_eq!(cut.groups[0].patterns, cut.all_patterns);
    assert!(cut.all_patterns.iter().all(|s| s.chars().count() <= 250));
    let patterns = matchers(&cut.all_patterns);
    assert!(matches(&patterns, &first_name));
    assert!(matches(&patterns, &second_name));
    assert!(!matches(&patterns, &format!("앞{first_name}")));
}

#[test]
fn gem_cut_eligible_patterns_exclude_acquired_and_over_level_gems() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    pack.names.item_classes.insert(
        "UncutSkillGemStackable".into(),
        NameEntry {
            en: "Uncut Skill Gems".into(),
            ko: "미가공 스킬 젬".into(),
        },
    );
    let clip = "아이템 종류: 미가공 스킬 젬\n아이템 희귀도: 화폐\n미가공 스킬 젬 (3레벨)\n--------";
    let Some(GemItem::Uncut { kind, level }) = item_text::parse(clip, &pack).unwrap().gem else {
        panic!("미가공 스킬 젬을 인식하지 못했습니다");
    };
    let checked = add(&mut pack, "checked", "Checked", "확인한 젬", false);
    let eligible = add(&mut pack, "eligible", "Eligible", "가능한 젬", false);
    let locked = add(&mut pack, "locked", "Locked", "높은 레벨 젬", false);
    let comet = add(&mut pack, "comet", "Comet", "혜성", false);
    pack.gems.get_mut(&checked).unwrap().required_level = 1;
    pack.gems.get_mut(&eligible).unwrap().required_level = 6;
    pack.gems.get_mut(&locked).unwrap().required_level = 10;
    pack.gems.get_mut(&comet).unwrap().required_level = 42;
    let set = SkillSet {
        id: 1,
        title: "합성 세트".into(),
        groups: vec![cut_group(
            "합성 그룹",
            &[&checked, &eligible, &locked, &comet],
        )],
    };
    let acquired = [checked];
    let all = gem_cut::for_set(&set, kind, &pack, &acquired, level, false).unwrap();
    assert!(all.groups[0].gems[0].acquired);
    assert!(!all.groups[0].gems[2].cuttable);
    let filtered = gem_cut::for_set(&set, kind, &pack, &acquired, level, true).unwrap();
    assert_eq!(filtered.all_patterns, ["^(가능한.젬)$"]);
    assert_eq!(filtered.groups[0].patterns, filtered.all_patterns);
    assert_eq!(filtered.groups[0].gems.len(), 1);
    assert_eq!(filtered.groups[0].gems[0].id, Some(&eligible));
    let out_of_range = gem_cut::for_set(&set, GemKind::Skill, &pack, &[], Some(21), true).unwrap();
    assert!(out_of_range.all_patterns.is_empty());
    assert!(out_of_range.groups.is_empty());
    assert!(out_of_range.has_candidates_of_kind);

    let other_kind = gem_cut::for_set(&set, GemKind::Support, &pack, &[], Some(1), true).unwrap();
    assert!(other_kind.groups.is_empty());
    assert!(!other_kind.has_candidates_of_kind);
}

#[test]
fn gem_cut_keeps_heading_and_candidate_state_when_filtering_poe2_supports() {
    let mut pack = pack();
    pack.meta.game = Game::Poe2;
    let parent = add(&mut pack, "parent", "Parent", "정신력 부모", false);
    let found = add(&mut pack, "found", "Found", "획득 보조", true);
    let other = add(&mut pack, "other", "Other", "남은 보조", true);
    let disabled = add(&mut pack, "off", "Off", "꺼진 보조", true);
    let unknown = GemId::from("unknown");
    pack.gems.get_mut(&parent).unwrap().kind = Some(GemKind::Spirit);
    pack.gems.get_mut(&found).unwrap().color = GemColor::Dex;
    pack.gems.get_mut(&other).unwrap().required_level = 16;
    let mut group = cut_group("", &[&parent, &found, &other, &disabled, &unknown]);
    group.gems[3].enabled = false;
    let set = SkillSet {
        id: 1,
        title: "합성 세트".into(),
        groups: vec![group],
    };
    let acquired = [found];
    let all = gem_cut::for_set(&set, GemKind::Support, &pack, &acquired, Some(2), false).unwrap();
    assert_eq!(all.groups[0].label, "정신력 부모");
    assert_eq!(all.groups[0].gems.len(), 4);
    assert_eq!(all.groups[0].gems[1].color, GemColor::Dex);
    assert!(all.groups[0].gems[1].acquired);
    assert!(!all.groups[0].gems[3].cuttable);
    assert!(all.has_candidates_of_kind);

    let filtered =
        gem_cut::for_set(&set, GemKind::Support, &pack, &acquired, Some(2), true).unwrap();
    assert_eq!(filtered.groups[0].label, "정신력 부모");
    assert_eq!(filtered.groups[0].gems[0].id, Some(&other));
    assert_eq!(filtered.groups[0].gems.len(), 1);
    assert_eq!(filtered.all_patterns, ["^(남은.보조)$"]);
    let hidden = gem_cut::for_set(&set, GemKind::Support, &pack, &acquired, Some(1), true).unwrap();
    assert!(hidden.groups.is_empty());
    assert!(hidden.has_candidates_of_kind);
}

#[test]
fn attribute_summary_counts_enabled_known_gems_and_tracks_each_maximum() {
    let mut pack = pack();
    let strong = add(&mut pack, "strong", "Strong", "힘 견본", false);
    let deft = add(&mut pack, "deft", "Deft", "민첩 견본", false);
    let bright = add(&mut pack, "bright", "Bright", "지능 견본", false);
    let extra = add(&mut pack, "extra", "Extra", "힘 보조 견본", true);
    let white = add(&mut pack, "white", "White", "무색 견본", false);
    for (id, color, required_level) in [
        (&strong, GemColor::Str, 22),
        (&deft, GemColor::Dex, 16),
        (&bright, GemColor::Int, 52),
        (&extra, GemColor::Str, 37),
        (&white, GemColor::White, 99),
    ] {
        let gem = pack.gems.get_mut(id).unwrap();
        gem.color = color;
        gem.required_level = required_level;
    }
    let mut first = cut_group("활성", &[&strong, &strong, &extra, &deft, &bright, &white]);
    first.gems[4].enabled = false;
    let mut disabled = cut_group("비활성", &[&bright]);
    disabled.enabled = false;
    let set = SkillSet {
        id: 1,
        title: "합성 세트".into(),
        groups: vec![first, disabled],
    };
    let summary = gem_cut::attribute_summary([&set], &pack);
    assert_eq!(summary.strength.max_required_level, 37);
    assert_eq!(summary.strength.gem_count, 3);
    assert_eq!(summary.dexterity.max_required_level, 16);
    assert_eq!(summary.intelligence.gem_count, 0);
    assert_eq!(summary.concentrated(), Some(GemColor::Str));
}

#[test]
fn lilly_targets_cover_every_act_and_class_but_not_skipped_or_unsold_gems() {
    use exile_core::datapack::{Classes, VendorReward};

    let mut pack = pack();
    let (mut slot, pob) = first_set(&pack);
    let plan = acquire::plan(&slot, &pob, &pack);
    let all = plan.lilly_targets(&pack);
    // Later-act and current-act purchases are all on one list.
    for act in 1..=10 {
        for id in plan.vendor_targets(act) {
            assert!(all.contains(&id), "missing {id:?} from act {act}");
        }
    }

    // A gem no vendor sells (drop-only) is left out.
    let other = all.last().unwrap().clone();
    pack.vendor
        .as_mut()
        .unwrap()
        .rewards
        .retain(|row| row.gem != other);
    let plan = acquire::plan(&slot, &pob, &pack);
    assert!(!plan.lilly_targets(&pack).contains(&other));

    // Another class's vendor row still counts: Lilly sells to everyone.
    pack.vendor.as_mut().unwrap().rewards.push(VendorReward {
        gem: other.clone(),
        quest: "a3q1".into(),
        npc: "Metadata/NPC/Act3/Clarissa".into(),
        act: 3,
        classes: Classes::List(vec!["Metadata/Characters/Nobody".into()]),
    });
    let plan = acquire::plan(&slot, &pob, &pack);
    assert!(plan.lilly_targets(&pack).contains(&other));

    let skip = all[0].clone();
    slot.gem_choices.insert(skip.clone(), GemChoice::Skip);
    slot.acquired.push(other.clone());
    let targets = acquire::plan(&slot, &pob, &pack).lilly_targets(&pack);
    assert!(!targets.contains(&skip));
    assert!(!targets.contains(&other));
    assert_eq!(targets.len(), all.len() - 2);
}

#[test]
fn lilly_targets_follow_vendor_edits_without_replanning() {
    let mut pack = pack();
    let (slot, pob) = first_set(&pack);
    let plan = acquire::plan(&slot, &pob, &pack);
    let mut complete = plan.clone();
    for (i, gem) in complete.gems.values_mut().enumerate() {
        gem.acquired = i.is_multiple_of(2);
        gem.skipped = !gem.acquired;
    }
    assert!(complete.lilly_targets(&pack).is_empty());

    let all = plan.lilly_targets(&pack);
    assert!(all.len() > 2 && all.is_sorted());

    let rewards = &mut pack.vendor.as_mut().unwrap().rewards;
    let row = |id: &GemId| rewards.iter().find(|r| &r.gem == id).unwrap().clone();
    *rewards = vec![row(&all[1]), row(&all[0]), row(&all[1])];
    assert_eq!(plan.lilly_targets(&pack), all[..2]);

    pack.vendor.as_mut().unwrap().rewards.clear();
    assert!(plan.lilly_targets(&pack).is_empty());
    pack.vendor = None;
    assert!(plan.lilly_targets(&pack).is_empty());
}
