use std::path::PathBuf;

use exile_core::{
    datapack::DataPack,
    guide::Bandit,
    ids::{ClassId, GemId},
    pob::{self, Pob, SkillSet},
    state::{GemChoice, PobRaw, SlotState, initial_skill_selection, validate_skill_selection},
};

fn pob_with_ids(ids: &[u32], active: Option<u32>) -> Pob {
    Pob {
        class: ClassId::from("Witch"),
        ascendancy: None,
        bandit: Bandit::None,
        active_skill_set: active,
        skill_sets: ids
            .iter()
            .map(|&id| SkillSet {
                id,
                title: String::new(),
                groups: Vec::new(),
            })
            .collect(),
        active_spec: None,
        specs: Vec::new(),
        warnings: Vec::new(),
    }
}

#[test]
fn gem_choice_skip_roundtrips_explicitly() {
    let mut slot = SlotState::default();
    slot.gem_choices
        .insert(GemId::from("Fireball"), GemChoice::Skip);
    let json = serde_json::to_value(&slot).unwrap();
    assert_eq!(
        json["gem_choices"]["Fireball"],
        serde_json::json!({"skip":true})
    );
    assert_eq!(serde_json::from_value::<SlotState>(json).unwrap(), slot);
}

#[test]
fn act_and_skip_together_are_rejected() {
    for json in [r#"{"act":2,"skip":true}"#, r#"{"skip":true,"act":2}"#] {
        assert!(serde_json::from_str::<GemChoice>(json).is_err(), "{json}");
    }
}

#[test]
fn invalid_act_is_not_a_skip_sentinel() {
    for json in [
        r#"{"act":0}"#,
        r#"{"act":11}"#,
        r#"{"act":255}"#,
        r#"{"act":-1}"#,
        r#"{"act":256}"#,
        r#"{"act":2.5}"#,
        r#"{"act":"2"}"#,
        r#"{"skip":false}"#,
        r#"{"skip":1}"#,
        r#"{"skip":null}"#,
        r#"{}"#,
        r#"null"#,
        r#""Skip""#,
        r#"{"Act":2}"#,
        r#"{"skip":true,"extra":1}"#,
        r#"{"act":2,"extra":1}"#,
        r#"{"act":2,"act":3}"#,
    ] {
        assert!(serde_json::from_str::<GemChoice>(json).is_err(), "{json}");
    }
    for act in [0, 11, 255] {
        assert!(serde_json::to_value(GemChoice::Act(act)).is_err());
    }
}

#[test]
fn valid_acts_roundtrip_and_absent_choice_is_automatic() {
    for act in 1..=10 {
        let json = serde_json::json!({"act":act});
        assert_eq!(serde_json::to_value(GemChoice::Act(act)).unwrap(), json);
        assert_eq!(
            serde_json::from_value::<GemChoice>(json).unwrap(),
            GemChoice::Act(act)
        );
    }
    let slot: SlotState =
        serde_json::from_value(serde_json::to_value(SlotState::default()).unwrap()).unwrap();
    assert!(!slot.gem_choices.contains_key(&GemId::from("Fireball")));
}

#[test]
fn invalid_explicit_slot_choice_errors_instead_of_becoming_skip() {
    for version in [1, 2] {
        for choice in [
            serde_json::json!({"act":0}),
            serde_json::json!({"skip":false}),
        ] {
            let mut json = serde_json::to_value(SlotState::default()).unwrap();
            json["format_version"] = serde_json::json!(version);
            json["gem_choices"]["Fireball"] = choice;
            assert!(serde_json::from_value::<SlotState>(json).is_err());
        }
    }
}

#[test]
fn active_id_one_selects_index_five() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let pack = DataPack::load(&root.join("datapack-mini")).unwrap();
    let pob = pob::parse(include_str!("fixtures/pob/fixed_build.xml"), &pack).unwrap();
    assert_eq!(
        pob.skill_sets.iter().map(|set| set.id).collect::<Vec<_>>(),
        [6, 7, 8, 4, 5, 1, 3, 2, 9]
    );
    assert_eq!(pob.active_skill_set, Some(1));
    assert_eq!(
        initial_skill_selection(&pob),
        [false, false, false, false, false, true, false, false, false]
    );
}

#[test]
fn selection_is_document_order_not_id_minus_one() {
    let pob = pob_with_ids(&[42, 8, 100], Some(8));
    assert_eq!(initial_skill_selection(&pob), [false, true, false]);
    assert!(validate_skill_selection(&[true, false, true], &pob).is_ok());
}

#[test]
fn missing_or_invalid_active_id_selects_first_without_gem_warning() {
    for active in [None, Some(1), Some(0)] {
        let pob = pob_with_ids(&[42, 8, 100], active);
        // Task 10 detects this None to show the non-gem import warning.
        assert_eq!(pob.active_skill_set_index(), None);
        assert_eq!(initial_skill_selection(&pob), [true, false, false]);
        assert!(pob.warnings.is_empty());
    }
    assert!(initial_skill_selection(&pob_with_ids(&[], None)).is_empty());
}

#[test]
fn all_false_selection_is_valid() {
    assert!(
        validate_skill_selection(&[false, false, false], &pob_with_ids(&[3, 1, 9], Some(1)))
            .is_ok()
    );
    assert!(validate_skill_selection(&[], &pob_with_ids(&[], None)).is_ok());
}

#[test]
fn wrong_selection_length_keeps_saved_values() {
    let pob = pob_with_ids(&[3, 1, 9], Some(1));
    for selection in [vec![], vec![true, false], vec![false; 4]] {
        let slot = SlotState {
            pob: Some(PobRaw {
                raw: " synthetic-export\n ".into(),
                imported_at: "unchanged".into(),
            }),
            skill_set_selection: selection,
            ..SlotState::default()
        };
        let before = slot.clone();
        let result = validate_skill_selection(&slot.skill_set_selection, &pob);
        assert!(result.is_err());
        assert!(!result.unwrap_err().is_empty());
        assert_eq!(slot, before);
    }
}
