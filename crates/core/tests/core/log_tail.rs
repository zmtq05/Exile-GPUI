use exile_core::log::tail::{
    FileIdentity, MAX_PARTIAL, TailState, WEB_ROOT_SEARCH_LIMIT, scan_startup,
};
use exile_core::log::{LogEvent, is_stale_log, parse_line};
use std::cell::Cell;
use std::io;
use std::time::{Duration, UNIX_EPOCH};

const ID: FileIdentity = FileIdentity {
    volume: 1,
    index: 2,
};

#[test]
fn partial_line_joined() {
    let input = include_bytes!("../fixtures/logs/partial_line.txt");
    let mut state = TailState::at_end(ID, 0);
    assert!(state.on_bytes(&input[..3]).lines.is_empty());
    assert_eq!(state.on_bytes(&input[3..]).lines, ["abcdef"]);
    assert_eq!(
        state.next_offset(ID, input.len() as u64),
        input.len() as u64
    );
    assert_eq!(state.on_bytes(b"\n").lines, ["x"]);
}
#[test]
fn truncate_restarts() {
    let mut state = TailState::at_end(ID, 100);
    state.on_bytes(b"unfinished");
    let input = include_bytes!("../fixtures/logs/truncate.txt");
    assert_eq!(state.next_offset(ID, input.len() as u64), 0);
    assert_eq!(state.on_bytes(input).lines, ["new start"]);
}
#[test]
fn rotation_restarts() {
    let mut state = TailState::at_end(ID, 0);
    state.on_bytes(include_bytes!("../fixtures/logs/rotate_a.txt"));
    let other = FileIdentity {
        volume: 2,
        index: 2,
    };
    assert_eq!(state.next_offset(other, 200), 0);
    assert_eq!(
        state
            .on_bytes(include_bytes!("../fixtures/logs/rotate_b.txt"))
            .lines,
        ["new line"]
    );
    assert_eq!(
        state.next_offset(
            FileIdentity {
                volume: 2,
                index: 3
            },
            200
        ),
        0
    );
}
#[test]
fn start_at_end_skips_old() {
    let mut state = TailState::at_end(ID, 500);
    assert_eq!(state.next_offset(ID, 500), 500);
    assert_eq!(state.next_offset(ID, 700), 500);
    assert_eq!(state.on_bytes(b"fresh\n").lines, ["fresh"]);
    assert_eq!(state.next_offset(ID, 700), 506);
}
#[test]
fn oversized_line_skipped() {
    let mut state = TailState::at_end(ID, 0);
    let chunk = state.on_bytes(&[vec![b'a'; 65 * 1024], b"\nnormal\n".to_vec()].concat());
    assert_eq!(chunk.oversized, 1);
    assert_eq!(chunk.lines, ["normal"]);
}
#[test]
fn oversized_across_reads_counts_once_and_recovers() {
    let mut state = TailState::at_end(ID, 0);
    assert_eq!(state.on_bytes(&vec![b'a'; MAX_PARTIAL]).oversized, 0);
    assert_eq!(state.on_bytes(b"b").oversized, 1);
    assert_eq!(state.on_bytes(b"still too long").oversized, 0);
    assert_eq!(state.on_bytes(b"\n\r\n\nokay\n").lines, ["okay"]);
    assert_eq!(state.on_bytes(&vec![b'a'; MAX_PARTIAL]).oversized, 0);
    assert_eq!(state.on_bytes(b"\n").lines[0].len(), MAX_PARTIAL);
}
#[test]
fn rotation_clears_discarding() {
    let mut state = TailState::at_end(ID, 0);
    state.on_bytes(&vec![b'a'; MAX_PARTIAL + 1]);
    assert_eq!(
        state.next_offset(
            FileIdentity {
                volume: 1,
                index: 3
            },
            100
        ),
        0
    );
    assert_eq!(state.on_bytes(b"new\n").lines, ["new"]);
}
#[test]
fn invalid_utf8_is_lossy_and_split_utf8_is_joined() {
    let mut state = TailState::at_end(ID, 0);
    state.on_bytes(&[0xea, 0xb0]);
    assert_eq!(
        state.on_bytes(&[0x80, b'\n', 0xff, b'\n']).lines,
        ["가", "�"]
    );
}
fn scan(data: &[u8], max_read: usize) -> io::Result<Option<String>> {
    scan_after(data, max_read, 0)
}

