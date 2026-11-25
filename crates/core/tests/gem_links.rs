use std::fs;
use std::path::Path;

use exile_core::datapack::DataPack;
use exile_core::gem_links::{LinksError, links_for};
use exile_core::ids::GemId;
use exile_core::pob::{Pob, PobGem, xml};

const ADDED_LIGHTNING: &str = "Metadata/Items/Gems/SupportGemAddedLightningDamage";
const ADDED_COLD: &str = "Metadata/Items/Gems/SupportGemAddedColdDamage";
const KINETIC_BOLT: &str = "Metadata/Items/Gems/SkillGemKineticBolt";
const FLAME_WALL: &str = "Metadata/Items/Gems/SkillGemFlameWall";
const PRISMATIC_BURST: &str = "Metadata/Items/Gems/SupportGemPrismaticBurst";

fn fixed_build() -> Pob {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let pack = DataPack::load(&fixtures.join("datapack-mini")).unwrap();
    let xml = fs::read_to_string(fixtures.join("pob/fixed_build.xml"))
        .unwrap()
        .replace("\r\n", "\n");
    xml::parse_xml(xml.as_bytes(), &pack).unwrap()
}

fn selected(index: usize) -> [bool; 9] {
    let mut selection = [false; 9];
    selection[index] = true;
    selection
}

#[test]
fn returns_enabled_groups_containing_gem_in_document_order() {
    let links = links_for(&fixed_build(), &[true; 9], &ADDED_LIGHTNING.into()).unwrap();
    assert_eq!(
        links
            .iter()
            .map(|group| (group.set_title.as_str(), group.label.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Level 1-12", "Get added damage when avaible"),
            ("Level 1-12", ""),
            ("Level 12-34 (first lab)", ""),
            ("Before Swap Level 55 (second lab)", ""),
        ],
    );
}

#[test]
fn only_selected_sets_are_searched() {
    let links = links_for(&fixed_build(), &selected(3), &ADDED_LIGHTNING.into()).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].set_title, "Before Swap Level 55 (second lab)");
    assert_eq!(
        links[0]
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
fn disabled_groups_and_disabled_gems_are_skipped() {
    let mut pob = fixed_build();
    let select = selected(0);
    let links = links_for(&pob, &select, &KINETIC_BOLT.into()).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].gems.len(), 3);
    assert!(
        links_for(&pob, &select, &PRISMATIC_BURST.into())
            .unwrap()
            .is_empty()
    );
    pob.skill_sets[0].groups[0].enabled = false;
    assert!(
        links_for(&pob, &select, &KINETIC_BOLT.into())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn identical_groups_across_sets_are_listed_once() {
    let mut pob = fixed_build();
    assert_eq!(
        links_for(&pob, &selected(1), &FLAME_WALL.into()).unwrap()[0].set_title,
        "Level 12-34 (first lab)"
    );
    let links = links_for(&pob, &[true; 9], &FLAME_WALL.into()).unwrap();
    assert_eq!(
        links
            .iter()
            .map(|group| (group.set_title.as_str(), group.gems.len()))
            .collect::<Vec<_>>(),
        [("Level 1-12", 1), ("Before Swap Level 55 (second lab)", 2)],
    );

    // 링크 순서가 같아도 라벨이 다르면 별도 묶음이다.
    pob.skill_sets[1].groups[3].label = "합성 라벨".into();
    let links = links_for(&pob, &[true; 9], &FLAME_WALL.into()).unwrap();
    assert_eq!(links.len(), 3);
    assert_eq!(links[1].label, "합성 라벨");
}

#[test]
fn unresolved_names_distinguish_otherwise_identical_links() {
    let mut pob = fixed_build();
    let groups = &mut pob.skill_sets[0].groups;
    let mut first = groups[0].clone();
    first.gems.truncate(1);
    first.gems.push(PobGem {
        name_spec: "A".into(),
        enabled: true,
        gem: None,
        xml_gem_id: None,
    });
    let mut second = first.clone();
    second.gems[1].name_spec = "B".into();
    *groups = vec![first.clone(), second, first];
    let links = links_for(&pob, &selected(0), &KINETIC_BOLT.into()).unwrap();
    assert_eq!(
        links
            .iter()
            .map(|g| g.gems[1].name_spec.as_str())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
}

#[test]
fn target_flag_marks_queried_gem() {
    let links = links_for(&fixed_build(), &selected(0), &ADDED_LIGHTNING.into()).unwrap();
    assert_eq!(
        links[0]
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
fn selection_errors() {
    let pob = fixed_build();
    let gem = ADDED_LIGHTNING.into();
    assert_eq!(
        links_for(&pob, &[true; 3], &gem),
        Err(LinksError::SelectionMismatch {
            expected: 9,
            actual: 3
        })
    );
    assert_eq!(
        links_for(&pob, &[false; 9], &gem),
        Err(LinksError::NoneSelected)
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
        name_spec: name.into(),
        xml_gem_id: None,
        gem: id.map(GemId::from),
        enabled: true,
    }));
    let links = links_for(&pob, &selected(0), &KINETIC_BOLT.into()).unwrap();
    assert_eq!(
        links[0].gems[3..]
            .iter()
            .map(|gem| (gem.gem.as_ref().map(GemId::as_str), gem.name_spec.as_str()))
            .collect::<Vec<_>>(),
        extras,
    );
    for id in extras.into_iter().filter_map(|(id, _)| id) {
        let links = links_for(&pob, &selected(0), &id.into()).unwrap();
        assert_eq!(links.len(), 1, "{id}");
    }
}
