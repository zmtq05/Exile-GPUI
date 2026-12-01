use exile_core::log::is_stale_log;
use exile_core::log::tail::{
    FileIdentity, MAX_PARTIAL, TailState, WEB_ROOT_SEARCH_LIMIT, find_last_web_root,
};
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
    find_last_web_root(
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
fn web_root_at_file_start_and_unterminated_end() {
    assert_eq!(
        scan(
            b"[synthetic] Web root: https://example.invalid/patch/3.29/",
            usize::MAX
        )
        .unwrap()
        .as_deref(),
        Some("3.29")
    );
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
    let result = find_last_web_root(
        (8 * MAX_PARTIAL) as u64,
        || reads.get() == 2,
        |_, buffer| {
            reads.set(reads.get() + 1);
            buffer.fill(b'x');
            Ok(buffer.len())
        },
    );

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert_eq!(reads.get(), 2);
}

#[test]
fn web_root_read_errors_propagate() {
    assert_eq!(
        find_last_web_root(
            10,
            || false,
            |_, _| Err(io::ErrorKind::PermissionDenied.into())
        )
        .unwrap_err()
        .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        find_last_web_root(10, || false, |_, _| Ok(0))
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
