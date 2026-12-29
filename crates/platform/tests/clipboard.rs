#![cfg(windows)]

use std::cell::Cell;
use std::sync::Mutex;

use exile_platform::clipboard::{
    ClipboardError, ClipboardWriteOutcome, FineTimer, Restore, Saved, read_text,
    read_text_with_sequence, restore_if_sequence, sequence, set_private_text_if_sequence,
    try_read_text, write_text, write_text_if_sequence,
};
use windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, SetLastError, WPARAM,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_DSPTEXT, CF_HDROP, CF_LOCALE, CF_MAX, CF_PALETTE, CF_TEXT, CF_UNICODETEXT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_NCDESTROY,
    WM_RENDERFORMAT,
};
use windows::core::{Owned, PCWSTR, w};

#[test]
fn write_error_preserves_publication_state() {
    assert!(ClipboardError::PublishedWrite.text_was_published());
    for error in [
        ClipboardError::Open,
        ClipboardError::Write,
        ClipboardError::RolledBack,
        ClipboardError::Cleared,
        ClipboardError::MutatedNotRestored,
        ClipboardError::Read,
        ClipboardError::TooLarge,
    ] {
        assert!(!error.text_was_published());
    }
}

struct Clipboard {
    hwnd: HWND,
    owned_write: bool,
    open: bool,
}
impl Clipboard {
    fn open() -> Self {
        // SAFETY: 테스트 전용 메시지 전용 창을 만들어 클립보드를 연다.
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .unwrap();
            for attempt in 0..20 {
                if OpenClipboard(Some(hwnd)).is_ok() {
                    return Self {
                        hwnd,
                        owned_write: false,
                        open: true,
                    };
                }
                if attempt < 19 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            let _ = DestroyWindow(hwnd);
            panic!("시험 클립보드 열기 실패");
        }
    }

    fn clear(&mut self) {
        // SAFETY: `self`가 클립보드를 열어 둔 상태에서 내용을 비우고 소유권을 확보한다.
        unsafe {
            EmptyClipboard().unwrap();
        }
        self.owned_write = true;
    }

    fn put(&mut self, format: u32, bytes: &[u8]) {
        put_raw(format, bytes).unwrap();
    }

