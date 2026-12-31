use std::path::PathBuf;

use exile_core::{
    acquire::{self, Availability, AvailabilityCounts, BuildPlan, GemPlan, Source},
    datapack::{Choice, Classes, DataPack, NameEntry, Offer, QuestEntry, Unresolved, VendorReward},
    game::Game,
    guide::Bandit,
    ids::{ClassId, GemId, NpcId, OfferId, QuestId},
    pob::{self, Pob, PobGem, SkillGroup, SkillSet},
    state::{GemChoice, PobRaw, SlotState, initial_skill_selection},
};
use serde::Deserialize;

#[test]
fn availability_counts_exclude_skipped_gems() {
    let mut build = BuildPlan::default();
    for (index, availability) in [Availability::Yes, Availability::No, Availability::Unknown]
        .into_iter()
        .enumerate()
    {
        for skipped in [false, true] {
            let gem = GemId::from(format!("fixture-{index}-{skipped}").as_str());
            build.gems.insert(
                gem.clone(),
                GemPlan {
                    gem,
                    candidates: Vec::new(),
                    selected: None,
                    availability,
                    skipped,
                    acquired: false,
                },
            );
        }
    }
    assert_eq!(
        build.availability_counts(),
        AvailabilityCounts {
            yes: 1,
            no: 1,
            unknown: 1
        }
    );
}

fn pack() -> DataPack {
    DataPack::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini"),
        Game::Poe1,
    )
    .unwrap()
}

fn setup(gems: &[&str]) -> (SlotState, Pob, DataPack) {
    let mut pack = pack();
    pack.quest_rewards.offers.clear();
    let vendor = pack.vendor.as_mut().unwrap();
    vendor.rewards.clear();
    vendor.unresolved.clear();
    for &gem in gems {
        pack.names.gems.insert(
            GemId::from(gem),
            NameEntry {
                en: gem.into(),
                ko: gem.into(),
            },
        );
    }
    let pob = Pob {
        game: Game::Poe1,
        class: ClassId::from("Witch"),
        ascendancy: None,
        bandit: Bandit::None,
        active_skill_set: Some(42),
        main_group: None,
        skill_sets: vec![SkillSet {
            id: 42,
            title: Default::default(),
            groups: vec![SkillGroup {
                enabled: true,
                label: String::new(),
                slot: None,
                gems: gems
                    .iter()
                    .map(|&gem| PobGem {
                        level: None,
                        name_spec: gem.into(),
                        xml_gem_id: None,
                        gem: Some(GemId::from(gem)),
                        enabled: true,
                    })
                    .collect(),
            }],
        }],
        active_spec: None,
        specs: Vec::new(),
        warnings: Vec::new(),
    };
    let slot = SlotState {
        skill_set_selection: initial_skill_selection(&pob),
        ..SlotState::default()
    };
    (slot, pob, pack)
}

fn quest(pack: &mut DataPack, offer: &str, quest: &str, act: u8, gems: &[&str]) {
    pack.names.quests.insert(
        QuestId::from(quest),
        QuestEntry {
            en: quest.into(),
            ko: quest.into(),
            act,
        },
    );
    pack.quest_rewards.offers.insert(
        OfferId::from(offer),
        Offer {
            quest: QuestId::from(quest),
            npcs: vec![NpcId::from("QuestNpc")],
            choices: gems
                .iter()
                .map(|&gem| Choice {
                    gem: GemId::from(gem),
                    classes: vec![ClassId::from("Witch")],
                })
                .collect(),
        },
    );
}

fn vendor(pack: &mut DataPack, gem: &str, quest: &str, act: u8) {
    pack.vendor.as_mut().unwrap().rewards.push(VendorReward {
        gem: GemId::from(gem),
        quest: QuestId::from(quest),
        npc: NpcId::from("VendorNpc"),
        act,
        classes: Classes::All,
    });
}

#[test]
fn poe2_does_not_plan_gem_acquisition_even_with_usable_rows() {
    let (slot, mut pob, mut pack) = setup(&["TestGem"]);
    quest(&mut pack, "offer", "quest", 1, &["TestGem"]);
    assert_eq!(
        acquire::plan(&slot, &pob, &pack).gems[&GemId::from("TestGem")].availability,
        Availability::Yes
    );

    pack.meta.game = Game::Poe2;
    pob.game = Game::Poe2;
    assert_eq!(
        acquire::plan(&slot, &pob, &pack),
        acquire::BuildPlan::default()
    );
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expected {
    gem: GemId,
    source: String,
    act: u8,
    offer: Option<OfferId>,
    npc: NpcId,
    availability: String,
}

#[test]
fn fixed_first_set_matches_human_expected() {
    let pack = pack();
    let pob = pob::parse(include_str!("../fixtures/pob/fixed_build.xml"), &pack).unwrap();
    assert_eq!(pob.skill_sets[0].id, 6);
    let mut slot = SlotState {
        skill_set_selection: vec![true, false, false, false, false, false, false, false, false],
        ..SlotState::default()
    };
    let expected: Vec<Expected> =
        serde_json::from_str(include_str!("../fixtures/acquire/expected.json")).unwrap();
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.gems.len(), 11);
    assert_eq!(expected.len(), 11);
    for row in expected {
        let gem = &build.gems[&row.gem];
        let selected = gem.selected.as_ref().unwrap();
        let source = match row.source.as_str() {
            "quest" => Source::Quest,
            "vendor" => Source::Vendor,
            other => panic!("unknown oracle source: {other}"),
        };
        let availability = match row.availability.as_str() {
            "yes" => Availability::Yes,
            "no" => Availability::No,
            "unknown" => Availability::Unknown,
            other => panic!("unknown oracle availability: {other}"),
        };
        assert_eq!(
            (
                selected.source,
                selected.act,
                &selected.reward_offer().cloned(),
                &selected.npc,
                gem.availability
            ),
            (source, row.act, &row.offer, &row.npc, availability),
            "{}",
            row.gem
        );
        assert!(!gem.skipped && !gem.acquired);
    }
    assert_eq!(
        build.lines_by_offer.values().map(Vec::len).sum::<usize>(),
        11
    );
    assert_eq!(build.vendor_targets(1).len(), 5);
    assert_eq!(
        build.vendor_targets(3),
        [GemId::from("Metadata/Items/Gems/SupportGemOnslaught")]
    );
    slot.conditions.library = true;
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.vendor_targets(3),
        [
            GemId::from("Metadata/Items/Gems/SkillGemFlameTotem"),
            GemId::from("Metadata/Items/Gems/SkillGemPrecision"),
            GemId::from("Metadata/Items/Gems/SkillGemShieldCharge"),
            GemId::from("Metadata/Items/Gems/SupportGemAddedColdDamage"),
            GemId::from("Metadata/Items/Gems/SupportGemFasterAttack"),
            GemId::from("Metadata/Items/Gems/SupportGemOnslaught"),
        ]
    );
}

