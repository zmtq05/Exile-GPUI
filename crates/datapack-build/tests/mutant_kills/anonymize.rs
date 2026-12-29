use datapack_build::anonymize::anonymize_range;

#[test]
fn only_the_selected_line_survives_between_two_allowed_events() {
    let event = |area| {
        format!("2026/01/01 00:00:00 1 a [DEBUG Client 1] Generating level 5 area \"{area}\"\n")
    };
    let input = [event("Before"), event("Selected"), event("After")].concat();

    assert_eq!(
        anonymize_range(&input, Some(2), Some(2)).unwrap(),
        event("Selected")
    );
}