    fn record_owned_sequence(&mut self) -> Option<u32> {
        if !self.open {
            return None;
        }
        // SAFETY: `self.hwnd`를 유지한 채 닫아 OS 파생 형식 합성을 끝내고, 다시 열어 여전히 우리가 소유자인 경우에만 번호를 읽는다.
        unsafe {
            CloseClipboard().ok()?;
            self.open = false;
            let mut recorded = None;
            for attempt in 0..20 {
                if OpenClipboard(Some(self.hwnd)).is_ok() {
                    self.open = true;
                    if GetClipboardOwner().is_ok_and(|owner| owner == self.hwnd) {
                        let seq = sequence();
                        note_sequence(seq);
                        recorded = Some(seq);
                    }
                    CloseClipboard().ok()?;
                    self.open = false;
                    break;
                }
                if attempt < 19 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            recorded
        }
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        if self.owned_write && self.open {
            let _ = self.record_owned_sequence();
        }
        // SAFETY: 열려 있으면 클립보드를 닫고 `open`이 만든 메시지 전용 창을 해제한다.
        unsafe {
            if self.open {
                let _ = CloseClipboard();
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
fn format(name: &str) -> u32 {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: `name`은 null로 끝나고 호출 동안 살아 있다.
    let id = unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) };
    assert_ne!(id, 0);
    id
}
thread_local! {
    static LAST_TEST_SEQUENCE: Cell<Option<u32>> = const { Cell::new(None) };
}

fn note_sequence(seq: u32) {
    LAST_TEST_SEQUENCE.set(Some(seq));
}

fn prepare_raw(bytes: &[u8]) -> windows::core::Result<Owned<HGLOBAL>> {
    // SAFETY: 소유한 메모리를 잠그고 할당한 길이만큼 복사한다.
    unsafe {
        let memory = Owned::new(GlobalAlloc(GMEM_MOVEABLE, bytes.len())?);
        let ptr = GlobalLock(*memory);
        if ptr.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
        let _ = GlobalUnlock(*memory);
        Ok(memory)
    }
}

#[test]
fn delayed_rendering_handles_an_empty_allocation_without_panicking() {
    assert!(prepare_raw(&[]).is_err());
    let memory = prepare_raw(&text_bytes("가")).unwrap();
    // SAFETY: 이 시험이 할당을 소유하고 있다.
    assert!(unsafe { GlobalSize(*memory) } >= 4);
}

fn put_raw(format: u32, bytes: &[u8]) -> windows::core::Result<()> {
    let memory = prepare_raw(bytes)?;
    // SAFETY: 게시자가 클립보드를 열었거나 WM_RENDERFORMAT을 처리 중이다. 성공한 메모리만 OS에 넘긴다.
    unsafe { SetClipboardData(format, Some(HANDLE(memory.0))) }?;
    std::mem::forget(memory);
    Ok(())
}
fn text_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_ne_bytes)
        .collect()
}
fn write_public(text: &str) {
    write_public_with(text, &[]);
}
fn write_public_with(text: &str, extra: &[(u32, &[u8])]) {
    let mut open = Clipboard::open();
    open.clear();
    open.put(CF_UNICODETEXT.0.into(), &text_bytes(text));
    for &(fmt, bytes) in extra {
        open.put(fmt, bytes);
    }
}
struct RestoreGuard(Saved);

impl Drop for RestoreGuard {
    fn drop(&mut self) {
        if let Some(seq) = LAST_TEST_SEQUENCE.take() {
            let result = restore_if_sequence(&self.0, seq);
            if !std::thread::panicking() {
                result.expect("Failed to restore the starting clipboard");
            }
        }
    }
}

fn publish_private(saved: &Saved, saved_seq: u32, text: &str) -> u32 {
    let published = set_private_text_if_sequence(saved, text, saved_seq)
        .expect("Failed to publish test clipboard text")
        .expect("Clipboard changed before test publication");
    note_sequence(published);
    published
}

fn restore_if_unchanged(saved: &Saved, ours: &str, seq: u32) -> Result<Restore, ClipboardError> {
    let result = exile_platform::clipboard::restore_if_unchanged(saved, ours, seq)?;
    if let Some(restored_seq) = result.sequence() {
        note_sequence(restored_seq);
    }
    Ok(result)
}

fn restore_copy(saved: &Saved, seq: u32) -> Result<Restore, ClipboardError> {
    let result = restore_if_sequence(saved, seq)?;
    if let Some(restored_seq) = result.sequence() {
        note_sequence(restored_seq);
    }
    Ok(result)
}

fn ensure_restorable_start() -> Result<(), String> {
    let _open = Clipboard::open();
    for name in [
        "ExcludeClipboardContentFromMonitorProcessing",
        "Clipboard Viewer Ignore",
    ] {
        // SAFETY: 클립보드를 연 상태에서 등록된 형식의 존재 여부만 확인한다.
        if unsafe { IsClipboardFormatAvailable(format(name)) }.is_ok() {
            return Err("개인정보 클립보드를 비운 뒤 시험을 실행해야 합니다".into());
        }
    }
    for name in ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"] {
        let id = format(name);
        // SAFETY: 클립보드를 연 상태에서 등록된 형식의 존재 여부만 확인한다.
        if unsafe { IsClipboardFormatAvailable(id) }.is_ok()
            && clipboard_dword(id).is_none_or(|mark| mark == 0)
        {
            return Err("개인정보 클립보드를 비운 뒤 시험을 실행해야 합니다".into());
        }
    }
    let standard = u32::from(CF_TEXT.0)..u32::from(CF_MAX.0);
    let ole = [format("DataObject"), format("Ole Private Data")];
    let mut previous = 0;
    loop {
        // SAFETY: 이 스레드의 오류 코드만 바꾼다.
        unsafe {
            SetLastError(ERROR_SUCCESS);
        }
        // SAFETY: 클립보드를 연 동안 형식 번호만 조회한다.
        let next = unsafe { EnumClipboardFormats(previous) };
        if next == 0 {
            // SAFETY: 이 스레드의 오류 코드만 읽는다.
            return if unsafe { GetLastError() } == ERROR_SUCCESS {
                Ok(())
            } else {
                Err("시험 시작 클립보드 형식을 조회할 수 없습니다".into())
            };
        }
        let can_restore = match next {
            n if n == u32::from(CF_PALETTE.0) || ole.contains(&n) => false,
            // SAFETY: 형식의 존재 여부만 조회한다.
            n if n == u32::from(CF_LOCALE.0) => unsafe {
                IsClipboardFormatAvailable(CF_UNICODETEXT.0.into()).is_ok()
            },
            _ => standard.contains(&next) || (0xc000..=0xffff).contains(&next),
        };
        if !can_restore {
            return Err(format!(
                "복원할 수 없는 클립보드 형식 번호 {next}가 있습니다. 클립보드를 비운 뒤 시험을 실행해야 합니다"
            ));
        }
        previous = next;
    }
}