fn scan_after(data: &[u8], max_read: usize, earliest_offset: u64) -> io::Result<Option<String>> {
    scan_with_tail(data, max_read, earliest_offset).map(|(_, patch)| patch)
}

fn scan_with_tail(
    data: &[u8],
    max_read: usize,
    earliest_offset: u64,
) -> io::Result<(TailState, Option<String>)> {
    scan_startup(
        ID,
        data.len() as u64,
        || false,
        |offset, buffer| {
            assert!(buffer.len() <= MAX_PARTIAL);
            assert!(offset >= earliest_offset);
            let start = offset as usize;
            let n = buffer.len().min(data.len() - start).min(max_read);
            buffer[..n].copy_from_slice(&data[start..start + n]);
            Ok(n)
        },
    )
}
#[test]
fn web_root_backwards() {
    let mut data = vec![b'\n'; 200 * 1024];
    let first = b"[synthetic] Web root: https://example.invalid/patch/3.28.0/\n";
    data[1000..1000 + first.len()].copy_from_slice(first);
    let last = b"[synthetic] Web root: https://example.invalid/patch/3.29.3.4/\r\n";
    let start = data.len() - 64 * 1024 - 20;
    data[start..start + last.len()].copy_from_slice(last);
    assert_eq!(
        scan(&data, usize::MAX).unwrap().as_deref(),
        Some("3.29.3.4")
    );
    assert_eq!(scan(&data, 97).unwrap().as_deref(), Some("3.29.3.4"));
}
#[test]
fn startup_web_root_only_matches_the_first_message_boundary() {
    let data = b"unrelated\n\
        [\xff] Web root: https://example.invalid/patch/3.29/\r\n\
        [test] #speaker: [test] Web root: https://example.invalid/patch/3.30/\n\
        unrelated\n";
    assert_eq!(scan(data, 7).unwrap().as_deref(), Some("3.29"));
}

#[test]
fn startup_carries_unterminated_web_root_until_completion() {
    let partial = b"[synthetic] Web root: https://example.invalid/patch/3.3";
    let complete = b"[synthetic] Web root: https://example.invalid/patch/3.29/\n";
    for (prefix, expected) in [([].as_slice(), None), (complete.as_slice(), Some("3.29"))] {
        let data = [prefix, partial].concat();
        let (mut tail, patch) = scan_with_tail(&data, 7, 0).unwrap();
        assert_eq!(patch.as_deref(), expected);
        assert_eq!(tail.next_offset(ID, data.len() as u64), data.len() as u64);

        let chunk = tail.on_bytes(b"0.0/\r\n");
        assert_eq!(chunk.lines.len(), 1);
        assert_eq!(
            parse_line(&chunk.lines[0]),
            Some(LogEvent::WebRoot {
                patch: "3.30.0".into()
            })
        );
        assert!(tail.on_bytes(b"\n").lines.is_empty());
    }
}

#[test]
fn startup_keeps_an_exact_block_and_discards_only_longer_tails() {
    let root = b"[synthetic] Web root: https://example.invalid/patch/3.29/\n";
    for len in [MAX_PARTIAL, MAX_PARTIAL + 1, 2 * MAX_PARTIAL + 1] {
        let mut data = root.to_vec();
        data.resize(data.len() + len, b'x');
        let (mut tail, patch) = scan_with_tail(&data, 97, 0).unwrap();
        assert_eq!(patch.as_deref(), Some("3.29"));
        let chunk = tail.on_bytes(b"\nfresh\n");
        if len == MAX_PARTIAL {
            assert_eq!(chunk.lines, ["x".repeat(len), "fresh".to_owned()]);
        } else {
            assert_eq!(chunk.lines, ["fresh"]);
        }
    }
}

