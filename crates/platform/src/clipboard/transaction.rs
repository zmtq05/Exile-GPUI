use std::sync::atomic::Ordering;

use windows::Win32::System::DataExchange::{EmptyClipboard, GetClipboardData};
use windows::Win32::System::Ole::CF_UNICODETEXT;

use super::snapshot::SavedFormat;
use super::win32::{Clipboard, ClipboardMemory, allocate};
use super::{
    ClipboardError, FORMATS, MAX_PUBLIC_BYTES, NEXT_WRITE, OUR_SEQUENCE, OUR_WRITE, PROCESS_COOKIE,
    Restore, Saved, is_our_current_write, matches_sequence, may_read_current, sequence,
};

/// Publishes ordinary clipboard text and returns the sequence observed under the write lock.
pub fn write_text(text: &str) -> Result<u32, ClipboardError> {
    let text = allocate_text(text)?;
    let mut open = Clipboard::open()?;
    publish_text(&mut open, text, None)?;
    open.published_sequence()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardWriteOutcome {
    Skipped,
    Written(Option<u32>),
}

/// 복사를 요청한 뒤 내용이 바뀌었거나 번호를 모르면 쓰지 않는다.
/// 게시 후 소유권을 다시 확인하지 못하면 Written(None)을 반환한다.
pub fn write_text_if_sequence(
    text: &str,
    expected_seq: u32,
) -> Result<ClipboardWriteOutcome, ClipboardError> {
    let text = allocate_text(text)?;
    conditional_write(
        Clipboard::open()?,
        text,
        expected_seq,
        Clipboard::finish_restore,
    )
}

fn conditional_write<B: Board>(
    mut board: B,
    text: B::Memory,
    expected: u32,
    finish: impl FnOnce(B) -> Option<u32>,
) -> Result<ClipboardWriteOutcome, ClipboardError> {
    if !publish_text(&mut board, text, Some(expected))? {
        return Ok(ClipboardWriteOutcome::Skipped);
    }
    Ok(ClipboardWriteOutcome::Written(finish(board)))
}

fn publish_text<B: Board>(
    board: &mut B,
    text: B::Memory,
    expected: Option<u32>,
) -> Result<bool, ClipboardError> {
    if !board.empty_for_write(expected)? {
        return Ok(false);
    }
    if !board.publish(CF_UNICODETEXT.0.into(), text) {
        return Err(ClipboardError::MutatedNotRestored);
    }
    Ok(true)
}

/// 저장 시점의 번호가 그대로일 때만 게시한다. 현재 번호가 바뀌었거나 확인할 수 없으면 `Ok(None)`.
pub fn set_private_text_if_sequence(
    saved: &Saved,
    text: &str,
    saved_seq: u32,
) -> Result<Option<u32>, ClipboardError> {
    if FORMATS.contains(&0) {
        return Err(ClipboardError::Write);
    }
    let text = allocate_text(text)?;
    let history = allocate(&[0u32])?;
    let cloud = allocate(&[0u32])?;
    let write = NEXT_WRITE.fetch_add(1, Ordering::Relaxed);
    let identity = allocate(&[*PROCESS_COOKIE, write])?;
    let mut open = Clipboard::open()?;
    if !replace(
        &mut open,
        saved,
        [
            (FORMATS[1], ClipboardMemory::Global(history)),
            (FORMATS[2], ClipboardMemory::Global(cloud)),
            (FORMATS[3], ClipboardMemory::Global(identity)),
            (CF_UNICODETEXT.0.into(), text),
        ],
        saved_seq,
    )? {
        return Ok(None);
    }
    OUR_SEQUENCE.store(0, Ordering::Release);
    OUR_WRITE.store(write, Ordering::Release);
    // SAFETY: 쓰기부터 계속 열어 둔 클립보드에서 방금 게시한 메모리 핸들만 조회한다.
    let expected = unsafe { GetClipboardData(CF_UNICODETEXT.0.into()) }
        .map_err(|_| ClipboardError::PublishedWrite)?;
    open.finish_write(expected).map(Some)
}

trait Board {
    type Memory;
    fn sequence(&self) -> u32;
    fn empty(&mut self) -> bool;
    fn publish(&mut self, format: u32, memory: Self::Memory) -> bool;
    fn republish(&mut self, saved: &SavedFormat) -> bool;

    fn empty_for_write(&mut self, expected: Option<u32>) -> Result<bool, ClipboardError> {
        if expected.is_some_and(|seq| !matches_sequence(self.sequence(), seq)) {
            return Ok(false);
        }
        if !self.empty() {
            return Err(ClipboardError::Write);
        }
        Ok(true)
    }
}

fn replace<B: Board>(
    board: &mut B,
    saved: &Saved,
    ours: [(u32, B::Memory); 4],
    expected: u32,
) -> Result<bool, ClipboardError> {
    if !board.empty_for_write(Some(expected))? {
        return Ok(false);
    }
    for (format, memory) in ours {
        if !board.publish(format, memory) {
            return Err(roll_back(board, saved));
        }
    }
    Ok(true)
}

fn roll_back(board: &mut impl Board, saved: &Saved) -> ClipboardError {
    if !board.empty() {
        return ClipboardError::MutatedNotRestored;
    }
    let mut restored = true;
    for format in &saved.formats {
        restored &= board.republish(format);
    }
    if !restored {
        ClipboardError::MutatedNotRestored
    } else if saved.private {
        ClipboardError::Cleared
    } else {
        ClipboardError::RolledBack
    }
}

fn allocate_text(text: &str) -> Result<ClipboardMemory, ClipboardError> {
    let units = unicode_text(text, MAX_PUBLIC_BYTES)?;
    allocate(&units).map(ClipboardMemory::Global)
}

fn unicode_text(text: &str, byte_limit: usize) -> Result<Vec<u16>, ClipboardError> {
    if text.contains('\0') {
        return Err(ClipboardError::Write);
    }
    let max_units = byte_limit / size_of::<u16>();
    let len = text.encode_utf16().take(max_units).count();
    if len >= max_units {
        return Err(ClipboardError::TooLarge);
    }
    let mut units = Vec::new();
    units
        .try_reserve_exact(len + 1)
        .map_err(|_| ClipboardError::Write)?;
    units.extend(text.encode_utf16());
    units.push(0);
    Ok(units)
}

/// 원문이 같아도 쓰기 번호와 식별 표시가 우리 것이 아니면 읽거나 복원하지 않는다.
/// 게시 마무리 실패로 쓰기 번호를 모르면 개인정보 제외 표시를 유지한 채 복원을 건너뛴다.
pub fn restore_if_unchanged(
    saved: &Saved,
    ours: &str,
    seq: u32,
) -> Result<Restore, ClipboardError> {
    let open = Clipboard::open()?;
    restore_when_current(sequence(), seq, || {
        if !is_current_text(&open, ours)? {
            return Ok(Restore::Skipped);
        }
        restore_saved(open, saved)
    })
}

fn is_current_text(open: &Clipboard, ours: &str) -> Result<bool, ClipboardError> {
    if !may_read_current(open)? || !is_our_current_write(open)? {
        return Ok(false);
    }
    let Some(current) = open.read_current_utf16()? else {
        return Ok(false);
    };
    Ok(current.units().eq(ours.encode_utf16()))
}

/// 클립보드를 열고 번호를 비교한 뒤, 같은 열기 구간에서 지원하는 저장 내용을 복원한다.
/// 호출자가 본 내용이 바뀌었거나 번호가 없으면 현재 내용은 건드리지 않는다.
pub fn restore_if_sequence(saved: &Saved, seq: u32) -> Result<Restore, ClipboardError> {
    let open = Clipboard::open()?;
    restore_when_current(sequence(), seq, || restore_saved(open, saved))
}

fn restore_when_current(
    current: u32,
    expected: u32,
    restore: impl FnOnce() -> Result<Restore, ClipboardError>,
) -> Result<Restore, ClipboardError> {
    if matches_sequence(current, expected) {
        restore()
    } else {
        Ok(Restore::Skipped)
    }
}

fn restore_saved(mut open: Clipboard, saved: &Saved) -> Result<Restore, ClipboardError> {
    let mut formats = Vec::new();
    formats
        .try_reserve_exact(saved.formats.len())
        .map_err(|_| ClipboardError::Write)?;
    for format in &saved.formats {
        formats.push(format.prepare()?);
    }
    restore_prepared(&mut open, formats)?;
    Ok(Restore::Restored(open.finish_restore()))
}

fn restore_prepared<B: Board>(
    board: &mut B,
    formats: impl IntoIterator<Item = (u32, B::Memory)>,
) -> Result<(), ClipboardError> {
    if !board.empty() {
        return Err(ClipboardError::Write);
    }
    let mut result = Ok(());
    for (format, memory) in formats {
        if !board.publish(format, memory) {
            result = Err(ClipboardError::Write);
        }
    }
    result
}

impl Board for Clipboard {
    type Memory = ClipboardMemory;

    fn sequence(&self) -> u32 {
        sequence()
    }

    fn empty(&mut self) -> bool {
        // SAFETY: 이 스레드가 유효한 소유 창으로 연 클립보드다.
        unsafe { EmptyClipboard() }.is_ok()
    }

    fn publish(&mut self, format: u32, memory: ClipboardMemory) -> bool {
        memory.publish(format).is_ok()
    }

    fn republish(&mut self, saved: &SavedFormat) -> bool {
        saved
            .prepare()
            .and_then(|(format, memory)| memory.publish(format))
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_copy_survives_failed_relock() {
        let board = FakeBoard::failing(&[]);
        let result = conditional_write(board, (), 10, |board| {
            assert_eq!(board.ops, [Op::Empty, Op::Publish(CF_UNICODETEXT.0.into())]);
            None
        });
        assert!(matches!(result, Ok(ClipboardWriteOutcome::Written(None))));
    }

    #[test]
    fn conditional_copy_publishes_only_unicode_text_for_the_requested_sequence() {
        for (current, expected) in [(11, 10), (0, 0), (10, 0), (0, 10), (10, 10)] {
            let mut board = FakeBoard::failing(&[]);
            board.sequence = current;
            let published = publish_text(&mut board, (), Some(expected)).unwrap();
            if current == 10 && expected == 10 {
                assert!(published);
                assert_eq!(board.ops, [Op::Empty, Op::Publish(CF_UNICODETEXT.0.into())]);
            } else {
                assert!(!published);
                assert!(board.ops.is_empty());
            }
        }
    }

    #[test]
    fn conditional_copy_reports_failure_before_and_after_emptying() {
        let mut board = FakeBoard::failing(&[0]);
        assert!(matches!(
            publish_text(&mut board, (), Some(10)),
            Err(ClipboardError::Write)
        ));
        assert_eq!(board.ops, [Op::Empty]);
        let mut board = FakeBoard::failing(&[1]);
        assert!(matches!(
            publish_text(&mut board, (), Some(10)),
            Err(ClipboardError::MutatedNotRestored)
        ));
        assert_eq!(board.ops, [Op::Empty, Op::Publish(CF_UNICODETEXT.0.into())]);
    }

    #[test]
    fn private_write_skips_empty_and_publish_for_changed_or_unknown_sequences() {
        for (current, expected) in [(43, 42), (0, 0), (42, 0), (0, 42)] {
            let mut board = FakeBoard::failing(&[]);
            board.sequence = current;
            assert!(!replace(&mut board, &public(), OURS, expected).unwrap());
            assert!(board.ops.is_empty());
        }
    }

    #[test]
    fn restore_only_runs_for_the_sequence_observed_by_the_request() {
        for (current, expected, result) in [
            (6, 6, Restore::Restored(Some(7))),
            (7, 6, Restore::Skipped),
            (0, 0, Restore::Skipped),
        ] {
            let mut restored = false;
            assert_eq!(
                restore_when_current(current, expected, || {
                    restored = true;
                    Ok(Restore::Restored(Some(7)))
                })
                .unwrap(),
                result
            );
            assert_eq!(restored, result.is_restored());
        }
    }

    #[test]
    fn write_budget_includes_the_terminator_and_both_surrogates() {
        for (text, required) in [("", 2), ("가", 4), ("a가", 6), ("😃", 6), ("😃가", 8)] {
            for limit in [0, required - 2, required - 1] {
                assert!(matches!(
                    unicode_text(text, limit),
                    Err(ClipboardError::TooLarge)
                ));
            }
            let units = unicode_text(text, required).unwrap();
            assert_eq!(size_of_val(units.as_slice()), required);
            assert_eq!(units.last(), Some(&0));
            assert_eq!(String::from_utf16(&units[..units.len() - 1]).unwrap(), text);
        }
    }

    #[test]
    fn text_with_nul_is_rejected_before_writing() {
        for text in ["a\0b", "\0", "끝\0"] {
            assert!(matches!(
                unicode_text(text, MAX_PUBLIC_BYTES),
                Err(ClipboardError::Write)
            ));
        }
        assert_eq!(
            unicode_text("가a", MAX_PUBLIC_BYTES).unwrap(),
            [0xAC00, 0x61, 0]
        );
    }

    #[derive(Debug, PartialEq)]
    enum Op {
        Empty,
        Publish(u32),
        Republish(u32, Vec<u8>),
    }

    struct FakeBoard {
        sequence: u32,
        ops: Vec<Op>,
        fail: Vec<usize>,
    }

    impl FakeBoard {
        fn failing(fail: &[usize]) -> Self {
            Self {
                sequence: 10,
                ops: Vec::new(),
                fail: fail.to_vec(),
            }
        }

        fn step(&mut self, op: Op) -> bool {
            let ok = !self.fail.contains(&self.ops.len());
            self.ops.push(op);
            ok
        }
    }

    impl Board for FakeBoard {
        type Memory = ();

        fn sequence(&self) -> u32 {
            self.sequence
        }

        fn empty(&mut self) -> bool {
            self.step(Op::Empty)
        }

        fn publish(&mut self, format: u32, _: ()) -> bool {
            self.step(Op::Publish(format))
        }

        fn republish(&mut self, saved: &SavedFormat) -> bool {
            let SavedFormat::Global { format, bytes } = saved else {
                panic!("전역 메모리 시험 형식");
            };
            self.step(Op::Republish(*format, bytes.clone()))
        }
    }

    const OURS: [(u32, ()); 4] = [(101, ()), (102, ()), (103, ()), (13, ())];

    fn public() -> Saved {
        Saved {
            private: false,
            formats: vec![
                SavedFormat::Global {
                    format: 0xc000,
                    bytes: b"test HTML\0".to_vec(),
                },
                SavedFormat::Global {
                    format: CF_UNICODETEXT.0.into(),
                    bytes: [0x41, 0, 0, 0].to_vec(),
                },
            ],
        }
    }

    #[test]
    fn write_publishes_marks_before_text() {
        let mut board = FakeBoard::failing(&[]);
        assert!(replace(&mut board, &public(), OURS, 10).unwrap());
        assert_eq!(
            board.ops,
            [
                Op::Empty,
                Op::Publish(101),
                Op::Publish(102),
                Op::Publish(103),
                Op::Publish(13)
            ]
        );
    }

    #[test]
    fn failed_empty_leaves_clipboard_untouched() {
        let mut board = FakeBoard::failing(&[0]);
        assert!(matches!(
            replace(&mut board, &public(), OURS, 10),
            Err(ClipboardError::Write)
        ));
        assert_eq!(board.ops, [Op::Empty]);
    }

    #[test]
    fn restore_attempts_every_prepared_format_after_a_publish_failure() {
        let formats = [(101, ()), (102, ()), (13, ())];
        let mut blocked = FakeBoard::failing(&[0]);
        assert!(matches!(
            restore_prepared(&mut blocked, formats),
            Err(ClipboardError::Write)
        ));
        assert_eq!(blocked.ops, [Op::Empty]);
        for mask in 0..8 {
            let fail: Vec<_> = (1..=3)
                .filter(|step| mask & (1 << (step - 1)) != 0)
                .collect();
            let mut board = FakeBoard::failing(&fail);
            let result = restore_prepared(&mut board, formats);
            if mask == 0 {
                result.unwrap();
            } else {
                assert!(matches!(result, Err(ClipboardError::Write)), "{mask:03b}");
            }
            assert_eq!(
                board.ops,
                [
                    Op::Empty,
                    Op::Publish(101),
                    Op::Publish(102),
                    Op::Publish(13)
                ],
                "{mask:03b}"
            );
        }
    }

    #[test]
    fn failure_after_empty_republishes_saved_formats() {
        for (fail, attempted) in [
            (1, &[101][..]),
            (2, &[101, 102][..]),
            (3, &[101, 102, 103][..]),
            (4, &[101, 102, 103, 13][..]),
        ] {
            let mut expected = vec![Op::Empty];
            expected.extend(attempted.iter().map(|&format| Op::Publish(format)));
            expected.push(Op::Empty);
            expected.extend([
                Op::Republish(0xc000, b"test HTML\0".to_vec()),
                Op::Republish(13, vec![0x41, 0, 0, 0]),
            ]);
            // 두 번째 Empty 뒤 HTML과 텍스트를 각각 복원한다.
            for mask in 0..4 {
                let mut failures = vec![fail];
                failures.extend(
                    (0..2)
                        .filter(|i| mask & (1 << i) != 0)
                        .map(|i| fail + 2 + i),
                );
                let mut board = FakeBoard::failing(&failures);
                let result = replace(&mut board, &public(), OURS, 10);
                if mask == 0 {
                    assert!(matches!(result, Err(ClipboardError::RolledBack)));
                } else {
                    assert!(matches!(result, Err(ClipboardError::MutatedNotRestored)));
                }
                assert_eq!(board.ops, expected, "publish={fail}, rollback={mask:02b}");
            }
        }
    }

    #[test]
    fn failed_rollback_reports_mutated_clipboard() {
        let mut board = FakeBoard::failing(&[2, 3]);
        assert!(matches!(
            replace(&mut board, &public(), OURS, 10),
            Err(ClipboardError::MutatedNotRestored)
        ));
        assert_eq!(
            board.ops,
            [Op::Empty, Op::Publish(101), Op::Publish(102), Op::Empty]
        );
    }

    #[test]
    fn private_rollback_only_empties() {
        let mut board = FakeBoard::failing(&[4]);
        assert_eq!(
            replace(&mut board, &Saved::private(), OURS, 10)
                .unwrap_err()
                .to_string(),
            "클립보드에 쓰지 못해 비웠습니다. 개인정보로 표시된 원래 내용은 보존하지 않아 되돌릴 수 없습니다"
        );
        assert_eq!(
            board.ops,
            [
                Op::Empty,
                Op::Publish(101),
                Op::Publish(102),
                Op::Publish(103),
                Op::Publish(13),
                Op::Empty
            ]
        );
    }
}
