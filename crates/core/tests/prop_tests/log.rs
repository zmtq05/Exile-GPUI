use super::harness::{Rng, check, check_sequence};
use exile_core::log::tail::{FileIdentity, MAX_PARTIAL, TailChunk, TailState, scan_startup};
use exile_core::log::{LogEvent, LogTime, parse_line, parse_log_time};
use exile_core::permanent_bonuses::RewardKind;
use std::io;

pub(super) const ID: FileIdentity = FileIdentity {
    volume: 1,
    index: 1,
};

pub(super) fn reference(bytes: &[u8]) -> TailChunk {
    let mut result = TailChunk::default();
    let mut lines = bytes.split(|&byte| byte == b'\n');
    let partial = lines.next_back().unwrap();
    for raw in lines {
        if raw.len() > MAX_PARTIAL {
            result.oversized += 1;
            continue;
        }
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if !line.is_empty() {
            result
                .lines
                .push(String::from_utf8_lossy(line).into_owned());
        }
    }
    result.oversized += u32::from(partial.len() > MAX_PARTIAL);
    result
}

pub(super) fn random_fragment(rng: &mut Rng) -> Vec<u8> {
    match rng.below(5) {
        0 => rng.poe_text(6).into_bytes(),
        1 => rng.sequence(12, |rng| rng.next() as u8),
        2 => rng
            .pick(&["\r", "\n", "\r\n", "\n\n", ""])
            .as_bytes()
            .to_vec(),
        3 => vec![rng.pick(&[0xea, 0xb0, 0x80, 0xc0, 0xff, 0, b'\n'])],
        _ => format!("[합성] : {}에 진입했습니다.\r\n", rng.hangul()).into_bytes(),
    }
}

#[test]
fn arbitrary_fragments_preserve_raw_lines_until_the_delimiter() {
    check_sequence(
        0x1a01,
        |rng| rng.sequence(14, random_fragment),
        |fragments| {
            let mut state = TailState::at_end(ID, 0);
            let mut actual = TailChunk::default();
            let mut bytes = Vec::new();
            for part in fragments {
                bytes.extend_from_slice(part);
                let chunk = state.on_bytes(part);
                actual.lines.extend(chunk.lines);
                actual.oversized += chunk.oversized;
                assert_eq!(state.next_offset(ID, u64::MAX), bytes.len() as u64);
            }
            assert_eq!(actual, reference(&bytes));
            bytes.extend_from_slice(b"!\n");
            actual.lines.extend(state.on_bytes(b"!\n").lines);
            assert_eq!(actual, reference(&bytes));
        },
    );
}

pub(super) fn scan(bytes: &[u8], read_size: usize) -> io::Result<(TailState, Option<String>)> {
    scan_startup(
        ID,
        bytes.len() as u64,
        || false,
        |offset, dst| {
            let len = dst.len().min(read_size);
            let start = offset as usize;
            dst[..len].copy_from_slice(&bytes[start..start + len]);
            Ok(len)
        },
    )
}

#[test]
fn reverse_scan_finds_the_last_complete_patch_and_restores_the_partial_line() {
    check(0x1a02, |rng| {
        let mut bytes = Vec::new();
        for _ in 0..rng.below(7) {
            let patch = rng.next() as u32;
            let url = format!("[합성] Web root: https://example.invalid/patch/3.{patch}/");
            match rng.below(4) {
                0 => bytes.extend_from_slice(&random_fragment(rng)),
                1 => bytes.extend_from_slice(format!("{url}?").as_bytes()),
                _ => bytes.extend_from_slice(url.as_bytes()),
            }
            bytes.extend_from_slice(rng.pick(&["", "\r\n", "\n"]).as_bytes());
        }
        let expected = reference(&bytes).lines.iter().rev().find_map(|line| {
            if let Some(LogEvent::WebRoot { patch }) = parse_line(line) {
                Some(patch)
            } else {
                None
            }
        });
        let (mut restored, patch) = scan(&bytes, 1 + rng.below(64)).unwrap();
        assert_eq!(patch, expected);
        let mut live = TailState::at_end(ID, 0);
        live.on_bytes(&bytes);
        let extra = [random_fragment(rng), b"\r\n".to_vec()].concat();
        assert_eq!(restored.on_bytes(&extra), live.on_bytes(&extra));
        assert_eq!(
            restored.next_offset(ID, u64::MAX),
            (bytes.len() + extra.len()) as u64
        );
    });
}

