use exile_core::lab::{
    Availability, Compass, Tracker, abbreviation, availability, is_compass_url, is_lab_area,
    is_lab_room, is_plaza, looks_like_compass_json, marker_rect, translate_room_name,
};

const ROOM: &str = "2_Labyrinth_MockRoom";
const TRIAL: &str = "2_Labyrinth_boss_1";
const PLAZA: &str = "Labyrinth_Airlock";
const HALL: &str = "가상 회랑";
const PASSAGE: &str = "가상 통로";
const TRIAL_NAME: &str = "지망자의 시험";

fn compass() -> Compass {
    Compass::parse(
        r#"{
            "difficulty":"Merciless", "date":"2030-02-03", "unused":true,
            "rooms":[
                {"id":"start", "name":"Estate Path", "x":"8", "y":4.5,
                 "exits":{"NW":"end","NE":10,"SW":"second","SE":"missing"}},
                {"id":"10", "name":"가상 회랑", "x":30, "y":"5", "exits":{"S":"start"}},
                {"id":"second", "name":"가상 회랑", "x":72, "y":6, "exits":{"E":"trial"}},
                {"id":"trial", "name":"Aspirant's Trial", "x":95, "y":6,
                 "exits":{"E":"end","W":"second"}},
                {"id":"end", "name":"가상 통로", "x":120, "y":7, "exits":{"E":20}},
                {"id":20, "name":"가상 회랑", "x":130, "y":7}
            ]
        }"#,
    )
    .unwrap()
}

#[test]
fn compass_parses_mixed_scalar_types_and_resolves_only_known_exits() {
    let compass = compass();
    assert_eq!(compass.difficulty, "Merciless");
    assert_eq!(compass.rooms[0].name, "사유지 보도");
    assert_eq!(compass.rooms[1].name, HALL);
    assert_eq!(compass.rooms[3].name, TRIAL_NAME);
    assert_eq!(compass.rooms[5].id, "20");
    assert_eq!(compass.rooms[0].exits, [1, 4, 2]);
    assert_eq!(compass.rooms[4].exits, [5]);
    assert_eq!(compass.rooms[1].exits, [0]);
    assert_eq!((compass.rooms[1].x, compass.rooms[1].y), (30.0, 5.0));
    assert_eq!(marker_rect(&compass.rooms[0], 0.5), (10.0, 26.25, 25.0));
    assert_eq!(
        translate_room_name("sAnItOrIuM ATrium"),
        Some("요양원 안마당")
    );
    assert_eq!(translate_room_name(HALL), None);
}

#[test]
fn compass_rejects_missing_data_and_invalid_coordinates() {
    for json in [
        r#"{"difficulty":"Normal"}"#,
        r#"{"difficulty":"Normal","rooms":[]}"#,
        r#"{"rooms":[{"id":1,"name":"Hall","x":0,"y":0}]}"#,
        r#"{"difficulty":"","rooms":[{"id":1,"name":"Hall","x":0,"y":0}]}"#,
        r#"{"difficulty":"Normal","rooms":[{"id":1,"name":"Hall","x":"NaN","y":0}]}"#,
    ] {
        assert!(Compass::parse(json).is_err(), "{json}");
    }
}

#[test]
fn availability_depends_on_image_and_utc_date() {
    let mut compass = compass();
    assert!(compass.is_current("20300203"));
    assert!(!compass.is_current("20300204"));
    assert_eq!(
        availability(true, Some(&compass), "20300204"),
        Availability::Missing
    );
    assert_eq!(
        availability(false, Some(&compass), "20300203"),
        Availability::Missing
    );
    assert_eq!(
        availability(true, None, "20300204"),
        Availability::ImageOnly
    );
    assert_eq!(
        availability(true, Some(&compass), "20300203"),
        Availability::Tracking
    );
    compass.date = Some(String::new());
    assert!(compass.is_current("20300204"));
    compass.date = None;
    assert!(compass.is_current("20300204"));
}