#[test]
fn earliest_act_then_quest_wins() {
    let (slot, pob, mut pack) = setup(&["A", "B"]);
    quest(&mut pack, "late", "late-quest", 2, &["A"]);
    vendor(&mut pack, "A", "early-quest", 1);
    vendor(&mut pack, "B", "same-quest", 1);
    quest(&mut pack, "same", "same-quest", 1, &["B"]);
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.gems[&GemId::from("A")]
            .selected
            .as_ref()
            .unwrap()
            .source,
        Source::Vendor
    );
    assert_eq!(
        build.gems[&GemId::from("B")]
            .selected
            .as_ref()
            .unwrap()
            .source,
        Source::Quest
    );
}

#[test]
fn siosa_is_chosen_last_only_when_league_start_skips_the_library() {
    let (mut slot, pob, mut pack) = setup(&["A", "SiosaOnly"]);
    quest(&mut pack, "a3q12", "a3q12", 3, &["A"]);
    vendor(&mut pack, "A", "a6q4", 6);
    vendor(&mut pack, "SiosaOnly", "a3q12", 3);
    // 리그 시작이 아니면 가이드가 3막 은신처에서 같은 젬을 사라고 안내한다.
    for (league_start, library, act) in [(true, false, 6), (true, true, 3), (false, false, 3)] {
        slot.conditions.league_start = league_start;
        slot.conditions.library = library;
        let build = acquire::plan(&slot, &pob, &pack);
        let selected = |gem: &str| build.gems[&GemId::from(gem)].selected.as_ref().unwrap().act;
        assert_eq!(selected("A"), act);
        assert_eq!(selected("SiosaOnly"), 3);
    }
}

#[test]
fn vendor_carry_only_if_sold_in_current_act() {
    let (mut slot, pob, mut pack) = setup(&[
        "Acquired",
        "Carry",
        "Current",
        "Future",
        "NotSold",
        "Reward",
        "RewardOnlyHere",
        "Skip",
        "Unknown",
        "WrongClass",
    ]);
    for gem in [
        "Acquired",
        "Carry",
        "Future",
        "NotSold",
        "Reward",
        "RewardOnlyHere",
        "Skip",
        "WrongClass",
    ] {
        vendor(&mut pack, gem, "earlier", 1);
    }
    for gem in ["Acquired", "Carry", "Current", "Reward", "Skip"] {
        vendor(&mut pack, gem, "here", 2);
    }
    vendor(&mut pack, "WrongClass", "here", 2);
    pack.vendor
        .as_mut()
        .unwrap()
        .rewards
        .last_mut()
        .unwrap()
        .classes = Classes::List(vec![ClassId::from("Templar")]);
    vendor(&mut pack, "Future", "later", 3);
    quest(&mut pack, "earlier-reward", "earlier", 1, &["Reward"]);
    quest(&mut pack, "here-reward", "here", 2, &["RewardOnlyHere"]);
    slot.gem_choices.insert("Future".into(), GemChoice::Act(3));
    slot.gem_choices.insert("Skip".into(), GemChoice::Skip);
    slot.acquired.push("Acquired".into());

    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.vendor_targets(2),
        [GemId::from("Carry"), GemId::from("Current")]
    );
    assert_eq!(
        build.gems[&GemId::from("Carry")]
            .selected
            .as_ref()
            .unwrap()
            .act,
        1
    );
    assert_eq!(build.vendor_targets(3), [GemId::from("Future")]);
    let lilly = build.lilly_targets(&pack);
    assert!(lilly.contains(&GemId::from("Reward")));
    assert!(!lilly.contains(&GemId::from("Acquired")));
    assert!(!lilly.contains(&GemId::from("Skip")));
}

#[test]
fn reward_offer_grants_only_one_choice() {
    let (slot, pob, mut pack) = setup(&["B", "A"]);
    quest(&mut pack, "shared", "quest", 1, &["B", "A"]);
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.gems[&GemId::from("A")]
            .selected
            .as_ref()
            .unwrap()
            .reward_offer()
            .cloned(),
        Some(OfferId::from("shared"))
    );
    assert_eq!(build.gems[&GemId::from("B")].selected, None);
    assert_eq!(
        build.gems[&GemId::from("B")].availability,
        Availability::Unknown
    );
    assert_eq!(build.lines_by_offer[&OfferId::from("shared")].len(), 1);
}

#[test]
fn irregular_vaal_names_share_one_purchase() {
    for (vaal, base) in [
        ("Vaal Domination", "Dominating Blow"),
        ("Vaal Impurity of Fire", "Purity of Fire"),
        ("Vaal Impurity of Ice", "Purity of Ice"),
        ("Vaal Impurity of Lightning", "Purity of Lightning"),
    ] {
        let (mut slot, mut pob, mut pack) = setup(&[vaal, base]);
        let entry = pack.gems[&GemId::from("Metadata/Items/Gems/SkillGemDiscipline")].clone();
        pack.gems.insert(base.into(), entry);
        vendor(&mut pack, base, "quest", 1);
        for enabled in [true, false] {
            pob.skill_sets[0].groups[0].gems[1].enabled = enabled;
            let plan = acquire::plan(&slot, &pob, &pack);
            assert_eq!(plan.gems.len(), 1, "{vaal}");
            assert_eq!(plan.vendor_targets(1), [GemId::from(base)]);
        }
        slot.acquired.push(base.into());
        assert!(
            acquire::plan(&slot, &pob, &pack)
                .vendor_targets(1)
                .is_empty()
        );
    }
}

#[test]
fn missing_vendor_table_leaves_class_restricted_reward_unknown() {
    let (slot, mut pob, mut pack) = setup(&["A"]);
    quest(&mut pack, "offer", "quest", 1, &["A"]);
    pack.vendor = None;
    let availability =
        |pob: &Pob| acquire::plan(&slot, pob, &pack).gems[&GemId::from("A")].availability;
    assert_eq!(availability(&pob), Availability::Yes);
    pob.class = "Templar".into();
    assert_eq!(availability(&pob), Availability::Unknown);
}

#[test]
fn purchased_gem_does_not_display_another_gems_claimed_reward() {
    let (mut slot, pob, mut pack) = setup(&["A", "B"]);
    quest(&mut pack, "shared", "quest", 1, &["A", "B"]);
    vendor(&mut pack, "B", "quest", 1);
    slot.acquired = vec!["A".into(), "B".into()];
    slot.claimed_rewards.insert("A".into(), "shared".into());
    let plan = acquire::plan(&slot, &pob, &pack);
    let source = |gem: &str| {
        plan.gems[&GemId::from(gem)]
            .selected
            .as_ref()
            .unwrap()
            .source
    };
    assert_eq!(source("A"), Source::Quest);
    assert_eq!(source("B"), Source::Vendor);
    slot.acquired.pop();
    slot.gem_choices.insert("B".into(), GemChoice::Skip);
    let skipped = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        skipped.gems[&GemId::from("B")]
            .selected
            .as_ref()
            .unwrap()
            .source,
        Source::Vendor
    );
}

#[test]
fn vaal_and_awakened_gems_plan_their_regular_gem_once() {
    let cold = "Metadata/Items/Gems/SupportGemAddedColdDamage";
    let (slot, pob, mut pack) = setup(&[
        "Vaal Arc",
        "Arc",
        "Awakened Added Cold Damage Support",
        "Vaal Breach",
    ]);
    let arc = pack.gems[&GemId::from("Metadata/Items/Gems/SkillGemDiscipline")].clone();
    pack.gems.insert("Arc".into(), arc);
    quest(&mut pack, "a1q3", "a1q3", 1, &["Arc"]);
    vendor(&mut pack, cold, "a1q2", 1);
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.gems.keys().map(GemId::as_str).collect::<Vec<_>>(),
        ["Arc", cold, "Vaal Breach"]
    );
    let lines = &build.lines_by_offer[&OfferId::from("a1q3")];
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].gem, GemId::from("Arc"));
    assert_eq!(build.vendor_targets(1), [GemId::from(cold)]);
}

