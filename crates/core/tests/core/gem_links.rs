use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use exile_core::datapack::{DataPack, GemKind, NameEntry};
use exile_core::game::Game;
use exile_core::gem_links::{LinkSet, LinkTarget, links_for};
use exile_core::ids::GemId;
use exile_core::item_text::{self, GemItem};
use exile_core::pob::{self, Pob, PobGem, xml};

use super::pob_import::{POE2_XML, poe2_pack};

const ADDED_LIGHTNING: &str = "Metadata/Items/Gems/SupportGemAddedLightningDamage";
const ADDED_COLD: &str = "Metadata/Items/Gems/SupportGemAddedColdDamage";
const KINETIC_BOLT: &str = "Metadata/Items/Gems/SkillGemKineticBolt";
const FLAME_WALL: &str = "Metadata/Items/Gems/SkillGemFlameWall";
const PRISMATIC_BURST: &str = "Metadata/Items/Gems/SupportGemPrismaticBurst";

static PACK: LazyLock<DataPack> = LazyLock::new(|| {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap()
});

fn fixed_build() -> Pob {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let xml = fs::read_to_string(fixtures.join("pob/fixed_build.xml"))
        .unwrap()
        .replace("\r\n", "\n");
    xml::parse_xml(xml.as_bytes(), &PACK).unwrap()
}

fn cut(id: &str) -> LinkTarget {
    LinkTarget::Cut(id.into())
}

fn summary(sets: &[LinkSet]) -> Vec<(usize, &str, usize)> {
    sets.iter()
        .flat_map(|set| {
            set.groups
                .iter()
                .map(|group| (set.set_index, group.label.as_str(), group.gems.len()))
        })
        .collect()
}

fn set_at(pob: &Pob, target: &LinkTarget, index: usize) -> LinkSet {
    links_for(pob, target, &PACK)
        .into_iter()
        .find(|set| set.set_index == index)
        .unwrap_or_else(|| panic!("세트 {index}"))
}

#[test]
fn every_set_with_the_gem_is_returned_in_document_order() {
    let pob = fixed_build();
    let sets = links_for(&pob, &cut(ADDED_LIGHTNING), &PACK);
    assert_eq!(
        sets.iter()
            .map(|set| (set.set_index, set.set_title.as_ref(), set.groups.len()))
            .collect::<Vec<_>>(),
        [
            (0, "Level 1-12", 2),
            (1, "Level 12-34 (first lab)", 1),
            (3, "Before Swap Level 55 (second lab)", 1),
        ],
    );
    for set in &sets {
        assert_eq!(
            &*set.set_title,
            pob.skill_sets[set.set_index].title.as_str()
        );
    }
    assert_eq!(
        sets[0]
            .groups
            .iter()
            .map(|group| group.label.as_str())
            .collect::<Vec<_>>(),
        ["Get added damage when avaible", ""],
    );
    assert_eq!(
        sets[2].groups[0]
            .gems
            .iter()
            .map(|gem| gem.name_spec.as_str())
            .collect::<Vec<_>>(),
        [
            "Power Siphon",
            "Sacred Wisps",
            "Increased Critical Damage",
            "Added Lightning Damage",
        ],
    );
}

#[test]
fn missing_gem_returns_no_sets() {
    let mut pob = fixed_build();
    assert!(links_for(&pob, &cut(PRISMATIC_BURST), &PACK).is_empty());
    pob.skill_sets.clear();
    assert!(links_for(&pob, &cut(ADDED_LIGHTNING), &PACK).is_empty());
}

#[test]
fn disabled_groups_and_disabled_gems_are_skipped() {
    let mut pob = fixed_build();
    let kinetic = set_at(&pob, &cut(KINETIC_BOLT), 0);
    assert_eq!(kinetic.groups.len(), 1);
    assert_eq!(kinetic.groups[0].gems.len(), 3);
    pob.skill_sets[0].groups[0].enabled = false;
    assert!(
        links_for(&pob, &cut(KINETIC_BOLT), &PACK)
            .iter()
            .all(|set| set.set_index != 0)
    );
}