fn with_original_clipboard(test: impl FnOnce()) {
    static SERIAL: Mutex<()> = Mutex::new(());
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var_os("EXILE_CLIPBOARD_TEST_CLEAR").is_some_and(|value| value == "1") {
        let _open = Clipboard::open();
        // SAFETY: 이 스레드가 클립보드를 열어 두었다.
        unsafe {
            EmptyClipboard().expect("허락받은 시험 시작 클립보드 비우기");
        }
    }
    let before = sequence();
    ensure_restorable_start().expect("시험 시작 내용 보존 검사");
    let (original, saved_seq) = Saved::capture_with_sequence().expect("시험 시작 내용 저장");
    assert_eq!(before, saved_seq, "시험 시작 전에 클립보드가 변경됨");
    let _original = RestoreGuard(original);
    let _timer = FineTimer::begin();
    test();
}

#[test]
#[ignore = "실제 클립보드를 덮어쓴다"]
fn clipboard_contract() {
    with_original_clipboard(|| {
        round_trip_restores_text();
        restore_skipped_when_clipboard_changed();
        paste_skips_new_content_between_capture_and_publish();
        paste_does_not_restore_over_a_later_private_write();
        same_public_text_does_not_authorize_restore();
        external_private_text_is_not_read();
        preserved_private_identity_does_not_authorize_read();
        private_clipboard_not_saved();
        set_private_text_marks_history_exclusion();
        dibv5_round_trip();
        copy_restore_skips_new_user_content();
        copy_read_checks_sequence_before_and_after_delayed_render();
        copy_restore_empties_instead_of_republishing_private_content();
        unsupported_start_is_rejected_without_changes();
    });
}

#[test]
#[ignore = "실제 클립보드를 덮어쓴다"]
fn restore_guard_restores_starting_text_and_preserves_a_later_external_write() {
    with_original_clipboard(|| {
        write_public("guard start");
        let guard = RestoreGuard(Saved::capture().unwrap());
        write_public("guard publication");
        drop(guard);
        let (_, restored_text) = try_read_text().unwrap();
        assert_eq!(restored_text.as_deref(), Some("guard start"));

        write_public("guard start");
        let guard = RestoreGuard(Saved::capture().unwrap());
        write_public("guard temp");
        let (inner_saved, inner_seq) = Saved::capture_with_sequence().unwrap();
        let published = publish_private(&inner_saved, inner_seq, "우리 내용");
        let restored = restore_if_unchanged(&inner_saved, "우리 내용", published).unwrap();
        assert!(restored.sequence().is_some());
        drop(guard);
        assert_eq!(read_text().as_deref(), Some("guard start"));

        write_public("guard start");
        let guard = RestoreGuard(Saved::capture().unwrap());
        write_public("guard publication");
        let published = LAST_TEST_SEQUENCE.get();
        write_public("later clipboard content");
        let external = LAST_TEST_SEQUENCE.replace(published);
        drop(guard);
        LAST_TEST_SEQUENCE.set(external);
        assert_eq!(read_text().as_deref(), Some("later clipboard content"));
    });
}