#[test]
fn reverse_scan_and_live_reader_agree_at_the_byte_limit() {
    let web = b"] Web root: https://example.invalid/patch/1.2/";
    for length in (MAX_PARTIAL - 2)..=(MAX_PARTIAL + 2) {
        let mut line = vec![b'x'; length - web.len()];
        line.extend_from_slice(web);
        for end in [b"\r\n".as_slice(), b"\n", b""] {
            let bytes = [line.as_slice(), end].concat();
            let mut live = TailState::at_end(ID, 0);
            let chunk = live.on_bytes(&bytes);
            assert_eq!(chunk, reference(&bytes));
            let (mut restored, patch) = scan(&bytes, 63).unwrap();
            assert_eq!(patch.as_deref(), (!chunk.lines.is_empty()).then_some("1.2"));
            assert_eq!(restored.on_bytes(b"\nfresh\n"), live.on_bytes(b"\nfresh\n"));
        }
    }
}

#[test]
fn reward_amounts_are_positive_u32_with_at_most_one_sign_and_percent() {
    check(0x1a03, |rng| {
        let amount = rng.next() >> 32;
        let n = rng.pick(&[0, 1, u32::MAX as u64, u32::MAX as u64 + 1, amount]);
        let sign = rng.pick(&["", "+", "++", "-"]);
        let unit = rng.pick(&["", "%", "%%"]);
        let gained = rng.below(2) == 0;
        let verb = if gained { "gained" } else { "lost" };
        let line = format!("[합성] : You have {verb} {sign}{n}{unit} Spirit.");
        let valid = (1..=u32::MAX as u64).contains(&n)
            && matches!(sign, "" | "+")
            && matches!(unit, "" | "%");
        assert_eq!(
            parse_line(&line),
            valid.then_some(LogEvent::PermanentReward {
                character: None,
                kind: RewardKind::Spirit,
                delta: n as u32,
                gained,
            }),
            "{line}"
        );
    });
}

#[test]
fn timestamps_require_a_real_calendar_date_and_clock_time() {
    check(0x1a04, |rng| {
        let year = 1800 + rng.below(500) as u16;
        let month = rng.below(14) as u8;
        let day = rng.pick(&[0, 1, 28, 29, 30, 31, 32]);
        let hour = rng.below(25) as u8;
        let minute = rng.below(61) as u8;
        let second = rng.below(61) as u8;
        let line = format!(
            "{year:04}/{month:02}/{day:02} {hour:02}:{minute:02}:{second:02} {}",
            rng.poe_text(3)
        );
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match month {
            2 => 28 + u8::from(leap),
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => 0,
        };
        let valid = (1..=days).contains(&day) && hour < 24 && minute < 60 && second < 60;
        assert_eq!(
            parse_log_time(&line),
            valid.then_some(LogTime {
                year,
                month,
                day,
                hour,
                minute,
                second,
            }),
            "{line}"
        );
    });
}

#[test]
fn duplicate_reward_markers_and_impossible_dates_are_rejected() {
    for amount in ["++1", "1%%"] {
        assert_eq!(
            parse_line(&format!("[합성] : You have gained {amount} Spirit.")),
            None
        );
    }
    assert!(parse_log_time("2000/02/29 00:00:00").is_some());
    assert_eq!(parse_log_time("1900/02/29 00:00:00"), None);
    assert_eq!(parse_log_time("2000/04/31 00:00:00"), None);
}
