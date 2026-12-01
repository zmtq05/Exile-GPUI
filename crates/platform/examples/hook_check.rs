//! 키 훅 진단(P0-2). 게임(또는 `--exe <이름>`)을 찾아 훅을 걸고 판정 기록을 한 줄씩 찍는다.
//!
//! 표준 입력 명령: `loss`(훅 강제 해제), `stats`, `q`(합계를 찍고 종료).
#![cfg(windows)]

use std::io::BufRead;

use exile_core::input::build_tables;
use exile_core::settings::Settings;
use exile_platform::elevation::{is_elevated, self_elevated};
use exile_platform::game::find_game;
use exile_platform::hook::{GameTarget, HookEvent, HookThread, tick_ms};
use exile_platform::keys::resolve;
use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows::core::HRESULT;

#[derive(Default)]
struct Totals {
    records: u32,
    actions: u32,
    foreground_changes: u32,
    /// 우리 표시가 없는 주입 Alt(`0x38`/`0x138`).
    foreign_injected_alt: u32,
    /// `HookEvent::Action`만 센 (동작, 단계)별 합계.
    per_action: std::collections::BTreeMap<String, u32>,
}

fn game_elevation(pid: u32) -> String {
    match is_elevated(pid) {
        Ok(true) => "elevated".into(),
        Ok(false) => "not elevated".into(),
        Err(e) if !self_elevated() && e.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) => {
            "elevated (access denied)".into()
        }
        Err(e) => format!("unknown ({e})"),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut exe: Option<String> = None;
    while let Some(arg) = args.next() {
        if arg == "--exe" {
            exe = args.next();
        }
    }
    let settings = Settings::default();
    let names = match exe {
        Some(name) => vec![name],
        None => settings.paths.game_exe_names.clone(),
    };
    let Some(game) = find_game(&names) else {
        eprintln!("게임을 찾지 못했다: {names:?}");
        std::process::exit(1);
    };
    println!(
        "game pid={} exe={} : {}",
        game.pid,
        game.exe_path.display(),
        game_elevation(game.pid)
    );
    println!(
        "self: {}",
        if self_elevated() {
            "elevated"
        } else {
            "not elevated"
        }
    );

    let tables = build_tables(&settings, resolve).expect("기본 설정의 대응표");
    let (handle, rx) = HookThread::start(
        GameTarget {
            pid: game.pid,
            hwnd: game.hwnd,
        },
        tables,
        &settings.timing,
    )
    .expect("훅 시작");
    handle.set_debug(true);

    let printer = std::thread::spawn(move || {
        let mut totals = Totals::default();
        while let Ok(event) = rx.recv_blocking() {
            match event {
                HookEvent::Record(r) => {
                    totals.records += 1;
                    if r.injected && (r.index == 0x38 || r.index == 0x138) {
                        totals.foreign_injected_alt += 1;
                    }
                    match r.action {
                        Some(a) => println!(
                            "rec  {} {:03X} {} injected={} consumed={} {:?} {:?}",
                            r.time,
                            r.index,
                            if r.pressed { "누름" } else { "뗌" },
                            r.injected,
                            r.consumed,
                            a.key,
                            a.phase
                        ),
                        None => println!(
                            "rec  {} {:03X} {} injected={} consumed={} -",
                            r.time,
                            r.index,
                            if r.pressed { "누름" } else { "뗌" },
                            r.injected,
                            r.consumed
                        ),
                    }
                }
                HookEvent::Action { action: a, at } => {
                    totals.actions += 1;
                    *totals
                        .per_action
                        .entry(format!("{:?} {:?}", a.key, a.phase))
                        .or_insert(0) += 1;
                    println!("act  {} {:?} {:?}", at, a.key, a.phase);
                }
                HookEvent::Foreground(on) => {
                    totals.foreground_changes += 1;
                    println!("fg   {} foreground game={on}", tick_ms());
                }
                HookEvent::Mouse(event) => println!("mouse {} {event:?}", tick_ms()),
                HookEvent::AcquireDigit { .. } => {}
                HookEvent::DismissItemMenu { id } => println!("menu {} dismiss={id}", tick_ms()),
                HookEvent::EscapeLongPress => println!("esc  {} long press", tick_ms()),
                HookEvent::DismissEscapeMenu { id } => println!("esc  {} dismiss={id}", tick_ms()),
                HookEvent::GemCutEscape { .. } | HookEvent::GemCutAlt { .. } => {}
                HookEvent::ModeEnded(mode) => println!("mode {} ended={mode:?}", tick_ms()),
            }
        }
        totals
    });

    println!("legend: count `act` lines (one per judged action); `rec` lines are raw key records");
    println!("commands: loss | stats | q");
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match line.trim() {
            "loss" => {
                handle.simulate_hook_loss();
                println!("hook removed (simulated loss)");
            }
            "stats" => println!("{:?}", handle.stats()),
            "q" => break,
            "" => {}
            other => println!("unknown command: {other}"),
        }
    }

    let stats = handle.stats();
    if handle.stop().is_err() {
        eprintln!("훅 스레드가 패닉했다");
    }
    let totals = printer.join().expect("출력 스레드");
    println!(
        "totals: records={} actions={} foreground_changes={} foreign_injected_alt={} overflow={} reinstalls={}",
        totals.records,
        totals.actions,
        totals.foreground_changes,
        totals.foreign_injected_alt,
        stats.overflow,
        stats.reinstalls
    );
    for (name, count) in &totals.per_action {
        println!("totals: {name} = {count}");
    }
}
