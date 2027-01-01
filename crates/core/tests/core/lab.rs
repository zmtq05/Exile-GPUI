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
fn compass_difficulty_accepts_json_whitespace_before_colon() {
    for whitespace in [' ', '\t', '\r', '\n'] {
        let json = format!(
            r#"{{"difficulty"{whitespace}: "Normal", "rooms":[{{"id":1,"name":"Hall","x":0,"y":0}}]}}"#
        );
        assert!(looks_like_compass_json(&json), "{json:?}");
        assert_eq!(Compass::parse(&json).unwrap().difficulty, "Normal");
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
    let mut tracker = Tracker::start(&compass, PLAZA, None, None);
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
fn tracker_started_in_a_room_backtracks_to_its_initial_seed() {
    let compass = Compass::parse(
        r#"{"difficulty":"Normal","rooms":[
            {"id":"A","name":"Same Room","x":0,"y":0,"exits":{"E":"B"}},
            {"id":"B","name":"Middle Room","x":1,"y":0,"exits":{"E":"C","W":"A"}},
            {"id":"C","name":"Same Room","x":2,"y":0}
        ]}"#,
    )
    .unwrap();
    assert_eq!(compass.rooms[1].exits, [2, 0]);
    let mut tracker = Tracker::start(&compass, ROOM, Some("Same Room"), Some(41));
    assert_eq!(tracker.current(), Some(0));
    enter(&mut tracker, &compass, ROOM, 42, "Middle Room");
    assert_eq!(tracker.current(), Some(1));
    enter(&mut tracker, &compass, ROOM, 41, "Same Room");
    assert_eq!(tracker.current(), Some(0));
}

#[test]
fn lost_tracker_skips_unvisited_rooms_before_live_trial() {
    let json = r#"{"difficulty":"Normal","rooms":[
            {"id":"S","name":"Start","x":0,"y":0,"exits":{"E":"T","N":"X1"}},
            {"id":"X1","name":"Same","x":0,"y":1},
            {"id":"T","name":"Aspirant's Trial","x":1,"y":0,"exits":{"E":"F"}},
            {"id":"F","name":"Fork","x":2,"y":0,"exits":{"E":"L","N":"R"}},
            {"id":"L","name":"Hall","x":3,"y":0},
            {"id":"R","name":"Hall","x":2,"y":1,"exits":{"E":"C"}},
            {"id":"C","name":"Corner","x":3,"y":1,"exits":{"E":"X2"}},
            {"id":"X2","name":"Same","x":4,"y":1}
        ]}"#;
    for (before, after, reverse) in [(1, 7, false), (7, 1, false), (7, 1, true)] {
        let mut layout: serde_json::Value = serde_json::from_str(json).unwrap();
        layout["rooms"].as_array_mut().unwrap().swap(1, before);
        if reverse {
            layout["rooms"][2]["exits"]["W"] = "S".into();
            layout["rooms"].as_array_mut().unwrap().swap(0, 3);
        }
        let compass = Compass::parse(&layout.to_string()).unwrap();
        let mut tracker = Tracker::start(&compass, ROOM, Some("Start"), Some(10));
        enter(&mut tracker, &compass, TRIAL, 11, TRIAL_NAME);
        enter(&mut tracker, &compass, ROOM, 12, "Fork");
        enter(&mut tracker, &compass, ROOM, 13, "Hall");
        enter(&mut tracker, &compass, ROOM, 14, "Corner");
        assert_eq!(tracker.current(), None);
        enter(&mut tracker, &compass, ROOM, 15, "Same");
        assert_eq!(tracker.current(), Some(after));
        assert!(!tracker.visited(before));
        let mut tracker = Tracker::start(&compass, ROOM, Some("Start"), Some(10));
        enter(&mut tracker, &compass, TRIAL, 11, TRIAL_NAME);
        enter(&mut tracker, &compass, ROOM, 12, "Unknown");
        enter(&mut tracker, &compass, ROOM, 13, "Hall");
        assert_eq!(tracker.current(), None);
    }
}

