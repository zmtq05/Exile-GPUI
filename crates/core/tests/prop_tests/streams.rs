use super::harness::{Rng, check, check_sequence};
use super::log::{ID, random_fragment, reference, scan};
use exile_core::log::tail::{
    FileIdentity, MAX_PARTIAL, TailChunk, TailState, scan_startup, scan_startup_with_lines,
};
use exile_core::log::{LogEvent, is_stale_log, parse_line, parse_log_time};
use std::io::ErrorKind;
use std::time::{Duration, SystemTime};

fn generate_stream(rng: &mut Rng) -> Vec<Vec<u8>> {
    let mut bytes = Vec::new();
    for _ in 0..rng.below(9) {
        let n = 1 + rng.below(100);
        let c = rng.hangul();
        let message = match rng.below(9) {
            0 => format!(
                "Generating level {n} area \"{c}지도\" with seed {}",
                rng.next()
            ),
            1 => format!(": {c}의 은신처에 진입했습니다."),
            2 => format!(": {c}견본(위치) 님이 {n}레벨이 되었습니다."),
            3 => format!(": You have gained {n} Spirit."),
            4 => format!("Web root: https://example.invalid/patch/3.{n}a/"),
            5 => format!(": [Spirit|정신력] +{n}을 획득했습니다."),
            6 => format!("@{c}: {}", rng.poe_text(6)),
            _ => {
                bytes.extend(random_fragment(rng));
                continue;
            }
        };
        let ending = rng.pick(&["\n", "\r\n", "\r\n", "\n\n"]);
        let stamp = rng.pick(&["2000/02/29 23:59:59", "1900/02/29 12:00:00", ""]);
        bytes.extend_from_slice(format!("{stamp} [합성] {message}{ending}").as_bytes());
    }
    if rng.below(2) == 0 {
        let keep = rng.below(bytes.len() + 1);
        bytes.truncate(keep);
    }
    let mut chunks = Vec::new();
    let mut rest = bytes.as_slice();
    while !rest.is_empty() {
        let (chunk, tail) = rest.split_at(rest.len().min(1 + rng.below(64)));
        chunks.push(chunk.to_vec());
        rest = tail;
    }
    chunks
}

fn assert_framing<'a>(
    bytes: &[u8],
    partitions: impl IntoIterator<Item = impl Iterator<Item = &'a [u8]>>,
) {
    let mut whole = TailState::at_end(ID, 0);
    let bulk = whole.on_bytes(bytes);
    assert_eq!(bulk, reference(bytes));
    let parse = |line: &str| (parse_log_time(line), parse_line(line));
    let expected: Vec<_> = bulk.lines.iter().map(|line| parse(line)).collect();
    let end = "\r\n[합성] : 끝에 진입했습니다.\n".as_bytes();
    let finished = whole.on_bytes(end);
    for chunks in partitions {
        let mut live = TailState::at_end(ID, 0);
        let mut frames = TailChunk::default();
        let mut events = Vec::new();
        for chunk in chunks {
            let part = live.on_bytes(chunk);
            for line in part.lines {
                events.push(parse(&line));
                frames.lines.push(line);
            }
            frames.oversized += part.oversized;
        }
        assert_eq!(frames, bulk);
        assert_eq!(events, expected);
        assert_eq!(live.next_offset(ID, u64::MAX), bytes.len() as u64);
        assert_eq!(live.on_bytes(b""), TailChunk::default());
        assert_eq!(live.on_bytes(end), finished);
    }
}

#[test]
fn one_to_sixty_four_byte_reads_preserve_lines_timestamps_and_events() {
    check_sequence(0x8a01, generate_stream, |chunks| {
        assert_framing(&chunks.concat(), [chunks.iter().map(Vec::as_slice)]);
    });
}

#[test]
fn every_read_width_handles_crlf_and_split_utf8_at_the_line_limit() {
    let mut bytes = vec![b'a'; MAX_PARTIAL - 4];
    bytes.extend_from_slice("한\r\n".as_bytes());
    bytes.extend(std::iter::repeat_n(b'b', MAX_PARTIAL));
    bytes.extend_from_slice(b"\r\n\xc0\xff\xed\xa0\x80\n");
    bytes.extend_from_slice("[합성] : 끝에 진입했습니다.\r\n😀".as_bytes());
    assert_eq!(reference(&bytes).oversized, 1);
    assert_framing(&bytes, (1..=64).map(|width| bytes.chunks(width)));
}