#[test]
fn starter_gems_do_not_reserve_quest_rewards() {
    let fireball = "Metadata/Items/Gems/SkillGemFireball";
    let freezing_pulse = "Metadata/Items/Gems/SkillGemFreezingPulse";
    let gems = [fireball, freezing_pulse];
    let (slot, mut pob, mut pack) = setup(&gems);
    pob.class = "Metadata/Characters/Int/Int".into();
    quest(&mut pack, "shared", "quest", 1, &gems);
    let offer = OfferId::from("shared");
    for choice in &mut pack.quest_rewards.offers.get_mut(&offer).unwrap().choices {
        choice.classes = vec![pob.class.clone()];
    }

    let build = acquire::plan(&slot, &pob, &pack);
    assert!(!build.gems.contains_key(&fireball.into()));
    let [reward] = build.lines_by_offer[&offer].as_slice() else {
        panic!("expected one reward from the shared offer");
    };
    assert_eq!(reward.gem, GemId::from(freezing_pulse));
    assert_eq!(reward.source, Source::Quest);
}

#[test]
fn plans_only_exclude_the_build_class_starters_and_universal_supports() {
    let starters = [
        (
            "Metadata/Characters/Int/Int",
            "Metadata/Items/Gems/SkillGemFireball",
            "Metadata/Items/Gems/SupportGemArcaneSurge",
        ),
        (
            "Metadata/Characters/DexInt/DexInt",
            "Metadata/Items/Gems/SkillGemViperStrike",
            "Metadata/Items/Gems/SupportGemLesserPoison",
        ),
        (
            "Metadata/Characters/Dex/Dex",
            "Metadata/Items/Gems/SkillGemBurningArrow",
            "Metadata/Items/Gems/SupportGemOnslaught",
        ),
        (
            "Metadata/Characters/StrDex/StrDex",
            "Metadata/Items/Gems/SkillGemDoubleStrike",
            "Metadata/Items/Gems/SupportGemChanceToBleed",
        ),
        (
            "Metadata/Characters/Str/Str",
            "Metadata/Items/Gems/SkillGemHeavyStrike",
            "Metadata/Items/Gems/SupportGemRuthless",
        ),
        (
            "Metadata/Characters/StrInt/StrInt",
            "Metadata/Items/Gems/SkillGemHolyStrike",
            "Metadata/Items/Gems/SupportGemHallow",
        ),
        (
            "Metadata/Characters/StrDexInt/StrDexInt",
            "Metadata/Items/Gems/SkillGemThrownWeapon",
            "Metadata/Items/Gems/SupportGemPrismaticBurst",
        ),
    ];
    let universal = [
        "Metadata/Items/Gems/SupportGemAdditionalLevel",
        "Metadata/Items/Gems/SupportGemAdditionalQuality",
        "Metadata/Items/Gems/SupportGemAdditionalXP",
    ];
    let gems: Vec<_> = starters
        .iter()
        .flat_map(|&(_, active, support)| [active, support])
        .chain(universal)
        .collect();
    let (slot, mut pob, mut pack) = setup(&gems);
    for gem in gems {
        vendor(&mut pack, gem, "shop", 1);
    }

    for (class, _, _) in starters {
        pob.class = class.into();
        let mut expected: Vec<_> = starters
            .iter()
            .filter(|&&(owner, _, _)| owner != class)
            .flat_map(|&(_, active, support)| [GemId::from(active), GemId::from(support)])
            .collect();
        expected.sort_unstable();
        let build = acquire::plan(&slot, &pob, &pack);
        assert_eq!(
            build.gems.keys().cloned().collect::<Vec<_>>(),
            expected,
            "{class}"
        );
        assert_eq!(build.vendor_targets(1), expected, "{class}");
    }
}

#[test]
fn offer_conflict_uses_vendor_fallback() {
    let (slot, pob, mut pack) = setup(&["B", "A"]);
    quest(&mut pack, "shared", "quest", 1, &["B", "A"]);
    vendor(&mut pack, "B", "quest", 1);
    let build = acquire::plan(&slot, &pob, &pack);
    let selected = build.gems[&GemId::from("B")].selected.as_ref().unwrap();
    assert_eq!(
        (selected.source, &selected.reward_offer().cloned()),
        (Source::Vendor, &None)
    );
    assert_eq!(build.vendor_targets(1), [GemId::from("B")]);
    assert_eq!(build.lines_by_offer[&OfferId::from("shared")].len(), 2);
}

#[test]
fn offer_conflict_uses_next_legal_quest_candidate() {
    let (slot, pob, mut pack) = setup(&["B", "A"]);
    quest(&mut pack, "first", "q1", 1, &["B", "A"]);
    quest(&mut pack, "next", "q2", 2, &["B"]);
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.gems[&GemId::from("B")]
            .selected
            .as_ref()
            .unwrap()
            .reward_offer()
            .cloned(),
        Some(OfferId::from("next"))
    );
}

#[test]
fn explicit_act_never_falls_back_to_another_act() {
    let (mut slot, pob, mut pack) = setup(&["A", "B"]);
    quest(&mut pack, "shared", "q1", 1, &["A", "B"]);
    vendor(&mut pack, "B", "q2", 2);
    slot.gem_choices.insert(GemId::from("B"), GemChoice::Act(1));
    let build = acquire::plan(&slot, &pob, &pack);
    let gem = &build.gems[&GemId::from("B")];
    assert_eq!(gem.candidates.len(), 2);
    assert_eq!(gem.selected, None);
    assert_eq!(gem.availability, Availability::Unknown);
    assert!(build.vendor_targets(2).is_empty());
}

#[test]
fn explicit_act_selects_only_that_act_and_missing_act_is_unknown() {
    let (mut slot, pob, mut pack) = setup(&["A"]);
    quest(&mut pack, "early", "q1", 1, &["A"]);
    vendor(&mut pack, "A", "q2", 2);
    slot.gem_choices.insert(GemId::from("A"), GemChoice::Act(2));
    assert_eq!(
        acquire::plan(&slot, &pob, &pack).gems[&GemId::from("A")]
            .selected
            .as_ref()
            .unwrap()
            .act,
        2
    );
    slot.gem_choices.insert(GemId::from("A"), GemChoice::Act(3));
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.gems[&GemId::from("A")].selected, None);
    assert_eq!(
        build.gems[&GemId::from("A")].availability,
        Availability::Unknown
    );
    assert!(build.lines_by_offer.is_empty());
}

#[test]
fn skip_and_acquired_remove_lines_and_vendor_targets() {
    let (mut slot, pob, mut pack) = setup(&["A", "B"]);
    quest(&mut pack, "anchor", "quest", 1, &[]);
    vendor(&mut pack, "A", "quest", 1);
    vendor(&mut pack, "B", "quest", 1);
    slot.gem_choices.insert(GemId::from("A"), GemChoice::Skip);
    slot.acquired.push(GemId::from("B"));
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.gems.len(), 2);
    assert!(build.gems[&GemId::from("A")].skipped);
    assert!(build.gems[&GemId::from("B")].acquired);
    assert!(build.lines_by_offer.is_empty());
    assert!(build.vendor_targets(1).is_empty());
}