#[test]
fn lost_tracker_skips_seeded_trials_and_preserves_visits() {
    let compass = Compass::parse(
        r#"{"difficulty":"Normal","rooms":[
            {"id":"first","name":"Aspirant's Trial","x":0,"y":0,"exits":{"E":"A"}},
            {"id":"A","name":"A","x":1,"y":0,"exits":{"E":"B"}},
            {"id":"B","name":"B","x":2,"y":0,"exits":{"E":"C"}},
            {"id":"C","name":"C","x":3,"y":0,"exits":{"E":"second"}},
            {"id":"second","name":"Aspirant's Trial","x":4,"y":0}
        ]}"#,
    )
    .unwrap();
    let mut tracker = Tracker::start(&compass, TRIAL, Some(TRIAL_NAME), Some(11));
    assert_eq!(tracker.current(), Some(0));
    enter(&mut tracker, &compass, ROOM, 12, "A");
    enter(&mut tracker, &compass, ROOM, 14, "C");
    assert_eq!(tracker.current(), None);

    enter(&mut tracker, &compass, TRIAL, 15, TRIAL_NAME);
    assert_eq!(tracker.current(), Some(4));
    assert!(tracker.visited(1));

    enter(&mut tracker, &compass, ROOM, 14, "C");
    assert_eq!(tracker.current(), None);
    enter(&mut tracker, &compass, TRIAL, 16, TRIAL_NAME);
    assert_eq!(tracker.current(), None);
    assert!(tracker.visited(1));
    assert!(tracker.visited(4));
    enter(&mut tracker, &compass, TRIAL, 15, TRIAL_NAME);
    assert_eq!(tracker.current(), Some(4));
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
        Tracker::start(&compass, ROOM, Some(HALL), None).current(),
        Some(1)
    );
    assert_eq!(
        Tracker::start(&compass, "MockTown", Some(HALL), None).current(),
        None
    );
}

#[test]
fn lost_tracker_uses_an_unseeded_match_but_prefers_a_known_seed_on_return() {
    let compass = compass();
    let mut tracker = Tracker::start(&compass, ROOM, Some(HALL), Some(11));
    enter(&mut tracker, &compass, ROOM, 20, "unknown");
    assert_eq!(tracker.current(), None);
    enter(&mut tracker, &compass, ROOM, 12, HALL);
    assert_eq!(tracker.current(), Some(2));
    enter(&mut tracker, &compass, ROOM, 11, HALL);
    assert_eq!(tracker.current(), Some(1));
}

#[test]
fn manual_placement_replaces_the_old_visit_only_when_names_match() {
    let compass = compass();
    let mut tracker = Tracker::start(&compass, ROOM, Some(HALL), None);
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
fn unmatched_entry_clears_the_current_room_until_manual_placement() {
    let compass = Compass::parse(
        r#"{"difficulty":"Normal","rooms":[
            {"id":"A","name":"Same Room","x":0,"y":0,"exits":{"E":"B","S":"C"}},
            {"id":"B","name":"Side Room","x":1,"y":0},
            {"id":"C","name":"End Room","x":0,"y":1},
            {"id":"D","name":"Same Room","x":2,"y":0,"exits":{"E":"E"}},
            {"id":"E","name":"Next Room","x":3,"y":0,"exits":{"W":"D","S":"C"}}
        ]}"#,
    )
    .unwrap();
    let mut tracker = Tracker::start(&compass, ROOM, Some("Same Room"), Some(41));
    assert_eq!(tracker.current(), Some(0));
    assert_eq!(tracker.neighbor_labels(&compass).len(), 2);

    enter(&mut tracker, &compass, ROOM, 42, "Next Room");
    assert_eq!(tracker.current(), None);
    assert_eq!(tracker.last_entered_name(), Some("Next Room"));
    assert!(tracker.visited(0));
    assert!(!tracker.visited(4));
    assert!(tracker.neighbor_labels(&compass).is_empty());

    assert!(tracker.place(&compass, 4, "Next Room"));
    assert_eq!(tracker.current(), Some(4));
    assert!(tracker.visited(0));
    assert!(tracker.visited(4));
    assert_eq!(
        tracker.neighbor_labels(&compass),
        [
            (2, abbreviation("End Room")),
            (3, abbreviation("Same Room"))
        ]
    );
}

#[test]
fn trial_keeps_earlier_visit_marks_but_resets_later_rooms_and_seed_matching() {
    let compass = compass();
    let mut tracker = Tracker::start(&compass, ROOM, Some(PASSAGE), None);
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
    assert_eq!(tracker.current(), None);
    assert!(tracker.visited(3));
    enter(&mut tracker, &compass, ROOM, 17, PASSAGE);
    assert_eq!(tracker.current(), Some(4));
    enter(&mut tracker, &compass, ROOM, 15, HALL);
    assert_eq!(tracker.current(), Some(5));
}