#[test]
fn rotation_and_truncation_start_a_fresh_utf8_line() {
    check(0x8a02, |rng| {
        let c = rng.hangul();
        let prefix = format!("[합성] : {c}");
        let split = prefix.len() - 1 - rng.below(2);
        let mut live = TailState::at_end(ID, 0);
        assert_eq!(
            live.on_bytes(&prefix.as_bytes()[..split]),
            TailChunk::default()
        );
        let (id, len) = match rng.below(3) {
            0 => (ID, rng.below(split) as u64),
            1 => (FileIdentity { index: 2, ..ID }, rng.next()),
            _ => (FileIdentity { volume: 2, ..ID }, rng.next()),
        };
        assert_eq!(live.next_offset(id, len), 0);
        let new_bytes = [random_fragment(rng), b"\r\n".to_vec()].concat();
        assert_eq!(live.on_bytes(&new_bytes), reference(&new_bytes));
        assert_eq!(live.next_offset(id, u64::MAX), new_bytes.len() as u64);
    });
}

#[test]
fn startup_and_live_readers_agree_across_reverse_block_boundaries() {
    let valid = b"[a] Web root: https://example.invalid/patch/1.2/\n";
    let later = b"[b] Web root: https://example.invalid/patch/3.4a/\r\n";
    for pos in [
        0,
        1,
        6,
        9,
        27,
        later.len() - 2,
        later.len() - 1,
        later.len(),
    ] {
        for length in [MAX_PARTIAL - 1, MAX_PARTIAL, MAX_PARTIAL + 1] {
            let mut bytes = valid.to_vec();
            bytes.extend(std::iter::repeat_n(b'x', length));
            bytes.push(b'\n');
            bytes.extend_from_slice(later);
            bytes.extend(std::iter::repeat_n(0x80, MAX_PARTIAL + pos - later.len()));
            let mut live = TailState::at_end(ID, 0);
            let chunk = live.on_bytes(&bytes);
            assert_eq!(chunk, reference(&bytes));
            assert_eq!(chunk.oversized, u32::from(length > MAX_PARTIAL));
            let (mut startup, patch) = scan(&bytes, 63).unwrap();
            assert_eq!(patch.as_deref(), Some("3.4a"));
            for more in [b"xx".as_slice(), b"\r\n", valid] {
                assert_eq!(startup.on_bytes(more), live.on_bytes(more));
            }
        }
    }
}

#[test]
fn startup_observer_reads_markerless_blocks_and_can_stop_before_the_patch() {
    let mut bytes = b"[a] Web root: https://example.invalid/patch/1.2/\n".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', MAX_PARTIAL + 1));
    bytes.extend_from_slice(b"\nold\nmiddle\nnew\npart");
    let mut seen = Vec::new();
    let (mut tail, patch) = scan_startup_with_lines(
        ID,
        bytes.len() as u64,
        || false,
        |offset, dst| {
            let start = offset as usize;
            dst.copy_from_slice(&bytes[start..start + dst.len()]);
            Ok(dst.len())
        },
        Some(|line: &[u8]| {
            seen.push(line.to_vec());
            seen.len() < 2
        }),
    )
    .unwrap();
    assert_eq!(seen, [b"new".as_slice(), b"middle"]);
    assert_eq!(patch.as_deref(), Some("1.2"));
    assert_eq!(tail.on_bytes(b"ial\r\n").lines, ["partial"]);
}

#[test]
fn idle_log_age_requires_both_grace_and_an_old_timestamp() {
    check(0x8a03, |rng| {
        let random = rng.below(120_000) as u64;
        let elapsed = rng.pick(&[59_999, 60_000, 60_001, random]);
        let age = rng.pick(&[4_999, 5_000, 5_001, random % 10_000]);
        let seen = rng.below(2) == 0;
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let started = modified + Duration::from_millis(age);
        let stale = |m, s| is_stale_log(Duration::from_millis(elapsed), seen, m, s);
        assert_eq!(
            stale(Some(modified), Some(started)),
            !seen && elapsed >= 60_000 && age > 5_000
        );
        assert!(!stale(Some(started), Some(modified)));
        assert!(!stale(Some(modified), None));
        assert!(!stale(None, Some(started)));
    });
}

