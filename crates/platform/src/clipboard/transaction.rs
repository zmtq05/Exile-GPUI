use std::sync::atomic::Ordering;

use windows::Win32::System::DataExchange::{EmptyClipboard, GetClipboardData};
use windows::Win32::System::Ole::CF_UNICODETEXT;

use super::snapshot::SavedFormat;
use super::win32::{Clipboard, ClipboardMemory, allocate, read_current_utf16};
use super::{
    ClipboardError, FORMATS, NEXT_WRITE, OUR_SEQUENCE, OUR_WRITE, PROCESS_COOKIE, Restore, Saved,
    is_our_current_write, matches_write_sequence, may_read_current, sequence,
};

/// Publishes ordinary clipboard text and returns the sequence observed under the write lock.
pub fn write_text(text: &str) -> Result<u32, ClipboardError> {
    let text = allocate(&unicode_text(text)?)?;
    let mut open = Clipboard::open()?;
    if !open.empty() {
        return Err(ClipboardError::Write);
    }
    if !open.publish(CF_UNICODETEXT.0.into(), ClipboardMemory::Global(text)) {
        return Err(ClipboardError::MutatedNotRestored);
    }
    let seq = sequence();
    if seq == 0 {
        return Err(ClipboardError::PublishedWrite);
    }
    Ok(seq)
}

/// 저장 시점의 번호가 그대로일 때만 게시한다. 현재 번호가 바뀌었거나 확인할 수 없으면 `Ok(None)`.
pub fn set_private_text_if_sequence(
    saved: &Saved,
    text: &str,
    saved_seq: u32,
) -> Result<Option<u32>, ClipboardError> {
    let text = unicode_text(text)?;
    if FORMATS.contains(&0) {
        return Err(ClipboardError::Write);
    }
    let text = allocate(&text)?;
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
            (CF_UNICODETEXT.0.into(), ClipboardMemory::Global(text)),
        ],
        matches_write_sequence(sequence(), saved_seq),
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
    fn empty(&mut self) -> bool;
    fn publish(&mut self, format: u32, memory: Self::Memory) -> bool;
    fn republish(&mut self, saved: &SavedFormat) -> bool;
}

fn replace<B: Board>(
    board: &mut B,
    saved: &Saved,
    ours: [(u32, B::Memory); 4],
    can_replace: bool,
) -> Result<bool, ClipboardError> {
    if !can_replace {
        return Ok(false);
    }
    if !board.empty() {
        return Err(ClipboardError::Write);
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

fn unicode_text(text: &str) -> Result<Vec<u16>, ClipboardError> {
    if text.contains('\0') {
        return Err(ClipboardError::Write);
    }
    Ok(text.encode_utf16().chain([0]).collect())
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
        if !is_current_text(ours)? {
            return Ok(Restore::Skipped);
        }
        restore_saved(open, saved)
    })
}

