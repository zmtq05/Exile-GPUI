#![cfg(windows)]

//! 새로 만든 window station의 클립보드만 쓴다. 사용자나 다른 프로세스의 클립보드는 건드리지 않는다.
//! 프로세스 전체의 window station을 바꾸므로 이 파일에는 시험을 하나만 둔다.

use std::path::{Path, PathBuf};

use exile_platform::clipboard::{Restore, Saved, restore_if_sequence, sequence, write_text};
use windows::Win32::Foundation::{E_ACCESSDENIED, GENERIC_ALL, HGLOBAL};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, IBindCtx};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_HDROP, OleGetClipboard, OleInitialize, OleUninitialize};
use windows::Win32::System::StationsAndDesktops::{
    CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, GetProcessWindowStation,
    GetThreadDesktop, HDESK, HWINSTA, SetProcessWindowStation, SetThreadDesktop,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, CMF_NORMAL, CMINVOKECOMMANDINFO, DragQueryFileW, FOF_NO_UI, FileOperation,
    HDROP, IContextMenu, IFileOperation, ILCreateFromPathW, ILFree, IShellItem,
    SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists,
};
use windows::Win32::UI::WindowsAndMessaging::{CWF_CREATE_ONLY, CreatePopupMenu};
use windows::core::{HSTRING, Owned, PCWSTR, s, w};

struct Ole;

impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: 이 시험 스레드에서 성공한 OleInitialize와 짝을 이룬다.
        unsafe { OleUninitialize() };
    }
}

#[test]
fn files_copied_in_explorer_survive_an_item_copy() {
    let Some(_station) = isolate_clipboard() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "CI에서는 새 window station을 만들 수 있어야 한다"
        );
        eprintln!("건너뜀: 새 window station을 만들려면 관리자 권한이 필요합니다");
        return;
    };
    // SAFETY: 이 스레드에서 초기화하고 스테이션을 복원하기 전에 해제한다.
    unsafe { OleInitialize(None) }.unwrap();
    let _ole = Ole;
    let dir = tempfile::tempdir().unwrap();
    let files = [("one.txt", "첫째"), ("둘.md", "둘째")].map(|(name, text)| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    });

    copy_with_shell(&files);
    assert!(
        // SAFETY: 등록된 형식의 존재 여부만 조회한다.
        unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("FileContents"))) }.is_ok(),
        "셸이 FileContents를 알리지 않으면 이 시험은 결함을 재현하지 못한다"
    );
    let before = copied_files();
    let (saved, item_seq) = replace_with_item();
    assert!(restore_if_sequence(&saved, item_seq).unwrap().is_restored());
    assert_eq!(copied_files(), before);
    assert!(
        // SAFETY: 등록된 형식의 존재 여부만 조회한다.
        unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(w!("FileGroupDescriptorW"))) }
            .is_err(),
        "내용 없이 설명자만 되돌리면 안 된다"
    );
    assert_eq!(resolved(&before.0), resolved(&files));

    let target = dir.path().join("pasted");
    std::fs::create_dir(&target).unwrap();
    paste_with_shell(&target);
    for file in &files {
        let pasted = target.join(file.file_name().unwrap());
        assert_eq!(
            std::fs::read(pasted).unwrap(),
            std::fs::read(file).unwrap(),
            "{file:?}"
        );
    }

    copy_with_shell(&files[..1]);
    let (saved, item_seq) = replace_with_item();
    copy_with_shell(&files[1..]);
    assert_eq!(
        restore_if_sequence(&saved, item_seq).unwrap(),
        Restore::Skipped
    );
    assert_eq!(resolved(&copied_files().0), resolved(&files[1..]));
}

struct TestStation {
    original_station: HWINSTA,
    original_desktop: HDESK,
    desktop: Option<Owned<HDESK>>,
    station: Owned<HWINSTA>,
}

impl Drop for TestStation {
    fn drop(&mut self) {
        // SAFETY: 전환 전에 빌린 핸들을 먼저 복원해야 이 시험의 데스크톱과 스테이션을 닫을 수 있다.
        unsafe {
            let station = SetProcessWindowStation(self.original_station);
            let desktop = SetThreadDesktop(self.original_desktop);
            if !std::thread::panicking() {
                station.unwrap();
                desktop.unwrap();
            }
        }
    }
}

/// 새 window station을 확보했을 때만 전환한다. 이름 없는 station은 같은 로그온 세션의
/// 프로세스가 공유할 수 있어 쓰지 않는다. 이름을 붙이는 데 필요한 권한이 없으면 `None`이다.
fn isolate_clipboard() -> Option<TestStation> {
    let name = HSTRING::from(format!("exile-clipboard-test-{}", std::process::id()));
    // SAFETY: 이 스레드에는 아직 창이 없다. 새 핸들만 소유하고 원래 핸들은 빌린다.
    unsafe {
        let station = match CreateWindowStationW(&name, CWF_CREATE_ONLY, GENERIC_ALL.0, None) {
            Ok(station) => Owned::new(station),
            Err(error) if error.code() == E_ACCESSDENIED => return None,
            Err(error) => panic!("새 window station 생성 실패: {error}"),
        };
        let mut isolation = TestStation {
            original_station: GetProcessWindowStation().unwrap(),
            original_desktop: GetThreadDesktop(GetCurrentThreadId()).unwrap(),
            desktop: None,
            station,
        };
        SetProcessWindowStation(*isolation.station).unwrap();
        let desktop = Owned::new(
            CreateDesktopW(
                w!("clipboard-test"),
                PCWSTR::null(),
                None,
                DESKTOP_CONTROL_FLAGS(0),
                GENERIC_ALL.0,
                None,
            )
            .unwrap(),
        );
        SetThreadDesktop(*desktop).unwrap();
        isolation.desktop = Some(desktop);
        Some(isolation)
    }
}

