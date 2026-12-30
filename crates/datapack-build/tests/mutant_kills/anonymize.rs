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

#[test]
fn rejected_export_reports_how_many_distinct_names_remain_without_disclosing_them() {
    use std::{fs, process::Command};

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.txt");
    let export = dir.path().join("export.txt");
    let header = "2026/01/01 00:00:00 1 a [INFO Client 1]";
    let names = ["FixtureAlpha", "FixtureBeta"];
    let mut lines = String::new();
    for name in names {
        lines.push_str(&format!("{header} Generating level 5 area \"{name}\"\n"));
        lines.push_str(&format!("{header} : {name} 님이 지역에 들어왔습니다.\n"));
        lines.push_str(&format!("{header} : {name} 님이 지역에서 나갔습니다.\n"));
    }
    fs::write(&input, lines).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .arg("anonymize-log")
        .arg(&input)
        .arg(&export)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(!export.exists());
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(
        message
            .split(|c: char| !c.is_ascii_digit())
            .any(|n| n == "2"),
        "{message}"
    );
    for name in names {
        assert!(!message.contains(name));
        assert!(!String::from_utf8_lossy(&result.stdout).contains(name));
    }
}