#[test]
fn identical_groups_fold_within_a_set_but_stay_in_every_set() {
    let mut pob = fixed_build();
    assert_eq!(
        summary(&links_for(&pob, &cut(FLAME_WALL), &PACK)),
        [(0, "", 1), (1, "", 1), (3, "", 2)],
    );

    let flame_wall = pob.skill_sets[1].groups[3].clone();
    pob.skill_sets[0].groups.push(flame_wall.clone());
    pob.skill_sets[1].groups.push(flame_wall.clone());
    pob.skill_sets[2].groups.push(flame_wall.clone());
    pob.skill_sets[2].groups.push(flame_wall);
    assert_eq!(
        summary(&links_for(&pob, &cut(FLAME_WALL), &PACK)),
        [(0, "", 1), (1, "", 1), (2, "", 1), (3, "", 2),],
    );
}

#[test]
fn groups_in_other_slots_fold_unless_their_label_differs() {
    let mut pob = fixed_build();
    let mut booted = pob.skill_sets[1].groups[3].clone();
    booted.slot = Some("Boots".into());
    let mut labelled = booted.clone();
    labelled.slot = None;
    labelled.label = "합성 라벨".into();
    pob.skill_sets[1].groups.extend([booted, labelled]);
    assert_eq!(
        summary(&[set_at(&pob, &cut(FLAME_WALL), 1)]),
        [(1, "", 1), (1, "합성 라벨", 1),],
    );
}

#[test]
fn set_indexes_follow_the_document() {
    let sets = links_for(
        &fixed_build(),
        &cut("Metadata/Items/Gems/SupportGemArcaneSurge"),
        &PACK,
    );
    assert_eq!(
        summary(&sets),
        [
            (4, "If clear bad Multi proj", 5),
            (5, "", 6),
            (5, "", 4),
            (6, "", 6),
            (6, "", 2),
            (7, "", 6),
            (7, "", 2),
            (8, "", 6),
            (8, "", 2),
        ],
    );
    let early = &sets[1];
    assert_eq!(early.set_title.as_ref(), "Early Game");
    assert_eq!(
        early.groups[1]
            .gems
            .iter()
            .map(|gem| (gem.name_spec.as_str(), gem.target))
            .collect::<Vec<_>>(),
        [
            ("Orb of Storms", false),
            ("Power Charge On Critical", false),
            ("Arcane Surge", true),
            ("Flame Dash", false),
        ],
    );
}