#[test]
fn startup_discards_oversized_trailing_record_through_its_newline() {
    let data = vec![b'x'; MAX_PARTIAL + 1];
    let (mut tail, patch) = scan_with_tail(&data, usize::MAX, 0).unwrap();
    assert!(patch.is_none());
    let chunk = tail.on_bytes(b"continuation\r\nfresh\r\n");
    assert_eq!(chunk.lines, ["fresh"]);
}
#[test]
fn no_web_root() {
    assert_eq!(scan(b"", usize::MAX).unwrap(), None);
    assert_eq!(scan(&vec![b'x'; 200 * 1024], usize::MAX).unwrap(), None);
}

#[test]
fn web_root_search_does_not_read_beyond_its_limit_or_parse_a_cut_line() {
    let line = b"[synthetic] Web root: https://example.invalid/patch/3.29/\n";
    let mut data = vec![b'\n'; WEB_ROOT_SEARCH_LIMIT as usize + 1];
    data[..line.len()].copy_from_slice(line);
    assert_eq!(scan_after(&data, usize::MAX, 1).unwrap(), None);
    assert_eq!(
        scan(&data[..data.len() - 1], usize::MAX)
            .unwrap()
            .as_deref(),
        Some("3.29")
    );
}

#[test]
fn oversized_web_root_line_is_discarded_until_previous_newline() {
    let suffix = b"] Web root: https://example.invalid/patch/3.29/";
    let mut line = vec![b'x'; MAX_PARTIAL - suffix.len()];
    line.extend_from_slice(suffix);
    line.push(b'\n');
    assert_eq!(scan(&line, usize::MAX).unwrap().as_deref(), Some("3.29"));

    let mut data = b"[synthetic] Web root: https://example.invalid/patch/3.28/\n".to_vec();
    let start = data.len();
    data.resize(start + 32 * MAX_PARTIAL, b'x');
    data.extend_from_slice(&line);

    assert_eq!(scan(&data[start..], usize::MAX).unwrap(), None);
    assert_eq!(scan(&data, usize::MAX).unwrap().as_deref(), Some("3.28"));
}

