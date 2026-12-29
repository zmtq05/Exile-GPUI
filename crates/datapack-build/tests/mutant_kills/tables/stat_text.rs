use std::fs;

use exile_core::anoints::{AnointDatabase, RECIPES_FILE};

use super::{TablesReport, build, raw_tables};

fn recipes(descriptions: &str) -> anyhow::Result<(AnointDatabase, TablesReport)> {
    let raw = raw_tables();
    let dir = raw.path().join("tables/StatDescriptions");
    fs::write(
        dir.join("passive_skill_stat_descriptions.csd"),
        descriptions,
    )?;
    fs::write(dir.join("stat_descriptions.csd"), "")?;
    let report = build(raw.path())?;
    let db = serde_json::from_slice(&fs::read(raw.path().join("out").join(RECIPES_FILE))?)?;
    Ok((db, report))
}

#[test]
fn an_empty_description_is_not_reported_as_an_english_fallback() {
    let (db, report) = recipes(
        r#"
description
1 dot_multiplier_+
1
# ""
description
1 attack_speed_+%
1
# "Attack speed {0}%"
"#,
    )
    .unwrap();
    assert_eq!(db.amulets[0].stats, ["Attack speed -5%"]);
    assert_eq!(report.english_fallback.len(), 1);
    assert!(report.english_fallback[0].contains("Attack speed -5%"));
}

#[test]
fn an_invalid_conversion_index_returns_a_build_error() {
    assert!(recipes("description\n1 dot_multiplier_+\n1\n# \"Damage {}\" double 2\n").is_err());
}

#[test]
fn anoint_descriptions_convert_each_value_before_filling_sequential_slots() {
    // 원본 Acrimony의 두 값은 15와 -5다.
    for (handlers, expected) in [
        ("double 1 negate_and_double 2", "30 / 10"),
        (
            "milliseconds_to_seconds_3dp 1 locations_to_metres 2",
            "0.015 / -0.5",
        ),
        ("divide_by_ten 1 divide_by_one_hundred 2", "1.5 / -0.05"),
    ] {
        let text = format!(
            "description\n2 dot_multiplier_+ attack_speed_+%\n1\n# # \"{{}} / {{}}\" {handlers}\n"
        );
        let (db, _) = recipes(&text).unwrap();
        assert_eq!(db.amulets[0].stats, [expected], "{handlers}");
    }
}