#[test]
fn unresolved_names_distinguish_otherwise_identical_links() {
    let mut pob = fixed_build();
    let groups = &mut pob.skill_sets[0].groups;
    let mut first = groups[0].clone();
    first.gems.truncate(1);
    first.gems.push(PobGem {
        level: None,
        name_spec: "A".into(),
        enabled: true,
        gem: None,
        xml_gem_id: None,
    });
    let mut second = first.clone();
    second.gems[1].name_spec = "B".into();
    *groups = vec![first.clone(), second, first];
    let links = set_at(&pob, &cut(KINETIC_BOLT), 0);
    assert_eq!(
        links
            .groups
            .iter()
            .map(|g| g.gems[1].name_spec.as_str())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
}

#[test]
fn poe1_base_gem_finds_its_vaal_links_only_in_one_direction() {
    const HASTE: &str = "Metadata/Items/Gems/SkillGemHaste";
    const VAAL: &str = "Metadata/Items/Gems/SkillGemVaalHaste";
    const DURATION: &str = "Metadata/Items/Gems/SupportGemIncreasedDuration";
    let mut pack = PACK.clone();
    for (id, en) in [
        (HASTE, "Haste"),
        (VAAL, "Vaal Haste"),
        (DURATION, "More Duration Support"),
    ] {
        let mut entry = pack.gems[&GemId::from(KINETIC_BOLT)].clone();
        entry.vaal = id == VAAL;
        entry.support = id == DURATION;
        pack.gems.insert(id.into(), entry);
        pack.names.gems.insert(
            id.into(),
            NameEntry {
                en: en.into(),
                ko: en.into(),
            },
        );
    }
    let mut build = pob::parse(
        r#"<PathOfBuilding><Build className="Witch" ascendClassName="Elementalist" bandit="None"/>
        <Skills><SkillSet id="1">
            <Skill><Gem nameSpec="Vaal Haste"/><Gem nameSpec="More Duration Support"/></Skill>
            <Skill enabled="false"><Gem nameSpec="Vaal Haste"/></Skill>
        </SkillSet></Skills></PathOfBuilding>"#,
        &pack,
    )
    .unwrap();
    for (vaal, base) in [
        ("Vaal Domination", "Dominating Blow"),
        ("Vaal Impurity of Fire", "Purity of Fire"),
        ("Vaal Impurity of Ice", "Purity of Ice"),
        ("Vaal Impurity of Lightning", "Purity of Lightning"),
        ("Vaal Haste", "Haste"),
    ] {
        pack.names.gems.get_mut(&VAAL.into()).unwrap().en = vaal.into();
        pack.names.gems.get_mut(&HASTE.into()).unwrap().en = base.into();
        let sets = links_for(&build, &cut(HASTE), &pack);
        assert_eq!(summary(&sets), [(0, "", 2)], "{vaal}");
        assert!(sets[0].groups[0].gems[0].target);
    }
    let sets = links_for(&build, &cut(HASTE), &pack);
    assert_eq!(
        sets[0].groups[0]
            .gems
            .iter()
            .map(|g| (g.gem.as_ref().map(GemId::as_str), g.target))
            .collect::<Vec<_>>(),
        [(Some(VAAL), true), (Some(DURATION), false)]
    );
    assert!(links_for(&build, &cut(KINETIC_BOLT), &pack).is_empty());
    pack.meta.game = Game::Poe2;
    assert!(links_for(&build, &cut(HASTE), &pack).is_empty());
    pack.meta.game = Game::Poe1;
    build.skill_sets[0].groups[0].gems[0].gem = Some(HASTE.into());
    assert!(links_for(&build, &cut(VAAL), &pack).is_empty());
}

#[test]
fn target_flag_marks_queried_gem() {
    let links = set_at(&fixed_build(), &cut(ADDED_LIGHTNING), 0);
    assert_eq!(
        links.groups[0]
            .gems
            .iter()
            .map(|gem| {
                (
                    gem.gem.as_ref().map(GemId::as_str),
                    gem.name_spec.as_str(),
                    gem.target,
                )
            })
            .collect::<Vec<_>>(),
        [
            (Some(KINETIC_BOLT), "Kinetic Bolt", false),
            (Some(ADDED_LIGHTNING), "Added Lightning Damage", true),
            (Some(ADDED_COLD), "Added Cold Damage", false),
        ],
    );
}

#[test]
fn links_keep_unresolved_and_acquisition_excluded_gems() {
    let mut pob = fixed_build();
    let group = &mut pob.skill_sets[0].groups[0];
    let extras = [
        (Some("Metadata/Items/Gems/SkillGemFireball"), "Fireball"),
        (
            Some("Metadata/Items/Gems/SupportGemAdditionalLevel"),
            "Empower",
        ),
        (
            Some("Metadata/Items/Gems/SupportGemAdditionalQuality"),
            "Enhance",
        ),
        (
            Some("Metadata/Items/Gems/SupportGemAdditionalXP"),
            "Enlighten",
        ),
        (None, "Synthetic unknown gem"),
    ];
    group.gems.extend(extras.map(|(id, name)| PobGem {
        level: None,
        name_spec: name.into(),
        xml_gem_id: None,
        gem: id.map(GemId::from),
        enabled: true,
    }));
    let links = set_at(&pob, &cut(KINETIC_BOLT), 0);
    assert_eq!(
        links.groups[0].gems[3..]
            .iter()
            .map(|gem| (gem.gem.as_ref().map(GemId::as_str), gem.name_spec.as_str()))
            .collect::<Vec<_>>(),
        extras,
    );
    for id in extras.into_iter().filter_map(|(id, _)| id) {
        assert_eq!(set_at(&pob, &cut(id), 0).groups.len(), 1, "{id}");
    }
}

#[test]
fn poe2_cut_gem_filters_groups_and_marks_only_matching_gems() {
    const FIREBALL: &str = "Metadata/Items/Gems/SkillGemFireball";
    const ARCANE_SURGE: &str = "Metadata/Items/Gems/SupportGemArcaneSurge";
    let pack = poe2_pack();
    let build = pob::parse(POE2_XML, &pack).unwrap();
    let sets = links_for(&build, &cut(FIREBALL), &pack);
    assert_eq!(sets.len(), 1);
    let groups = &sets[0].groups;
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].label, "Fire damage");
    assert_eq!(
        groups[0]
            .gems
            .iter()
            .map(|gem| (gem.gem.as_ref().map(GemId::as_str), gem.target))
            .collect::<Vec<_>>(),
        [(Some(FIREBALL), true), (Some(ARCANE_SURGE), false)]
    );
}

