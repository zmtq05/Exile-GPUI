use exile_core::{
    geometry::PhysicalRect,
    state::{AppState, load_or_default, save_atomic},
};

#[test]
fn saved_guide_geometry_round_trips_on_a_secondary_monitor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app_state.json");
    let window = PhysicalRect {
        x: -1580,
        y: -42,
        width: 630,
        height: 255,
    };
    let mut state = AppState::default();
    state.window_rects.insert("guide".into(), window.into());
    save_atomic(&path, &state).unwrap();

    let loaded = load_or_default::<AppState>(&path);
    let restored: PhysicalRect = loaded.value.window_rects["guide"].clone().into();
    assert_eq!(restored, window);
}

#[test]
fn empty_legacy_calibration_upgrades_but_grouped_entries_require_version_two() {
    use exile_core::state::calibration::Calibration;
    use serde_json::json;

    let read = |version, entries| {
        serde_json::from_value::<Calibration>(
            json!({"format_version": version, "entries": entries}),
        )
    };
    assert_eq!(read(1, json!({})).unwrap(), Calibration::default());
    assert!(read(1, json!({"vendor": []})).is_err());
    let current = read(2, json!({"vendor": []})).unwrap();
    assert!(current.entries["vendor"].is_empty());
}

#[test]
fn map_and_betrayal_presets_keep_independent_files() {
    use exile_core::state::{
        BetrayalPresets, DEFAULT_PRESET_ID, MapModPresets, betrayal_presets_path,
        map_mod_presets_path,
    };

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut maps = MapModPresets::default();
    let mut betrayal = BetrayalPresets::default();
    maps.rename(DEFAULT_PRESET_ID, "원소 반사").unwrap();
    betrayal.rename(DEFAULT_PRESET_ID, "중재").unwrap();
    save_atomic(&map_mod_presets_path(root), &maps).unwrap();
    save_atomic(&betrayal_presets_path(root), &betrayal).unwrap();

    assert_eq!(
        load_or_default::<MapModPresets>(&root.join("map_mod_presets.json")).value,
        maps
    );
    assert_eq!(
        load_or_default::<BetrayalPresets>(&root.join("betrayal_presets.json")).value,
        betrayal
    );
}

#[test]
fn renaming_a_preset_accepts_twenty_four_korean_characters_after_trimming() {
    use exile_core::state::{DEFAULT_PRESET_ID, MapModPresets, PresetError};

    let mut book = MapModPresets::default();
    let name = "지도".repeat(12);
    assert_eq!(
        book.rename(DEFAULT_PRESET_ID, &format!(" {name} ")),
        Ok(true)
    );
    assert_eq!(book.rename(DEFAULT_PRESET_ID, &name), Ok(false));
    assert_eq!(
        book.rename("removed", "새 이름"),
        Err(PresetError::NotFound)
    );
    assert_eq!(book.active().name, name);
}

#[test]
fn a_full_saved_preset_book_has_room_again_after_one_deletion() {
    use exile_core::state::{MapModPresets, PresetError};
    use serde_json::json;

    let mut saved = serde_json::to_value(MapModPresets::default()).unwrap();
    for number in 1..9 {
        saved["presets"].as_array_mut().unwrap().push(json!({
            "id": format!("p{number}"),
            "name": format!("지도 {number}"),
            "data": {},
        }));
    }
    let mut book: MapModPresets = serde_json::from_value(saved).unwrap();
    assert!(!book.can_add());
    assert_eq!(book.add("추가", Default::default()), Err(PresetError::Full));

    book.delete("p8").unwrap();
    assert!(book.can_add());
}
