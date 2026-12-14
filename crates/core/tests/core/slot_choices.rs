use exile_core::{
    game::Game,
    guide::Bandit,
    ids::{ClassId, GemId},
    pob::{Pob, SkillSet, TreeSpec},
    state::{
        GemChoice, SlotState, initial_skill_selection, initial_tree_selection,
        validate_skill_selection, validate_tree_selection,
    },
};

fn pob_with_ids(ids: &[u32], active: Option<u32>) -> Pob {
    Pob {
        game: Game::Poe1,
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
    assert!(serde_json::to_value(GemChoice::Act(0)).is_err());
}

#[test]
fn valid_acts_roundtrip_and_absent_choice_is_automatic() {
    for act in [1, 2, 10, 11, 255] {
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
fn selection_is_document_order_not_id_minus_one() {
    let pob = pob_with_ids(&[42, 8, 100], Some(8));
    assert_eq!(initial_skill_selection(&pob), [true; 3]);
    assert!(validate_skill_selection(&[true, false, true], &pob).is_ok());
    for wrong_length in [0, 2, 4] {
        assert!(validate_skill_selection(&vec![false; wrong_length], &pob).is_err());
    }
}

#[test]
fn missing_or_invalid_active_id_does_not_limit_selection() {
    for active in [None, Some(1), Some(0)] {
        let pob = pob_with_ids(&[42, 8, 100], active);
        assert_eq!(initial_skill_selection(&pob), [true; 3]);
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

fn pob_with_trees(count: usize) -> Pob {
    let spec = TreeSpec {
        title: String::new(),
        tree_version: String::new(),
        nodes: Default::default(),
        mastery_effects: Default::default(),
        class_id: 0,
        ascendancy_id: 0,
    };
    Pob {
        specs: vec![spec; count],
        ..pob_with_ids(&[], None)
    }
}

#[test]
fn tree_selection_must_match_the_pob_tree_count() {
    let pob = pob_with_trees(3);
    assert_eq!(initial_tree_selection(&pob), [true; 3]);
    assert!(validate_tree_selection(&[false, true, false], &pob).is_ok());
    for wrong_length in [0, 2, 4] {
        assert!(validate_tree_selection(&vec![true; wrong_length], &pob).is_err());
    }
    assert!(validate_tree_selection(&[], &pob_with_trees(0)).is_ok());
}

/// A slot saved before `tree_selection` existed gets every tree checked once its PoB is known.
#[test]
fn legacy_slot_without_tree_selection_is_filled_once() {
    let mut json = serde_json::to_value(SlotState::default()).unwrap();
    json.as_object_mut().unwrap().remove("tree_selection");
    let mut slot: SlotState = serde_json::from_value(json).unwrap();
    assert!(slot.tree_selection_missing());
    assert!(
        serde_json::to_value(&slot)
            .unwrap()
            .get("tree_selection")
            .is_none(),
        "an unfilled legacy slot keeps the field absent"
    );

    slot.fill_missing_tree_selection(&pob_with_trees(2));
    assert!(!slot.tree_selection_missing());
    assert_eq!(slot.tree_selection, [true, true]);
    assert_eq!(
        serde_json::to_value(&slot).unwrap()["tree_selection"],
        serde_json::json!([true, true])
    );

    slot.tree_selection = vec![false, true];
    slot.fill_missing_tree_selection(&pob_with_trees(3));
    assert_eq!(
        slot.tree_selection,
        [false, true],
        "only the first fill applies"
    );
}

#[test]
fn gem_cut_filter_preference_defaults_off_and_round_trips_when_on() {
    let mut json = serde_json::to_value(SlotState::default()).unwrap();
    assert!(json.get("gem_cut_only_eligible").is_none());
    assert!(
        !serde_json::from_value::<SlotState>(json.clone())
            .unwrap()
            .gem_cut_only_eligible
    );

    json["gem_cut_only_eligible"] = serde_json::json!(true);
    let mut slot: SlotState = serde_json::from_value(json).unwrap();
    assert!(slot.gem_cut_only_eligible);
    assert_eq!(
        serde_json::to_value(&slot).unwrap()["gem_cut_only_eligible"],
        true
    );
    slot.gem_cut_only_eligible = false;
    assert!(
        serde_json::to_value(&slot)
            .unwrap()
            .get("gem_cut_only_eligible")
            .is_none()
    );
}

#[test]
fn explicit_tree_selection_is_never_replaced_even_when_invalid() {
    let mut json = serde_json::to_value(SlotState::default()).unwrap();
    json["tree_selection"] = serde_json::json!([false]);
    let mut slot: SlotState = serde_json::from_value(json).unwrap();
    assert!(!slot.tree_selection_missing());
    let pob = pob_with_trees(2);
    slot.fill_missing_tree_selection(&pob);
    assert_eq!(slot.tree_selection, [false]);
    assert!(validate_tree_selection(&slot.tree_selection, &pob).is_err());
}
