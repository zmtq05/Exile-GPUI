use exile_core::{
    acquire::plan,
    datapack::{Classes, DataPack, VendorReward},
    guide::{Guide, purchase_marker, validate_acquire_anchors, visible_steps},
    ids::GemId,
    pob::{self, Pob},
    state::{GemChoice, SlotState, initial_skill_selection},
};

use super::{first_act, mini_pack};

const BLIGHT: &str = "Metadata/Items/Gems/SkillGemBlight";

fn blight_build() -> (SlotState, Pob, DataPack) {
    let mut pack = mini_pack();
    let pob = pob::parse(
        r#"<PathOfBuilding><Build className="Witch"/>
        <Skills><SkillSet id="1"><Skill><Gem nameSpec="Blight"/></Skill></SkillSet></Skills>
        </PathOfBuilding>"#,
        &pack,
    )
    .unwrap();
    let slot = SlotState {
        skill_set_selection: initial_skill_selection(&pob),
        ..SlotState::default()
    };
    for offer in pack.quest_rewards.offers.values_mut() {
        offer.choices.clear();
    }
    let vendor = pack.vendor.as_mut().unwrap();
    vendor.rewards.clear();
    vendor.unresolved.clear();
    (slot, pob, pack)
}

fn sale(quest: &str, npc: &str, act: u8) -> VendorReward {
    VendorReward {
        gem: BLIGHT.into(),
        quest: quest.into(),
        npc: npc.into(),
        act,
        classes: Classes::All,
    }
}

#[test]
fn another_gem_at_the_same_vendor_cannot_cover_a_missing_quest_step() {
    let (slot, mut pob, mut pack) = blight_build();
    let flame_wall = GemId::from("Metadata/Items/Gems/SkillGemFlameWall");
    pob.skill_sets[0].groups[0].gems.push(pob::PobGem {
        name_spec: "Flame Wall".into(),
        gem: Some(flame_wall.clone()),
        enabled: true,
        level: None,
        xml_gem_id: None,
    });
    pack.vendor.as_mut().unwrap().rewards = vec![
        VendorReward {
            gem: flame_wall,
            ..sale("a1q1", "Nessa", 1)
        },
        sale("shop-only", "Nessa", 1),
    ];
    let build = plan(&slot, &pob, &pack);
    let mut guide = Guide::new(vec![first_act()]);
    let missing = validate_acquire_anchors(&guide, &build);
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert!(missing[0].contains(BLIGHT));
    assert!(missing[0].contains("shop-only"));

    guide.files[0].sections[0].pages[1].steps[1].quest = Some("shop-only".into());
    assert!(validate_acquire_anchors(&guide, &build).is_empty());
}

#[test]
fn another_shop_in_the_same_act_cannot_move_the_purchase_marker() {
    let (slot, pob, mut pack) = blight_build();
    pack.vendor.as_mut().unwrap().rewards = vec![
        sale("a1q1", "Metadata/NPC/Act1/Tarkleigh", 1),
        sale("a1q4", "Metadata/NPC/Act1/Nessa", 1),
    ];
    let build = plan(&slot, &pob, &pack);
    let mut file = first_act();
    let shop = &mut file.sections[0].pages[1].steps[1];
    shop.quest = Some("a1q4".into());
    shop.reward_offers = vec!["a1q4".into()];
    let guide = Guide::new(vec![file]);
    let view = visible_steps(&guide, &slot.conditions, Some(&build));
    let marker = purchase_marker(&view, &build, &pack.names.areas, 1).unwrap();
    assert_eq!(view[marker].step.id.as_str(), "a1-004");
    assert!(
        view.iter()
            .find(|s| s.step.id.as_str() == "a1-003")
            .unwrap()
            .skipped
    );
}

#[test]
fn planned_vendor_purchase_carries_forward_but_never_backwards() {
    let (mut slot, pob, mut pack) = blight_build();
    slot.gem_choices.insert(BLIGHT.into(), GemChoice::Act(2));
    pack.vendor.as_mut().unwrap().rewards = vec![
        sale("a1q1", "Nessa", 1),
        sale("a2q4", "Yeena", 2),
        sale("a3q1", "Clarissa", 3),
    ];
    let build = plan(&slot, &pob, &pack);
    assert!(build.vendor_targets(1).is_empty());
    assert_eq!(build.vendor_targets(2), [GemId::from(BLIGHT)]);
    assert_eq!(build.vendor_targets(3), [GemId::from(BLIGHT)]);
}

#[test]
fn skipping_the_only_available_gem_clears_the_availability_summary() {
    use exile_core::acquire::AvailabilityCounts;

    let (mut slot, pob, mut pack) = blight_build();
    pack.vendor
        .as_mut()
        .unwrap()
        .rewards
        .push(sale("a1q1", "Nessa", 1));
    assert_eq!(
        plan(&slot, &pob, &pack).availability_counts(),
        AvailabilityCounts {
            yes: 1,
            no: 0,
            unknown: 0
        }
    );
    slot.gem_choices.insert(BLIGHT.into(), GemChoice::Skip);
    assert_eq!(
        plan(&slot, &pob, &pack).availability_counts(),
        AvailabilityCounts::default()
    );
}

#[test]
fn restoring_a_vaal_alias_merges_acquisitions_and_preserves_the_base_choice() {
    use exile_core::{acquire::restore_gem_keys, datapack::NameEntry};

    let mut pack = mini_pack();
    let vaal = GemId::from("Metadata/Items/Gems/SkillGemVaalDomination");
    let base = GemId::from("Metadata/Items/Gems/SkillGemDominatingBlow");
    for (id, name) in [(&vaal, "Vaal Domination"), (&base, "Dominating Blow")] {
        let mut gem = pack.gems[&BLIGHT.into()].clone();
        gem.vaal = id == &vaal;
        pack.gems.insert(id.clone(), gem);
        pack.names.gems.insert(
            id.clone(),
            NameEntry {
                en: name.into(),
                ko: name.into(),
            },
        );
    }

    for direct in [None, Some(GemChoice::Act(4))] {
        let mut slot = SlotState {
            acquired: vec![vaal.clone(), BLIGHT.into(), base.clone()],
            ..SlotState::default()
        };
        slot.gem_choices.insert(vaal.clone(), GemChoice::Skip);
        if let Some(choice) = direct {
            slot.gem_choices.insert(base.clone(), choice);
        }
        restore_gem_keys(&mut slot, &pack);
        assert_eq!(slot.acquired, [base.clone(), BLIGHT.into()]);
        assert!(!slot.gem_choices.contains_key(&vaal));
        assert_eq!(slot.gem_choices[&base], direct.unwrap_or(GemChoice::Skip));

        let restored = slot.clone();
        restore_gem_keys(&mut slot, &pack);
        assert_eq!(slot, restored);
    }
}