#[test]
fn skipped_and_acquired_do_not_consume_quest_capacity() {
    for acquired in [false, true] {
        let (mut slot, pob, mut pack) = setup(&["A", "B"]);
        quest(&mut pack, "shared", "quest", 1, &["A", "B"]);
        if acquired {
            slot.acquired.push(GemId::from("A"));
        } else {
            slot.gem_choices.insert(GemId::from("A"), GemChoice::Skip);
        }
        let build = acquire::plan(&slot, &pob, &pack);
        assert_eq!(build.gems.len(), 2);
        assert_eq!(
            build.gems[&GemId::from("B")]
                .selected
                .as_ref()
                .unwrap()
                .source,
            Source::Quest
        );
        assert_eq!(
            build.lines_by_offer[&OfferId::from("shared")][0].gem,
            GemId::from("B")
        );
        assert_eq!(build.lines_by_offer[&OfferId::from("shared")].len(), 1);
    }
}

#[test]
fn unchecking_acquired_restores_target() {
    let (mut slot, pob, mut pack) = setup(&["A"]);
    quest(&mut pack, "anchor", "quest", 1, &[]);
    vendor(&mut pack, "A", "quest", 1);
    slot.acquired.push(GemId::from("A"));
    assert!(
        acquire::plan(&slot, &pob, &pack)
            .vendor_targets(1)
            .is_empty()
    );
    slot.acquired.clear();
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.vendor_targets(1), [GemId::from("A")]);
    assert_eq!(build.lines_by_offer[&OfferId::from("anchor")].len(), 1);
}

#[test]
fn disabled_gem_and_empty_group_do_not_add_targets() {
    let (slot, mut pob, mut pack) = setup(&["A", "B"]);
    vendor(&mut pack, "A", "quest", 1);
    vendor(&mut pack, "B", "quest", 1);
    pob.skill_sets[0].groups[0].gems[0].enabled = false;
    pob.skill_sets[0].groups.push(SkillGroup {
        enabled: true,
        label: String::new(),
        slot: None,
        gems: Vec::new(),
    });
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.gems.keys().cloned().collect::<Vec<_>>(),
        [GemId::from("B")]
    );
}

#[test]
fn same_gem_across_groups_is_counted_once() {
    let (slot, mut pob, mut pack) = setup(&["A"]);
    quest(&mut pack, "anchor", "quest", 1, &[]);
    vendor(&mut pack, "A", "quest", 1);
    let group = pob.skill_sets[0].groups[0].clone();
    pob.skill_sets[0].groups.extend(vec![group; 100]);
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.gems.len(), 1);
    assert_eq!(build.gems[&GemId::from("A")].candidates.len(), 1);
    assert_eq!(build.vendor_targets(1), [GemId::from("A")]);
    assert_eq!(build.lines_by_offer[&OfferId::from("anchor")].len(), 1);
}

#[test]
fn disabled_group_excludes_enabled_gems() {
    let (slot, mut pob, pack) = setup(&["A"]);
    pob.skill_sets[0].groups[0].enabled = false;
    assert!(acquire::plan(&slot, &pob, &pack).gems.is_empty());
}

#[test]
fn only_selected_sets_contribute_and_all_false_is_empty() {
    let (mut slot, mut pob, pack) = setup(&["A"]);
    let mut other = pob.skill_sets[0].clone();
    other.id = 7;
    other.groups[0].gems[0].gem = Some(GemId::from("B"));
    pob.skill_sets.push(other);
    slot.skill_set_selection = vec![false, true];
    assert_eq!(
        acquire::plan(&slot, &pob, &pack)
            .gems
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        [GemId::from("B")]
    );
    slot.skill_set_selection = vec![true, true];
    assert_eq!(acquire::plan(&slot, &pob, &pack).gems.len(), 2);
    slot.skill_set_selection.fill(false);
    assert!(acquire::plan(&slot, &pob, &pack).gems.is_empty());
}

#[test]
fn invalid_selection_stops_planning_without_mutation() {
    let (mut slot, pob, mut pack) = setup(&["A"]);
    vendor(&mut pack, "A", "quest", 1);
    slot.pob = Some(PobRaw {
        raw: " synthetic-export\n ".into(),
        imported_at: "unchanged".into(),
    });
    for selection in [vec![], vec![true, true]] {
        slot.skill_set_selection = selection;
        let before = slot.clone();
        let build = acquire::plan(&slot, &pob, &pack);
        assert!(build.gems.is_empty());
        assert!(build.lines_by_offer.is_empty());
        assert_eq!(slot, before);
    }
}

#[test]
fn empty_quest_reward_classes_allow_any_class_without_a_vendor() {
    let (slot, mut pob, mut pack) = setup(&["A"]);
    let offer = OfferId::from("all-classes");
    quest(&mut pack, offer.as_str(), "quest", 1, &["A"]);
    pack.quest_rewards.offers.get_mut(&offer).unwrap().choices[0]
        .classes
        .clear();
    pack.vendor = None;

    for class in ["Witch", "Ranger"] {
        pob.class = ClassId::from(class);
        let build = acquire::plan(&slot, &pob, &pack);
        let gem = &build.gems[&GemId::from("A")];
        assert_eq!(gem.availability, Availability::Yes, "{class}");
        let candidate = gem.selected.as_ref().unwrap();
        assert_eq!(candidate.source, Source::Quest, "{class}");
        assert_eq!(candidate.reward_offer(), Some(&offer), "{class}");
    }
}

#[test]
fn no_class_candidate_differs_from_unknown() {
    let (slot, pob, mut pack) = setup(&["A", "B", "C"]);
    quest(&mut pack, "other-class", "quest", 1, &["A"]);
    pack.quest_rewards
        .offers
        .get_mut(&OfferId::from("other-class"))
        .unwrap()
        .choices[0]
        .classes = vec![ClassId::from("Ranger")];
    vendor(&mut pack, "C", "quest", 1);
    pack.vendor.as_mut().unwrap().rewards[0].classes = Classes::List(vec![ClassId::from("Ranger")]);
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.gems[&GemId::from("A")].availability, Availability::No);
    assert_eq!(build.gems[&GemId::from("C")].availability, Availability::No);
    assert_eq!(
        build.gems[&GemId::from("B")].availability,
        Availability::Unknown
    );
    assert!(build.gems.values().all(|gem| gem.selected.is_none()));
}

#[test]
fn unresolved_entry_is_unknown() {
    let (slot, pob, mut pack) = setup(&["A", "B"]);
    quest(&mut pack, "other-class", "quest", 1, &["A", "B"]);
    for choice in &mut pack
        .quest_rewards
        .offers
        .get_mut(&OfferId::from("other-class"))
        .unwrap()
        .choices
    {
        choice.classes = vec![ClassId::from("Ranger")];
    }
    pack.vendor.as_mut().unwrap().unresolved.push(Unresolved {
        wiki_page: "A".into(),
        reason: "unmatched row".into(),
    });
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.gems[&GemId::from("A")].availability,
        Availability::Unknown
    );
    assert_eq!(build.gems[&GemId::from("B")].availability, Availability::No);
}

