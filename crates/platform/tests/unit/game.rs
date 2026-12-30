use std::path::Path;

#[cfg(windows)]
use exile_platform::elevation::{is_elevated, self_elevated};
use exile_platform::game::{exe_name_matches, find_game};

#[test]
fn exe_name_match_is_case_insensitive_basename() {
    let names = vec!["PathOfExile_KG.exe".to_string()];
    assert!(exe_name_matches(
        Path::new("C:/Games/POE/pathofexile_kg.EXE"),
        &names
    ));
    assert!(!exe_name_matches(
        Path::new("C:/PathOfExile_KG.exe/other.exe"),
        &names
    ));
}

#[test]
fn missing_game_is_none() {
    assert!(find_game(&["definitely-not-running-exile.exe".to_string()]).is_none());
}

#[cfg(windows)]
#[test]
fn self_elevation_consistent() {
    assert_eq!(is_elevated(std::process::id()).unwrap(), self_elevated());
}