#[test]
fn converted_penetration_supports_find_the_elemental_link() {
    let mut pack = poe2_pack();
    let mut gem = pack.gems[&GemId::from("Metadata/Items/Gems/SupportGemArcaneSurge")].clone();
    gem.kind = Some(GemKind::Support);
    let id = |element| format!("Metadata/Items/Gems/SupportGem{element}Penetration");
    for element in ["Cold", "Fire", "Lightning", "Elemental"] {
        let key = GemId::from(id(element).as_str());
        pack.gems.insert(key.clone(), gem.clone());
        pack.names.gems.insert(
            key,
            NameEntry {
                en: "Elemental Penetration".into(),
                ko: "원소 관통".into(),
            },
        );
    }
    let xml = format!(
        "<PathOfBuilding2><Build className='Witch'/><Skills><SkillSet id='1'><Skill active='true'><Gem nameSpec='Elemental Penetration' gemId='{}'/></Skill></SkillSet></Skills></PathOfBuilding2>",
        id("Elemental")
    );
    let build = pob::parse(&xml, &pack).unwrap();
    assert!(build.skill_sets[0].groups[0].enabled);
    assert_eq!(
        build.skill_sets[0].groups[0].gems[0]
            .gem
            .as_ref()
            .unwrap()
            .as_str(),
        id("Elemental")
    );
    let clip = "아이템 종류: 보조 젬\n아이템 희귀도: 젬\n원소 관통\n--------";
    let Some(GemItem::Cut(Some(copied))) = item_text::parse(clip, &pack).unwrap().gem else {
        panic!("원소 관통")
    };
    assert_eq!(copied.as_str(), id("Cold"));
    for element in ["Cold", "Fire", "Lightning", "Elemental"] {
        let sets = links_for(&build, &cut(&id(element)), &pack);
        assert_eq!(sets.len(), 1, "{element}");
        assert!(sets[0].groups[0].gems[0].target);
    }
    let mixed = xml.replace(
        "</SkillSet>",
        &format!(
            "<Skill active='true'><Gem nameSpec='Cold Penetration' gemId='{}'/></Skill></SkillSet>",
            id("Cold")
        ),
    );
    let mixed = pob::parse(&mixed, &pack).unwrap();
    let set = &mixed.skill_sets[0];
    assert_eq!(set.groups[1].gems[0].gem.as_ref(), Some(&copied));
    let cut_set = |eligible| {
        exile_core::gem_cut::for_set(
            set,
            GemKind::Support,
            &pack,
            std::slice::from_ref(&copied),
            None,
            eligible,
        )
        .unwrap()
    };
    assert!(
        cut_set(false)
            .groups
            .iter()
            .all(|group| group.gems[0].acquired)
    );
    assert!(cut_set(true).groups.is_empty());
    assert_eq!(
        links_for(&mixed, &cut(&id("Fire")), &pack)[0].groups.len(),
        1
    );
    pack.names.gems.get_mut(&copied).unwrap().en = "Cold Penetration".into();
    assert!(links_for(&build, &LinkTarget::Cut(copied), &pack).is_empty());
}