#[test]
fn unresolved_metadata_matches_exact_gem_not_prefix() {
    let a = "Metadata/Items/Gems/SkillGemArcaneLink";
    let b = "Metadata/Items/Gems/SkillGemArcaneLink2";
    let (slot, pob, mut pack) = setup(&[a, b]);
    quest(&mut pack, "other-class", "quest", 1, &[a, b]);
    for choice in &mut pack
        .quest_rewards
        .offers
        .get_mut(&OfferId::from("other-class"))
        .unwrap()
        .choices
    {
        choice.classes = vec![ClassId::from("Ranger")];
    }
    pack.vendor.as_mut().unwrap().unresolved.push(Unresolved {
        wiki_page: "unrelated page".into(),
        reason: format!("unmatched metadata_id: {b}"),
    });
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.gems[&GemId::from(a)].availability, Availability::No);
    assert_eq!(
        build.gems[&GemId::from(b)].availability,
        Availability::Unknown
    );
}

#[test]
fn missing_vendor_is_not_false_no() {
    let (slot, pob, mut pack) = setup(&["A"]);
    pack.vendor = None;
    let gem = &acquire::plan(&slot, &pob, &pack).gems[&GemId::from("A")];
    assert_eq!(gem.availability, Availability::Unknown);
    assert!(gem.candidates.is_empty());
    assert_eq!(gem.selected, None);
}

#[test]
fn known_quest_still_works_without_vendor_data() {
    let (slot, pob, mut pack) = setup(&["A"]);
    quest(&mut pack, "offer", "quest", 1, &["A"]);
    pack.vendor = None;
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.gems[&GemId::from("A")].availability,
        Availability::Yes
    );
    assert_eq!(
        build.gems[&GemId::from("A")]
            .selected
            .as_ref()
            .unwrap()
            .source,
        Source::Quest
    );
}

#[test]
fn quest_offer_and_npc_order_are_lexical_not_input_order() {
    let (slot, pob, mut pack) = setup(&["A"]);
    quest(&mut pack, "z-offer", "quest", 1, &["A"]);
    quest(&mut pack, "a-offer", "quest", 1, &["A"]);
    pack.quest_rewards
        .offers
        .get_mut(&OfferId::from("a-offer"))
        .unwrap()
        .npcs = vec![NpcId::from("Z"), NpcId::from("A")];
    let build = acquire::plan(&slot, &pob, &pack);
    let selected = build.gems[&GemId::from("A")].selected.as_ref().unwrap();
    assert_eq!(
        (
            &selected.reward_offer().cloned(),
            &selected.quest,
            &selected.npc
        ),
        (
            &Some(OfferId::from("a-offer")),
            &QuestId::from("quest"),
            &NpcId::from("A")
        )
    );
    assert_eq!(build.gems[&GemId::from("A")].candidates.len(), 2);
}

#[test]
fn lexical_reward_winner_leaves_vendor_fallback_at_the_first_offer_anchor() {
    let (slot, pob, mut pack) = setup(&["Zulu", "Alpha"]);
    quest(&mut pack, "shared", "early", 1, &["Zulu", "Alpha"]);
    quest(&mut pack, "a-anchor", "later", 2, &[]);
    quest(&mut pack, "z-anchor", "later", 2, &["Unselected"]);
    vendor(&mut pack, "Zulu", "unavailable", 1);
    pack.vendor.as_mut().unwrap().rewards[0].classes = Classes::List(vec![ClassId::from("Other")]);
    vendor(&mut pack, "Zulu", "later", 2);
    quest(&mut pack, "other-anchor", "other", 1, &[]);
    vendor(&mut pack, "Mulu", "other", 1);

    let build = acquire::plan(&slot, &pob, &pack);
    let alpha = build.gems[&GemId::from("Alpha")].selected.as_ref().unwrap();
    assert_eq!(alpha.reward_offer().cloned(), Some(OfferId::from("shared")));
    let zulu = build.gems[&GemId::from("Zulu")].selected.as_ref().unwrap();
    assert_eq!(
        (zulu.source, &zulu.quest, &zulu.reward_offer().cloned()),
        (Source::Vendor, &QuestId::from("later"), &None)
    );
    assert_eq!(zulu.anchor.as_ref(), Some(&OfferId::from("a-anchor")));
    assert!(
        !build
            .gems
            .values()
            .flat_map(|g| &g.candidates)
            .any(|c| c.quest == QuestId::from("other"))
    );
    assert_eq!(
        build.lines_by_offer[&OfferId::from("a-anchor")][0].gem,
        GemId::from("Zulu")
    );
}

#[test]
fn vendor_anchor_is_first_offer_for_quest_not_a_fabricated_source_offer() {
    let (slot, pob, mut pack) = setup(&["A"]);
    quest(&mut pack, "z-anchor", "quest", 1, &[]);
    quest(&mut pack, "a-anchor", "quest", 1, &[]);
    vendor(&mut pack, "A", "quest", 1);
    let build = acquire::plan(&slot, &pob, &pack);
    let selected = build.gems[&GemId::from("A")].selected.as_ref().unwrap();
    assert_eq!(
        (&selected.reward_offer().cloned(), &selected.quest),
        (&None, &QuestId::from("quest"))
    );
    assert_eq!(
        build.lines_by_offer.keys().cloned().collect::<Vec<_>>(),
        [OfferId::from("a-anchor")]
    );
    let line = &build.lines_by_offer[&OfferId::from("a-anchor")][0];
    assert_eq!(
        (&line.gem, line.source, &line.npc),
        (&GemId::from("A"), Source::Vendor, &NpcId::from("VendorNpc"))
    );
}

#[test]
fn unanchored_vendor_remains_selected_and_targeted_for_later_diagnostics() {
    let (slot, pob, mut pack) = setup(&["A"]);
    vendor(&mut pack, "A", "quest-without-offer", 2);
    let build = acquire::plan(&slot, &pob, &pack);
    let gem = &build.gems[&GemId::from("A")];
    assert_eq!(gem.availability, Availability::Yes);
    assert_eq!(gem.selected.as_ref().unwrap().reward_offer().cloned(), None);
    assert_eq!(build.vendor_targets(2), [GemId::from("A")]);
    assert!(build.lines_by_offer.is_empty());
}

#[test]
fn vendor_npc_order_and_duplicate_rows_are_deterministic() {
    let (slot, pob, mut pack) = setup(&["A"]);
    vendor(&mut pack, "A", "quest", 1);
    vendor(&mut pack, "A", "quest", 1);
    let mut earlier = pack.vendor.as_ref().unwrap().rewards[0].clone();
    earlier.npc = NpcId::from("A");
    pack.vendor.as_mut().unwrap().rewards.push(earlier);
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.gems[&GemId::from("A")].candidates.len(), 2);
    assert_eq!(
        build.gems[&GemId::from("A")].selected.as_ref().unwrap().npc,
        NpcId::from("A")
    );
}

