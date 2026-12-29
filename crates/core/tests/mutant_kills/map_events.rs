use exile_core::{log::LogEvent, map_events::MapEvents, settings::MapEventsSettings};

#[test]
fn map_events_identify_the_current_instance_by_seed_or_by_level_without_a_seed() {
    let mut events = MapEvents::default();
    let settings = MapEventsSettings::default();
    let area = |seed| LogEvent::AreaGenerated {
        area: "MapBeach".into(),
        seed,
        level: 81,
    };

    events.on_log(&area(Some(7)), &settings);
    assert!(events.is_current_area("MapBeach", Some(7), 83));
    assert!(!events.is_current_area("MapBeach", Some(8), 81));
    assert!(!events.is_current_area("MapDunes", Some(7), 81));

    events.on_log(&area(None), &settings);
    assert!(events.is_current_area("MapBeach", None, 81));
    assert!(!events.is_current_area("MapBeach", None, 83));
    assert!(!events.is_current_area("MapBeach", Some(7), 81));

    events.reset();
    assert!(!events.is_current_area("MapBeach", None, 81));
}
