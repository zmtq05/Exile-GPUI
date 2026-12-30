use std::fs;

use datapack_build::exceptions::{EXCEPTIONS_PATH, load};

use super::mini_pack;

#[test]
fn loading_rules_applies_the_configured_quest_and_rejects_unknown_keys() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(EXCEPTIONS_PATH);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let rule = r#"
[[quest_rule]]
quest = "a1q2"
target_offer = "a1q2b"
reason = "Split the support gem reward"
checked_on = "2026-01-19"
"#;
    fs::write(&path, rule).unwrap();
    let rules = load(root.path()).unwrap();
    assert!(rules.validate(&mini_pack().names).is_empty());
    assert_eq!(rules.quest_rule.len(), 1);
    assert_eq!(rules.quest_rule[0].quest.as_str(), "a1q2");
    assert_eq!(
        rules.quest_rule[0].target_offer.as_ref().unwrap().as_str(),
        "a1q2b"
    );

    fs::write(path, format!("{rule}skipp = true\n")).unwrap();
    assert!(load(root.path()).is_err());
}

#[test]
fn a_real_calendar_date_still_requires_a_padded_month_and_day() {
    use datapack_build::exceptions::{Exceptions, ExtraArea};

    let pack = mini_pack();
    let validate = |date: &str| {
        Exceptions {
            extra_area: vec![ExtraArea {
                area: "1_1_1".into(),
                reason: "Include starting area".into(),
                checked_on: date.into(),
            }],
            ..Exceptions::default()
        }
        .validate(&pack.names)
    };
    assert!(validate("2026-03-09").is_empty());
    assert!(!validate("2026-3-09").is_empty());
    assert!(!validate("2026-03-9").is_empty());
}
