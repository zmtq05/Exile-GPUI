use std::fs;
use std::process::Command;

use datapack_build::anonymize::{AnonymizeError, anonymize_range};
use exile_core::log::{LogEvent, parse_line};

const SAMPLE: &str = include_str!("../fixtures/log_sample.txt");
const HEADER: &str = "2026/11/09 12:34:56 100 a1b2 [INFO Client 1]";

#[test]
fn cli_anonymize_requires_a_fresh_output_file() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.txt");
    fs::write(&input, SAMPLE).unwrap();
    let existing = dir.path().join("existing.txt");
    let existing_bytes = b"existing output";
    fs::write(&existing, existing_bytes).unwrap();

    for (path, bytes) in [
        (&input, SAMPLE.as_bytes()),
        (&existing, &existing_bytes[..]),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
            .arg("anonymize-log")
            .arg(&input)
            .arg(path)
            .output()
            .unwrap();
        assert!(!result.status.success(), "{}", path.display());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    let fresh = dir.path().join("fresh.txt");
    let result = Command::new(env!("CARGO_BIN_EXE_datapack-build"))
        .arg("anonymize-log")
        .arg(&input)
        .arg(&fresh)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        fs::read_to_string(fresh).unwrap(),
        anonymize_range(SAMPLE, None, None).unwrap()
    );
    assert_eq!(fs::read(input).unwrap(), SAMPLE.as_bytes());
}

#[test]
fn keeps_only_allowlisted() {
    let output = anonymize_range(SAMPLE, None, None).unwrap();
    assert_eq!(output.lines().count(), 6);
    assert!(output.lines().all(|line| parse_line(line).is_some()));
}

#[test]
fn npc_dialogue_never_reaches_anonymized_output() {
    let input = format!("{SAMPLE}{HEADER} GFixtureSpeaker: Fixture dialogue\n");
    assert_eq!(
        anonymize_range(&input, None, None).unwrap(),
        anonymize_range(SAMPLE, None, None).unwrap()
    );
}

#[test]
fn names_replaced_in_order() {
    let output = anonymize_range(SAMPLE, None, None).unwrap();
    assert!(output.contains(": 캐릭터1(위치)"));
    assert!(output.contains(": 캐릭터2(머라우더)"));
    let repeated = format!("{SAMPLE}{HEADER} : 가짜하나(위치) 님이 4레벨이 되었습니다.\n");
    assert!(
        anonymize_range(&repeated, None, None)
            .unwrap()
            .contains(": 캐릭터1(위치) 님이 4레벨")
    );
}

#[test]
fn no_collected_name_left() {
    let output = anonymize_range(SAMPLE, None, None).unwrap();
    for name in ["가짜하나", "가짜둘", "가짜셋"] {
        assert!(!output.contains(name));
    }
}

#[test]
fn range_option() {
    let output = anonymize_range(SAMPLE, Some(2), Some(4)).unwrap();
    assert_eq!(output.lines().count(), 3);
    assert!(!output.contains("seed 1"));
    assert!(!output.contains("seed 3"));
    assert!(output.contains("캐릭터1"));
}

#[test]
fn checks_names_outside_selected_range_and_never_discloses_them() {
    for suffix in [
        "사망했습니다.",
        "스스로 목숨을 끊었습니다.",
        "지역에 들어왔습니다.",
        "지역에서 나갔습니다.",
    ] {
        let input = format!(
            "{HEADER} Generating level 1 area \"비밀이름\" with seed 1\n{HEADER} : 비밀이름 님이 {suffix}\n"
        );
        let error = anonymize_range(&input, Some(1), Some(1)).unwrap_err();
        assert!(matches!(error, AnonymizeError::NameLeft(1)));
        assert!(!error.to_string().contains("비밀이름"));
        assert!(!format!("{error:?}").contains("비밀이름"));
    }
}

#[test]
fn rejects_nonstandard_headers() {
    for header in [
        "가짜하나 [INFO]",
        "2026/11/9 12:34:56 100 a1b2 [INFO Client 1]",
        "2026/11/09 12:34-56 100 a1b2 [INFO Client 1]",
        "2026/11/09 12:34:56  100 a1b2 [INFO Client 1]",
        "2026/11/09 12:34:56 +100 a1b2 [INFO Client 1]",
        "2026/11/09 12:34:56 100 A1b2 [INFO Client 1]",
        "2026/11/09 12:34:56 100 a1b2 [info Client 1]",
        "2026/11/09 12:34:56 100 a1b2 [INFO Client 가짜하나]",
    ] {
        let input = format!("{header} : 가짜하나(위치) 님이 2레벨이 되었습니다.\n");
        assert_eq!(anonymize_range(&input, None, None).unwrap(), "", "{header}");
    }
}

#[test]
fn rebuilds_web_root_with_only_the_validated_patch() {
    let input = format!(
        "{HEADER} Web root: http://private.example/account/patch/3.29.3.4\n\
         {HEADER} Web root: https://private.example/account/patch/3.29.invalid/\n\
         {HEADER} Web root: https://private.example/account/patch/3/\n\
         {HEADER} Web root: https://private.example/account/patch/3.4294967296/\n"
    );
    let output = anonymize_range(&input, None, None).unwrap();
    assert_eq!(
        output,
        format!("{HEADER} Web root: https://patch.example/patch/3.29.3.4/\n")
    );
    assert!(parse_line(output.trim_end()).is_some());
}

#[test]
fn rebuilds_area_generation_without_trailing_private_text() {
    for seed in [" with seed 123", ""] {
        let expected = format!("{HEADER} Generating level 5 area \"MockArea\"{seed}");
        let input = format!("{expected} SyntheticPrivateMarker\n");
        let event = parse_line(&input).unwrap();
        assert!(matches!(event, LogEvent::AreaGenerated { .. }));
        let output = anonymize_range(&input, Some(1), Some(1)).unwrap();
        assert_eq!(output, format!("{expected}\n"));
        assert_eq!(parse_line(&output), Some(event));
    }
}

#[test]
fn rejects_invalid_ranges() {
    assert!(anonymize_range(SAMPLE, Some(0), None).is_err());
    assert!(anonymize_range(SAMPLE, Some(4), Some(2)).is_err());
}

fn xorshift64(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

#[test]
fn mutated_logs_never_panic() {
    const PIECES: [&str; 12] = [
        "] ",
        ": ",
        " 님이 사망했습니다.",
        " 님이 지역에 들어왔습니다.",
        "(위치) 님이 3레벨이 되었습니다.",
        "Generating level 9 area \"",
        "Web root: https://x/patch/",
        "[INFO Client 1]",
        "\n",
        "\r",
        "가짜",
        "",
    ];
    let lines: Vec<&str> = SAMPLE.lines().collect();
    let mut rng = 0x2468_ace0_1357_9bdf;
    for _ in 0..3_000 {
        let mut input = String::new();
        for _ in 0..1 + xorshift64(&mut rng) % 12 {
            let line = lines[(xorshift64(&mut rng) % lines.len() as u64) as usize];
            let mut chars: Vec<char> = line.chars().collect();
            for _ in 0..xorshift64(&mut rng) % 4 {
                let at = (xorshift64(&mut rng) % (chars.len() as u64 + 1)) as usize;
                let piece = PIECES[(xorshift64(&mut rng) % PIECES.len() as u64) as usize];
                chars.splice(at..at, piece.chars());
            }
            input.extend(chars);
            input.push('\n');
        }
        let _ = anonymize_range(&input, None, None);
    }
}
