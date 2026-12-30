use datapack_build::exceptions::{Exceptions, QuestRule};
use datapack_build::wiki::{CargoRow, WikiReport, map_rows};
use exile_core::datapack::{Classes, DataPack};

use super::mini_pack;

const BLIGHT: &str = "Metadata/Items/Gems/SkillGemBlight";

fn row() -> CargoRow {
    CargoRow {
        row_id: 1,
        wiki_page: "Blight".into(),
        metadata_id: Some(BLIGHT.into()),
        quest_id: Some("a1q1".into()),
        quest: "Enemy at the Gate".into(),
        act: Some(1),
        class_ids: String::new(),
        classes: String::new(),
        npc: Some("Nessa".into()),
    }
}

fn map(pack: &DataPack, rows: &[CargoRow], rules: &Exceptions) -> WikiReport {
    map_rows(
        rows,
        &pack.names,
        &pack.gems,
        &pack.quest_rewards,
        &Default::default(),
        rules,
        "2026-01-01T00:00:00Z",
    )
}

#[test]
fn an_explicit_all_classes_list_must_be_complete_and_consistent() {
    let pack = mini_pack();
    let names = "Marauder, Ranger, Witch, Duelist, Templar, Shadow, Scion";
    for classes in ["All", names] {
        let input = CargoRow {
            classes: classes.into(),
            ..row()
        };
        let report = map(&pack, &[input], &Exceptions::default());
        assert_eq!(report.vendor.rewards[0].classes, Classes::All);
    }
    for classes in ["All, Witch".to_string(), names.replace("Scion", "Unknown")] {
        let input = CargoRow { classes, ..row() };
        let report = map(&pack, &[input], &Exceptions::default());
        assert!(report.vendor.rewards.is_empty());
        assert_eq!(report.vendor.unresolved.len(), 1);
    }
}

#[test]
fn a_gem_requires_both_a_name_and_a_gem_record() {
    for missing_name in [true, false] {
        let mut pack = mini_pack();
        if missing_name {
            pack.names.gems.remove(&BLIGHT.into()).unwrap();
        } else {
            pack.gems.remove(&BLIGHT.into()).unwrap();
        }
        let report = map(&pack, &[row()], &Exceptions::default());
        assert!(report.vendor.rewards.is_empty());
        assert_eq!(report.vendor.unresolved.len(), 1);
        assert_eq!(report.matched_gems, 0);
    }
}

#[test]
fn skipping_a_quest_does_not_hide_the_same_gem_in_another_quest() {
    let skip = Exceptions {
        quest_rule: vec![QuestRule {
            quest: "a1q2".into(),
            gems: vec![],
            target_offer: None,
            skip: Some(true),
            reason: "Exclude this quest".into(),
            checked_on: "2026-01-01".into(),
        }],
        ..Exceptions::default()
    };
    let other = CargoRow {
        row_id: 2,
        quest_id: Some("a1q2".into()),
        quest: "The Caged Brute".into(),
        ..row()
    };
    let report = map(&mini_pack(), &[row(), other], &skip);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].rows, 1);
    assert_eq!(report.vendor.rewards.len(), 1);
    assert_eq!(report.vendor.rewards[0].quest.as_str(), "a1q1");
}
