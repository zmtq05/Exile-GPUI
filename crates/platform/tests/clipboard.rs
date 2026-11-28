#![cfg(windows)]

use exile_platform::clipboard::{
    ClipboardError, FineTimer, Restore, Saved, read_text, read_text_with_sequence,
    restore_if_sequence, restore_if_unchanged, sequence, set_private_text,
    set_private_text_if_sequence,
};
use windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, HANDLE, HGLOBAL, HWND, SetLastError,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{Owned, PCWSTR, w};

// 원문이나 Win32 API 없이 작업자가 복원 경로를 선택할 오류 정보를 검사한다.
// 되돌리기 오류는 텍스트를 게시하지 않았으므로 대기와 조건부 복원 대상이 아니다.
#[test]
fn write_error_preserves_publication_state() {
    assert!(ClipboardError::PublishedWrite.text_was_published());
    for error in [
        ClipboardError::Open,
        ClipboardError::Write,
        ClipboardError::RolledBack,
        ClipboardError::MutatedNotRestored,
        ClipboardError::Read,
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
        if next != u32::from(CF_UNICODETEXT.0) && next != u32::from(CF_DIBV5.0) {
            return Err(format!(
                "복원할 수 없는 클립보드 형식 번호 {next}가 있습니다. 클립보드를 비운 뒤 시험을 실행해야 합니다"
            ));
        }
        previous = next;
    }
}

// 한 시험 안에서 순서대로 실행하여 실제 클립보드 접근을 직렬화한다.
#[test]
#[ignore = "실제 클립보드를 덮어쓴다"]
fn clipboard_contract() {
    // 소유자가 명시적으로 허락한 실행에서만 시작 내용을 읽지 않고 한 번 비운다.
    if std::env::var_os("EXILE_CLIPBOARD_TEST_CLEAR").is_some_and(|value| value == "1") {
        let _open = Clipboard::open();
        unsafe {
            EmptyClipboard().expect("허락받은 시험 시작 클립보드 비우기");
        }
    }
    ensure_restorable_start().expect("시험 시작 내용 보존 검사");
    let original = Saved::capture().expect("시험 시작 내용 저장");
    // 개인정보는 시험을 위해서도 읽거나 덮어쓰지 않는다.
    assert!(
        !original.is_private(),
        "개인정보 클립보드를 비운 뒤 시험을 실행해야 합니다"
    );
    let _original = Original(original);
    let _timer = FineTimer::begin();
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
    copy_restore_empties_instead_of_republishing_private_content();
    unsupported_start_is_rejected_without_changes();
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
    let (copied, text) = read_text_with_sequence(|_| true).unwrap();
    assert_eq!(text.as_deref(), Some("게임 복사 내용"));
    write_public("새 사용자 내용");
    assert_eq!(
        restore_if_sequence(&saved, copied).unwrap(),
        Restore::Skipped
    );
    assert_eq!(read_text().as_deref(), Some("새 사용자 내용"));
}

fn copy_restore_empties_instead_of_republishing_private_content() {
    write_public("저장하지 않는 시험 내용");
    {
        let _open = Clipboard::open();
        put(format("ExcludeClipboardContentFromMonitorProcessing"), &[1]);
    }
    let (private_seq, text) = read_text_with_sequence(|_| true).unwrap();
    assert!(text.is_none());
    assert_eq!(private_seq, sequence());
    let saved = Saved::capture().unwrap();
    assert!(saved.is_private());
    write_public("게임 복사 내용");
    assert_eq!(
        restore_if_sequence(&saved, sequence()).unwrap(),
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
        "CanIncludeInClipboardHistory",
        "CanUploadToCloudClipboard",
    ] {
        write_public("이전 내용");
        let saved = Saved::capture().unwrap();
        let seq = set_private_text(&saved, "우리 내용").unwrap();
        // 동일한 원문이어도 외부의 새 개인정보 내용이면 읽거나 복원하지 않는다.
        write_public("우리 내용");
        {
            let _open = Clipboard::open();
            put(format(name), &0u32.to_ne_bytes());
        }
        let before = sequence();
        assert!(read_text().is_none(), "외부 개인정보를 읽으면 안 됩니다");
        assert_eq!(
            restore_if_unchanged(&saved, "우리 내용", seq).unwrap(),
            Restore::Skipped
        );
        assert_eq!(sequence(), before, "외부 개인정보를 변경하면 안 됩니다");
        // 같은 형식 이름만 붙인 외부 내용도 우리 쓰기로 오인하지 않는다.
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
        // 유효한 식별 표시와 두 제외 표시를 그대로 둔 채 외부 작성자가 텍스트만 바꾼다.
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
        put(format("ExileGpuiClipboardTestUnsupported"), &[1, 2, 3, 4]);
    }
    let before = sequence();
    assert!(ensure_restorable_start().is_err());
    assert_eq!(sequence(), before);
    let _open = Clipboard::open();
    assert!(
        unsafe { IsClipboardFormatAvailable(format("ExileGpuiClipboardTestUnsupported")) }.is_ok()
    );
}
fn private_clipboard_not_saved() {
    for (name, mark) in [
        ("ExcludeClipboardContentFromMonitorProcessing", vec![1]),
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
    // BITMAPV5HEADER와 1x1 BGRA 픽셀의 최소 DIBV5 픽스처다.
    let mut dib = vec![0u8; 128];
    dib[0..4].copy_from_slice(&124u32.to_ne_bytes());
    dib[4..8].copy_from_slice(&1i32.to_ne_bytes());
    dib[8..12].copy_from_slice(&1i32.to_ne_bytes());
    dib[12..14].copy_from_slice(&1u16.to_ne_bytes());
    dib[14..16].copy_from_slice(&32u16.to_ne_bytes());
    dib[20..24].copy_from_slice(&4u32.to_ne_bytes());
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