#[test]
fn web_root_scan_stops_before_reading_next_block() {
    let reads = Cell::new(0);
    let result = scan_startup(
        ID,
        (8 * MAX_PARTIAL) as u64,
        || reads.get() == 2,
        |_, buffer| {
            reads.set(reads.get() + 1);
            buffer.fill(b'x');
            Ok(buffer.len())
        },
    );

    assert_eq!(
        result.map(drop).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert_eq!(reads.get(), 2);
}

#[test]
fn web_root_read_errors_propagate() {
    assert_eq!(
        scan_startup(
            ID,
            10,
            || false,
            |_, _| Err(io::ErrorKind::PermissionDenied.into())
        )
        .map(drop)
        .unwrap_err()
        .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        scan_startup(ID, 10, || false, |_, _| Ok(0))
            .map(drop)
            .unwrap_err()
            .kind(),
        io::ErrorKind::UnexpectedEof
    );
}

#[test]
fn stale_log_requires_grace_no_activity_and_an_older_modification_time() {
    let grace = Duration::from_secs(60);
    let started = UNIX_EPOCH + Duration::from_secs(100);
    let older = started - Duration::from_millis(5_001);
    assert!(is_stale_log(grace, false, Some(older), Some(started)));
    for (elapsed, activity, modified, game_started) in [
        (
            grace - Duration::from_millis(1),
            false,
            Some(older),
            Some(started),
        ),
        (grace, true, Some(older), Some(started)),
        (
            grace,
            false,
            Some(started - Duration::from_secs(5)),
            Some(started),
        ),
        (grace, false, Some(started), Some(started)),
        (
            grace,
            false,
            Some(started + Duration::from_secs(1)),
            Some(started),
        ),
        (grace, false, Some(older), None),
        (grace, false, None, Some(started)),
    ] {
        assert!(!is_stale_log(elapsed, activity, modified, game_started));
    }
}

#[test]
fn seeded_tail_chunkings_match_complete_lines_and_synthetic_event_order() {
    for seed in [0x5EED_2026, 0xC0DE_0001] {
        let mut rng = seed;
        for poe2 in [false, true] {
            let mut bytes = Vec::new();
            let mut mandatory_cuts = Vec::new();
            let mut expected_events = Vec::new();
            for (index, (line, expected)) in super::log_parse::synthetic_events(poe2)
                .into_iter()
                .enumerate()
            {
                let start = bytes.len();
                bytes.extend_from_slice(line.as_bytes());
                mandatory_cuts.extend(
                    line.char_indices()
                        .filter(|&(_, c)| c.len_utf8() > 1)
                        .map(|(offset, _)| start + offset + 1),
                );
                mandatory_cuts.push(bytes.len() + 1);
                bytes.extend_from_slice(b"\r\n");
                expected_events.push(expected);
                if index < 3 {
                    let length = MAX_PARTIAL + index - 1;
                    bytes.resize(bytes.len() + length - 1, b'x');
                    bytes.extend_from_slice(b"\r\n");
                    mandatory_cuts.extend([bytes.len() - 2, bytes.len() - 1, bytes.len()]);
                }
            }
            bytes.extend_from_slice(b"\n\r\nunfinished");
            let mut reference_lines = Vec::new();
            let mut reference_oversized = 0;
            for line in bytes.split_inclusive(|&byte| byte == b'\n') {
                let Some(line) = line.strip_suffix(b"\n") else {
                    break;
                };
                if line.len() > MAX_PARTIAL {
                    reference_oversized += 1;
                } else {
                    let line = line.strip_suffix(b"\r").unwrap_or(line);
                    if !line.is_empty() {
                        reference_lines.push(String::from_utf8(line.to_vec()).unwrap());
                    }
                }
            }
            for step in 0..24 {
                let context = format!("seed={seed:#x} step={step} poe2={poe2}");
                let mut cuts = mandatory_cuts.clone();
                let mut offset = 0;
                while offset < bytes.len() {
                    offset += 1 + (super::xorshift64(&mut rng) % 8192) as usize;
                    cuts.push(offset.min(bytes.len()));
                }
                cuts.sort_unstable();
                cuts.dedup();
                let mut tail = TailState::at_end(ID, 0);
                let mut lines = Vec::new();
                let mut oversized = 0;
                let mut start = 0;
                for end in cuts {
                    let chunk = tail.on_bytes(&bytes[start..end]);
                    lines.extend(chunk.lines);
                    oversized += chunk.oversized;
                    start = end;
                    assert_eq!(
                        tail.next_offset(ID, bytes.len() as u64),
                        end as u64,
                        "{context} offset={end}"
                    );
                }
                assert_eq!(lines, reference_lines, "{context}");
                assert_eq!(oversized, reference_oversized, "{context}");
                assert_eq!(
                    lines
                        .iter()
                        .filter_map(|line| parse_line(line))
                        .collect::<Vec<_>>(),
                    expected_events,
                    "{context}"
                );
                assert_eq!(
                    tail.next_offset(ID, bytes.len() as u64),
                    bytes.len() as u64,
                    "{context}"
                );
            }
        }
    }
}

#[test]
fn rotation_and_truncation_clear_both_partial_and_discarding_states() {
    let partial = &"한글".as_bytes()[..2];
    let oversized = vec![b'x'; MAX_PARTIAL + 1];
    for (case, rotate) in [false, true].into_iter().enumerate() {
        for (step, prefix) in [partial, oversized.as_slice()].into_iter().enumerate() {
            let identity = if rotate {
                FileIdentity {
                    index: ID.index + 1,
                    ..ID
                }
            } else {
                ID
            };
            let mut state = TailState::at_end(ID, 128);
            state.on_bytes(prefix);
            let fresh = "새 줄\r\n".as_bytes();
            let len = if rotate {
                256 + prefix.len() as u64
            } else {
                fresh.len() as u64
            };
            assert_eq!(
                state.next_offset(identity, len),
                0,
                "case={case} step={step}"
            );
            let chunk = state.on_bytes(fresh);
            assert_eq!(chunk.lines, ["새 줄"], "case={case} step={step}");
            assert_eq!(chunk.oversized, 0, "case={case} step={step}");
            assert_eq!(
                state.next_offset(identity, len),
                fresh.len() as u64,
                "case={case} step={step}"
            );
        }
    }
}