/// Omni처럼 저장한 뒤 아이템 글로 덮어쓰고, 그 글을 확인한 시점의 번호를 돌려준다.
fn replace_with_item() -> (Saved, u32) {
    let (saved, _) = Saved::capture_with_sequence().unwrap();
    write_text("아이템 종류: 시험").unwrap();
    (saved, sequence())
}

struct ItemId(*const ITEMIDLIST);

impl Drop for ItemId {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: ILCreateFromPathW로 얻은 유일한 소유권을 돌려준다.
            unsafe { ILFree(Some(self.0)) };
        }
    }
}

/// 탐색기 상황 메뉴의 "복사"와 같은 셸 명령을 실행한다.
fn copy_with_shell(files: &[PathBuf]) {
    // SAFETY: OLE를 초기화한 스레드에서 호출하며 ID 목록·메뉴·문자열은 호출이 끝날 때까지 유효하다.
    unsafe {
        let items: Vec<_> = files
            .iter()
            .map(|file| ItemId(ILCreateFromPathW(&HSTRING::from(file.as_path()))))
            .collect();
        let ids: Vec<_> = items.iter().map(|item| item.0).collect();
        assert!(ids.iter().all(|id| !id.is_null()));
        let menu: IContextMenu = SHCreateShellItemArrayFromIDLists(&ids)
            .unwrap()
            .BindToHandler(None::<&IBindCtx>, &BHID_SFUIObject)
            .unwrap();
        let popup = Owned::new(CreatePopupMenu().unwrap());
        menu.QueryContextMenu(*popup, 0, 1, 0x7fff, CMF_NORMAL)
            .ok()
            .unwrap();
        menu.InvokeCommand(&CMINVOKECOMMANDINFO {
            cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
            lpVerb: s!("copy"),
            ..Default::default()
        })
        .unwrap();
    }
}

/// 클립보드의 데이터 객체를 셸 파일 작업에 넘겨 폴더에 붙여넣는다.
fn paste_with_shell(target: &Path) {
    // SAFETY: OLE를 초기화한 스레드에서 호출하며 모든 객체가 작업이 끝날 때까지 살아 있다.
    unsafe {
        let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).unwrap();
        operation.SetOperationFlags(FOF_NO_UI).unwrap();
        let target: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from(target), None::<&IBindCtx>).unwrap();
        operation
            .CopyItems(&OleGetClipboard().unwrap(), &target)
            .unwrap();
        operation.PerformOperations().unwrap();
        assert!(!operation.GetAnyOperationsAborted().unwrap().as_bool());
    }
}

/// 셸은 `RUNNER~1` 같은 짧은 이름을 긴 이름으로 바꿔 게시하므로 실제 경로로 비교한다.
fn resolved(files: &[PathBuf]) -> Vec<PathBuf> {
    files
        .iter()
        .map(|file| file.canonicalize().unwrap())
        .collect()
}

struct OpenClipboardGuard;

impl Drop for OpenClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: 이 스레드에서 성공한 OpenClipboard와 짝을 이룬다.
        let result = unsafe { CloseClipboard() };
        if !std::thread::panicking() {
            result.unwrap();
        }
    }
}

/// 클립보드의 파일 경로와 복사·이동 구분.
fn copied_files() -> (Vec<PathBuf>, u32) {
    // SAFETY: 클립보드를 연 동안 Windows가 소유한 핸들만 조회하고, DWORD 크기를 확인한 뒤 읽는다.
    unsafe {
        OpenClipboard(None).unwrap();
        let _open = OpenClipboardGuard;
        let drop = HDROP(GetClipboardData(CF_HDROP.0.into()).unwrap().0);
        let files = (0..DragQueryFileW(drop, u32::MAX, None))
            .map(|index| {
                let mut path = vec![0; DragQueryFileW(drop, index, None) as usize + 1];
                let length = DragQueryFileW(drop, index, Some(&mut path));
                PathBuf::from(String::from_utf16(&path[..length as usize]).unwrap())
            })
            .collect();
        let effect = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        let effect = HGLOBAL(GetClipboardData(effect).unwrap().0);
        assert!(GlobalSize(effect) >= size_of::<u32>());
        let pointer = GlobalLock(effect).cast::<u32>();
        assert!(!pointer.is_null());
        let value = pointer.read_unaligned();
        let _ = GlobalUnlock(effect);
        (files, value)
    }
}