#[test]
fn poe2_copied_gem_prefers_the_regular_link_over_a_lower_level_unique_skill() {
    const REGULAR: &str = "Metadata/Items/Gems/SkillGemHeraldOfIce";
    const UNIQUE: &str = "Metadata/Items/Gems/UniqueSkillGemHeraldOfIce";
    let mut pack = poe2_pack();
    pack.quest_rewards.offers.clear();
    pack.vendor = None;
    let name = pack.names.gems[&GemId::from(REGULAR)].clone();
    pack.names.gems.insert(UNIQUE.into(), name);
    let mut gem = pack.gems[&GemId::from(REGULAR)].clone();
    gem.kind = Some(GemKind::Spirit);
    for (id, level) in [(REGULAR, 11), (UNIQUE, 1)] {
        gem.required_level = level;
        pack.gems.insert(id.into(), gem.clone());
    }

    let xml = format!(
        "<PathOfBuilding2><Build className='Witch'/><Skills><SkillSet id='1'>\
         <Skill active='true' label='일반'><Gem nameSpec='Herald of Ice' gemId='{REGULAR}'/></Skill>\
         <Skill active='true' label='고유'><Gem nameSpec='Herald of Ice' gemId='{UNIQUE}'/></Skill>\
         </SkillSet></Skills></PathOfBuilding2>"
    );
    let build = pob::parse(&xml, &pack).unwrap();
    let clip = "아이템 종류: 스킬 젬\n아이템 희귀도: 젬\n얼음의 전령\n--------";
    let check = |pack: &DataPack, expected: &str, label: &str| {
        let Some(GemItem::Cut(Some(id))) = item_text::parse(clip, pack).unwrap().gem else {
            panic!("얼음의 전령 젬을 찾을 수 없습니다");
        };
        assert_eq!(id.as_str(), expected);
        assert_eq!(pob::gems::resolve("Herald of Ice", pack), Some(id.clone()));
        assert_eq!(
            summary(&links_for(&build, &LinkTarget::Cut(id), pack)),
            [(0, label, 1)]
        );
    };
    check(&pack, REGULAR, "일반");
    pack.gems.remove(&GemId::from(REGULAR));
    check(&pack, UNIQUE, "고유");
}