#[test]
fn bilingual_rewards_and_area_seeds_agree_at_integer_limits() {
    use exile_core::permanent_bonuses::RewardKind;
    check(0x8a04, |rng| {
        let random = rng.next() as u32;
        let n = rng.pick(&[0, 1, u32::MAX, random]);
        let gained = rng.below(2) == 0;
        let (ko, en) = if gained {
            ("획득했습니다", "gained")
        } else {
            ("잃었습니다", "lost")
        };
        let expected = (n != 0).then_some(LogEvent::PermanentReward {
            character: None,
            kind: RewardKind::Spirit,
            delta: n,
            gained,
        });
        for text in [
            format!(": You have {en} {n} Spirit."),
            format!(": [Spirit|정신력] +{n}을 {ko}."),
            format!(": {n} 정신력을 {ko}."),
        ] {
            assert_eq!(parse_line(&format!("[합성] {text}")), expected, "{text}");
            assert_eq!(parse_line(&format!("[합성] @견본{text}")), None);
        }
        let random = rng.next();
        let seed = rng.pick(&[0, u64::MAX, random]);
        let area = format!("시험{}😀", rng.hangul());
        let header = format!("[합성] Generating level {n} area \"{area}\" with seed ");
        for (suffix, expected) in [
            (seed.to_string(), Some(seed)),
            (format!("{seed} end"), Some(seed)),
            (format!("{seed}q"), None),
            ("18446744073709551616".to_string(), None),
        ] {
            assert_eq!(
                parse_line(&format!("{header}{suffix}")),
                Some(LogEvent::AreaGenerated {
                    level: n,
                    area: area.as_str().into(),
                    seed: expected
                })
            );
        }
    });
}

#[test]
fn file_offsets_never_wrap_back_to_the_start_of_the_same_log() {
    check(0x8a05, |rng| {
        let remaining = rng.below(65) as u64;
        let at = u64::MAX - remaining;
        let mut live = TailState::at_end(ID, at);
        let bytes = random_fragment(rng);
        let consumed = remaining.min(bytes.len() as u64);
        assert_eq!(live.on_bytes(&bytes), reference(&bytes));
        assert_eq!(live.next_offset(ID, u64::MAX), at + consumed);
        assert_eq!(live.next_offset(ID, at - 1), 0);
        assert_eq!(live.on_bytes(b"new\n").lines, ["new"]);
    });
    let mut live = TailState::at_end(ID, u64::MAX);
    live.on_bytes(b"x");
    assert_eq!(live.next_offset(ID, u64::MAX), u64::MAX);
}

#[test]
fn startup_rejects_bad_read_counts_and_propagates_mid_block_errors() {
    let result = scan_startup(ID, 1, || false, |_, _| Ok(2));
    assert_eq!(result.map(drop).unwrap_err().kind(), ErrorKind::InvalidData);
    check(0x8a06, |rng| {
        let len = 2 + rng.below(64);
        let read = 1 + rng.below(len - 1);
        let (second, expected) = rng.pick(&[
            (
                Err(ErrorKind::PermissionDenied),
                ErrorKind::PermissionDenied,
            ),
            (Err(ErrorKind::Interrupted), ErrorKind::Interrupted),
            (Ok(0), ErrorKind::UnexpectedEof),
            (Ok(len - read + 1), ErrorKind::InvalidData),
        ]);
        let result = scan_startup(
            ID,
            len as u64,
            || false,
            |offset, out| {
                if offset == 0 {
                    out[..read].fill(b'x');
                    return Ok(read);
                }
                assert_eq!(offset, read as u64);
                assert_eq!(out.len(), len - read);
                second.map_err(Into::into)
            },
        );
        assert_eq!(result.map(drop).unwrap_err().kind(), expected);
    });
}