#[test]
fn compass_rejects_duplicate_numeric_and_string_room_ids() {
    let json = r#"{"difficulty":"Normal","rooms":[
        {"id":1,"name":"첫 방","x":0,"y":0},{"id":"1","name":"둘째 방","x":1,"y":2}
    ]}"#;
    assert!(
        matches!(Compass::parse(json), Err(exile_core::lab::LabError::DuplicateRoom(id)) if id == "1")
    );
}

#[test]
fn shuffled_compass_edges_and_tracker_follow_the_id_graph() {
    use std::collections::BTreeSet;

    let ids = [11, 22, 33, 44, 55, 66];
    let names = [
        "가상 정원",
        "가상 뜰",
        "가상 복도",
        "가상 신전",
        "가상 회랑",
        "가상 관문",
    ];
    let neighbors = |index: usize| [(index + 1) % ids.len(), (index + ids.len() - 1) % ids.len()];
    let expected_edges: BTreeSet<_> = (0..ids.len())
        .flat_map(|from| neighbors(from).map(|to| (ids[from], ids[to])))
        .collect();
    for seed in [0x5EED_2026, 0xC0DE_0001] {
        let mut rng = seed;
        for case in 0..20 {
            let mut order = [0, 1, 2, 3, 4, 5];
            for index in (1..order.len()).rev() {
                order.swap(
                    index,
                    (super::xorshift64(&mut rng) % (index + 1) as u64) as usize,
                );
            }
            let rooms = order.map(|index| {
                let [next, prev] = neighbors(index);
                let room_id = if index % 2 == 0 {
                    serde_json::json!(ids[index])
                } else {
                    serde_json::json!(ids[index].to_string())
                };
                serde_json::json!({"id":room_id, "name":names[index], "x":0, "y":0,
                    "exits":{"a":ids[next].to_string(), "b":ids[prev], "missing":999}})
            });
            let parsed = Compass::parse(
                &serde_json::json!({"difficulty":"Normal","rooms":rooms}).to_string(),
            )
            .unwrap_or_else(|error| panic!("seed={seed:#x} case={case} step=0: {error}"));
            let mut edges = BTreeSet::new();
            for (step, room) in parsed.rooms.iter().enumerate() {
                assert_eq!(
                    room.id,
                    ids[order[step]].to_string(),
                    "seed={seed:#x} case={case} step={step}"
                );
                for &exit in &room.exits {
                    assert!(exit < ids.len(), "seed={seed:#x} case={case} step={step}");
                    edges.insert((ids[order[step]], ids[order[exit]]));
                }
            }
            assert_eq!(edges, expected_edges, "seed={seed:#x} case={case} step=0");

            let mut tracker = Tracker::new(ids.len());
            let mut current = None;
            let mut visited = BTreeSet::new();
            let mut known_seeds = BTreeSet::new();
            for step in 0..128 {
                let context = format!("seed={seed:#x} case={case} step={step}");
                let random = super::xorshift64(&mut rng);
                let target = (random % ids.len() as u64) as usize;
                if step % 23 == 0 {
                    tracker.on_area(&parsed, PLAZA, None);
                    current = None;
                    visited.clear();
                    visited.insert(order[0]);
                    known_seeds.clear();
                } else {
                    tracker.on_area(&parsed, ROOM, Some(ids[target]));
                    tracker.on_entered(&parsed, names[target]);
                    if known_seeds.contains(&target)
                        || current.is_none_or(|from| neighbors(from).contains(&target))
                    {
                        current = Some(target);
                        visited.insert(target);
                        known_seeds.insert(target);
                    } else {
                        current = None;
                    }
                    tracker.on_entered(&parsed, "가상 중복 이름 이벤트");
                }
                let observed = tracker.current().map(|idx| order[idx]);
                assert_eq!(
                    observed,
                    if step % 23 == 0 {
                        Some(order[0])
                    } else {
                        current
                    },
                    "{context}"
                );
                for (index, id) in order.into_iter().enumerate() {
                    assert_eq!(
                        tracker.visited(index),
                        visited.contains(&id),
                        "{context} index={index}"
                    );
                }
            }
        }
    }
}
