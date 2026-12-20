#![cfg(windows)]

//! 격리한 window station의 클립보드를 쓰므로 사용자의 실제 클립보드를 건드리지 않는다.
//! 프로세스 전체의 window station을 바꾸므로 이 파일에는 시험을 하나만 둔다.

use exile_platform::clipboard::{Saved, restore_if_sequence, sequence, write_text};
use windows::Win32::Foundation::{GENERIC_ALL, HGLOBAL};
use windows::Win32::System::Com::IBindCtx;
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_HDROP, OleInitialize, OleUninitialize};
use windows::Win32::System::StationsAndDesktops::{
    CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, SetProcessWindowStation,
    SetThreadDesktop,
};
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, CMF_NORMAL, CMINVOKECOMMANDINFO, IContextMenu, IShellItem,
    SHCreateItemFromParsingName,
};
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu};
use windows::core::{HSTRING, PCWSTR, s, w};

#[test]
fn files_copied_in_explorer_survive_an_item_copy() {
    isolate_clipboard();
    // SAFETY: 이 스레드에서 초기화하고 아래에서 짝을 맞춰 해제한다.
    unsafe { OleInitialize(None) }.unwrap();
    copy_with_shell(concat!(env!("CARGO_MANIFEST_DIR"), "\\Cargo.toml"));
    // SAFETY: 등록된 형식의 존재 여부만 조회한다.
    assert!(
        unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("FileContents"))) }.is_ok(),
        "셸이 FileContents를 알리지 않으면 이 시험은 결함을 재현하지 못한다"
    );
    let before = file_formats();

    let (saved, _) = Saved::capture_with_sequence().unwrap();
    write_text("아이템 종류: 시험").unwrap();
    assert!(
        restore_if_sequence(&saved, sequence())
            .unwrap()
            .is_restored()
    );

    assert_eq!(file_formats(), before);
    // SAFETY: 위 초기화와 짝을 이룬다.
    unsafe { OleUninitialize() };
}

/// 이후 이 프로세스의 클립보드 호출은 새 window station의 빈 클립보드만 본다.
fn isolate_clipboard() {
    // SAFETY: 이 스레드에는 아직 창이 없다. 핸들은 프로세스가 끝날 때까지 유지한다.
    unsafe {
        let station = CreateWindowStationW(PCWSTR::null(), 0, GENERIC_ALL.0, None).unwrap();
        SetProcessWindowStation(station).unwrap();
        let desktop = CreateDesktopW(
            w!("clipboard-test"),
            PCWSTR::null(),
            None,
            DESKTOP_CONTROL_FLAGS(0),
            GENERIC_ALL.0,
            None,
        )
        .unwrap();
        SetThreadDesktop(desktop).unwrap();
    }
}

/// 탐색기 상황 메뉴의 "복사"와 같은 셸 명령을 실행한다.
fn copy_with_shell(path: &str) {
    // SAFETY: OLE를 초기화한 스레드에서 호출하며 메뉴와 문자열은 호출이 끝날 때까지 유효하다.
    unsafe {
        let item: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from(path), None::<&IBindCtx>).unwrap();
        let menu: IContextMenu = item
            .BindToHandler(None::<&IBindCtx>, &BHID_SFUIObject)
            .unwrap();
        let popup = CreatePopupMenu().unwrap();
        menu.QueryContextMenu(popup, 0, 1, 0x7fff, CMF_NORMAL)
            .ok()
            .unwrap();
        menu.InvokeCommand(&CMINVOKECOMMANDINFO {
            cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
            lpVerb: s!("copy"),
            ..Default::default()
        })
        .unwrap();
        DestroyMenu(popup).unwrap();
    }
}

/// 탐색기 붙여넣기에 필요한 파일 목록과 복사·이동 구분.
fn file_formats() -> [Vec<u8>; 2] {
    // SAFETY: 클립보드를 연 동안 Windows가 소유한 메모리를 잠그고 크기만큼만 복사한다.
    unsafe {
        OpenClipboard(None).unwrap();
        let formats = [
            CF_HDROP.0.into(),
            RegisterClipboardFormatW(w!("Preferred DropEffect")),
        ]
        .map(|format| {
            let handle = HGLOBAL(GetClipboardData(format).unwrap().0);
            let pointer = GlobalLock(handle).cast::<u8>();
            assert!(!pointer.is_null());
            let bytes = std::slice::from_raw_parts(pointer, GlobalSize(handle)).to_vec();
            let _ = GlobalUnlock(handle);
            bytes
        });
        CloseClipboard().unwrap();
        formats
    }
}
