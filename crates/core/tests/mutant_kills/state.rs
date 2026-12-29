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