#[test]
#[ignore = "실제 클립보드를 덮어쓴다"]
fn conditional_copy_is_public_and_survives_a_temporary_paste() {
    with_original_clipboard(|| {
        write_public("old");
        let old = sequence();
        write_public("external");
        let current = sequence();
        for expected in [0, old] {
            assert_eq!(
                write_text_if_sequence("skipped", expected).unwrap(),
                ClipboardWriteOutcome::Skipped
            );
            assert_eq!(try_read_text().unwrap(), (current, Some("external".into())));
        }
        {
            let mut open = Clipboard::open();
            open.clear();
            open.put(CF_DSPTEXT.0.into(), b"display only\0");
        }
        assert!(matches!(Saved::capture(), Err(ClipboardError::Read)));
        let ClipboardWriteOutcome::Written(Some(copied)) =
            write_text_if_sequence("PoB", sequence()).unwrap()
        else {
            panic!("expected a confirmed write")
        };
        note_sequence(copied);
        assert_eq!(try_read_text().unwrap(), (copied, Some("PoB".into())));
        let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
        assert!(!saved.private);
        let temporary = publish_private(&saved, saved_seq, "temporary");
        assert!(
            restore_if_unchanged(&saved, "temporary", temporary)
                .unwrap()
                .is_restored()
        );
        assert_eq!(read_text().as_deref(), Some("PoB"));
    });
}

#[test]
#[ignore = "실제 클립보드를 덮어쓴다"]
fn clipboard_public_write_and_privacy_aware_read() {
    with_original_clipboard(|| {
        let exclude = format("ExcludeClipboardContentFromMonitorProcessing");
        write_public_with("외부 개인정보", &[(exclude, &[1])]);
        assert_eq!(try_read_text().unwrap(), (sequence(), None));

        {
            let mut open = Clipboard::open();
            open.clear();
            // 뒤따르는 낮은 서로게이트가 없는 UTF-16.
            open.put(CF_UNICODETEXT.0.into(), &[0, 0xd8, 0, 0]);
        }
        assert!(matches!(try_read_text(), Err(ClipboardError::Read)));

        let text = "가😀나";
        assert_ne!(write_text(text).unwrap(), 0);
        let published = sequence();
        assert_eq!(try_read_text().unwrap(), (published, Some(text.into())));

        assert!(matches!(write_text("a\0b"), Err(ClipboardError::Write)));
        {
            let _held = Clipboard::open();
            let write = std::thread::spawn(|| write_text("잠긴 동안 쓰지 않는다"));
            assert!(matches!(write.join().unwrap(), Err(ClipboardError::Open)));
        }
        assert_eq!(try_read_text().unwrap(), (published, Some(text.into())));
        let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
        let seq = publish_private(&saved, saved_seq, "우리 내용");
        assert!(
            restore_if_unchanged(&saved, "우리 내용", seq)
                .unwrap()
                .is_restored()
        );
        assert_eq!(try_read_text().unwrap().1.as_deref(), Some(text));
    });
}

#[test]
#[ignore = "실제 클립보드를 덮어쓴다"]
fn clipboard_restores_html_and_text() {
    with_original_clipboard(|| {
        let html = b"Version:0.9\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:0000000089\r\nEndFragment:0000000100\r\n<p>test</p>\0";
        let text = text_bytes("test");
        round_trip_formats(&[
            (format("HTML Format"), html),
            (CF_UNICODETEXT.0.into(), &text),
        ]);
    });
}