#[test]
fn unresolved_pob_name_is_not_fabricated_into_a_gem_id() {
    let (slot, mut pob, pack) = setup(&["A"]);
    pob.skill_sets[0].groups[0].gems[0].gem = None;
    pob.warnings.push(pob::PobWarning {
        name_spec: "Synthetic Unknown".into(),
    });
    let before = pob.clone();
    assert!(acquire::plan(&slot, &pob, &pack).gems.is_empty());
    assert_eq!(pob, before);
}

#[test]
fn missing_guide_anchor_is_reported() {
    use exile_core::guide::{Guide, validate_acquire_anchors};
    let (slot, pob, mut pack) = setup(&["A", "B"]);
    quest(&mut pack, "offer-id", "quest-id", 1, &["A"]);
    vendor(&mut pack, "B", "quest-id", 1);
    let build = acquire::plan(&slot, &pob, &pack);
    let diagnostics = validate_acquire_anchors(&Guide::new(Vec::new()), &build);
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("offer-id"));
    assert!(!diagnostics[0].contains("VendorNpc"));
}

#[test]
fn selected_vendor_without_pack_anchor_is_diagnosed_without_fake_offer() {
    use exile_core::guide::{Guide, validate_acquire_anchors};
    let (mut slot, pob, mut pack) = setup(&["A"]);
    vendor(&mut pack, "A", "quest-without-offer", 2);
    let guide = Guide::new(Vec::new());
    let build = acquire::plan(&slot, &pob, &pack);
    let diagnostics = validate_acquire_anchors(&guide, &build);
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("A") && diagnostics[0].contains("quest-without-offer"));
    assert!(diagnostics[0].contains("VendorNpc"));
    assert!(!diagnostics[0].contains("offer:"));
    for acquired in [true, false] {
        slot.acquired.clear();
        slot.gem_choices.clear();
        if acquired {
            slot.acquired.push("A".into());
        } else {
            slot.gem_choices.insert("A".into(), GemChoice::Skip);
        }
        assert!(validate_acquire_anchors(&guide, &acquire::plan(&slot, &pob, &pack)).is_empty());
    }
}

#[test]
fn present_guide_anchor_and_excluded_gems_need_no_diagnostics() {
    use exile_core::guide::{Guide, guide_files_in, read_guide_files, validate_acquire_anchors};
    let (mut slot, pob, mut pack) = setup(&["A", "B"]);
    quest(&mut pack, "offer-id", "quest-id", 1, &["A"]);
    vendor(&mut pack, "B", "quest-id", 1);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/guide/valid");
    let mut guide = read_guide_files(&guide_files_in(&root)).unwrap();
    guide.files[0].sections[0].pages[0].steps[0]
        .reward_offers
        .push("offer-id".into());
    assert!(validate_acquire_anchors(&guide, &acquire::plan(&slot, &pob, &pack)).is_empty());
    slot.acquired = vec!["A".into(), "B".into()];
    assert!(
        validate_acquire_anchors(&Guide::new(Vec::new()), &acquire::plan(&slot, &pob, &pack))
            .is_empty()
    );
}

mod quest_anchor {
    use std::path::Path;

    use exile_core::{
        acquire::{AcquireLine, BuildPlan},
        guide::{
            Conditions, Guide, Step, VisibleStep, all_combinations, guide_files_in, page,
            parse_template, read_guide_files, render_spans, validate_acquire_anchors,
            visible_steps,
        },
    };

    use super::*;

    const A6_STEP: &str = "a6.2_6_town.1490ea";
    const LILLY: &str = "Metadata/NPC/Act6/Lilly";
    const ABSOLUTION: &str = "Metadata/Items/Gems/SkillGemAbsolution";

    fn load_guide(root: &Path) -> Guide {
        read_guide_files(&guide_files_in(root)).unwrap()
    }

