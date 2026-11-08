//! 실제 앱의 시작, 게임 연결과 종료를 조정한다.

use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use exile_core::{
    datapack::DataPack,
    geometry::{PhysicalRect, clamp_into},
    guide::sources::{load_guide, resolve_all},
    input::build_tables,
    paths,
    settings::{DEFAULT_SETTINGS_TOML, Settings},
    state::{AppState, Loaded, SlotState, load_or_default, save_atomic, slot_path, to_json_bytes},
};
use exile_platform::{
    Hwnd, elevation,
    game::{self, Game},
    hook::{GameTarget, HookEvent, HookHandle, HookThread, tick_ms},
    instance::{message_box, open_folder, single_instance},
    log_reader::{LogMessage, LogReader, LogReaderHandle},
    window::{self, WindowMode},
};
use gpui::{App, AppContext as _, AsyncApp, Entity, Task, WindowHandle};

use crate::{
    dirs::AppDirs,
    logging,
    overlay::{open_overlay, request_place},
    save_queue::SaveQueue,
    session::{Session, UiNotice},
    tray::{Tray, TrayCommand},
    ui::{DebugPanel, DebugState, GuidePanel, SessionModel, ToastView},
};

fn panel_rects(state: &AppState, client: PhysicalRect) -> [PhysicalRect; 3] {
    let w = client.width as i64;
    let h = client.height as i64;
    [
        ("guide", 24, h - 264, 640, 240),
        ("debug", w - 664, 24, 640, 360),
        ("toast", w - 504, h - 144, 480, 120),
    ]
    .map(|(name, x, y, width, height)| {
        let rect = state
            .window_rects
            .get(name)
            .cloned()
            .map(Into::into)
            .unwrap_or(PhysicalRect {
                x: (i64::from(client.x) + x).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                y: (i64::from(client.y) + y).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                width,
                height,
            });
        clamp_into(rect, client)
    })
}

fn load_active_slot(home: &Path, active: u8) -> Result<(u8, Loaded<SlotState>)> {
    let existing = (1..=9)
        .filter(|n| slot_path(home, *n).is_ok_and(|p| p.exists()))
        .collect::<Vec<_>>();
    let n = if existing.is_empty() {
        1
    } else if existing.contains(&active) {
        active
    } else {
        existing[0]
    };
    let path = slot_path(home, n)?;
    let loaded = load_or_default::<SlotState>(&path);
    if existing.is_empty() && loaded.writable {
        save_atomic(&path, &loaded.value)?;
    }
    Ok((n, loaded))
}

fn diagnostics_text(diagnostics: &[exile_core::Diagnostic]) -> String {
    let mut text = diagnostics
        .iter()
        .take(5)
        .map(|d| format!("{}:{}: {}", d.file.display(), d.line, d.message))
        .collect::<Vec<_>>()
        .join("\n");
    if diagnostics.len() > 5 {
        text.push_str(&format!("\n나머지 진단 {}개", diagnostics.len() - 5));
    }
    text
}

