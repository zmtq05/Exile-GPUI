#![cfg(windows)]

use std::sync::Mutex;

use exile_platform::clipboard::{
    ClipboardError, FineTimer, Restore, Saved, read_text, read_text_with_sequence,
    restore_if_sequence, restore_if_unchanged, sequence, set_private_text,
    set_private_text_if_sequence, try_read_text, write_text,
};
use windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, SetLastError, WPARAM,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_DSPTEXT, CF_HDROP, CF_LOCALE, CF_MAX, CF_PALETTE, CF_TEXT, CF_UNICODETEXT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_RENDERFORMAT,
};
use windows::core::{Owned, PCWSTR, w};

#[test]
fn write_error_preserves_publication_state() {
    assert!(ClipboardError::PublishedWrite.text_was_published());
    for error in [
        ClipboardError::Open,
        ClipboardError::Write,
        ClipboardError::RolledBack,
        ClipboardError::MutatedNotRestored,
        ClipboardError::Read,
        ClipboardError::TooLarge,
    ] {
        assert!(!error.text_was_published());
    }
}

struct Clipboard(HWND);
impl Clipboard {
    fn open() -> Self {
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
                    return Self(hwnd);
                }
                if attempt < 19 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            let _ = DestroyWindow(hwnd);
            panic!("시험 클립보드 열기 실패");
        }
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
            let _ = DestroyWindow(self.0);
        }
    }
}
fn format(name: &str) -> u32 {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let id = unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) };
    assert_ne!(id, 0);
    id
}
fn put(format: u32, bytes: &[u8]) {
    unsafe {
        let memory = Owned::new(GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap());
        let ptr = GlobalLock(*memory);
        assert!(!ptr.is_null());
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
        let _ = GlobalUnlock(*memory);
        SetClipboardData(format, Some(HANDLE(memory.0))).unwrap();
        std::mem::forget(memory);
    }
}
fn text_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_ne_bytes)
        .collect()
}
fn write_public(text: &str) {
    let _open = Clipboard::open();
    unsafe {
        EmptyClipboard().unwrap();
    }
    put(CF_UNICODETEXT.0.into(), &text_bytes(text));
}
struct Original(Saved);
impl Drop for Original {
    fn drop(&mut self) {
        let seq = set_private_text(&self.0, "clipboard-test-cleanup").expect("시험 종료 쓰기");
        restore_if_unchanged(&self.0, "clipboard-test-cleanup", seq).expect("시험 시작 내용 복원");
    }
}