#[test]
fn poe2_uncut_gem_filters_groups_and_highlights_every_active_gem_of_its_kind() {
    const FIREBALL: &str = "Metadata/Items/Gems/SkillGemFireball";
    const ARCANE_SURGE: &str = "Metadata/Items/Gems/SupportGemArcaneSurge";
    let mut pack = poe2_pack();
    for (id, kind) in [
        (FIREBALL, GemKind::Skill),
        (FLAME_WALL, GemKind::Spirit),
        (ARCANE_SURGE, GemKind::Support),
    ] {
        pack.gems.get_mut(&GemId::from(id)).unwrap().kind = Some(kind);
    }
    let mut build = pob::parse(POE2_XML, &pack).unwrap();
    let gems = &mut build.skill_sets[0].groups[0].gems;
    gems.swap(0, 1);
    gems.push(PobGem {
        level: None,
        name_spec: "Added Lightning Damage".into(),
        xml_gem_id: None,
        gem: Some(ADDED_LIGHTNING.into()),
        enabled: true,
    });

    for (kind, label, expected) in [
        (
            GemKind::Skill,
            "Fire damage",
            &[
                (Some(ARCANE_SURGE), false),
                (Some(FIREBALL), true),
                (Some(ADDED_LIGHTNING), false),
            ][..],
        ),
        (
            GemKind::Support,
            "Fire damage",
            &[
                (Some(ARCANE_SURGE), true),
                (Some(FIREBALL), false),
                (Some(ADDED_LIGHTNING), true),
            ][..],
        ),
        (
            GemKind::Spirit,
            "Burning area",
            &[(Some(FLAME_WALL), true), (None, false)][..],
        ),
    ] {
        let sets = links_for(&build, &LinkTarget::Uncut(kind), &pack);
        assert_eq!(sets.len(), 1, "{kind:?}");
        let groups = &sets[0].groups;
        assert_eq!(groups.len(), 1, "{kind:?}");
        assert_eq!(groups[0].label, label);
        assert_eq!(
            groups[0]
                .gems
                .iter()
                .map(|gem| (gem.gem.as_ref().map(GemId::as_str), gem.target))
                .collect::<Vec<_>>(),
            expected,
        );
    }
}

#[test]
fn seeded_groups_keep_first_occurrence_enabled_gems_per_set() {
    let mut pob = fixed_build();
    pob.skill_sets.truncate(2);
    let template = pob.skill_sets[0].groups[0].clone();
    let gem = |id: &str, enabled| PobGem {
        level: None,
        name_spec: id.into(),
        enabled,
        gem: Some(id.into()),
        xml_gem_id: None,
    };
    for seed in [0x5EED_2026, 0xC0DE_0001] {
        let mut rng = seed;
        let mut expected = [Vec::new(), Vec::new()];
        for (set_index, set) in pob.skill_sets.iter_mut().enumerate() {
            let mut seen = [false; 9];
            set.title = format!("세트 {set_index} {}", "제목".repeat(256)).into();
            set.groups.clear();
            for step in 0..64 {
                let random = super::xorshift64(&mut rng);
                let key = (random % 6) as usize + set_index * 3;
                let enabled = step < 3 || random & 0x100 != 0;
                let target_enabled = step < 3 || random & 0x200 != 0;
                let key = if step < 3 { set_index * 6 + step } else { key };
                let mut group = template.clone();
                group.label = format!("group-{key}");
                group.enabled = enabled;
                group.gems = vec![
                    gem(KINETIC_BOLT, true),
                    gem(ADDED_COLD, false),
                    gem(ADDED_LIGHTNING, target_enabled),
                ];
                if enabled && target_enabled && !std::mem::replace(&mut seen[key], true) {
                    expected[set_index].push(group.label.clone());
                }
                set.groups.push(group);
            }
        }
        let sets = links_for(&pob, &cut(ADDED_LIGHTNING), &PACK);
        assert_eq!(sets.len(), 2, "seed={seed:#x}");
        for (set, expected) in sets.iter().zip(&expected) {
            let context = format!("seed={seed:#x} set={}", set.set_index);
            assert_eq!(
                &*set.set_title,
                pob.skill_sets[set.set_index].title.as_str(),
                "{context}"
            );
            assert_eq!(
                set.groups
                    .iter()
                    .map(|group| group.label.as_str())
                    .collect::<Vec<_>>(),
                *expected,
                "{context}"
            );
            for group in &set.groups {
                assert_eq!(
                    group
                        .gems
                        .iter()
                        .map(|gem| (gem.name_spec.as_str(), gem.target))
                        .collect::<Vec<_>>(),
                    [(KINETIC_BOLT, false), (ADDED_LIGHTNING, true)],
                    "{context}"
                );
            }
        }
    }
}