/// 시작 오류는 진입점에서 메시지 상자로 표시한다.
pub fn run() -> Result<()> {
    let Some(_instance) = single_instance("Local\\Exile-GPUI") else {
        message_box("이미 실행 중입니다");
        return Ok(());
    };
    let dpi_error = exile_platform::dpi::enable_per_monitor_v2().err();
    let dirs = AppDirs::resolve()?;
    dirs.ensure()?;
    logging::init(&dirs)?;
    if let Some(error) = dpi_error {
        log::warn!("DPI 설정 실패: {error}");
    }
    let mut startup_notices = Vec::new();
    if !dirs.settings_file.exists() {
        std::fs::write(&dirs.settings_file, DEFAULT_SETTINGS_TOML)?;
    }
    let settings_text = std::fs::read_to_string(&dirs.settings_file)?;
    let settings = match Settings::parse(&dirs.settings_file, &settings_text) {
        Ok(settings) => settings,
        Err(diagnostic) => {
            startup_notices.push(UiNotice {
                key: "settings".into(),
                text: format!(
                    "설정을 읽지 못해 기본값을 사용합니다\n{}:{}: {}",
                    diagnostic.file.display(),
                    diagnostic.line,
                    diagnostic.message
                ),
            });
            Settings::default()
        }
    };
    let exe = std::env::current_exe()?;
    let pack_dir = paths::datapack_dir(
        &settings.paths.datapack_dir,
        exe.parent().context("실행 파일 폴더가 없습니다")?,
        &dirs.home,
    );
    let pack = Arc::new(
        DataPack::load(&pack_dir).with_context(|| format!("데이터 팩: {}", pack_dir.display()))?,
    );
    let guide_dir =
        (!settings.paths.guide_dir.is_empty()).then(|| Path::new(&settings.paths.guide_dir));
    let (guide, warnings) = load_guide(&resolve_all(guide_dir, &pack_dir), &pack)
        .map_err(|diagnostics| anyhow::anyhow!(diagnostics_text(&diagnostics)))?;
    for warning in warnings {
        log::warn!("{}", diagnostics_text(&[warning]));
    }
    let mut app_state = load_or_default::<AppState>(&dirs.state.join("app.json"));
    let (slot_no, slot) = load_active_slot(&dirs.home, app_state.value.active_slot)?;
    app_state.value.active_slot = slot_no;
    for notice in app_state.notices.iter().chain(&slot.notices) {
        startup_notices.push(UiNotice {
            key: notice.file.to_string_lossy().into_owned(),
            text: notice.message.clone(),
        });
    }
    let session = Session::new(pack, guide, slot_no, slot.value, slot.writable, &settings);
    gpui_platform::application().run(move |cx| {
        if let Err(error) = start(cx, dirs, settings, app_state, session, startup_notices) {
            message_box(&format!("{error:#}"));
            cx.quit();
        }
    });
    Ok(())
}

struct Windows {
    hwnds: [Hwnd; 3],
    toast: WindowHandle<ToastView>,
}

impl Windows {
    fn place(&self, cx: &mut App, state: &AppState, client: PhysicalRect) {
        for (hwnd, rect) in self.hwnds.into_iter().zip(panel_rects(state, client)) {
            request_place(cx, hwnd, rect);
        }
    }

    // 호출자는 반드시 cx.spawn 전경 작업이며 App 대여 밖이어야 한다.
    fn hide(&self) {
        for hwnd in self.hwnds {
            window::hide(hwnd);
        }
    }
}

fn push_notice(windows: &Windows, notice: UiNotice, cx: &mut AsyncApp) {
    log::warn!("알림: {}", notice.text);
    if let Err(error) = windows
        .toast
        .update(cx, |view, _, cx| view.push_notice(notice, cx))
    {
        log::error!("알림 창 갱신 실패: {error}");
    }
    // 이 함수는 전경 작업에서만 부른다.
    window::show(windows.hwnds[2]);
}

struct Attached {
    game: Game,
    rect: PhysicalRect,
    scale: f32,
    hook: Option<HookHandle>,
    log: Option<LogReaderHandle>,
    pumps: Vec<Task<()>>,
}

impl Attached {
    fn request_stop(&self) {
        if let Some(hook) = &self.hook {
            hook.request_stop();
        }
        if let Some(log) = &self.log {
            log.request_stop();
        }
    }

    async fn stop(self, cx: &mut AsyncApp) {
        self.request_stop();
        cx.background_executor()
            .spawn(async move {
                if let Some(hook) = self.hook
                    && hook.join().is_err()
                {
                    log::error!("훅 스레드 패닉");
                }
                if let Some(log) = self.log
                    && log.join().is_err()
                {
                    log::error!("로그 스레드 패닉");
                }
            })
            .await;
        // 닫힌 채널의 마지막 backlog까지 적용한 뒤에만 다시 연결/저장한다.
        for pump in self.pumps {
            pump.await;
        }
    }
}