#[test]
#[ignore = "실제 클립보드를 덮어쓴다"]
fn clipboard_restores_hdrop_only() {
    with_original_clipboard(|| {
        let mut files = [20u32, 0, 0, 0, 1].map(u32::to_le_bytes).concat();
        files.extend(text_bytes("C:\\clipboard-test.txt"));
        files.extend([0, 0]);
        round_trip_formats(&[(CF_HDROP.0.into(), &files)]);
    });
}

#[test]
#[ignore = "실제 클립보드를 덮어쓴다"]
fn clipboard_restores_dib_only() {
    with_original_clipboard(|| {
        let mut dib = [0; 44];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        dib[20..24].copy_from_slice(&4u32.to_le_bytes());
        dib[40..44].copy_from_slice(&[11, 22, 33, 0]);
        round_trip_formats(&[(CF_DIB.0.into(), &dib)]);
    });
}

fn round_trip_formats(formats: &[(u32, &[u8])]) {
    {
        let mut open = Clipboard::open();
        open.clear();
        for &(format, bytes) in formats {
            open.put(format, bytes);
        }
    }
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    let seq = publish_private(&saved, saved_seq, "시험용 덮어쓰기");
    assert!(
        restore_if_unchanged(&saved, "시험용 덮어쓰기", seq)
            .unwrap()
            .is_restored()
    );
    let _open = Clipboard::open();
    let mut previous = 0;
    for &(format, expected) in formats {
        // SAFETY: `_open`이 클립보드를 열어 둔 상태이며 형식이 일치하는지 바이트 단위로 확인한다.
        unsafe {
            assert_eq!(EnumClipboardFormats(previous), format);
            let handle = HGLOBAL(GetClipboardData(format).unwrap().0);
            assert!(GlobalSize(handle) >= expected.len());
            let ptr = GlobalLock(handle);
            assert!(!ptr.is_null());
            let matches = std::slice::from_raw_parts(ptr.cast::<u8>(), expected.len()) == expected;
            let _ = GlobalUnlock(handle);
            assert!(matches, "형식 번호 {format}");
        }
        previous = format;
    }
}

fn round_trip_restores_text() {
    write_public("원래 내용 🦀\r\n두 번째 줄");
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    let seq = publish_private(&saved, saved_seq, "우리 내용");
    assert_ne!(sequence(), saved_seq);
    assert_eq!(read_text().as_deref(), Some("우리 내용"));
    assert!(
        restore_if_unchanged(&saved, "우리 내용", seq)
            .unwrap()
            .is_restored()
    );
    assert_eq!(read_text().as_deref(), Some("원래 내용 🦀\r\n두 번째 줄"));
}
fn restore_skipped_when_clipboard_changed() {
    write_public("이전 내용");
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    let seq = publish_private(&saved, saved_seq, "우리 내용");
    write_public("사용자가 바꾼 내용");
    assert_eq!(
        restore_if_unchanged(&saved, "우리 내용", seq).unwrap(),
        Restore::Skipped
    );
    assert_eq!(read_text().as_deref(), Some("사용자가 바꾼 내용"));
}

fn paste_skips_new_content_between_capture_and_publish() {
    write_public("이전 내용");
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    write_public("새 사용자 내용");
    let replacement_seq = sequence();
    assert_eq!(
        set_private_text_if_sequence(&saved, "우리 내용", saved_seq).unwrap(),
        None
    );
    assert_eq!(sequence(), replacement_seq);
    assert_eq!(read_text().as_deref(), Some("새 사용자 내용"));
}

