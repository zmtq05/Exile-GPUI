use exile_core::{
    progress::{Progress, StepPos},
    state::SlotState,
};

#[test]
fn a_saved_slot_keeps_the_last_area_and_the_guide_position_independently() {
    let step = StepPos {
        step: "a1-003".into(),
        act: 1,
    };
    for progress in [
        Progress {
            last_area: Some("1_1_town".into()),
            ..Progress::default()
        },
        Progress {
            display: step.clone(),
            max: step,
            ..Progress::default()
        },
    ] {
        let slot = SlotState {
            progress,
            ..SlotState::default()
        };
        let saved = serde_json::to_vec(&slot).unwrap();
        let reloaded: SlotState = serde_json::from_slice(&saved).unwrap();
        assert_eq!(reloaded.progress, slot.progress);
    }
}
