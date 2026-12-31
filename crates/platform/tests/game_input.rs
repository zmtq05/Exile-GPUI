#![cfg(windows)]

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Once, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use exile_core::geometry::PhysicalRect;
use exile_core::input::build_tables;
use exile_core::input::scene::{
    DigitRow, DigitTarget, Digits, Scene, Surface, SurfaceId, SurfaceKind,
};
use exile_core::settings::Settings;
use exile_platform::hook::{GameTarget, HookEvent, HookHandle, HookInbox, HookThread};
use exile_platform::window::{WindowMode, adopt, place_now, try_show};
use exile_platform::{Hwnd, clipboard, keys, send};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_SCANCODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
    SendInput, SetFocus, VK_CONTROL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
    GetForegroundWindow, GetMessageW, GetWindowTextW, GetWindowThreadProcessId, HMENU, MSG,
    PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursorPos,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WNDCLASSW, WS_CHILD, WS_POPUP, WS_VISIBLE, WindowFromPoint,
};
use windows::core::{PCWSTR, w};

const TAB: u16 = 0x0f;
const INVENTORY: u16 = 0x17;
const ESCAPE: u16 = 0x01;
const ONE: u16 = 0x02;
const OVERLAY: PhysicalRect = PhysicalRect {
    x: 200,
    y: 200,
    width: 200,
    height: 100,
};
const INSIDE: (i32, i32) = (250, 250);
const OUTSIDE: (i32, i32) = (500, 400);

static DESKTOP: Mutex<()> = Mutex::new(());
static RECEIVED: Mutex<Vec<Received>> = Mutex::new(Vec::new());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Received {
    Down(u16),
    Up(u16),
    GameClick,
    OverlayClick,
}
use Received::*;

fn key_message(message: u32, lp: LPARAM) -> Option<Received> {
    let scan = (lp.0 >> 16) as u16 & 0xff;
    let repeated = lp.0 & (1 << 30) != 0;
    match message {
        WM_KEYDOWN if !repeated => Some(Down(scan)),
        WM_KEYUP => Some(Up(scan)),
        _ => None,
    }
}

extern "system" fn game_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message == WM_LBUTTONDOWN {
        RECEIVED.lock().unwrap().push(GameClick);
    }
    if message == WM_CLOSE {
        // SAFETY: 이 창의 스레드가 부른다.
        unsafe {
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(0);
        }
        return LRESULT(0);
    }
    // SAFETY: Windows가 넘긴 인자를 그대로 돌려준다.
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

extern "system" fn overlay_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message == WM_LBUTTONDOWN {
        RECEIVED.lock().unwrap().push(OverlayClick);
    }
    // SAFETY: Windows가 넘긴 인자를 그대로 돌려준다.
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

fn create(class: PCWSTR, style: WINDOW_STYLE, rect: PhysicalRect, parent: Option<HWND>) -> HWND {
    static REGISTER: Once = Once::new();
    // SAFETY: null은 현재 실행 파일의 모듈을 뜻한다.
    let instance = unsafe { GetModuleHandleW(None) }.unwrap();
    REGISTER.call_once(|| {
        exile_platform::dpi::enable_per_monitor_v2().unwrap();
        for (name, proc) in [
            (
                w!("exile_fake_game"),
                game_proc as extern "system" fn(_, _, _, _) -> _,
            ),
            (w!("exile_fake_overlay"), overlay_proc),
        ] {
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: name,
                ..Default::default()
            };
            // SAFETY: 프로시저와 이름은 프로세스 수명 동안 유효하다.
            assert_ne!(unsafe { RegisterClassW(&class) }, 0);
        }
    });
    // SAFETY: 등록한 클래스와 살아 있는 부모 창을 넘긴다.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!(""),
            style,
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            parent,
            None::<HMENU>,
            Some(instance.into()),
            None,
        )
    }
    .unwrap()
}

struct Game {
    hwnd: Hwnd,
    chat: Hwnd,
    search: Hwnd,
    thread: Option<JoinHandle<()>>,
}