#[test]
fn clipboard_heuristics_match_compass_inputs() {
    assert!(looks_like_compass_json(r#"{"difficulty": "normal"}"#));
    assert!(!looks_like_compass_json(r#"{"other":"difficulty"}"#));
    assert!(is_compass_url(
        " \r\nhttps://www.poelab.com/layouts/test.json?example=1 \n"
    ));
    for invalid in [
        "http://www.poelab.com/test.json",
        "https://www.poelab.com/test.jpg",
        "https://www.poelab.com/test.json\nhttps://www.poelab.com/other.json",
        "https://www.poelab.com.example/test.json",
        "https://other.example/www.poelab.com/test.json",
    ] {
        assert!(!is_compass_url(invalid), "{invalid}");
    }
}

#[test]
fn abbreviations_preserve_original_case_and_character_boundaries() {
    assert_eq!(abbreviation("Estate Path"), "Es Pa");
    assert_eq!(abbreviation("지망자의 시험"), "지망 시험");
    assert_eq!(abbreviation("통로"), "통로 통로");
}

#[test]
fn overlay_and_tracker_have_different_area_rules() {
    assert!(is_plaza("lABYRINTH_aIRLOCK"));
    assert!(is_lab_area(PLAZA));
    assert!(!is_lab_room(PLAZA));
    assert!(!is_plaza(TRIAL));
    assert!(is_lab_room(TRIAL));
    assert!(is_lab_area("EndGame_Labyrinth_mock"));
    assert!(!is_lab_area("1_Labyrinth_TrIaLs_mock"));
    assert!(!is_lab_room("1_Labyrinth_TrIaLs_mock"));
    assert!(!is_lab_area("MockTown"));
}

#[test]
fn layout_uses_original_crop_only_when_it_fits_and_scales_to_client_width() {
    use exile_core::lab::{layout_crop, layout_size};

    assert_eq!(layout_crop(1432, 598), Some((257, 42, 1175, 556)));
    assert_eq!(layout_crop(1431, 598), None);
    assert_eq!(layout_crop(1432, 597), None);
    assert_eq!(layout_crop(1175, 556), None);
    assert_eq!(layout_size(1920), (795, 376));
    assert_eq!(layout_size(2560), (1060, 502));
}

fn enter(tracker: &mut Tracker, compass: &Compass, area: &str, seed: u64, name: &str) {
    tracker.on_area(compass, area, Some(seed));
    tracker.on_entered(compass, name);
}

#[test]
fn tracker_matches_exits_then_backtracks_by_name_and_seed() {
    let compass = compass();
    let start = &compass.rooms[0].name;
    let mut tracker = Tracker::start(&compass, PLAZA, None);
    assert_eq!(tracker.current(), Some(0));
    assert!(tracker.neighbor_labels(&compass).is_empty());

    enter(&mut tracker, &compass, ROOM, 10, start);
    assert_eq!(
        tracker.neighbor_labels(&compass),
        [
            (1, "가상 회랑".into()),
            (2, "가상 회랑".into()),
            (4, "가상 통로".into())
        ]
    );
    enter(&mut tracker, &compass, ROOM, 11, HALL);
    assert_eq!(tracker.current(), Some(1));
    assert!(tracker.visited(1));
    assert!(tracker.neighbor_labels(&compass).is_empty());
    enter(&mut tracker, &compass, ROOM, 10, start);
    assert_eq!(tracker.current(), Some(0));
    enter(&mut tracker, &compass, ROOM, 12, HALL);
    assert_eq!(tracker.current(), Some(2));
    assert!(tracker.visited(2));
    enter(&mut tracker, &compass, ROOM, 11, HALL);
    assert_eq!(tracker.current(), Some(1));
    assert_eq!(tracker.last_entered_name(), Some(HALL));

    tracker.on_area(&compass, PLAZA, None);
    assert_eq!(tracker.current(), Some(0));
    assert!(!tracker.visited(1));
    assert!(!tracker.visited(2));
    assert_eq!(tracker.last_entered_name(), None);
}

#[test]
fn restart_and_import_choose_the_earliest_match_and_consume_only_one_name() {
    let compass = compass();
    let mut tracker = Tracker::new(compass.rooms.len());
    tracker.on_entered(&compass, HALL);
    assert_eq!(tracker.current(), None);
    tracker.on_area(&compass, ROOM, None);
    tracker.on_area(&compass, "MockTown", None);
    tracker.on_entered(&compass, HALL);
    assert_eq!(tracker.current(), None);
    enter(&mut tracker, &compass, ROOM, 12, HALL);
    assert_eq!(tracker.current(), Some(1));
    tracker.on_entered(&compass, &compass.rooms[0].name);
    assert_eq!(tracker.current(), Some(1));
    assert_eq!(tracker.last_entered_name(), Some(HALL));

    assert_eq!(
        Tracker::start(&compass, ROOM, Some(HALL)).current(),
        Some(1)
    );
    assert_eq!(
        Tracker::start(&compass, "MockTown", Some(HALL)).current(),
        None
    );
}

#[test]
fn manual_placement_replaces_the_old_visit_only_when_names_match() {
    let compass = compass();
    let mut tracker = Tracker::start(&compass, ROOM, Some(HALL));
    assert!(!tracker.place(&compass, 0, HALL));
    assert!(!tracker.place(&compass, 99, HALL));
    assert_eq!(tracker.current(), Some(1));
    assert!(tracker.visited(1));
    assert!(tracker.place(&compass, 2, HALL));
    assert_eq!(tracker.current(), Some(2));
    assert!(!tracker.visited(1));
    assert!(tracker.visited(2));
}

#[test]
fn trial_keeps_earlier_visit_marks_but_resets_later_rooms_and_seed_matching() {
    let compass = compass();
    let mut tracker = Tracker::start(&compass, ROOM, Some(PASSAGE));
    // Visit a later room first, as if the tracker were started in the next section.
    assert!(tracker.visited(4));
    enter(&mut tracker, &compass, ROOM, 15, HALL);
    assert_eq!(tracker.current(), Some(5));
    assert!(tracker.place(&compass, 2, HALL));
    enter(&mut tracker, &compass, TRIAL, 16, TRIAL_NAME);
    assert_eq!(tracker.current(), Some(3));
    assert_eq!(tracker.neighbor_labels(&compass), [(2, "가상 회랑".into())]);
    assert!(tracker.visited(2));
    assert!(!tracker.visited(4));
    assert!(!tracker.visited(5));

    enter(&mut tracker, &compass, ROOM, 15, HALL);
    assert_eq!(tracker.current(), Some(3));
    enter(&mut tracker, &compass, ROOM, 17, PASSAGE);
    assert_eq!(tracker.current(), Some(4));
    enter(&mut tracker, &compass, ROOM, 15, HALL);
    assert_eq!(tracker.current(), Some(5));
}
