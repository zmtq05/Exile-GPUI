//! 알림 영역 아이콘과 팝업 메뉴는 생성한 UI 스레드에서만 사용한다.
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io,
    rc::{Rc, Weak},
    sync::OnceLock,
};

use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, PCWSTR, PWSTR, Result, w},
};

struct OwnedMenu(HMENU);

impl Drop for OwnedMenu {
    fn drop(&mut self) {
        // SAFETY: CreatePopupMenu로 만든 독립 메뉴의 마지막 참조다.
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

pub struct Menu(Rc<OwnedMenu>);

pub struct MenuItem {
    menu: Rc<OwnedMenu>,
    id: u16,
}

impl Menu {
    pub fn new() -> Result<Self> {
        // SAFETY: 인자가 없고 성공한 핸들은 OwnedMenu로 넘긴다.
        Ok(Self(Rc::new(OwnedMenu(unsafe { CreatePopupMenu()? }))))
    }

    pub fn item(&mut self, text: &str, enabled: bool) -> Result<MenuItem> {
        let text = wide(text);
        let flags = if enabled { MF_ENABLED } else { MF_GRAYED };
        let menu = self.0.0;
        // SAFETY: 메뉴는 살아 있고 AppendMenuW가 문자열을 복사한다.
        let id = unsafe {
            let count = GetMenuItemCount(Some(menu));
            if count < 0 {
                return Err(Error::from_thread());
            }
            if count >= u16::MAX as i32 {
                return Err(Error::from_hresult(
                    windows::Win32::Foundation::E_INVALIDARG,
                ));
            }
            let id = count as u16 + 1;
            AppendMenuW(menu, MF_STRING | flags, id.into(), PCWSTR(text.as_ptr()))?;
            id
        };
        Ok(MenuItem {
            menu: self.0.clone(),
            id,
        })
    }

    pub fn separator(&mut self) -> Result<()> {
        // SAFETY: 구분선은 문자열과 명령 ID를 사용하지 않는다.
        unsafe { AppendMenuW(self.0.0, MF_SEPARATOR, 0, None) }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

impl MenuItem {
    pub fn id(&self) -> u16 {
        self.id
    }

    pub fn set_text(&self, text: &str) {
        let mut text = wide(text);
        let info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_STRING,
            dwTypeData: PWSTR(text.as_mut_ptr()),
            ..Default::default()
        };
        // SAFETY: 메뉴와 문자열은 호출 내내 유효하고 문자열만 교체한다.
        unsafe {
            let _ = SetMenuItemInfoW(self.menu.0, self.id.into(), false, &info);
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        let flags = if enabled { MF_ENABLED } else { MF_GRAYED };
        // SAFETY: 항목이 메뉴를 소유하며 생성 후 항목을 삭제하지 않는다.
        unsafe {
            let _ = EnableMenuItem(self.menu.0, self.id.into(), MF_BYCOMMAND | flags);
        }
    }

    pub fn set_checked(&self, checked: bool) {
        let flags = if checked { MF_CHECKED } else { MF_UNCHECKED };
        // SAFETY: 항목이 소유한 메뉴의 명령 ID다.
        unsafe {
            CheckMenuItem(self.menu.0, self.id.into(), (MF_BYCOMMAND | flags).0);
        }
    }

    pub fn is_checked(&self) -> bool {
        // SAFETY: 항목이 소유한 메뉴의 명령 ID다.
        let state = unsafe { GetMenuState(self.menu.0, self.id.into(), MF_BYCOMMAND) };
        state != u32::MAX && state & MF_CHECKED.0 != 0
    }
}

struct Icon(HICON);

impl Icon {
    fn load(id: u16) -> Result<Self> {
        // SAFETY: 하위 16비트는 정수 리소스 ID다. LR_SHARED 없이 로드해 직접 해제한다.
        unsafe {
            LoadImageW(
                Some(instance()?),
                PCWSTR(id as usize as *const u16),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            )
            .map(|handle| Self(HICON(handle.0)))
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: LoadImageW로 소유권을 얻은 아이콘이다.
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}

fn instance() -> Result<HINSTANCE> {
    // SAFETY: NULL은 실행 중인 프로세스의 모듈을 지정한다.
    unsafe { GetModuleHandleW(None).map(Into::into) }
}

pub fn validate_resource_icon(id: u16) -> Result<()> {
    Icon::load(id).map(drop)
}

fn tooltip(text: &str) -> [u16; 128] {
    let mut tip = [0; 128];
    let mut len = 0;
    for ch in text.chars() {
        if ch == '\0' || len + ch.len_utf16() >= tip.len() {
            break;
        }
        len += ch.encode_utf16(&mut tip[len..]).len();
    }
    tip
}

const CALLBACK: u32 = WM_APP + 1;
const CLASS: PCWSTR = w!("ExileGPUI.Tray");

#[cfg(test)]
type NotifyHook = Box<dyn Fn(NOTIFY_ICON_MESSAGE, [u16; 128]) -> io::Result<()>>;

struct State {
    hwnd: Cell<HWND>,
    taskbar_created: u32,
    menu: Menu,
    icon: Icon,
    tip: Cell<Option<[u16; 128]>>,
    commands: RefCell<Vec<u16>>,
    #[cfg(test)]
    notify_hook: RefCell<Option<NotifyHook>>,
    #[cfg(test)]
    teardown: RefCell<Vec<(u32, bool)>>,
}

impl State {
    fn notify(&self, action: NOTIFY_ICON_MESSAGE, tip: [u16; 128]) -> io::Result<()> {
        if self.hwnd.get().is_invalid() {
            return Err(io::Error::other("트레이 창이 닫혔습니다"));
        }
        #[cfg(test)]
        if let Some(notify) = self.notify_hook.borrow().as_ref() {
            return notify(action, tip);
        }
        let data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd.get(),
            uID: 1,
            uFlags: if action == NIM_ADD {
                NIF_ICON | NIF_MESSAGE | NIF_TIP
            } else {
                NIF_TIP
            },
            uCallbackMessage: CALLBACK,
            hIcon: self.icon.0,
            szTip: tip,
            ..Default::default()
        };
        // SAFETY: 구조체와 아이콘은 동기 호출이 끝날 때까지 유지된다.
        if unsafe { Shell_NotifyIconW(action, &data) }.as_bool() {
            Ok(())
        } else {
            Err(io::Error::other("Shell_NotifyIconW failed"))
        }
    }

    fn remove_icon(&self) {
        if let Some(tip) = self.tip.take()
            && self.notify(NIM_DELETE, [0; 128]).is_err()
            && !self.hwnd.get().is_invalid()
        {
            self.tip.set(Some(tip));
        }
    }

    fn popup(&self, hwnd: HWND) {
        let mut pos = POINT::default();
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN;
        // SAFETY: 콜백이 상태를 소유하므로 중첩 메시지 루프에서도 메뉴가 살아 있다.
        unsafe {
            if GetCursorPos(&mut pos).is_err() {
                return;
            }
            crate::window::activate_game_after_settings(
                crate::Hwnd::from_native(hwnd),
                std::process::id(),
            );
            if self.hwnd.get() != hwnd {
                return;
            }
            let command = TrackPopupMenuEx(self.menu.0.0, flags.0, pos.x, pos.y, hwnd, None).0;
            if self.hwnd.get() == hwnd {
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                if command != 0 {
                    self.commands.borrow_mut().push(command as u16);
                }
            }
        }
    }
}

pub struct TrayIcon(Rc<State>);

thread_local! {
    static TRAYS: RefCell<BTreeMap<isize, Weak<State>>> = const { RefCell::new(BTreeMap::new()) };
}

fn state_for(hwnd: HWND) -> Option<Rc<State>> {
    TRAYS
        .try_with(|trays| trays.borrow().get(&(hwnd.0 as isize))?.upgrade())
        .ok()
        .flatten()
}

impl TrayIcon {
    pub fn new(resource: u16, menu: Menu, text: &str) -> io::Result<Self> {
        let tray = Self::window(Icon::load(resource)?, menu)?;
        tray.add(tooltip(text));
        Ok(tray)
    }

    fn add(&self, tip: [u16; 128]) {
        self.0.tip.set(Some(tip));
        if let Err(error) = self.0.notify(NIM_ADD, tip) {
            log::warn!("트레이 아이콘 등록 실패, TaskbarCreated 수신 시 재시도합니다: {error}");
        }
    }

    fn window(icon: Icon, menu: Menu) -> Result<Self> {
        static CLASS_INFO: OnceLock<Result<u32>> = OnceLock::new();
        let instance = instance()?;
        let taskbar_created = CLASS_INFO
            // SAFETY: 클래스 이름과 콜백의 수명은 프로세스와 같다.
            .get_or_init(|| unsafe {
                let msg = RegisterWindowMessageW(w!("TaskbarCreated"));
                if msg == 0
                    || RegisterClassW(&WNDCLASSW {
                        hInstance: instance,
                        lpszClassName: CLASS,
                        lpfnWndProc: Some(wnd_proc),
                        ..Default::default()
                    }) == 0
                {
                    return Err(Error::from_thread());
                }
                Ok(msg)
            })
            .clone()?;
        let state = Rc::new(State {
            hwnd: Cell::default(),
            taskbar_created,
            menu,
            icon,
            tip: Cell::new(None),
            commands: RefCell::default(),
            #[cfg(test)]
            notify_hook: RefCell::default(),
            #[cfg(test)]
            teardown: RefCell::default(),
        });
        // SAFETY: 등록한 클래스에 숨은 최상위 창을 만들어 TaskbarCreated를 받는다.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        state.hwnd.set(hwnd);
        let tray = Self(state);
        TRAYS.with_borrow_mut(|trays| trays.insert(hwnd.0 as isize, Rc::downgrade(&tray.0)));
        if let Err(error) =
            // SAFETY: 방금 생성한 트레이 창에 등록된 TaskbarCreated 메시지만 허용한다.
            unsafe { ChangeWindowMessageFilterEx(hwnd, taskbar_created, MSGFLT_ALLOW, None) }
        {
            log::warn!("트레이 창의 TaskbarCreated 메시지 허용 실패: {error}");
        }
        Ok(tray)
    }

    pub fn set_tooltip(&self, text: &str) -> io::Result<()> {
        let tip = tooltip(text);
        self.0.notify(NIM_MODIFY, tip)?;
        if self.0.hwnd.get().is_invalid() {
            return Err(io::Error::other("트레이 창이 닫혔습니다"));
        }
        self.0.tip.set(Some(tip));
        Ok(())
    }

    pub fn poll(&self) -> Vec<u16> {
        self.0.commands.take()
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        let hwnd = self.0.hwnd.get();
        if !hwnd.is_invalid() {
            self.0.remove_icon();
            if self.0.hwnd.get() == hwnd {
                // SAFETY: Rc가 창 생성 스레드에 묶여 있고 재진입으로 닫힌 창은 건너뛴다.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::ffi_callback(|| {
        if let Some(state) = state_for(hwnd) {
            match msg {
                WM_DESTROY => {
                    state.remove_icon();
                    #[cfg(test)]
                    state
                        .teardown
                        .borrow_mut()
                        .push((msg, state_for(hwnd).is_some()));
                }
                WM_NCDESTROY => {
                    TRAYS.with_borrow_mut(|trays| trays.remove(&(hwnd.0 as isize)));
                    state.hwnd.set(HWND::default());
                    state.tip.set(None);
                    #[cfg(test)]
                    state
                        .teardown
                        .borrow_mut()
                        .push((msg, state_for(hwnd).is_some()));
                }
                WM_CLOSE => return LRESULT(0),
                CALLBACK => {
                    if matches!(lp.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU) {
                        state.popup(hwnd);
                    }
                    return LRESULT(0);
                }
                _ if msg == state.taskbar_created => {
                    if let Some(tip) = state.tip.get() {
                        let _ = state.notify(NIM_ADD, tip);
                    }
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        // SAFETY: 처리하지 않은 메시지는 창 프로시저가 받은 인자 그대로 넘긴다.
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_reserves_a_nul_and_keeps_whole_characters() {
        let tip = tooltip("게임 연결\0ignored");
        assert_eq!(&tip[..6], wide("게임 연결"));
        assert!(tip[6..].iter().all(|&unit| unit == 0));
        assert_eq!(
            tooltip(&"가".repeat(128)).as_slice(),
            wide(&"가".repeat(127))
        );
        let prefix = "나".repeat(126);
        assert_eq!(tooltip(&format!("{prefix}😀")), tooltip(&prefix));
        let exact = format!("{}😀", "다".repeat(125));
        assert_eq!(tooltip(&exact).as_slice(), wide(&exact));
    }

    fn test_icon() -> Icon {
        // SAFETY: LoadIconW의 공유 핸들은 그대로 두고 복제본만 소유한다.
        unsafe { Icon(CopyIcon(LoadIconW(None, IDI_APPLICATION).unwrap()).unwrap()) }
    }

    #[test]
    fn destroy_retries_a_failed_delete_without_registering_again() {
        let tray = TrayIcon::window(test_icon(), Menu::new().unwrap()).unwrap();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let recorded = calls.clone();
        *tray.0.notify_hook.borrow_mut() = Some(Box::new(move |action, _| {
            let mut calls = recorded.borrow_mut();
            calls.push(action);
            if action == NIM_DELETE && calls.len() == 2 {
                return Err(io::Error::other("delete failed"));
            }
            Ok(())
        }));
        tray.add(tooltip("대기"));
        drop(tray);
        assert_eq!(*calls.borrow(), [NIM_ADD, NIM_DELETE, NIM_DELETE]);
    }

    #[test]
    fn taskbar_callback_contains_a_panicking_payload_and_keeps_dispatching() {
        struct PanicsOnDrop;
        impl Drop for PanicsOnDrop {
            fn drop(&mut self) {
                panic!("패닉 값 해제 실패");
            }
        }

        let tray = TrayIcon::window(test_icon(), Menu::new().unwrap()).unwrap();
        let count = Rc::new(Cell::new(0));
        let received = count.clone();
        *tray.0.notify_hook.borrow_mut() = Some(Box::new(move |action, _| {
            if action == NIM_ADD {
                received.set(received.get() + 1);
                if received.get() == 2 {
                    std::panic::panic_any(PanicsOnDrop);
                }
            }
            Ok(())
        }));
        tray.add(tooltip("대기"));
        for _ in 0..2 {
            // SAFETY: 현재 스레드가 소유한 창에 등록된 메시지를 보낸다.
            unsafe { SendMessageW(tray.0.hwnd.get(), tray.0.taskbar_created, None, None) };
        }
        assert_eq!(count.get(), 3);
    }

    #[test]
    fn native_destroy_during_modify_deletes_once_and_rejects_the_stale_tip() {
        let tray = TrayIcon::window(test_icon(), Menu::new().unwrap()).unwrap();
        let hwnd = tray.0.hwnd.get();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let recorded = calls.clone();
        *tray.0.notify_hook.borrow_mut() = Some(Box::new(move |action, _| {
            recorded.borrow_mut().push(action);
            if action == NIM_MODIFY {
                // SAFETY: 이 시험 스레드가 만든 트레이 창을 갱신 도중 한 번만 닫는다.
                unsafe { DestroyWindow(hwnd) }.unwrap();
            }
            Ok(())
        }));
        tray.add(tooltip("대기"));
        let result = tray.set_tooltip("갱신");
        let state = tray.0.clone();
        drop(tray);
        assert_eq!(*calls.borrow(), [NIM_ADD, NIM_MODIFY, NIM_DELETE]);
        assert!(result.is_err());
        assert!(state.tip.get().is_none());
        assert!(state.hwnd.get().is_invalid());
        assert_eq!(Rc::strong_count(&state), 1);
    }

    #[test]
    fn taskbar_recovery_does_not_depend_on_the_user_data_slot() {
        let tray = TrayIcon::window(test_icon(), Menu::new().unwrap()).unwrap();
        let calls = Rc::new(Cell::new(0));
        let recorded = calls.clone();
        *tray.0.notify_hook.borrow_mut() = Some(Box::new(move |action, _| {
            if action == NIM_ADD {
                recorded.set(recorded.get() + 1);
            }
            Ok(())
        }));
        tray.add(tooltip("대기"));
        let hwnd = tray.0.hwnd.get();
        // SAFETY: 이 스레드의 시험 창에서 사용자 데이터를 잠시 비운 뒤 원래 값으로 되돌린다.
        unsafe {
            let old = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            SendMessageW(hwnd, tray.0.taskbar_created, None, None);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, old);
        }
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn taskbar_created_retries_failed_initial_add_with_original_tooltip() {
        let tray = TrayIcon::window(test_icon(), Menu::new().unwrap()).unwrap();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let recorded = calls.clone();
        *tray.0.notify_hook.borrow_mut() = Some(Box::new(move |action, tip| {
            let mut calls = recorded.borrow_mut();
            calls.push((action, tip));
            if calls.len() == 1 {
                return Err(io::Error::other("Explorer not ready"));
            }
            Ok(())
        }));

        let tip = tooltip("대기");
        tray.add(tip);
        // SAFETY: 현재 스레드가 소유한 보조 창에 등록된 메시지만 동기 전송한다.
        unsafe {
            SendMessageW(tray.0.hwnd.get(), tray.0.taskbar_created, None, None);
        }
        assert_eq!(calls.borrow().len(), 2);
        assert_eq!(*calls.borrow(), [(NIM_ADD, tip), (NIM_ADD, tip)]);
    }

    #[test]
    #[ignore = "requires an interactive Explorer taskbar"]
    fn taskbar_created_restores_the_icon() {
        let tray = TrayIcon::window(test_icon(), Menu::new().unwrap()).unwrap();
        tray.add(tooltip("대기"));
        tray.set_tooltip("연결").unwrap();
        tray.0.notify(NIM_DELETE, [0; 128]).unwrap();
        // SAFETY: 실제 Explorer를 종료하지 않고 이 창에만 재등록 메시지를 보낸다.
        unsafe {
            SendMessageW(tray.0.hwnd.get(), tray.0.taskbar_created, None, None);
        }
        tray.set_tooltip("복원").unwrap();
    }

    #[test]
    fn helper_is_not_an_overlay_and_detaches_only_at_nc_destroy() {
        let mut menu = Menu::new().unwrap();
        let status = menu.item("대기", false).unwrap();
        menu.separator().unwrap();
        let item = menu.item("게임 로그 읽기 일시정지", true).unwrap();
        assert_ne!(item.id(), status.id());
        status.set_text("연결");
        item.set_checked(true);
        item.set_enabled(false);
        assert!(item.is_checked());
        item.set_checked(false);
        assert!(!item.is_checked());
        let tray = TrayIcon::window(test_icon(), menu).unwrap();
        let state = tray.0.clone();
        let hwnd = state.hwnd.get();
        // SAFETY: 현재 스레드가 소유한 실제 창과 메뉴를 파괴 전에 검사한다.
        unsafe {
            assert_eq!(
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0,
                0
            );
            assert_eq!(GetWindowLongPtrW(hwnd, GWLP_USERDATA), 0);
            assert!(Rc::ptr_eq(&state_for(hwnd).unwrap(), &state));
            assert_ne!(
                GetMenuState(status.menu.0, status.id.into(), MF_BYCOMMAND) & MF_GRAYED.0,
                0
            );
        }
        drop(tray);
        assert_eq!(
            *state.teardown.borrow(),
            [(WM_DESTROY, true), (WM_NCDESTROY, false)]
        );
        assert!(state.hwnd.get().is_invalid());
        assert_eq!(Rc::strong_count(&state), 1);
    }
}
