#[cfg(not(windows))]
fn main() {
    eprintln!("이 예제는 Windows에서만 실행할 수 있습니다.");
}

#[cfg(windows)]
#[derive(Default)]
struct Totals {
    actions: u32,
    foreground_changes: u32,
    per_action: std::collections::BTreeMap<String, u32>,
}

#[cfg(windows)]
fn game_elevation(pid: u32) -> String {
    use exile_platform::elevation::{is_elevated, self_elevated};
    use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
    use windows::core::HRESULT;

    match is_elevated(pid) {
        Ok(true) => "elevated".into(),
        Ok(false) => "not elevated".into(),
        Err(e) if !self_elevated() && e.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) => {
            "elevated (access denied)".into()
        }
        Err(e) => format!("unknown ({e})"),
    }
}

#[cfg(windows)]
fn main() {
    use exile_core::input::build_tables;
    use exile_core::settings::Settings;
    use exile_platform::elevation::self_elevated;
    use exile_platform::game::find_game;
    use exile_platform::hook::{GameTarget, HookEvent, HookThread, tick_ms};
    use exile_platform::keys::resolve;
    use std::io::BufRead;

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
    let (handle, inbox) = HookThread::start(
        GameTarget {
            pid: game.pid,
            hwnd: game.hwnd,
        },
        tables,
        &settings.timing,
    )
    .expect("훅 시작");
    handle.set_debug(true);

    let record_printer = std::thread::spawn(move || {
        let mut records = 0;
        let mut foreign_injected_alt = 0;
        while let Ok(record) = inbox.records.recv_blocking() {
            records += 1;
            if record.injected && matches!(record.index, 0x38 | 0x138) {
                foreign_injected_alt += 1;
            }
            let edge = if record.pressed { "누름" } else { "뗌" };
            match record.action {
                Some(action) => println!(
                    "rec  {} {:03X} {edge} injected={} consumed={} {:?} {:?}",
                    record.time,
                    record.index,
                    record.injected,
                    record.consumed,
                    action.key,
                    action.phase
                ),
                None => println!(
                    "rec  {} {:03X} {edge} injected={} consumed={} -",
                    record.time, record.index, record.injected, record.consumed
                ),
            }
        }
        (records, foreign_injected_alt)
    });

    let printer = std::thread::spawn(move || {
        let mut totals = Totals::default();
        while let Ok(event) = inbox.events.recv_blocking() {
            match event {
                HookEvent::Action { action: a, at, .. } => {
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
                HookEvent::Digit { .. } => {}
                HookEvent::DismissItemMenu { id } => println!("menu {} dismiss={id}", tick_ms()),
                HookEvent::EscapeLongPress => println!("esc  {} long press", tick_ms()),
                HookEvent::ClickOutsideWidget { id } => println!("esc  {} dismiss={id}", tick_ms()),
                HookEvent::Close(_)
                | HookEvent::GemCutAlt { .. }
                | HookEvent::StashKey { .. }
                | HookEvent::Text { .. } => {}
                HookEvent::Calibration { id, key } => println!("calibration {id} key={key:?}"),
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
    if handle.join().is_err() {
        eprintln!("훅 스레드가 패닉했다");
    }
    let totals = printer.join().expect("출력 스레드");
    let (records, foreign_injected_alt) = record_printer.join().expect("입력 기록 출력 스레드");
    println!(
        "totals: records={records} actions={} foreground_changes={} foreign_injected_alt={foreign_injected_alt} overflow={} passthrough={} reinstalls={}",
        totals.actions,
        totals.foreground_changes,
        stats.overflow,
        stats.passthrough,
        stats.reinstalls
    );
    for (name, count) in &totals.per_action {
        println!("totals: {name} = {count}");
    }
}