impl Game {
    fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let area = |x, y, width, height| PhysicalRect {
                x,
                y,
                width,
                height,
            };
            let game = create(
                w!("exile_fake_game"),
                WS_POPUP | WS_VISIBLE,
                area(0, 0, 800, 600),
                None,
            );
            let edit = |y| {
                let rect = area(600, y, 180, 24);
                create(w!("EDIT"), WS_CHILD | WS_VISIBLE, rect, Some(game))
            };
            let (chat, search) = (edit(10), edit(40));
            tx.send([game, chat, search].map(|hwnd| Hwnd(hwnd.0 as isize)))
                .unwrap();
            let mut message = MSG::default();
            // SAFETY: 이 스레드의 메시지 큐와 창만 다룬다.
            unsafe {
                let _ = SetFocus(Some(game));
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    RECEIVED
                        .lock()
                        .unwrap()
                        .extend(key_message(message.message, message.lParam));
                    let ctrl = GetKeyState(i32::from(VK_CONTROL.0)) < 0;
                    if message.message == WM_KEYDOWN
                        && ctrl
                        && message.wParam.0 == usize::from(b'F')
                    {
                        let _ = SetFocus(Some(search));
                        continue;
                    }
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        });
        let [hwnd, chat, search] = rx.recv().unwrap();
        let game = Self {
            hwnd,
            chat,
            search,
            thread: Some(thread),
        };
        wait_until("게임 창이 전경이 되지 않았다", || {
            game.is_foreground()
        });
        RECEIVED.lock().unwrap().clear();
        game
    }

    fn is_foreground(&self) -> bool {
        // SAFETY: 인자가 없다.
        let foreground = unsafe { GetForegroundWindow() };
        foreground == raw(self.hwnd)
    }

    fn hook(&self) -> (HookHandle, HookInbox) {
        let settings = Settings::default();
        let started = HookThread::start(
            GameTarget {
                pid: std::process::id(),
                hwnd: self.hwnd,
            },
            build_tables(&settings, keys::resolve).unwrap(),
            &settings.timing,
        )
        .unwrap();
        assert!(started.0.initial_foreground());
        started
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        // SAFETY: 창의 스레드에 닫으라고 알린다.
        let _ = unsafe { PostMessageW(Some(raw(self.hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        self.thread.take().unwrap().join().unwrap();
    }
}

struct Overlay(Hwnd);

impl Overlay {
    fn show(mode: WindowMode, kind: SurfaceKind) -> Self {
        let hwnd = Hwnd(create(w!("exile_fake_overlay"), WS_POPUP, OVERLAY, None).0 as isize);
        adopt(hwnd, mode, Some(kind)).unwrap();
        place_now(hwnd, OVERLAY).unwrap();
        try_show(hwnd).unwrap();
        Self(hwnd)
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: 이 스레드가 만든 창이다.
        let _ = unsafe { DestroyWindow(raw(self.0)) };
    }
}

fn raw(hwnd: Hwnd) -> HWND {
    HWND(hwnd.0 as *mut _)
}

fn pump() {
    let mut message = MSG::default();
    // SAFETY: 이 스레드의 메시지만 꺼낸다.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

fn wait(duration: Duration) {
    let end = Instant::now() + duration;
    while Instant::now() < end {
        pump();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[track_caller]
fn wait_until(problem: &str, mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(3);
    while !ready() {
        assert!(
            Instant::now() < end,
            "{problem}: {:?}",
            RECEIVED.lock().unwrap()
        );
        wait(Duration::from_millis(5));
    }
}

#[track_caller]
fn assert_received(expected: &[Received]) {
    let end = Instant::now() + Duration::from_secs(3);
    while RECEIVED.lock().unwrap().len() < expected.len() && Instant::now() < end {
        wait(Duration::from_millis(5));
    }
    wait(Duration::from_millis(150));
    let received = std::mem::take(&mut *RECEIVED.lock().unwrap());
    assert_eq!(received, expected);
}

fn send_input(input: INPUT) {
    // SAFETY: 완전히 채운 입력 하나를 넘긴다.
    let sent = unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    assert_eq!(sent, 1);
}

fn assert_ours(hwnd: HWND) {
    let mut pid = 0;
    // SAFETY: 창이 사라졌으면 0을 돌려주고 pid를 쓰지 않는다.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    assert_eq!(pid, std::process::id(), "다른 앱에 입력하지 않게 멈춘다");
}

fn physical_key(scan: u16, pressed: bool) {
    if pressed {
        // SAFETY: 인자가 없다.
        assert_ours(unsafe { GetForegroundWindow() });
    }
    let up = if pressed {
        Default::default()
    } else {
        KEYEVENTF_KEYUP
    };
    send_input(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wScan: scan,
                dwFlags: KEYEVENTF_SCANCODE | up,
                ..Default::default()
            },
        },
    });
}

fn press(scan: u16, held: Duration) {
    physical_key(scan, true);
    wait(held);
    physical_key(scan, false);
}

fn tap(scan: u16) {
    press(scan, Duration::from_millis(40));
}

fn click(at: (i32, i32)) {
    let button = |flags: MOUSE_EVENT_FLAGS| {
        send_input(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        });
    };
    move_to(at);
    let mut cursor = POINT::default();
    // SAFETY: 유효한 출력 포인터와 그 결과 좌표만 넘긴다.
    assert_ours(unsafe {
        GetCursorPos(&mut cursor).unwrap();
        WindowFromPoint(cursor)
    });
    button(MOUSEEVENTF_LEFTDOWN);
    button(MOUSEEVENTF_LEFTUP);
}

fn move_to((x, y): (i32, i32)) {
    // SAFETY: 좌표만 넘긴다.
    unsafe { SetCursorPos(x, y) }.unwrap();
    wait(Duration::from_millis(20));
}

fn text(hwnd: Hwnd) -> String {
    let mut buffer = [0; 128];
    // SAFETY: 살아 있는 창과 길이를 아는 버퍼를 넘긴다.
    let length = unsafe { GetWindowTextW(raw(hwnd), &mut buffer) };
    String::from_utf16_lossy(&buffer[..length as usize])
}

fn surface(kind: SurfaceKind, raised: u64, digits: Option<(DigitTarget, bool)>) -> Surface {
    let id = SurfaceId { kind, opening: 7 };
    let mut surface = Surface::new(id, OVERLAY, raised, true);
    surface.digits = digits.map(|(target, needs_cursor)| Digits {
        keys: DigitRow::first(4),
        target,
        needs_cursor,
    });
    surface
}

fn events(inbox: &HookInbox) -> Vec<HookEvent> {
    std::iter::from_fn(|| inbox.events.try_recv().ok()).collect()
}

fn desktop() -> std::sync::MutexGuard<'static, ()> {
    DESKTOP.lock().unwrap_or_else(|error| error.into_inner())
}

#[test]
#[ignore = "대화형 데스크톱 필요: 가짜 게임 창에 키와 클릭을 보낸다"]
fn tab_reaches_the_game_when_there_is_nothing_to_show() {
    let _desktop = desktop();
    let game = Game::start();
    let (hook, _inbox) = game.hook();
    hook.set_empty_holds(true, true);

    press(TAB, Duration::from_secs(1));
    assert_received(&[Down(TAB), Up(TAB)]);
    tap(TAB);
    assert_received(&[Down(TAB), Up(TAB)]);
    hook.join().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요: 가짜 게임 창에 키와 클릭을 보낸다"]
fn a_click_on_the_guide_goes_through_to_the_game() {
    let _desktop = desktop();
    let game = Game::start();
    let (hook, _inbox) = game.hook();
    let _guide = Overlay::show(WindowMode::Passive, SurfaceKind::Guide);

    click(INSIDE);
    tap(INVENTORY);
    assert_received(&[GameClick, Down(INVENTORY), Up(INVENTORY)]);
    assert!(game.is_foreground());
    hook.join().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요: 가짜 게임 창에 키와 클릭을 보낸다"]
fn clicking_the_gem_window_leaves_the_keyboard_with_the_game() {
    let _desktop = desktop();
    let game = Game::start();
    let (hook, _inbox) = game.hook();
    let _gems = Overlay::show(WindowMode::Interactive, SurfaceKind::Acquire);

    click(INSIDE);
    assert_received(&[OverlayClick]);
    tap(INVENTORY);
    assert_received(&[Down(INVENTORY), Up(INVENTORY)]);
    assert!(game.is_foreground());
    hook.join().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요: 가짜 게임 창에 키와 클릭을 보낸다"]
fn a_digit_over_map_info_is_held_and_reaches_the_game_outside_it() {
    let _desktop = desktop();
    let game = Game::start();
    let (hook, inbox) = game.hook();
    let _map = Overlay::show(WindowMode::Interactive, SurfaceKind::MapInfo);
    let map = surface(SurfaceKind::MapInfo, 1, Some((DigitTarget::Rank(7), true)));
    hook.set_scene(Arc::new(Scene::new(vec![map])));

    move_to(INSIDE);
    tap(ONE);
    assert_received(&[]);
    let digit = HookEvent::Digit {
        row: 1,
        target: DigitTarget::Rank(7),
    };
    assert!(events(&inbox).contains(&digit));

    move_to(OUTSIDE);
    tap(ONE);
    assert_received(&[Down(ONE), Up(ONE)]);
    assert!(!events(&inbox).contains(&digit));
    hook.join().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요: 가짜 게임 창에 키와 클릭을 보낸다"]
fn escape_opens_and_closes_only_our_menu_until_it_is_gone() {
    let _desktop = desktop();
    let game = Game::start();
    let (hook, inbox) = game.hook();

    press(ESCAPE, Duration::from_secs(1));
    assert_received(&[]);
    assert!(events(&inbox).contains(&HookEvent::EscapeLongPress));

    let menu = surface(SurfaceKind::MenuWidget, 1, None);
    hook.set_scene(Arc::new(Scene::new(vec![menu])));
    tap(ESCAPE);
    assert_received(&[]);
    assert_eq!(events(&inbox), [HookEvent::Close(menu.id)]);

    hook.set_scene(Arc::default());
    tap(ESCAPE);
    assert_received(&[Down(ESCAPE), Up(ESCAPE)]);
    hook.join().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요: 가짜 게임 창에 키와 클릭을 보낸다"]
fn stacked_price_windows_take_digits_and_escape_one_at_a_time() {
    let _desktop = desktop();
    let game = Game::start();
    let (hook, inbox) = game.hook();
    let prices = surface(SurfaceKind::Stash, 1, Some((DigitTarget::Stash(5), false)));
    let sheet = surface(
        SurfaceKind::CheatSheet,
        2,
        Some((DigitTarget::CheatSheet(6), true)),
    );
    hook.set_scene(Arc::new(Scene::new(vec![prices, sheet])));

    for (at, target) in [
        (INSIDE, DigitTarget::CheatSheet(6)),
        (OUTSIDE, DigitTarget::Stash(5)),
    ] {
        move_to(at);
        tap(ONE);
        assert_received(&[]);
        assert_eq!(events(&inbox), [HookEvent::Digit { row: 1, target }]);
    }

    for (open, front) in [(vec![prices, sheet], sheet), (vec![prices], prices)] {
        hook.set_scene(Arc::new(Scene::new(open)));
        tap(ESCAPE);
        assert_received(&[]);
        assert_eq!(events(&inbox), [HookEvent::Close(front.id)]);
    }

    hook.set_scene(Arc::default());
    tap(ONE);
    assert_received(&[Down(ONE), Up(ONE)]);
    hook.join().unwrap();
}

#[test]
#[ignore = "대화형 데스크톱 필요: 클립보드를 덮어쓰고 가짜 게임 창에 붙여넣는다"]
fn search_text_lands_only_in_the_search_box_with_chat_closed_or_open() {
    let _desktop = desktop();
    for chat_open in [false, true] {
        let game = Game::start();
        let (hook, _inbox) = game.hook();
        if chat_open {
            click((620, 20));
        }
        clipboard::write_text("젬 검색어").unwrap();
        let steps = send::paste_steps(50);
        let run = send::run_paste(&steps, &AtomicBool::new(false), || game.is_foreground());
        assert_eq!(run, (true, send::SendRun::Done));
        wait_until("검색칸에 붙지 않았다", || {
            !text(game.search).is_empty()
        });
        assert_eq!(text(game.search), "젬 검색어");
        assert_eq!(text(game.chat), "", "chat_open={chat_open}");
        hook.join().unwrap();
    }
}
