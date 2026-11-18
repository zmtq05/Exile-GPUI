use std::path::PathBuf;

use exile_core::{
    acquire::{self, Availability, Source},
    datapack::{Choice, Classes, DataPack, NameEntry, Offer, QuestEntry, Unresolved, VendorReward},
    guide::Bandit,
    ids::{ClassId, GemId, NpcId, OfferId, QuestId},
    pob::{self, Pob, PobGem, SkillGroup, SkillSet},
    state::{GemChoice, PobRaw, SlotState, initial_skill_selection},
};
use serde::Deserialize;

fn pack() -> DataPack {
    DataPack::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini"))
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
        class: ClassId::from("Witch"),
        ascendancy: None,
        bandit: Bandit::None,
        active_skill_set: Some(42),
        skill_sets: vec![SkillSet {
            id: 42,
            title: String::new(),
            groups: vec![SkillGroup {
                enabled: true,
                label: String::new(),
                slot: None,
                gems: gems
                    .iter()
                    .map(|&gem| PobGem {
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

// Catches incorrect class/source selection without deriving an oracle from plan().
#[test]
fn fixed_first_set_matches_human_expected() {
    let pack = pack();
    let pob = pob::parse(include_str!("fixtures/pob/fixed_build.xml"), &pack).unwrap();
    assert_eq!(pob.active_skill_set_index(), Some(5));
    assert_eq!(pob.skill_sets[0].id, 6);
    let slot = SlotState {
        skill_set_selection: vec![true, false, false, false, false, false, false, false, false],
        ..SlotState::default()
    };
    let expected: Vec<Expected> =
        serde_json::from_str(include_str!("fixtures/acquire/expected.json")).unwrap();
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(build.gems.len(), 11);
    assert_eq!(expected.len(), 11);
    for row in expected {
        let gem = &build.gems[&row.gem];
        let selected = gem.selected.as_ref().unwrap();
        let source = match row.source.as_str() {
            "quest" => Source::Quest,
            "vendor" => Source::Vendor,
            "unknown" => Source::Unknown,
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
                &selected.offer,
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
fn reward_offer_grants_only_one_choice() {
    let (slot, pob, mut pack) = setup(&["B", "A"]);
    quest(&mut pack, "shared", "quest", 1, &["B", "A"]);
    let build = acquire::plan(&slot, &pob, &pack);
    assert_eq!(
        build.gems[&GemId::from("A")]
            .selected
            .as_ref()
            .unwrap()
            .offer,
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
fn offer_conflict_uses_vendor_fallback() {
    let (slot, pob, mut pack) = setup(&["B", "A"]);
    quest(&mut pack, "shared", "quest", 1, &["B", "A"]);
    vendor(&mut pack, "B", "quest", 1);
    let build = acquire::plan(&slot, &pob, &pack);
    let selected = build.gems[&GemId::from("B")].selected.as_ref().unwrap();
    assert_eq!((selected.source, &selected.offer), (Source::Vendor, &None));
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
            .offer,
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
        (&selected.offer, &selected.quest, &selected.npc),
        (
            &Some(OfferId::from("a-offer")),
            &QuestId::from("quest"),
            &NpcId::from("A")
        )
    );
    assert_eq!(build.gems[&GemId::from("A")].candidates.len(), 2);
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
        (&selected.offer, &selected.quest),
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
    assert_eq!(gem.selected.as_ref().unwrap().offer, None);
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
    guide.files[0].sections[0].steps[0]
        .reward_offers
        .push("offer-id".into());
    assert!(validate_acquire_anchors(&guide, &acquire::plan(&slot, &pob, &pack)).is_empty());
    slot.acquired = vec!["A".into(), "B".into()];
    assert!(
        validate_acquire_anchors(&Guide::new(Vec::new()), &acquire::plan(&slot, &pob, &pack))
            .is_empty()
    );
}