fn paste_does_not_restore_over_a_later_private_write() {
    write_public("이전 내용");
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    let paste_seq = publish_private(&saved, saved_seq, "같은 문자열");
    let (later_saved, later_saved_seq) = Saved::capture_with_sequence().unwrap();
    let later_seq = publish_private(&later_saved, later_saved_seq, "같은 문자열");
    assert_ne!(paste_seq, later_seq);
    assert_eq!(
        restore_if_unchanged(&saved, "같은 문자열", paste_seq).unwrap(),
        Restore::Skipped
    );
    assert_eq!(sequence(), later_seq);
    assert_eq!(read_text().as_deref(), Some("같은 문자열"));
}

fn copy_restore_skips_new_user_content() {
    write_public("이전 내용");
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    assert_eq!(saved_seq, sequence());
    write_public("게임 복사 내용");
    let (copied, text) = read_text_with_sequence(sequence(), |_| true).unwrap();
    assert_eq!(text.as_deref(), Some("게임 복사 내용"));
    write_public("새 사용자 내용");
    assert_eq!(restore_copy(&saved, copied).unwrap(), Restore::Skipped);
    assert_eq!(read_text().as_deref(), Some("새 사용자 내용"));
}

fn copy_read_checks_sequence_before_and_after_delayed_render() {
    write_public("original");
    let saved = Saved::capture().unwrap();
    let mut owner = Clipboard::open();
    owner.clear();
    owner.put(CF_UNICODETEXT.0.into(), &text_bytes("observed copy"));
    let observed = owner
        .record_owned_sequence()
        .expect("observed copy clipboard owner");
    assert_eq!(
        read_text_with_sequence(observed, |pid| pid == Some(std::process::id())),
        Some((observed, Some("observed copy".into())))
    );

    // SAFETY: `owner.hwnd`는 이 스레드가 만든 유효한 창이며, 지연 렌더링 테스트를 위해 서브클래스 후 클립보드를 갱신한다.
    unsafe {
        assert!(SetWindowSubclass(owner.hwnd, Some(render_copy_text), 1, 0).as_bool());
        OpenClipboard(Some(owner.hwnd)).unwrap();
        owner.open = true;
        owner.clear();
        let _ = SetClipboardData(CF_UNICODETEXT.0.into(), None);
    }
    let replacement = owner
        .record_owned_sequence()
        .expect("delayed render clipboard owner");
    assert_ne!(replacement, observed);
    let stale = read_text_with_sequence(observed, |_| panic!("stale owner check"));
    assert_eq!(stale, None);
    let (rendered, text) =
        read_text_with_sequence(replacement, |pid| pid == Some(std::process::id())).unwrap();
    assert_eq!(text.as_deref(), Some("delayed replacement"));
    // Windows 11 26300 renders on demand without advancing the sequence; older builds advance it.
    if rendered != replacement {
        assert_eq!(restore_copy(&saved, replacement).unwrap(), Restore::Skipped);
    }
    assert!(restore_copy(&saved, rendered).unwrap().is_restored());
}

unsafe extern "system" fn render_copy_text(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_RENDERFORMAT && wparam.0 == usize::from(CF_UNICODETEXT.0) {
        let _ = put_raw(CF_UNICODETEXT.0.into(), &text_bytes("delayed replacement"));
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        // SAFETY: 설치된 서브클래스의 창과 식별자다.
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(render_copy_text), id) };
    }
    // SAFETY: 서브클래스 프로시저에서 처리하지 않는 메시지는 기본 프로시저로 넘긴다.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn copy_restore_empties_instead_of_republishing_private_content() {
    write_public_with(
        "저장하지 않는 시험 내용",
        &[(format("ExcludeClipboardContentFromMonitorProcessing"), &[1])],
    );
    let mut ownerless = false;
    assert_eq!(
        read_text_with_sequence(sequence(), |owner| {
            ownerless = owner.is_none();
            true
        }),
        None
    );
    assert!(ownerless);
    let saved = Saved::capture().unwrap();
    write_public("게임 복사 내용");
    let (copied_seq, text) = read_text_with_sequence(sequence(), |_| true).unwrap();
    assert_eq!(text.as_deref(), Some("게임 복사 내용"));
    assert!(restore_copy(&saved, copied_seq).unwrap().is_restored());
    let _open = Clipboard::open();
    // SAFETY: 이 스레드가 클립보드를 연 동안 형식 번호만 조회한다.
    unsafe {
        SetLastError(ERROR_SUCCESS);
        assert_eq!(EnumClipboardFormats(0), 0);
        assert_eq!(GetLastError(), ERROR_SUCCESS);
    }
}

