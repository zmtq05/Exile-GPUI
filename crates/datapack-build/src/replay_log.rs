use std::fmt::Write;

use exile_core::datapack::DataPack;
use exile_core::guide::{Conditions, Guide, visible_steps};
use exile_core::log::LogEvent;
use exile_core::replay::{Variant, guide_walk};

pub const CHARACTER: &str = "TestExile";
const CLASS: &str = "레인저";
const AREA_SECONDS: u32 = 30;
const LEVEL_SECONDS: u32 = 5;

pub fn parse_variant(token: &str) -> Result<Variant, String> {
    match token {
        "plain" => Ok(Variant::Plain),
        "town" => Ok(Variant::TownRoundTrip),
        "reentry" => Ok(Variant::Reentry),
        _ => Err(format!(
            "지원하지 않는 변형: {token} (plain, town, reentry)"
        )),
    }
}

/// 지역마다 생성·진입 줄을 쓰고, 마을이 아닌 지역에 들어가면 캐릭터를 그 지역 레벨까지 올린다.
pub fn guide_log(
    guide: &Guide,
    pack: &DataPack,
    conditions: &Conditions,
    variant: Variant,
) -> String {
    let view = visible_steps(guide, conditions, None);
    let areas = &pack.names.areas;
    let mut out = String::new();
    let mut clock = 0;
    let mut level = 1;
    for event in guide_walk(&view, areas, variant) {
        let LogEvent::AreaGenerated { area, .. } = event else {
            continue;
        };
        let entry = areas.get(&area);
        let area_level = entry.and_then(|entry| entry.level).unwrap_or(1);
        clock += AREA_SECONDS;
        let time = stamp(clock);
        writeln!(
            out,
            "{time} 1 00000000 [DEBUG Client 1] Generating level {area_level} area \"{area}\" with seed 1"
        )
        .expect("writing to String");
        if let Some(entry) = entry.filter(|entry| !entry.ko.is_empty()) {
            writeln!(
                out,
                "{time} 1 00000000 [INFO Client 1] : {}에 진입했습니다.",
                entry.ko
            )
            .expect("writing to String");
        }
        if entry.is_some_and(|entry| entry.is_town) {
            continue;
        }
        while level < area_level.min(100) {
            level += 1;
            clock += LEVEL_SECONDS;
            writeln!(
                out,
                "{} 1 00000000 [INFO Client 1] : {CHARACTER}({CLASS}) 님이 {level}레벨이 되었습니다.",
                stamp(clock)
            )
            .expect("writing to String");
        }
    }
    out
}

fn stamp(seconds: u32) -> String {
    let day = 1 + seconds / 86_400;
    assert!(day <= 31, "재생 시나리오가 한 달을 넘습니다");
    let rest = seconds % 86_400;
    format!(
        "2026/01/{day:02} {:02}:{:02}:{:02}",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use exile_core::game::Game;
    use exile_core::guide::{guide_files_in, read_guide_files};
    use exile_core::log::{parse_line, parse_log_time};
    use exile_core::replay::replay;

    use super::*;

    fn fixture() -> (Guide, DataPack) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let guide = read_guide_files(&guide_files_in(&root.join("guide/progress"))).expect("guide");
        let pack = DataPack::load(&root.join("datapack-mini"), Game::Poe1).expect("pack");
        (guide, pack)
    }

    #[test]
    fn generated_log_parses_back_and_replays_clean() {
        let (guide, pack) = fixture();
        let conditions = Conditions::default();
        let view = visible_steps(&guide, &conditions, None);
        for variant in [Variant::Plain, Variant::TownRoundTrip, Variant::Reentry] {
            let text = guide_log(&guide, &pack, &conditions, variant);
            let mut events = Vec::new();
            for line in text.lines() {
                assert!(parse_log_time(line).is_some(), "{line}");
                events.push(parse_line(line).unwrap_or_else(|| panic!("{line}")));
            }
            let walked: Vec<_> = guide_walk(&view, &pack.names.areas, variant)
                .into_iter()
                .map(|event| match event {
                    LogEvent::AreaGenerated { area, .. } => area,
                    LogEvent::AreaEntered { .. }
                    | LogEvent::LevelUp { .. }
                    | LogEvent::PlayerDeath { .. }
                    | LogEvent::PermanentReward { .. }
                    | LogEvent::NpcDialogue { .. }
                    | LogEvent::WebRoot { .. }
                    | LogEvent::LoginServerConnected
                    | LogEvent::HideoutSpawned
                    | LogEvent::InfamousMercenary
                    | LogEvent::GraftbloodWarning => unreachable!(),
                })
                .collect();
            let generated: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    LogEvent::AreaGenerated { area, .. } => Some(area.clone()),
                    LogEvent::AreaEntered { .. }
                    | LogEvent::LevelUp { .. }
                    | LogEvent::PlayerDeath { .. }
                    | LogEvent::PermanentReward { .. }
                    | LogEvent::NpcDialogue { .. }
                    | LogEvent::WebRoot { .. }
                    | LogEvent::LoginServerConnected
                    | LogEvent::HideoutSpawned
                    | LogEvent::InfamousMercenary
                    | LogEvent::GraftbloodWarning => None,
                })
                .collect();
            assert_eq!(generated, walked);
            for event in &events {
                if let LogEvent::LevelUp { character, .. } = event {
                    assert_eq!(character, CHARACTER);
                }
            }
            let failures = replay(&events, &view, &pack.names.areas, 3, variant);
            assert!(failures.is_empty(), "{failures:#?}");
        }
    }

    #[test]
    fn level_ups_follow_non_town_area_levels_one_at_a_time() {
        let (guide, mut pack) = fixture();
        for (area, level) in [("1_1_1", 2), ("1_1_town", 13), ("1_1_2", 4)] {
            pack.names.areas.get_mut(&area.into()).expect("area").level = Some(level);
        }
        let text = guide_log(&guide, &pack, &Conditions::default(), Variant::Plain);
        let mut level = 1;
        let mut area_level = 1;
        for event in text.lines().filter_map(parse_line) {
            match event {
                LogEvent::AreaGenerated { area, level: l, .. } => {
                    if !pack.names.areas[&area].is_town {
                        area_level = l;
                    }
                }
                LogEvent::LevelUp { level: next, .. } => {
                    assert_eq!(next, level + 1);
                    assert!(next <= area_level);
                    level = next;
                }
                LogEvent::AreaEntered { .. }
                | LogEvent::PlayerDeath { .. }
                | LogEvent::PermanentReward { .. }
                | LogEvent::NpcDialogue { .. }
                | LogEvent::WebRoot { .. }
                | LogEvent::LoginServerConnected
                | LogEvent::HideoutSpawned
                | LogEvent::InfamousMercenary
                | LogEvent::GraftbloodWarning => {}
            }
        }
        assert_eq!(level, 4);
    }

    #[test]
    fn committed_scenarios_are_event_lines() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/replay");
        let mut files = 0;
        for entry in std::fs::read_dir(dir).expect("tools/replay") {
            let text = std::fs::read_to_string(entry.expect("entry").path()).expect("scenario");
            for line in text
                .lines()
                .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            {
                assert!(parse_log_time(line).is_some(), "{line}");
                assert!(parse_line(line).is_some(), "{line}");
            }
            files += 1;
        }
        assert!(files > 0);
    }

    #[test]
    fn stamps_roll_over_days() {
        assert_eq!(stamp(0), "2026/01/01 00:00:00");
        assert_eq!(stamp(86_400 + 3661), "2026/01/02 01:01:01");
    }
}
