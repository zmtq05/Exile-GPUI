use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use exile_core::datapack::{DataPack, GemKind};
use exile_core::game::Game;
use exile_core::gem_links::{LinkTarget, LinksError, links_for};
use exile_core::ids::GemId;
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

fn selected(index: usize) -> [bool; 9] {
    let mut selection = [false; 9];
    selection[index] = true;
    selection
}

#[test]
fn returns_enabled_groups_containing_gem_in_document_order() {
    let links = links_for(&fixed_build(), &[true; 9], &cut(ADDED_LIGHTNING), &PACK).unwrap();
    assert_eq!(
        links
            .iter()
            .map(|group| (group.set_title.as_ref(), group.label.as_str()))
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
    let links = links_for(&fixed_build(), &selected(3), &cut(ADDED_LIGHTNING), &PACK).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(
        links[0].set_title.as_ref(),
        "Before Swap Level 55 (second lab)"
    );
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
    let links = links_for(&pob, &select, &cut(KINETIC_BOLT), &PACK).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].gems.len(), 3);
    assert!(
        links_for(&pob, &select, &cut(PRISMATIC_BURST), &PACK)
            .unwrap()
            .is_empty()
    );
    pob.skill_sets[0].groups[0].enabled = false;
    assert!(
        links_for(&pob, &select, &cut(KINETIC_BOLT), &PACK)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn identical_groups_across_sets_are_listed_once() {
    let mut pob = fixed_build();
    assert_eq!(
        links_for(&pob, &selected(1), &cut(FLAME_WALL), &PACK).unwrap()[0]
            .set_title
            .as_ref(),
        "Level 12-34 (first lab)"
    );
    let links = links_for(&pob, &[true; 9], &cut(FLAME_WALL), &PACK).unwrap();
    assert_eq!(
        links
            .iter()
            .map(|group| (group.set_title.as_ref(), group.gems.len()))
            .collect::<Vec<_>>(),
        [("Level 1-12", 1), ("Before Swap Level 55 (second lab)", 2)],
    );

    pob.skill_sets[1].groups[3].label = "합성 라벨".into();
    let links = links_for(&pob, &[true; 9], &cut(FLAME_WALL), &PACK).unwrap();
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
        level: None,
        name_spec: "A".into(),
        enabled: true,
        gem: None,
        xml_gem_id: None,
    });
    let mut second = first.clone();
    second.gems[1].name_spec = "B".into();
    *groups = vec![first.clone(), second, first];
    let links = links_for(&pob, &selected(0), &cut(KINETIC_BOLT), &PACK).unwrap();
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
    let links = links_for(&fixed_build(), &selected(0), &cut(ADDED_LIGHTNING), &PACK).unwrap();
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
    let gem = cut(ADDED_LIGHTNING);
    assert_eq!(
        links_for(&pob, &[true; 3], &gem, &PACK),
        Err(LinksError::SelectionMismatch {
            expected: 9,
            actual: 3
        })
    );
    assert_eq!(
        links_for(&pob, &[false; 9], &gem, &PACK),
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
        level: None,
        name_spec: name.into(),
        xml_gem_id: None,
        gem: id.map(GemId::from),
        enabled: true,
    }));
    let links = links_for(&pob, &selected(0), &cut(KINETIC_BOLT), &PACK).unwrap();
    assert_eq!(
        links[0].gems[3..]
            .iter()
            .map(|gem| (gem.gem.as_ref().map(GemId::as_str), gem.name_spec.as_str()))
            .collect::<Vec<_>>(),
        extras,
    );
    for id in extras.into_iter().filter_map(|(id, _)| id) {
        let links = links_for(&pob, &selected(0), &cut(id), &PACK).unwrap();
        assert_eq!(links.len(), 1, "{id}");
    }
}

#[test]
fn poe2_cut_gem_filters_groups_and_marks_only_matching_gems() {
    const FIREBALL: &str = "Metadata/Items/Gems/SkillGemFireball";
    const ARCANE_SURGE: &str = "Metadata/Items/Gems/SupportGemArcaneSurge";
    let pack = poe2_pack();
    let build = pob::parse(POE2_XML, &pack).unwrap();
    let groups = links_for(&build, &[true, true], &cut(FIREBALL), &pack).unwrap();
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

    let links =
        |kind, selected| links_for(&build, selected, &LinkTarget::Uncut(kind), &pack).unwrap();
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
        let groups = links(kind, &[true, true]);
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
    assert!(links(GemKind::Support, &[false, true]).is_empty());
}

#[test]
fn seeded_groups_keep_first_occurrence_enabled_gems_and_shared_titles() {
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
        let mut expected = Vec::new();
        let mut seen = [false; 9];
        for (set_index, set) in pob.skill_sets.iter_mut().enumerate() {
            set.title = format!("세트 {set_index} {}", "제목".repeat(256));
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
                    expected.push((set_index, group.label.clone()));
                }
                set.groups.push(group);
            }
        }
        let links = links_for(&pob, &[true, true], &cut(ADDED_LIGHTNING), &PACK)
            .unwrap_or_else(|error| panic!("seed={seed:#x} step=64: {error:?}"));
        assert_eq!(links.len(), expected.len(), "seed={seed:#x} step=64");
        let mut titles = [None, None];
        for (step, (link, (set_index, label))) in links.iter().zip(expected).enumerate() {
            let context = format!("seed={seed:#x} step={step}");
            assert_eq!(link.label, label, "{context}");
            assert_eq!(
                &*link.set_title, pob.skill_sets[set_index].title,
                "{context}"
            );
            assert_eq!(
                link.gems
                    .iter()
                    .map(|gem| (gem.name_spec.as_str(), gem.target))
                    .collect::<Vec<_>>(),
                [(KINETIC_BOLT, false), (ADDED_LIGHTNING, true)],
                "{context}"
            );
            let first = titles[set_index].get_or_insert(&link.set_title);
            assert!(std::sync::Arc::ptr_eq(first, &link.set_title), "{context}");
        }
    }
}
