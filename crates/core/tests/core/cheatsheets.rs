use std::collections::HashSet;

use exile_core::cheatsheets::{Highlight, SheetTab, filter_rows, sheet};

#[test]
fn all_tabs_expose_complete_tables_in_tab_order() {
    for (tab, label, minimum) in [
        (SheetTab::Betrayal, "배신", 15),
        (SheetTab::Incursion, "침공", 10),
        (SheetTab::VendorRecipes, "상인 레시피", 10),
        (SheetTab::HeistExpedition, "강탈 · 탐험", 13),
    ] {
        let table = sheet(tab);
        assert!(SheetTab::ALL.contains(&tab));
        assert_eq!(tab.label(), label);
        assert_eq!(table.tab, tab);
        assert!(!table.title.is_empty() && !table.summary.is_empty());
        assert!(table.rows.len() >= minimum);
        let mut names = HashSet::new();
        for row in table.rows {
            assert!(names.insert(row.name));
            assert!(!row.name.is_empty() && !row.subtitle.is_empty());
            assert!(!row.cells.is_empty());
            assert!(
                row.cells
                    .iter()
                    .all(|cell| !cell.header.is_empty() && !cell.text.is_empty())
            );
        }
    }
    assert_eq!(
        SheetTab::ALL,
        [
            SheetTab::Betrayal,
            SheetTab::Incursion,
            SheetTab::VendorRecipes,
            SheetTab::HeistExpedition
        ]
    );
}

#[test]
fn betrayal_recommends_at_least_one_of_four_divisions_per_member() {
    for row in sheet(SheetTab::Betrayal).rows {
        assert_eq!(
            row.cells.iter().map(|cell| cell.header).collect::<Vec<_>>(),
            ["수송", "방어", "연구", "개입"]
        );
        assert!(
            row.cells
                .iter()
                .any(|cell| cell.highlight == Highlight::High)
        );
    }
}

#[test]
fn filter_matches_names_subtitles_headers_and_cell_text_ignoring_case_and_space() {
    let tab = SheetTab::Betrayal;
    assert_eq!(filter_rows(tab, " 그라 비시 우스 ")[0].name, "그라비시우스");
    assert_eq!(filter_rows(tab, " GrAv ICIuS ")[0].name, "그라비시우스");
    let rows = &sheet(tab).rows;
    assert_eq!(
        filter_rows(tab, " 연 구 ").as_slice(),
        rows.iter().collect::<Vec<_>>()
    );
    assert_eq!(filter_rows(tab, " 완성\t세트 ")[0].name, "그라비시우스");
    assert_eq!(
        filter_rows(tab, "\n\t \u{3000}").as_slice(),
        rows.iter().collect::<Vec<_>>()
    );
    assert!(filter_rows(tab, "unexpected entry").is_empty());
    assert!(filter_rows(SheetTab::VendorRecipes, "Gravicius").is_empty());
}