fn hook_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<HookEvent>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(first) = rx.recv().await {
            model.update(cx, |model, cx| {
                let mut event = Some(first);
                while let Some(next) = event {
                    match next {
                        HookEvent::Action(action) => {
                            model.session.apply_action(action, tick_ms());
                            let (max, display) = model.session.max_and_display();
                            log::info!(
                                "action {:?} {:?}: max={max} display={display}",
                                action.key,
                                action.phase
                            );
                            if model.force_redraw {
                                cx.notify();
                            }
                        }
                        HookEvent::Foreground(on) => {
                            model.debug.game_foreground = on;
                            log::info!("game foreground={on}");
                        }
                        HookEvent::Record(record) => model.debug.push_record(record),
                    }
                    event = rx.try_recv().ok();
                }
                cx.notify();
            });
        }
    })
}

fn log_pump(
    cx: &mut App,
    model: Entity<SessionModel>,
    rx: async_channel::Receiver<LogMessage>,
    notice_tx: async_channel::Sender<UiNotice>,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(first) = rx.recv().await {
            model.update(cx, |model, cx| {
                let mut event = Some(first);
                while let Some(next) = event {
                    match next {
                        LogMessage::Event(event) => {
                            model.session.apply_log(&event, tick_ms());
                            let (max, display) = model.session.max_and_display();
                            log::info!(
                                "log applied: max={max} display={display} area={}",
                                model.session.last_area().map_or("-", |a| a.0.as_str())
                            );
                        }
                        LogMessage::StartPatch(patch) => {
                            model.session.apply_start_patch(patch.as_deref());
                            log::info!("start patch={}", patch.as_deref().unwrap_or("unknown"));
                        }
                        LogMessage::Oversized(_) => {
                            let _ = notice_tx.try_send(UiNotice {
                                key: "oversized".into(),
                                text: "로그 줄 크기 초과".into(),
                            });
                        }
                        LogMessage::Error(error) => log::error!("로그 읽기 실패: {error}"),
                    }
                    event = rx.try_recv().ok();
                }
                cx.notify();
            });
        }
    })
}