fn is_current_text(ours: &str) -> Result<bool, ClipboardError> {
    if !may_read_current()? || !is_our_current_write()? {
        return Ok(false);
    }
    let Some(current) = read_current_utf16()? else {
        return Ok(false);
    };
    let units = current.units();
    Ok(units[..units.len() - 1]
        .iter()
        .copied()
        .eq(ours.encode_utf16()))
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
    if matches_write_sequence(current, expected) {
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
    use std::mem::MaybeUninit;

    use super::*;

    #[test]
    fn changed_capture_sequence_skips_empty_and_publish() {
        let mut board = FakeBoard::failing(&[]);
        let can_replace = matches_write_sequence(43, 42);
        assert!(!replace(&mut board, &public(), OURS, can_replace).unwrap());
        assert!(board.ops.is_empty());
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
    fn text_with_nul_is_rejected_before_writing() {
        for text in ["a\0b", "\0", "끝\0"] {
            assert!(matches!(unicode_text(text), Err(ClipboardError::Write)));
        }
        assert_eq!(unicode_text("가a").unwrap(), [0xAC00, 0x61, 0]);
    }

    #[derive(Debug, PartialEq)]
    enum Op {
        Empty,
        Publish(u32),
        Republish(u32, Vec<u8>),
    }

    struct FakeBoard {
        ops: Vec<Op>,
        fail: Vec<usize>,
    }

    impl FakeBoard {
        fn failing(fail: &[usize]) -> Self {
            Self {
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
            // SAFETY: 이 보드에 넘기는 시험 픽스처는 모든 바이트를 초기화한다.
            let bytes = bytes
                .iter()
                .map(|byte| unsafe { byte.assume_init() })
                .collect();
            self.step(Op::Republish(*format, bytes))
        }
    }

    const OURS: [(u32, ()); 4] = [(101, ()), (102, ()), (103, ()), (13, ())];

    fn public() -> Saved {
        Saved {
            private: false,
            formats: vec![
                SavedFormat::Global {
                    format: 0xc000,
                    bytes: b"test HTML\0".map(MaybeUninit::new).to_vec(),
                },
                SavedFormat::Global {
                    format: CF_UNICODETEXT.0.into(),
                    bytes: [0x41, 0, 0, 0].map(MaybeUninit::new).to_vec(),
                },
            ],
        }
    }

    #[test]
    fn write_publishes_marks_before_text() {
        let mut board = FakeBoard::failing(&[]);
        assert!(replace(&mut board, &public(), OURS, true).is_ok());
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
            replace(&mut board, &public(), OURS, true),
            Err(ClipboardError::Write)
        ));
        assert_eq!(board.ops, [Op::Empty]);
    }

    #[test]
    fn restore_attempts_every_prepared_format_after_a_publish_failure() {
        for fail in [1, 2] {
            let mut board = FakeBoard::failing(&[fail]);
            let result = restore_prepared(&mut board, [(101, ()), (102, ()), (13, ())]);
            assert!(matches!(result, Err(ClipboardError::Write)));
            assert_eq!(
                board.ops,
                [
                    Op::Empty,
                    Op::Publish(101),
                    Op::Publish(102),
                    Op::Publish(13)
                ]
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
            let mut board = FakeBoard::failing(&[fail]);
            assert!(
                matches!(
                    replace(&mut board, &public(), OURS, true),
                    Err(ClipboardError::RolledBack)
                ),
                "{fail}"
            );
            let mut expected = vec![Op::Empty];
            expected.extend(attempted.iter().map(|&format| Op::Publish(format)));
            expected.push(Op::Empty);
            expected.extend([
                Op::Republish(0xc000, b"test HTML\0".to_vec()),
                Op::Republish(13, vec![0x41, 0, 0, 0]),
            ]);
            assert_eq!(board.ops, expected, "{fail}");
        }
    }

    #[test]
    fn failed_rollback_reports_mutated_clipboard() {
        let mut board = FakeBoard::failing(&[2, 3]);
        assert!(matches!(
            replace(&mut board, &public(), OURS, true),
            Err(ClipboardError::MutatedNotRestored)
        ));
        assert_eq!(
            board.ops,
            [Op::Empty, Op::Publish(101), Op::Publish(102), Op::Empty]
        );
        let mut board = FakeBoard::failing(&[1, 3]);
        assert!(matches!(
            replace(&mut board, &public(), OURS, true),
            Err(ClipboardError::MutatedNotRestored)
        ));
        let mut expected = vec![Op::Empty, Op::Publish(101), Op::Empty];
        expected.extend([
            Op::Republish(0xc000, b"test HTML\0".to_vec()),
            Op::Republish(13, vec![0x41, 0, 0, 0]),
        ]);
        assert_eq!(board.ops, expected);
    }

    #[test]
    fn private_rollback_only_empties() {
        let mut board = FakeBoard::failing(&[4]);
        assert_eq!(
            replace(&mut board, &Saved::private(), OURS, true)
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
