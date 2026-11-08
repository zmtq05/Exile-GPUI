use exile_core::ids::AreaId;
use exile_core::log::{LogEvent, parse_line};

const AREA: &str = "2026/10/03 19:11:46 14544687 1186a8a3 [DEBUG Client 6768] Generating level 45 area \"2_6_2\" with seed 1839173563";
const WEB: &str = "2026/10/03 19:10:46 14484312 587ddd6f [INFO Client 6768] Web root: https://poe.gdn.gamecdn.net/live/patch/3.29.3.3/";
const BACKUP: &str = "2026/10/03 19:10:46 14484312 587ddd6e [INFO Client 6768] Backup Web root: https://poe.gdn.gamecdn.net/live/patch/3.29.3.3";
const LEVEL: &str = "2026/10/30 05:03:00 216697953 cffb065b [INFO Client 7616] : 가짜이름(레인저) 님이 2레벨이 되었습니다.";

#[test]
fn three_events() {
    assert_eq!(
        parse_line(AREA),
        Some(LogEvent::AreaGenerated {
            level: 45,
            area: AreaId("2_6_2".into())
        })
    );
    assert_eq!(
        parse_line(WEB),
        Some(LogEvent::WebRoot {
            patch: "3.29.3.3".into()
        })
    );
    assert_eq!(
        parse_line(LEVEL),
        Some(LogEvent::LevelUp {
            character: "가짜이름".into(),
            level: 2
        })
    );
}

#[test]
fn ignores_others() {
    assert_eq!(parse_line(BACKUP), None);
    assert_eq!(
        parse_line(
            "2026/10/30 05:03:00 1 a [INFO Client 1] #가짜: Generating level 1 area \"1_1_1\" with seed 1"
        ),
        None
    );
    assert_eq!(
        parse_line("2026/10/30 05:03:00 1 a [INFO Client 1] : 가짜이름 님이 지역에 들어왔습니다."),
        None
    );
    assert_eq!(
        parse_line("2026/10/30 05:03:00 1 a [INFO Client 1] @From 가짜: 안녕"),
        None
    );
}

#[test]
fn hex_id_and_date_do_not_matter() {
    let swapped = AREA.replace(
        "2026/10/03 19:11:46 14544687 1186a8a3",
        "2025/01/01 00:00:00 1 ffffffff",
    );
    assert_eq!(parse_line(&swapped), parse_line(AREA));
    assert_eq!(parse_line(&format!("{AREA}\r")), parse_line(AREA));
}

#[test]
fn anonymized_scene_parses() {
    let scene = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/logs/act1_scene.txt"
    ))
    .expect("anonymized act 1 scene fixture");
    let mut first_area = None;
    for (index, line) in scene.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let event = parse_line(line).unwrap_or_else(|| panic!("unparsed scene line {}", index + 1));
        if let LogEvent::AreaGenerated { area, .. } = event {
            first_area.get_or_insert(area);
        }
    }
    assert_eq!(first_area, Some(AreaId("1_1_1".into())));
}
