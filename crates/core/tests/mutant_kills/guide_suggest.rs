use exile_core::guide::suggest;

#[test]
fn area_suggestions_consider_both_translations_and_scale_with_query_length() {
    let areas = [
        ("1_1_1", "The Twilight Strand", "황혼의 해안"),
        ("1_1_2", "The Coast", "해안 지대"),
    ];
    assert_eq!(suggest("황혼의 해안", areas.into_iter()), ["1_1_1"]);
    assert_eq!(suggest("The Coastline", areas.into_iter()), ["1_1_2"]);
    assert!(suggest("The Coastlines", areas.into_iter()).is_empty());
}

#[test]
fn each_fire_symbol_counts_as_one_edit_at_the_three_character_limit() {
    let names = [
        ("fire-zone", "Burning Ground", "🔥🔥🔥🔥"),
        ("fire-trap", "Burning Trap", "🔥🔥🔥🔥🔥"),
    ];
    assert_eq!(suggest("🔥", names.into_iter()), ["fire-zone"]);
}

#[test]
fn a_single_digit_change_outranks_an_extra_sequence_of_repeated_digits() {
    let areas = [
        ("1_1_11_1", "The Cavern of Wrath", "진노의 암굴"),
        ("1_1_3", "The Mud Flats", "갯벌"),
    ];
    assert_eq!(suggest("1_1_1", areas.into_iter()), ["1_1_3", "1_1_11_1"]);
}