    fn repo_guide() -> Guide {
        load_guide(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../guide"))
    }

    fn fixture_guide() -> Guide {
        let mut guide = load_guide(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/guide/valid"),
        );
        for step in steps_mut(&mut guide) {
            step.quest = None;
            step.reward_offers.clear();
        }
        guide
    }

    fn steps_mut(guide: &mut Guide) -> impl Iterator<Item = &mut Step> {
        guide
            .files
            .iter_mut()
            .flat_map(|file| file.sections.iter_mut())
            .flat_map(|section| section.pages.iter_mut())
            .flat_map(|page| page.steps.iter_mut())
    }

    fn step_mut<'a>(guide: &'a mut Guide, id: &str) -> &'a mut Step {
        steps_mut(guide)
            .find(|step| step.id.as_str() == id)
            .unwrap()
    }

    fn set_quest(guide: &mut Guide, id: &str, quest: &str) {
        step_mut(guide, id).quest = Some(QuestId::from(quest));
    }

    fn last_step_id(guide: &Guide) -> String {
        guide
            .files
            .last()
            .and_then(|file| file.sections.last())
            .and_then(|section| section.pages.last())
            .and_then(|page| page.steps.last())
            .unwrap()
            .id
            .as_str()
            .to_owned()
    }

    fn ids(view: &[VisibleStep<'_>]) -> Vec<String> {
        view.iter()
            .map(|visible| visible.step.id.as_str().to_owned())
            .collect()
    }

    fn step_lines<'a>(view: &[VisibleStep<'a>], id: &str) -> Vec<&'a AcquireLine> {
        view.iter()
            .find(|visible| visible.step.id.as_str() == id)
            .unwrap()
            .acquisition_lines()
            .collect()
    }

    fn attached(view: &[VisibleStep<'_>]) -> Vec<(String, Vec<String>)> {
        view.iter()
            .filter_map(|visible| {
                let gems: Vec<String> = visible
                    .acquisition_lines()
                    .map(|line| line.gem.as_str().to_owned())
                    .collect();
                (!gems.is_empty()).then(|| (visible.step.id.as_str().to_owned(), gems))
            })
            .collect()
    }

    fn owned(rows: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        rows.iter()
            .map(|(id, gems)| {
                (
                    (*id).to_owned(),
                    gems.iter().map(|gem| (*gem).to_owned()).collect(),
                )
            })
            .collect()
    }

    fn pob_for(class: &str, gems: &[GemId]) -> (SlotState, Pob) {
        let pob = Pob {
            game: Game::Poe1,
            class: ClassId::from(class),
            ascendancy: None,
            bandit: Bandit::None,
            active_skill_set: Some(42),
            main_group: None,
            skill_sets: vec![SkillSet {
                id: 42,
                title: Default::default(),
                groups: vec![SkillGroup {
                    enabled: true,
                    label: String::new(),
                    slot: None,
                    gems: gems
                        .iter()
                        .map(|gem| PobGem {
                            level: None,
                            name_spec: gem.as_str().into(),
                            xml_gem_id: None,
                            gem: Some(gem.clone()),
                            enabled: true,
                        })
                        .collect(),
                }],
            }],
            active_spec: None,
            specs: Vec::new(),
            warnings: Vec::new(),
        };
        let slot = SlotState {
            skill_set_selection: initial_skill_selection(&pob),
            ..SlotState::default()
        };
        (slot, pob)
    }

    #[test]
    fn offerless_vendor_lines_attach_to_the_quest_step() {
        let (slot, pob, mut pack) = setup(&["A", "B"]);
        vendor(&mut pack, "B", "q-none", 2);
        vendor(&mut pack, "A", "q-none", 2);
        let mut guide = fixture_guide();
        set_quest(&mut guide, "a1-003", "q-none");
        let build = acquire::plan(&slot, &pob, &pack);
        assert!(build.lines_by_offer.is_empty());
        assert_eq!(
            build.vendor_targets(2),
            [GemId::from("A"), GemId::from("B")]
        );
        let view = visible_steps(&guide, &Conditions::default(), Some(&build));
        assert_eq!(attached(&view), owned(&[("a1-003", &["A", "B"])]));
        assert!(
            step_lines(&view, "a1-003").iter().all(|line| {
                line.source == Source::Vendor && line.npc == NpcId::from("VendorNpc")
            })
        );
        assert!(validate_acquire_anchors(&guide, &build).is_empty());
    }

    #[test]
    fn quest_anchor_lines_do_not_change_steps_pages_or_skips() {
        let (slot, pob, mut pack) = setup(&["A", "B"]);
        vendor(&mut pack, "A", "q-none", 2);
        vendor(&mut pack, "B", "q-none", 2);
        let mut guide = fixture_guide();
        set_quest(&mut guide, "a1-003", "q-none");
        set_quest(&mut guide, "a1-004", "q-none");
        let build = acquire::plan(&slot, &pob, &pack);
        let empty = BuildPlan::default();
        for conditions in all_combinations() {
            let with = visible_steps(&guide, &conditions, Some(&build));
            let without = visible_steps(&guide, &conditions, Some(&empty));
            let none = visible_steps(&guide, &conditions, None);
            assert_eq!(ids(&with), ids(&without));
            assert_eq!(ids(&with), ids(&none));
            assert!(with.iter().all(|visible| !visible.skipped));
            for i in 0..with.len() {
                assert_eq!(page(&with, i), page(&without, i));
                assert_eq!(page(&with, i), page(&none, i));
            }
            assert_eq!(
                attached(&with),
                owned(&[("a1-003", &["A", "B"])]),
                "{conditions:?}"
            );
        }
    }

    #[test]
    fn quest_with_reward_offer_keeps_lines_under_the_offer() {
        let (slot, pob, mut pack) = setup(&["A", "B"]);
        quest(&mut pack, "offer-id", "q", 1, &["A"]);
        vendor(&mut pack, "B", "q", 1);
        let mut guide = fixture_guide();
        set_quest(&mut guide, "a1-002", "q");
        set_quest(&mut guide, "a1-003", "q");
        step_mut(&mut guide, "a1-003")
            .reward_offers
            .push("offer-id".into());
        let build = acquire::plan(&slot, &pob, &pack);
        assert_eq!(build.lines_by_offer[&OfferId::from("offer-id")].len(), 2);
        let view = visible_steps(&guide, &Conditions::default(), Some(&build));
        assert_eq!(attached(&view), owned(&[("a1-003", &["A", "B"])]));
        assert!(step_lines(&view, "a1-002").is_empty());
        assert!(validate_acquire_anchors(&guide, &build).is_empty());
    }

    #[test]
    fn quest_without_offer_or_step_keeps_both_diagnostics() {
        let (slot, pob, mut pack) = setup(&["A", "B"]);
        quest(&mut pack, "offer-id", "q-offer", 1, &["A"]);
        vendor(&mut pack, "B", "q-none", 2);
        let mut guide = fixture_guide();
        set_quest(&mut guide, "a1-002", "unrelated-quest");
        let build = acquire::plan(&slot, &pob, &pack);
        assert_eq!(
            validate_acquire_anchors(&guide, &build),
            [
                "획득 안내 anchor 누락: offer:offer-id".to_owned(),
                "판매 안내 anchor 누락: gem:B quest:q-none npc:VendorNpc".to_owned(),
            ]
        );
        let view = visible_steps(&guide, &Conditions::default(), Some(&build));
        assert!(attached(&view).is_empty());
    }

    #[test]
    fn optional_quest_step_is_not_hidden_or_skipped_by_purchase_lines() {
        let (slot, pob, mut pack) = setup(&["A"]);
        vendor(&mut pack, "A", "q-none", 2);
        let mut guide = fixture_guide();
        {
            let step = step_mut(&mut guide, "a1-004");
            assert!(step.optional && step.reward_offers.is_empty());
            step.quest = Some(QuestId::from("q-none"));
        }
        let build = acquire::plan(&slot, &pob, &pack);
        let view = visible_steps(&guide, &Conditions::default(), Some(&build));
        let step = view
            .iter()
            .find(|visible| visible.step.id.as_str() == "a1-004")
            .unwrap();
        assert!(!step.skipped);
        assert_eq!(attached(&view), owned(&[("a1-004", &["A"])]));
        let empty = BuildPlan::default();
        let bare = visible_steps(&guide, &Conditions::default(), Some(&empty));
        assert!(
            bare.iter()
                .any(|v| v.step.id.as_str() == "a1-004" && !v.skipped)
        );
    }

    #[test]
    fn duplicate_quest_steps_use_only_the_first_in_guide_order() {
        let (slot, pob, mut pack) = setup(&["A"]);
        vendor(&mut pack, "A", "q-none", 2);
        let mut guide = fixture_guide();
        let last = last_step_id(&guide);
        assert_ne!(last, "a1-003");
        set_quest(&mut guide, "a1-003", "q-none");
        set_quest(&mut guide, &last, "q-none");
        let build = acquire::plan(&slot, &pob, &pack);
        let view = visible_steps(&guide, &Conditions::default(), Some(&build));
        assert_eq!(attached(&view), owned(&[("a1-003", &["A"])]));
        assert!(step_lines(&view, &last).is_empty());
        assert!(validate_acquire_anchors(&guide, &build).is_empty());
    }

    #[test]
    fn quest_anchor_is_the_first_visible_step() {
        let (slot, pob, mut pack) = setup(&["A"]);
        vendor(&mut pack, "A", "q-none", 2);
        let mut guide = fixture_guide();
        set_quest(&mut guide, "a1-005", "q-none");
        set_quest(&mut guide, "a1-006", "q-none");
        let build = acquire::plan(&slot, &pob, &pack);
        for (league_start, expected) in [(true, "a1-006"), (false, "a1-005")] {
            let conditions = Conditions {
                league_start,
                ..Conditions::default()
            };
            let view = visible_steps(&guide, &conditions, Some(&build));
            assert_eq!(attached(&view), owned(&[(expected, &["A"])]));
        }
        assert!(validate_acquire_anchors(&guide, &build).is_empty());
    }

    #[test]
    fn real_guide_mercy_mission_keeps_the_flask_with_or_without_a_support_gem() {
        const SUPPORT: &str = "Metadata/Items/Gems/SupportGemStormBarrier";
        let guide = repo_guide();
        let pack = pack();
        let witch = |gem: &str| {
            let (slot, pob) = pob_for("Metadata/Characters/Int/Int", &[GemId::from(gem)]);
            acquire::plan(&slot, &pob, &pack)
        };
        let without = witch("Metadata/Items/Gems/SkillGemFreezingPulse");
        let with = witch(SUPPORT);
        let quest = QuestId::from("a1q5");
        let mission = |v: &VisibleStep<'_>| v.step.quest.as_ref() == Some(&quest);

        for (build, expected) in [(Some(&without), 0), (Some(&with), 1), (None, 0)] {
            let view = visible_steps(&guide, &Conditions::default(), build);
            let island = view
                .iter()
                .position(|v| v.page.area.as_str() == "1_1_2a")
                .expect("리그 시작 경로의 물결 섬");
            let turn_in = page(&view, island).end;
            let town = &view[page(&view, turn_in)];
            assert_eq!(town[0].page.area.as_str(), "1_1_town", "물결 섬 귀환지");

            let mut flasks = 0;
            for v in town.iter().filter(|v| mission(v)) {
                let pieces = parse_template(&v.step.text).unwrap();
                let text: String = render_spans(&pieces, &v.step.refs, &pack)
                    .into_iter()
                    .map(|s| s.text)
                    .collect();
                assert!(!v.skipped, "귀환 후 ‘{text}’ 안내가 흐려졌습니다");
                if text.contains("수은 플라스크") {
                    assert!(
                        text.contains("네사") && text.contains("자비로운 임무"),
                        "{text}"
                    );
                    flasks += 1;
                }
            }
            assert_eq!(flasks, 1, "네사의 수은 플라스크 안내 횟수");

            let gems = town
                .iter()
                .flat_map(|v| v.acquisition_lines())
                .filter(|line| line.source == Source::Quest && line.gem.as_str() == SUPPORT);
            assert_eq!(gems.count(), expected);
        }

        let alt = Conditions {
            league_start: false,
            ..Conditions::default()
        };
        let view = visible_steps(&guide, &alt, Some(&with));
        assert!(!view.iter().any(mission));
    }

    #[test]
    fn skipped_library_excludes_siosa_carryover() {
        use exile_core::{datapack::AreaEntry, guide::purchase_marker};

        let mut pack = pack();
        pack.names.areas.insert(
            "1_3_town".into(),
            AreaEntry {
                en: "The Sarn Encampment".into(),
                ko: "사안 야영지".into(),
                act: 3,
                is_town: true,
                level: None,
            },
        );
        let guide = repo_guide();
        let gems = [GemId::from("Metadata/Items/Gems/SkillGemShieldCharge")];
        let (mut slot, pob) = pob_for("Metadata/Characters/Int/Int", &gems);
        for (league_start, library, expected_area) in [
            (true, false, None),
            (true, true, Some("1_3_17_1")),
            (false, false, Some("1_3_town")),
        ] {
            slot.conditions.league_start = league_start;
            slot.conditions.library = library;
            let build = acquire::plan(&slot, &pob, &pack);
            let view = visible_steps(&guide, &slot.conditions, Some(&build));
            let area = purchase_marker(&view, &build, &pack.names.areas, 3).map(|i| {
                assert!(!view[i].skipped);
                view[i].page.area.as_str()
            });
            assert_eq!(area, expected_area);
            assert_eq!(
                build.vendor_targets(3).contains(&gems[0]),
                expected_area.is_some()
            );
            assert_eq!(build.vendor_targets(6), gems);
        }

        slot.conditions = Conditions::default();
        slot.gem_choices.insert(gems[0].clone(), GemChoice::Act(3));
        assert_eq!(acquire::plan(&slot, &pob, &pack).vendor_targets(3), gems);
    }

    #[test]
    fn real_guide_a6q4_vendor_gem_attaches_to_the_act_6_quest_step() {
        let (slot, pob, mut pack) = setup(&[ABSOLUTION]);
        vendor(&mut pack, ABSOLUTION, "a6q4", 6);
        pack.vendor.as_mut().unwrap().rewards[0].npc = NpcId::from(LILLY);
        let guide = repo_guide();
        let build = acquire::plan(&slot, &pob, &pack);
        assert!(build.lines_by_offer.is_empty());
        let view = visible_steps(&guide, &Conditions::default(), Some(&build));
        assert_eq!(attached(&view), owned(&[(A6_STEP, &[ABSOLUTION])]));
        let lines = step_lines(&view, A6_STEP);
        assert_eq!(
            (lines[0].source, &lines[0].npc),
            (Source::Vendor, &NpcId::from(LILLY))
        );
        assert!(validate_acquire_anchors(&guide, &build).is_empty());
    }

    #[test]
    fn approved_pack_a6q4_vendor_gems_land_on_the_act_6_quest_step() {
        let expected: Vec<GemId> =
            serde_json::from_str(include_str!("../fixtures/acquire/a6q4-witch.json")).unwrap();
        assert_eq!(check_a6q4_step(&pack()), expected);
        if let Some(dir) = std::env::var_os("EXILE_APPROVED_PACK_DIR") {
            let approved = DataPack::load(Path::new(&dir), Game::Poe1).unwrap();
            check_a6q4_step(&approved);
        }
    }

    fn check_a6q4_step(pack: &DataPack) -> Vec<GemId> {
        let a6q4 = QuestId::from("a6q4");
        assert!(
            pack.quest_rewards
                .offers
                .values()
                .all(|offer| offer.quest != a6q4)
        );
        let mut gems: Vec<GemId> = pack
            .vendor
            .as_ref()
            .unwrap()
            .rewards
            .iter()
            .filter(|reward| reward.quest == a6q4)
            .map(|reward| reward.gem.clone())
            .collect();
        gems.sort();
        gems.dedup();
        assert!(!gems.is_empty());
        let (slot, pob) = pob_for("Metadata/Characters/Int/Int", &gems);
        let build = acquire::plan(&slot, &pob, pack);
        let expected: Vec<_> = build
            .gems
            .values()
            .filter(|gem| {
                gem.selected
                    .as_ref()
                    .is_some_and(|c| c.source == Source::Vendor && c.quest == a6q4)
            })
            .map(|gem| gem.gem.clone())
            .collect();
        assert!(!expected.is_empty());
        let guide = repo_guide();
        let view = visible_steps(&guide, &Conditions::default(), Some(&build));
        let lines = step_lines(&view, A6_STEP);
        let actual: Vec<_> = lines.iter().map(|line| line.gem.clone()).collect();
        assert_eq!(actual, expected);
        assert!(
            lines
                .iter()
                .all(|line| { line.source == Source::Vendor && line.npc == NpcId::from(LILLY) })
        );
        let diagnostics = validate_acquire_anchors(&guide, &build);
        assert_eq!(
            diagnostics.iter().filter(|d| d.contains("a6q4")).count(),
            0,
            "{diagnostics:?}"
        );
        actual
    }
}

#[test]
fn vendor_order_uses_npc_before_display_anchor() {
    let (slot, pob, mut pack) = setup(&["A"]);
    quest(&mut pack, "a-anchor", "first", 1, &[]);
    quest(&mut pack, "z-anchor", "second", 1, &[]);
    vendor(&mut pack, "A", "first", 1);
    vendor(&mut pack, "A", "second", 1);
    let rewards = &mut pack.vendor.as_mut().unwrap().rewards;
    rewards[0].npc = "Z".into();
    rewards[1].npc = "A".into();
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.gems[&GemId::from("A")].selected.as_ref().unwrap().npc,
        NpcId::from("A")
    );
    assert_eq!(
        build.lines_by_offer[&OfferId::from("z-anchor")][0].gem,
        GemId::from("A")
    );
}
