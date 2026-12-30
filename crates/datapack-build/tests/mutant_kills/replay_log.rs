use std::path::Path;

use datapack_build::replay_log::{guide_log, parse_variant};
use exile_core::guide::{Conditions, read_guide_files};
use exile_core::log::{LogEvent, parse_line, parse_log_time};
use exile_core::replay::Variant;

use super::mini_pack;

#[test]
fn replay_variant_tokens_select_distinct_walks() {
    assert_eq!(parse_variant("plain").unwrap(), Variant::Plain);
    assert_eq!(parse_variant("town").unwrap(), Variant::TownRoundTrip);
    assert_eq!(parse_variant("reentry").unwrap(), Variant::Reentry);
    assert!(parse_variant("other").is_err());
}

#[test]
fn area_entry_and_level_ups_have_their_own_timestamps() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../core/tests/fixtures/guide/progress/act-1.toml");
    let guide = read_guide_files(&[file]).unwrap();
    let mut pack = mini_pack();
    let first = pack.names.areas.get_mut(&"1_1_1".into()).unwrap();
    first.level = Some(3);
    first.ko = "황혼의 해안".into();
    let log = guide_log(&guide, &pack, &Conditions::default(), Variant::Plain);
    let events: Vec<_> = log
        .lines()
        .take(5)
        .map(|line| {
            let time = parse_log_time(line).unwrap();
            (time.minute, time.second, parse_line(line).unwrap())
        })
        .collect();
    assert!(
        matches!(events.as_slice(), [
        (0, 30, LogEvent::AreaGenerated { level: 3, .. }),
        (0, 30, LogEvent::AreaEntered { name }),
        (0, 35, LogEvent::LevelUp { level: 2, .. }),
        (0, 40, LogEvent::LevelUp { level: 3, .. }),
        (1, 10, LogEvent::AreaGenerated { .. }),
    ] if name == "황혼의 해안"),
        "{events:?}"
    );
}
