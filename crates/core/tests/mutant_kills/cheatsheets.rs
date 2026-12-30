use exile_core::{
    cheatsheets::{RewardRank, SheetTab, filter_tab_rows, retain_typed_rows},
    typed_text::TypedText,
};

#[test]
fn only_the_three_recommended_rewards_have_numbered_labels() {
    assert_eq!(
        RewardRank::ALL.map(RewardRank::label),
        ["1순위", "2순위", "3순위", "기피"]
    );
}

#[test]
fn recommended_endgame_filter_keeps_the_selected_mechanic() {
    let rows = filter_tab_rows(SheetTab::EndgameMechanics, true, Some("탐험"), None);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "탐험");
}

#[test]
fn an_exchange_search_finds_gravicius_only_in_the_research_column() {
    let mut query = TypedText::default();
    for key in "ryghks".chars() {
        query.push(key);
    }
    assert_eq!(query.hangul(), "교환");
    let tab = SheetTab::Betrayal;
    for (division, found) in [("연구", true), ("수송", false), ("개입", false)] {
        let filter = Some(division);
        let mut rows = filter_tab_rows(tab, false, filter, None);
        retain_typed_rows(tab, &mut rows, filter, &query);
        assert_eq!(
            rows.iter().any(|row| row.subtitle == "Gravicius"),
            found,
            "{division}"
        );
    }
}