fn same_public_text_does_not_authorize_restore() {
    write_public("이전 내용");
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    let seq = publish_private(&saved, saved_seq, "같은 문자열");
    write_public("같은 문자열");
    let copied = sequence();
    assert_eq!(
        restore_if_unchanged(&saved, "같은 문자열", seq).unwrap(),
        Restore::Skipped
    );
    assert_eq!(sequence(), copied);
    assert_eq!(read_text().as_deref(), Some("같은 문자열"));
}
fn external_private_text_is_not_read() {
    for name in [
        "ExcludeClipboardContentFromMonitorProcessing",
        "Clipboard Viewer Ignore",
        "CanIncludeInClipboardHistory",
        "CanUploadToCloudClipboard",
    ] {
        write_public("이전 내용");
        let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
        let seq = publish_private(&saved, saved_seq, "우리 내용");
        write_public("우리 내용");
        {
            let mut open = Clipboard::open();
            let mark = u32::from(name == "Clipboard Viewer Ignore");
            open.put(format(name), &mark.to_ne_bytes());
        }
        let before = sequence();
        assert_eq!(try_read_text().unwrap(), (before, None));
        assert_eq!(
            restore_if_unchanged(&saved, "우리 내용", seq).unwrap(),
            Restore::Skipped
        );
        assert_eq!(sequence(), before, "외부 개인정보를 변경하면 안 됩니다");
        {
            let mut open = Clipboard::open();
            open.put(format("ExileGpuiClipboardWriteIdentity"), &[0u8; 16]);
        }
        let before = sequence();
        assert!(read_text().is_none());
        assert_eq!(
            restore_if_unchanged(&saved, "우리 내용", seq).unwrap(),
            Restore::Skipped
        );
        assert_eq!(sequence(), before);
    }
}
fn preserved_private_identity_does_not_authorize_read() {
    for external in ["외부의 비밀 시험 내용", "우리 내용"] {
        write_public("이전 내용");
        let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
        let seq = publish_private(&saved, saved_seq, "우리 내용");
        let ours = sequence();
        {
            let mut open = Clipboard::open();
            open.put(CF_UNICODETEXT.0.into(), &text_bytes(external));
        }
        let changed = sequence();
        assert_ne!(changed, ours);
        assert!(
            read_text().is_none(),
            "재게시된 개인정보는 읽으면 안 됩니다"
        );
        assert_eq!(
            restore_if_unchanged(&saved, "우리 내용", seq).unwrap(),
            Restore::Skipped
        );
        assert_eq!(sequence(), changed);
    }
}
fn unsupported_start_is_rejected_without_changes() {
    write_public_with(
        "보존할 시험 내용",
        &[(CF_DSPTEXT.0.into(), b"display only\0")],
    );
    let before = sequence();
    assert!(ensure_restorable_start().is_err());
    assert_eq!(sequence(), before);
    let _open = Clipboard::open();
    // SAFETY: 형식의 존재 여부만 조회한다.
    assert!(unsafe { IsClipboardFormatAvailable(CF_DSPTEXT.0.into()) }.is_ok());
}
fn private_clipboard_not_saved() {
    for (name, mark) in [
        ("ExcludeClipboardContentFromMonitorProcessing", vec![1]),
        ("Clipboard Viewer Ignore", vec![1]),
        ("CanIncludeInClipboardHistory", vec![0, 0, 0, 0]),
        ("CanUploadToCloudClipboard", vec![0, 0, 0, 0]),
        ("CanIncludeInClipboardHistory", vec![1]),
        ("CanUploadToCloudClipboard", vec![1]),
    ] {
        write_public_with("저장하면 안 되는 시험 내용", &[(format(name), &mark)]);
        let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
        let seq = publish_private(&saved, saved_seq, "우리 내용");
        assert!(
            restore_if_unchanged(&saved, "우리 내용", seq)
                .unwrap()
                .is_restored()
        );
        assert!(read_text().is_none());
        let _open = Clipboard::open();
        // SAFETY: 형식의 존재 여부만 조회한다.
        assert!(unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT.0.into()) }.is_err());
    }
    write_public_with(
        "공개 내용",
        &[
            (format("CanIncludeInClipboardHistory"), &1u32.to_ne_bytes()),
            (format("CanUploadToCloudClipboard"), &1u32.to_ne_bytes()),
        ],
    );
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    let seq = publish_private(&saved, saved_seq, "우리 내용");
    assert!(
        restore_if_unchanged(&saved, "우리 내용", seq)
            .unwrap()
            .is_restored()
    );
    assert_eq!(try_read_text().unwrap().1.as_deref(), Some("공개 내용"));
}