fn start(
    cx: &mut App,
    dirs: AppDirs,
    settings: Settings,
    app_state: Loaded<AppState>,
    session: Session,
    startup_notices: Vec<UiNotice>,
) -> Result<()> {
    let tray = Tray::create()?;
    let model = cx.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: settings.debug.force_redraw,
    });
    let initial = PhysicalRect {
        x: 0,
        y: 0,
        width: 640,
        height: 360,
    };
    let (_, guide_hwnd) =
        open_overlay(cx, WindowMode::Interactive, initial, 1.0, false, |_, cx| {
            GuidePanel::new(model.clone(), settings.timing.long_press_ms, cx)
        })?;
    let (_, debug_hwnd) = open_overlay(cx, WindowMode::Passive, initial, 1.0, false, |_, cx| {
        DebugPanel::new(model.clone(), cx)
    })?;
    let (toast, toast_hwnd) =
        open_overlay(cx, WindowMode::Interactive, initial, 1.0, false, |_, cx| {
            ToastView::new(model.clone(), cx)
        })?;
    let windows = Windows {
        hwnds: [guide_hwnd, debug_hwnd, toast_hwnd],
        toast,
    };
    let (done_tx, done_rx) = async_channel::unbounded();
    let queue = Rc::new(RefCell::new(Some(SaveQueue::start(done_tx))));
    let observer_queue = queue.clone();
    let slot_file = slot_path(&dirs.home, model.read(cx).session.slot_no)?;
    let observer = cx.observe(&model, move |model, cx| {
        model.update(cx, |model, _| {
            if let Some(bytes) = model.session.take_slot_save()
                && let Some(queue) = observer_queue.borrow().as_ref()
            {
                queue.request(slot_file.clone(), bytes);
            }
        });
    });
    let toast_entity = toast.entity(cx)?;
    let empty = cx.subscribe(
        &toast_entity,
        move |_, _: &crate::ui::toast::ToastsEmpty, cx| {
            cx.spawn(async move |_| window::hide(toast_hwnd)).detach();
        },
    );
    let (notice_tx, notice_rx) = async_channel::unbounded();
    cx.spawn(async move |cx| {
        // 두 구독과 저장 작업자의 수명은 앱 조정 작업에 묶는다.
        let _observer = observer;
        let _empty = empty;
        let mut attached: Option<Attached> = None;
        let mut debug = settings.debug.panel;
        let mut paused = false;
        let mut next_search = Instant::now();
        let mut next_check = Instant::now();
        let mut next_stats = Instant::now();
        for notice in startup_notices {
            push_notice(&windows, notice, cx);
        }
        log::info!("startup ready; waiting for game");
        loop {
            let mut quit = false;
            for command in tray.poll() {
                match command {
                    TrayCommand::OpenSettingsFolder => {
                        if let Err(error) = open_folder(&dirs.home) {
                            push_notice(
                                &windows,
                                UiNotice {
                                    key: "open-folder".into(),
                                    text: error,
                                },
                                cx,
                            );
                        }
                    }
                    TrayCommand::ToggleDebug => {
                        debug = !debug;
                        if let Some(current) = &attached {
                            if let Some(hook) = &current.hook {
                                hook.set_debug(debug);
                            }
                            if debug {
                                window::show(debug_hwnd);
                            } else {
                                window::hide(debug_hwnd);
                            }
                        }
                        log::info!("debug visible={debug}");
                    }
                    TrayCommand::ToggleLogPause => {
                        paused = !paused;
                        if let Some(current) = &attached
                            && let Some(log) = &current.log
                        {
                            log.set_paused(paused);
                        }
                        model.update(cx, |model, cx| {
                            model.debug.log_paused = paused;
                            cx.notify();
                        });
                        log::info!("log paused={paused}");
                    }
                    TrayCommand::Quit => {
                        quit = true;
                        break;
                    }
                }
            }
            if quit {
                windows.hide();
                if let Some(current) = attached.take() {
                    current.stop(cx).await;
                }
                model.update(cx, |model, _| {
                    if let Some(bytes) = model.session.final_slot_save()
                        && let Some(queue) = queue.borrow().as_ref()
                    {
                        queue.request(
                            slot_path(&dirs.home, model.session.slot_no).expect("valid slot"),
                            bytes,
                        );
                    }
                });
                if app_state.writable
                    && let Some(queue) = queue.borrow().as_ref()
                {
                    queue.request(dirs.state.join("app.json"), to_json_bytes(&app_state.value));
                }
                let queue = queue.borrow_mut().take();
                cx.background_executor()
                    .spawn(async move {
                        if let Some(queue) = queue {
                            queue.shutdown();
                        }
                    })
                    .await;
                while let Ok(done) = done_rx.try_recv() {
                    if let Err(error) = done.result {
                        log::error!("최종 저장 실패: {error}");
                    }
                }
                for hwnd in windows.hwnds {
                    window::forget(hwnd);
                }
                log::info!("graceful quit complete");
                cx.update(|cx| cx.quit());
                break;
            }
            while let Ok(done) = done_rx.try_recv() {
                if let Err(error) = done.result {
                    push_notice(
                        &windows,
                        UiNotice {
                            key: "save-error".into(),
                            text: format!("저장 실패: {error}"),
                        },
                        cx,
                    );
                }
            }
            while let Ok(notice) = notice_rx.try_recv() {
                push_notice(&windows, notice, cx);
            }
            // ToastView가 Session 알림을 소비한 뒤 표시 여부를 읽는다.
            if attached.is_some()
                && toast
                    .update(cx, |view, _, _| !view.is_empty())
                    .unwrap_or(false)
            {
                window::show(toast_hwnd);
            }
            let now = Instant::now();
            if attached.is_some() && now >= next_check {
                next_check = now + Duration::from_millis(250);
                let current = attached.as_mut().expect("attached");
                if !game::is_alive(&current.game) {
                    windows.hide();
                    attached.take().expect("attached").stop(cx).await;
                    model.update(cx, |model, cx| {
                        model.debug.game_foreground = false;
                        model.debug.stats = None;
                        cx.notify();
                    });
                    log::info!("game detached; waiting");
                    next_search = Instant::now();
                } else if let Ok(rect) = game::client_rect(current.game.hwnd) {
                    let scale = game::dpi_scale(current.game.hwnd);
                    if rect != current.rect || scale != current.scale {
                        cx.update(|cx| windows.place(cx, &app_state.value, rect));
                        current.rect = rect;
                        current.scale = scale;
                        log::info!("game placement rect={rect:?} scale={scale}");
                    }
                }
            }
            if attached.is_none() && now >= next_search {
                next_search = now + Duration::from_secs(3);
                if let Some(game) = game::find_game(&settings.paths.game_exe_names)
                    && let Ok(rect) = game::client_rect(game.hwnd)
                {
                    let scale = game::dpi_scale(game.hwnd);
                    if !elevation::self_elevated() {
                        match elevation::is_elevated(game.pid) {
                            Ok(true) => push_notice(
                                &windows,
                                UiNotice {
                                    key: "elevation".into(),
                                    text: "훅과 키 보내기가 막힙니다".into(),
                                },
                                cx,
                            ),
                            Err(error) if error.code().0 as u32 == 0x80070005 => push_notice(
                                &windows,
                                UiNotice {
                                    key: "elevation".into(),
                                    text: "훅과 키 보내기가 막힙니다".into(),
                                },
                                cx,
                            ),
                            Err(error) => log::warn!("게임 권한 확인 실패: {error}"),
                            Ok(false) => {}
                        }
                    }
                    let mut current = Attached {
                        game,
                        rect,
                        scale,
                        hook: None,
                        log: None,
                        pumps: Vec::new(),
                    };
                    match build_tables(&settings, exile_platform::keys::resolve) {
                        Ok(tables) => match HookThread::start(
                            GameTarget {
                                pid: current.game.pid,
                                hwnd: current.game.hwnd,
                            },
                            tables,
                            &settings.timing,
                        ) {
                            Ok((hook, rx)) => {
                                hook.set_debug(debug);
                                current.hook = Some(hook);
                                current
                                    .pumps
                                    .push(cx.update(|cx| hook_pump(cx, model.clone(), rx)));
                            }
                            Err(error) => push_notice(
                                &windows,
                                UiNotice {
                                    key: "hook".into(),
                                    text: format!("훅 시작 실패: {error}"),
                                },
                                cx,
                            ),
                        },
                        Err(error) => push_notice(
                            &windows,
                            UiNotice {
                                key: "bindings".into(),
                                text: format!("단축키 설정 오류: {error:?}"),
                            },
                            cx,
                        ),
                    }
                    let log_path = paths::log_file(&settings.paths, &current.game.exe_path);
                    let (tx, rx) = async_channel::bounded(1024);
                    match LogReader::spawn(log_path.clone(), tx) {
                        Ok(reader) => {
                            reader.set_paused(paused);
                            current.log = Some(reader);
                            current.pumps.push(
                                cx.update(|cx| log_pump(cx, model.clone(), rx, notice_tx.clone())),
                            );
                        }
                        Err(error) => push_notice(
                            &windows,
                            UiNotice {
                                key: "log-start".into(),
                                text: format!("로그 시작 실패: {error}"),
                            },
                            cx,
                        ),
                    }
                    model.update(cx, |model, cx| {
                        model.debug.game_foreground =
                            game::foreground_pid() == Some(current.game.pid);
                        cx.notify();
                    });
                    cx.update(|cx| windows.place(cx, &app_state.value, rect));
                    // request_place의 작업 뒤에 배치가 반영된 상태로 표시한다.
                    window::flush_deferred();
                    window::show(guide_hwnd);
                    if debug {
                        window::show(debug_hwnd);
                    }
                    log::info!(
                        "game attached pid={} rect={rect:?} scale={scale} log={}",
                        current.game.pid,
                        log_path.display()
                    );
                    attached = Some(current);
                    next_check = now + Duration::from_millis(250);
                }
            }
            if debug && now >= next_stats {
                next_stats = now + Duration::from_millis(500);
                if let Some(current) = &attached
                    && let Some(hook) = &current.hook
                {
                    model.update(cx, |model, cx| {
                        model.debug.stats = Some(hook.stats());
                        cx.notify();
                    });
                }
            }
            let deadline = if attached.is_some() {
                next_check
            } else {
                next_search
            };
            let mut delay =
                Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now()));
            if debug && attached.is_some() {
                delay = delay.min(next_stats.saturating_duration_since(Instant::now()));
            }
            cx.background_executor().timer(delay).await;
        }
    })
    .detach();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::{
        geometry::PhysicalRect,
        state::{AppState, RectJson},
    };

    #[test]
    fn default_panels_are_client_relative_and_clamped() {
        let client = PhysicalRect {
            x: 100,
            y: 200,
            width: 1200,
            height: 800,
        };
        let rects = panel_rects(&AppState::default(), client);
        assert_eq!(
            rects[0],
            PhysicalRect {
                x: 124,
                y: 736,
                width: 640,
                height: 240
            }
        );
        assert_eq!(
            rects[1],
            PhysicalRect {
                x: 636,
                y: 224,
                width: 640,
                height: 360
            }
        );
        assert_eq!(
            rects[2],
            PhysicalRect {
                x: 796,
                y: 856,
                width: 480,
                height: 120
            }
        );
        let tiny = PhysicalRect {
            x: -800,
            y: 0,
            width: 320,
            height: 200,
        };
        for rect in panel_rects(&AppState::default(), tiny) {
            assert!(rect.x >= tiny.x && rect.y >= tiny.y);
            assert!(rect.x + rect.width as i32 <= tiny.x + tiny.width as i32);
            assert!(rect.y + rect.height as i32 <= tiny.y + tiny.height as i32);
        }
    }

    #[test]
    fn saved_rectangles_are_clamped_without_mutating_state() {
        let mut state = AppState::default();
        state.window_rects.insert(
            "guide".into(),
            RectJson {
                x: 50,
                y: 60,
                width: 900,
                height: 700,
            },
        );
        let client = PhysicalRect {
            x: 100,
            y: 200,
            width: 500,
            height: 400,
        };
        assert_eq!(panel_rects(&state, client)[0], client);
        assert_eq!(state.window_rects["guide"].x, 50);
    }

    #[test]
    fn newer_slot_is_not_treated_as_missing() {
        let home = std::env::temp_dir().join(format!(
            "exile-startup-{}-{}",
            std::process::id(),
            exile_platform::hook::tick_ms()
        ));
        std::fs::create_dir_all(home.join("state/slots")).unwrap();
        let path = home.join("state/slots/2.json");
        let bytes = b"{\"format_version\":999}";
        std::fs::write(&path, bytes).unwrap();
        let loaded = load_active_slot(&home, 2).unwrap();
        assert_eq!(loaded.0, 2);
        assert!(!loaded.1.writable);
        assert!(!home.join("state/slots/1.json").exists());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        std::fs::remove_dir_all(home).unwrap();
    }
}