fn ensure_restorable_start() -> Result<(), String> {
    let _open = Clipboard::open();
    let standard = u32::from(CF_TEXT.0)..u32::from(CF_MAX.0);
    let ole = [format("DataObject"), format("Ole Private Data")];
    let mut previous = 0;
    loop {
        unsafe {
            SetLastError(ERROR_SUCCESS);
        }
        let next = unsafe { EnumClipboardFormats(previous) };
        if next == 0 {
            return if unsafe { GetLastError() } == ERROR_SUCCESS {
                Ok(())
            } else {
                Err("시험 시작 클립보드 형식을 조회할 수 없습니다".into())
            };
        }
        let can_restore = match next {
            n if n == u32::from(CF_PALETTE.0) || ole.contains(&n) => false,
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
        unsafe {
            EmptyClipboard().expect("허락받은 시험 시작 클립보드 비우기");
        }
    }
    ensure_restorable_start().expect("시험 시작 내용 보존 검사");
    let original = Saved::capture().expect("시험 시작 내용 저장");
    assert!(
        !original.is_private(),
        "개인정보 클립보드를 비운 뒤 시험을 실행해야 합니다"
    );
    let _original = Original(original);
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
fn clipboard_public_write_and_privacy_aware_read() {
    with_original_clipboard(|| {
        let exclude = format("ExcludeClipboardContentFromMonitorProcessing");
        write_public("외부 개인정보");
        {
            let _open = Clipboard::open();
            put(exclude, &[1]);
        }
        assert_eq!(try_read_text().unwrap(), (sequence(), None));

        let text = "가😀나";
        assert_ne!(write_text(text).unwrap(), 0);
        let published = sequence();
        assert_eq!(try_read_text().unwrap(), (published, Some(text.into())));
        assert!(!Saved::capture().unwrap().is_private());

        assert!(matches!(write_text("a\0b"), Err(ClipboardError::Write)));
        {
            let _held = Clipboard::open();
            let write = std::thread::spawn(|| write_text("잠긴 동안 쓰지 않는다"));
            assert!(matches!(write.join().unwrap(), Err(ClipboardError::Open)));
        }
        assert_eq!(try_read_text().unwrap(), (published, Some(text.into())));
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
        let _open = Clipboard::open();
        unsafe { EmptyClipboard() }.unwrap();
        for &(format, bytes) in formats {
            put(format, bytes);
        }
    }
    let saved = Saved::capture().unwrap();
    let seq = set_private_text(&saved, "시험용 덮어쓰기").unwrap();
    assert_eq!(
        restore_if_unchanged(&saved, "시험용 덮어쓰기", seq).unwrap(),
        Restore::Restored
    );
    let _open = Clipboard::open();
    let mut previous = 0;
    for &(format, expected) in formats {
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
    let saved = Saved::capture().unwrap();
    assert!(!saved.is_private());
    let before = sequence();
    let seq = set_private_text(&saved, "우리 내용").unwrap();
    assert_ne!(sequence(), before);
    assert_eq!(read_text().as_deref(), Some("우리 내용"));
    assert_eq!(
        restore_if_unchanged(&saved, "우리 내용", seq).unwrap(),
        Restore::Restored
    );
    assert_eq!(read_text().as_deref(), Some("원래 내용 🦀\r\n두 번째 줄"));
}
fn restore_skipped_when_clipboard_changed() {
    write_public("이전 내용");
    let saved = Saved::capture().unwrap();
    let seq = set_private_text(&saved, "우리 내용").unwrap();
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
    let paste_seq = set_private_text_if_sequence(&saved, "같은 문자열", saved_seq)
        .unwrap()
        .unwrap();
    let later_seq = set_private_text(&Saved::capture().unwrap(), "같은 문자열").unwrap();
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
    assert_eq!(
        restore_if_sequence(&saved, copied).unwrap(),
        Restore::Skipped
    );
    assert_eq!(read_text().as_deref(), Some("새 사용자 내용"));
}

fn copy_read_checks_sequence_before_and_after_delayed_render() {
    write_public("original");
    let saved = Saved::capture().unwrap();
    let owner = Clipboard::open();
    unsafe { EmptyClipboard().unwrap() };
    put(CF_UNICODETEXT.0.into(), &text_bytes("observed copy"));
    unsafe { CloseClipboard().unwrap() };
    let observed = sequence();
    assert_eq!(
        read_text_with_sequence(observed, |pid| pid == Some(std::process::id())),
        Some((observed, Some("observed copy".into())))
    );

    unsafe {
        assert!(SetWindowSubclass(owner.0, Some(render_copy_text), 1, 0).as_bool());
        OpenClipboard(Some(owner.0)).unwrap();
        EmptyClipboard().unwrap();
        // A null handle advertises the format and asks the owner to render it on demand.
        let _ = SetClipboardData(CF_UNICODETEXT.0.into(), None);
        CloseClipboard().unwrap();
    }
    let replacement = sequence();
    assert_ne!(replacement, observed);
    let stale = read_text_with_sequence(observed, |_| panic!("stale owner check"));
    assert_eq!(stale, None);
    let (rendered, text) =
        read_text_with_sequence(replacement, |pid| pid == Some(std::process::id())).unwrap();
    assert_eq!(text.as_deref(), Some("delayed replacement"));
    // Windows 11 26300 renders on demand without advancing the sequence; older builds advance it.
    if rendered != replacement {
        assert_eq!(
            restore_if_sequence(&saved, replacement).unwrap(),
            Restore::Skipped
        );
    }
    assert_eq!(
        restore_if_sequence(&saved, rendered).unwrap(),
        Restore::Restored
    );
}

unsafe extern "system" fn render_copy_text(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_RENDERFORMAT && wparam.0 == usize::from(CF_UNICODETEXT.0) {
        put(CF_UNICODETEXT.0.into(), &text_bytes("delayed replacement"));
        return LRESULT(0);
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn copy_restore_empties_instead_of_republishing_private_content() {
    write_public("저장하지 않는 시험 내용");
    {
        let _open = Clipboard::open();
        put(format("ExcludeClipboardContentFromMonitorProcessing"), &[1]);
    }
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
    assert!(saved.is_private());
    write_public("게임 복사 내용");
    let (copied_seq, text) = read_text_with_sequence(sequence(), |_| true).unwrap();
    assert_eq!(text.as_deref(), Some("게임 복사 내용"));
    assert_eq!(
        restore_if_sequence(&saved, copied_seq).unwrap(),
        Restore::Restored
    );
    let _open = Clipboard::open();
    unsafe {
        SetLastError(ERROR_SUCCESS);
        assert_eq!(EnumClipboardFormats(0), 0);
        assert_eq!(GetLastError(), ERROR_SUCCESS);
    }
}

fn same_public_text_does_not_authorize_restore() {
    write_public("이전 내용");
    let saved = Saved::capture().unwrap();
    let seq = set_private_text(&saved, "같은 문자열").unwrap();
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
        let saved = Saved::capture().unwrap();
        let seq = set_private_text(&saved, "우리 내용").unwrap();
        write_public("우리 내용");
        {
            let _open = Clipboard::open();
            let mark = u32::from(name == "Clipboard Viewer Ignore");
            put(format(name), &mark.to_ne_bytes());
        }
        let before = sequence();
        assert!(Saved::capture().unwrap().is_private());
        assert!(read_text().is_none(), "외부 개인정보를 읽으면 안 됩니다");
        assert_eq!(
            restore_if_unchanged(&saved, "우리 내용", seq).unwrap(),
            Restore::Skipped
        );
        assert_eq!(sequence(), before, "외부 개인정보를 변경하면 안 됩니다");
        {
            let _open = Clipboard::open();
            put(format("ExileGpuiClipboardWriteIdentity"), &[0u8; 16]);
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
        let saved = Saved::capture().unwrap();
        let seq = set_private_text(&saved, "우리 내용").unwrap();
        let ours = sequence();
        {
            let _open = Clipboard::open();
            put(CF_UNICODETEXT.0.into(), &text_bytes(external));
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
    write_public("보존할 시험 내용");
    {
        let _open = Clipboard::open();
        put(CF_DSPTEXT.0.into(), b"display only\0");
    }
    let before = sequence();
    assert!(ensure_restorable_start().is_err());
    assert_eq!(sequence(), before);
    let _open = Clipboard::open();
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
        write_public("저장하면 안 되는 시험 내용");
        {
            let _open = Clipboard::open();
            put(format(name), &mark);
        }
        let saved = Saved::capture().unwrap();
        assert!(saved.is_private());
        let seq = set_private_text(&saved, "우리 내용").unwrap();
        assert_eq!(
            restore_if_unchanged(&saved, "우리 내용", seq).unwrap(),
            Restore::Restored
        );
        assert!(read_text().is_none());
        let _open = Clipboard::open();
        assert!(unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT.0.into()) }.is_err());
    }
    write_public("공개 내용");
    {
        let _open = Clipboard::open();
        put(format("CanIncludeInClipboardHistory"), &1u32.to_ne_bytes());
        put(format("CanUploadToCloudClipboard"), &1u32.to_ne_bytes());
    }
    assert!(!Saved::capture().unwrap().is_private());
}
fn set_private_text_marks_history_exclusion() {
    set_private_text(&Saved::capture().unwrap(), "시험 문자열").unwrap();
    let _open = Clipboard::open();
    for name in ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"] {
        unsafe {
            let handle = HGLOBAL(GetClipboardData(format(name)).unwrap().0);
            assert!(GlobalSize(handle) >= 4);
            let ptr = GlobalLock(handle);
            assert!(!ptr.is_null());
            let mark = ptr.cast::<u32>().read_unaligned();
            let _ = GlobalUnlock(handle);
            assert_eq!(mark, 0);
        }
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
    write_public("이미지와 글자");
    {
        let _open = Clipboard::open();
        put(CF_DIBV5.0.into(), &dib);
    }
    let saved = Saved::capture().unwrap();
    let seq = set_private_text(&saved, "우리 내용").unwrap();
    assert_eq!(
        restore_if_unchanged(&saved, "우리 내용", seq).unwrap(),
        Restore::Restored
    );
    assert_eq!(read_text().as_deref(), Some("이미지와 글자"));
    let _open = Clipboard::open();
    unsafe {
        let handle = HGLOBAL(GetClipboardData(CF_DIBV5.0.into()).unwrap().0);
        let ptr = GlobalLock(handle);
        assert!(!ptr.is_null());
        let matches = std::slice::from_raw_parts(ptr.cast::<u8>(), dib.len()) == dib;
        let _ = GlobalUnlock(handle);
        assert!(matches);
    }
}