fn clipboard_dword(format: u32) -> Option<u32> {
    // SAFETY: 호출자가 클립보드를 열어 둔다. 잠근 메모리의 크기를 확인한 뒤 읽고 잠금을 푼다.
    unsafe {
        let handle = HGLOBAL(GetClipboardData(format).ok()?.0);
        if GlobalSize(handle) < size_of::<u32>() {
            return None;
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            return None;
        }
        let mark = ptr.cast::<u32>().read_unaligned();
        let _ = GlobalUnlock(handle);
        Some(mark)
    }
}

fn set_private_text_marks_history_exclusion() {
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    publish_private(&saved, saved_seq, "시험 문자열");
    let _open = Clipboard::open();
    for name in ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"] {
        assert_eq!(clipboard_dword(format(name)), Some(0));
    }
}
fn dibv5_round_trip() {
    let mut dib = vec![0u8; 128];
    dib[0..4].copy_from_slice(&124u32.to_ne_bytes());
    dib[4..8].copy_from_slice(&1i32.to_ne_bytes());
    dib[8..12].copy_from_slice(&1i32.to_ne_bytes());
    dib[12..14].copy_from_slice(&1u16.to_ne_bytes());
    dib[14..16].copy_from_slice(&32u16.to_ne_bytes());
    dib[20..24].copy_from_slice(&4u32.to_ne_bytes());
    dib[56..60].copy_from_slice(&0x7352_4742u32.to_ne_bytes());
    dib[108..112].copy_from_slice(&4u32.to_ne_bytes());
    dib[124..128].copy_from_slice(&[11, 22, 33, 255]);
    write_public_with("이미지와 글자", &[(CF_DIBV5.0.into(), &dib)]);
    let (saved, saved_seq) = Saved::capture_with_sequence().unwrap();
    let seq = publish_private(&saved, saved_seq, "우리 내용");
    assert!(
        restore_if_unchanged(&saved, "우리 내용", seq)
            .unwrap()
            .is_restored()
    );
    assert_eq!(read_text().as_deref(), Some("이미지와 글자"));
    let _open = Clipboard::open();
    // SAFETY: 클립보드를 연 동안 메모리가 유효하고, 잠금을 확인한 뒤 우리가 쓴 길이만 읽는다.
    unsafe {
        let handle = HGLOBAL(GetClipboardData(CF_DIBV5.0.into()).unwrap().0);
        assert!(GlobalSize(handle) >= dib.len());
        let ptr = GlobalLock(handle);
        assert!(!ptr.is_null());
        let matches = std::slice::from_raw_parts(ptr.cast::<u8>(), dib.len()) == dib;
        let _ = GlobalUnlock(handle);
        assert!(matches);
    }
}
