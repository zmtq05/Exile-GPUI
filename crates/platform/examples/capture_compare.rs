//! P0-3 캡처 비교. 게임 전경에서 단축키로 진행하고 표본은 공개하지 않는다.
#![cfg(windows)]

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use exile_core::detect::{CaptureContext, CaptureMethod, Image, find, search_region};
use exile_core::geometry::PhysicalRect;
use exile_core::settings::{Hotkey, Modifiers, Paths};
use exile_platform::Hwnd;
use exile_platform::capture::{
    BitBltCapturer, CaptureError, DxgiDupCapturer, PrintWindowCapturer, WgcCapturer, hdr_active,
};
use exile_platform::dpi::{enable_per_monitor_v2, is_per_monitor_v2};
use exile_platform::game::{client_rect, dpi_scale, find_game, foreground_pid};
use exile_platform::keys::resolve;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MB_ICONHAND, MB_OK, MSG, WM_HOTKEY};

struct Args {
    id: String,
    rect: PhysicalRect,
    out: PathBuf,
    count: u32,
    tolerance: u8,
    methods: Vec<CaptureMethod>,
    key_name: String,
    key: Hotkey,
}

impl Args {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let (mut id, mut rect, mut out) = (None, None, None);
        let (mut count, mut tolerance) = (20, 15);
        let mut methods = Vec::with_capacity(4);
        let mut key_name = "F9".to_string();
        let mut key = Hotkey::parse(&key_name).expect("기본 단축키");
        while let Some(flag) = args.next() {
            if !matches!(
                flag.as_str(),
                "--id" | "--rect" | "--out" | "--count" | "--tolerance" | "--method" | "--key"
            ) {
                return Err(format!("모르는 인자: {flag}"));
            }
            let value = args
                .next()
                .ok_or_else(|| format!("{flag} 값이 필요합니다"))?;
            match flag.as_str() {
                "--id" => {
                    if value == "universal" {
                        return Err("--id universal은 받지 않습니다".into());
                    }
                    if value.is_empty()
                        || value == "."
                        || value == ".."
                        || value
                            .chars()
                            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
                        || value.ends_with(['.', ' '])
                    {
                        return Err("--id는 폴더 이름으로 쓸 수 있는 목록 id여야 합니다".into());
                    }
                    id = Some(value);
                }
                "--rect" => {
                    let parts: Vec<_> = value.split(',').collect();
                    let invalid = || "--rect 형식: x,y,w,h (0 이상의 좌표, 양수 크기)".to_string();
                    if parts.len() != 4 {
                        return Err(invalid());
                    }
                    let x: i32 = parts[0].parse().map_err(|_| invalid())?;
                    let y: i32 = parts[1].parse().map_err(|_| invalid())?;
                    let width: u32 = parts[2].parse().map_err(|_| invalid())?;
                    let height: u32 = parts[3].parse().map_err(|_| invalid())?;
                    if x < 0 || y < 0 || width == 0 || height == 0 {
                        return Err(invalid());
                    }
                    rect = Some(PhysicalRect {
                        x,
                        y,
                        width,
                        height,
                    });
                }
                "--out" => {
                    if value.is_empty() {
                        return Err("--out 폴더가 필요합니다".into());
                    }
                    out = Some(PathBuf::from(value));
                }
                "--count" => {
                    count = value
                        .parse()
                        .map_err(|_| "--count는 양의 정수여야 합니다")?;
                    if count == 0 {
                        return Err("--count는 양의 정수여야 합니다".into());
                    }
                }
                "--tolerance" => {
                    tolerance = value
                        .parse()
                        .map_err(|_| "--tolerance 범위는 0..255입니다")?;
                }
                "--method" => {
                    for name in value.split(',') {
                        let method = match name {
                            "print_window" => CaptureMethod::PrintWindow,
                            "bitblt" => CaptureMethod::BitBlt,
                            "dxgi_dup" => CaptureMethod::DxgiDuplication,
                            "wgc" => CaptureMethod::GraphicsCapture,
                            _ => return Err(format!("모르는 캡처 방식: {name}")),
                        };
                        if !methods.contains(&method) {
                            methods.push(method);
                        }
                    }
                }
                "--key" => {
                    key = Hotkey::parse(&value)
                        .map_err(|error| format!("--key {value:?}: {error}"))?;
                    key_name = value;
                }
                _ => unreachable!(),
            }
        }
        if methods.is_empty() {
            methods.extend([
                CaptureMethod::PrintWindow,
                CaptureMethod::BitBlt,
                CaptureMethod::DxgiDuplication,
                CaptureMethod::GraphicsCapture,
            ]);
        }
        Ok(Self {
            id: id.ok_or("--id가 필요합니다")?,
            rect: rect.ok_or("--rect가 필요합니다")?,
            out: out.ok_or("--out이 필요합니다")?,
            count,
            tolerance,
            methods,
            key_name,
            key,
        })
    }
}

#[derive(Clone, Copy)]
enum CaptureStep {
    Template,
    Sample { round: u32, open: bool },
    Done,
}

impl CaptureStep {
    fn round(self) -> Option<u32> {
        match self {
            Self::Sample { round, .. } => Some(round),
            _ => None,
        }
    }

    fn open(self) -> Option<bool> {
        match self {
            Self::Template => Some(true),
            Self::Sample { open, .. } => Some(open),
            Self::Done => None,
        }
    }

    fn beeps(self) -> u8 {
        match self.open() {
            Some(false) => 1,
            Some(true) => 2,
            None => 3,
        }
    }
}

fn measurement_steps(count: u32) -> impl Iterator<Item = CaptureStep> {
    std::iter::once(CaptureStep::Template)
        .chain(
            (1..=count)
                .flat_map(|round| [false, true].map(|open| CaptureStep::Sample { round, open })),
        )
        .chain(std::iter::once(CaptureStep::Done))
}

fn hotkey_modifiers(bits: u8) -> HOT_KEY_MODIFIERS {
    let mut modifiers = MOD_NOREPEAT;
    for (bit, modifier) in [
        (Modifiers::CTRL, MOD_CONTROL),
        (Modifiers::SHIFT, MOD_SHIFT),
        (Modifiers::ALT, MOD_ALT),
        (Modifiers::WIN, MOD_WIN),
    ] {
        if bits & bit != 0 {
            modifiers |= modifier;
        }
    }
    modifiers
}

fn play_beeps(count: u8) {
    for index in 0..count {
        if index != 0 {
            std::thread::sleep(Duration::from_millis(150));
        }
        // SAFETY: 포인터 없이 시스템 알림음을 요청한다.
        let _ = unsafe { MessageBeep(MB_OK) };
    }
}

struct CaptureTrigger<'a> {
    key_name: &'a str,
}

impl<'a> CaptureTrigger<'a> {
    const ID: i32 = 1;

    fn register(key_name: &'a str, key: &Hotkey) -> Result<Self, String> {
        let resolved = resolve(key).map_err(|error| format!("--key {key_name}: {error}"))?;
        // SAFETY: 창 없이 현재 메인 스레드에 등록하고 Drop에서 같은 등록을 해제한다.
        unsafe {
            RegisterHotKey(
                None,
                Self::ID,
                hotkey_modifiers(resolved.modifiers),
                u32::from(resolved.vk),
            )
        }
        .map_err(|error| {
            format!(
                "단축키 {key_name} 등록 실패: 다른 프로그램이 사용 중일 수 있습니다. --key로 다른 키를 고르세요: {error}"
            )
        })?;
        Ok(Self { key_name })
    }

    fn wait(&self) -> io::Result<()> {
        let mut message = MSG::default();
        loop {
            // SAFETY: 쓸 수 있는 MSG를 넘기고 현재 스레드의 메시지만 받는다.
            let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
            if result.0 == -1 {
                return Err(io::Error::last_os_error());
            }
            if result.0 == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "단축키 대기가 종료되었습니다",
                ));
            }
            if message.message == WM_HOTKEY && message.wParam.0 == Self::ID as usize {
                return Ok(());
            }
        }
    }

    fn ensure_foreground(&self, pid: u32) -> io::Result<()> {
        while foreground_pid() != Some(pid) {
            // SAFETY: 포인터 없이 시스템 오류음을 요청한다.
            let _ = unsafe { MessageBeep(MB_ICONHAND) };
            println!(
                "게임이 전경이 아니므로 캡처하지 않습니다. 게임으로 돌아가 {}를 다시 누르세요.",
                self.key_name
            );
            io::stdout().flush()?;
            self.wait()?;
        }
        Ok(())
    }

    fn wait_step(&self, step: CaptureStep, count: u32, pid: u32) -> io::Result<()> {
        if let Some(round) = step.round() {
            println!(
                "{round}/{count}: 창을 {} {}",
                if step.open() == Some(true) {
                    "열고"
                } else {
                    "닫고"
                },
                self.key_name
            );
        } else {
            println!("표본: 게임으로 돌아가 대상 창을 열고 {}", self.key_name);
        }
        io::stdout().flush()?;
        play_beeps(step.beeps());
        self.wait()?;
        self.ensure_foreground(pid)
    }
}

impl Drop for CaptureTrigger<'_> {
    fn drop(&mut self) {
        // SAFETY: 이 메인 스레드에서 성공한 등록만 해제한다.
        let _ = unsafe { UnregisterHotKey(None, Self::ID) };
    }
}

// 비교용 열거형은 판정 뒤 삭제할 이 예제에만 둔다.
enum Capturer {
    PrintWindow(PrintWindowCapturer),
    BitBlt(BitBltCapturer),
    Dxgi(DxgiDupCapturer),
    Wgc(WgcCapturer),
}

impl Capturer {
    fn new(method: CaptureMethod) -> Result<Self, CaptureError> {
        match method {
            CaptureMethod::PrintWindow => PrintWindowCapturer::new().map(Self::PrintWindow),
            CaptureMethod::BitBlt => BitBltCapturer::new().map(Self::BitBlt),
            CaptureMethod::DxgiDuplication => DxgiDupCapturer::new().map(Self::Dxgi),
            CaptureMethod::GraphicsCapture => WgcCapturer::new().map(Self::Wgc),
        }
    }

    fn method(&self) -> CaptureMethod {
        match self {
            Self::PrintWindow(c) => c.method(),
            Self::BitBlt(c) => c.method(),
            Self::Dxgi(c) => c.method(),
            Self::Wgc(c) => c.method(),
        }
    }

    fn capture(&mut self, hwnd: Hwnd, region: PhysicalRect) -> Result<Image, CaptureError> {
        match self {
            Self::PrintWindow(c) => c.capture(hwnd, region),
            Self::BitBlt(c) => c.capture(hwnd, region),
            Self::Dxgi(c) => c.capture(hwnd, region),
            Self::Wgc(c) => c.capture(hwnd, region),
        }
    }
}

fn method_name(method: CaptureMethod) -> &'static str {
    match method {
        CaptureMethod::PrintWindow => "print_window",
        CaptureMethod::BitBlt => "bit_blt",
        CaptureMethod::DxgiDuplication => "dxgi_duplication",
        CaptureMethod::GraphicsCapture => "graphics_capture",
    }
}

#[derive(Default)]
struct Stats {
    calls: u64,
    total_ms: f64,
    max_ms: f64,
    open_hits: u32,
    closed_false: u32,
    errors: u64,
    closed_ok: bool,
    current_streak: u32,
    streak: u32,
}

impl Stats {
    // 첫 호출은 이 함수에 넣지 않는다. 한 회차의 닫힘과 열림이 모두 맞아야 연속 성공이다.
    fn record(&mut self, ms: f64, open: bool, hit: Option<bool>) {
        self.calls += 1;
        self.total_ms += ms;
        self.max_ms = self.max_ms.max(ms);
        self.errors += u64::from(hit.is_none());
        if open {
            self.open_hits += u32::from(hit == Some(true));
            if self.closed_ok && hit == Some(true) {
                self.current_streak += 1;
                self.streak = self.streak.max(self.current_streak);
            } else {
                self.current_streak = 0;
            }
        } else {
            self.closed_false += u32::from(hit == Some(true));
            self.closed_ok = hit == Some(false);
            if !self.closed_ok {
                self.current_streak = 0;
            }
        }
    }

    fn average(&self) -> Option<f64> {
        (self.calls != 0).then(|| self.total_ms / self.calls as f64)
    }
}

struct MethodRun {
    method: CaptureMethod,
    first_ms: f64,
    active: Option<(Capturer, Image)>,
    folder: PathBuf,
    stats: Stats,
}

fn save_png(path: &Path, image: &mut Image) -> Result<(), Box<dyn std::error::Error>> {
    // PNG는 RGBA 순서다. 캡처의 알파는 비교하지 않으므로 표본은 불투명하게 저장한다.
    for pixel in image.bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    let result = image::save_buffer_with_format(
        path,
        &image.bgra,
        image.width,
        image.height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    );
    for pixel in image.bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    result?;
    Ok(())
}

fn prompt(text: &str) -> io::Result<()> {
    println!("{text}");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "입력이 끝났습니다",
        ));
    }
    Ok(())
}

fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    if let Err(error) = enable_per_monitor_v2() {
        eprintln!("enable_per_monitor_v2 failed: {error}");
    }
    if !is_per_monitor_v2() {
        return Err("Per-Monitor V2 DPI 인식이 필요합니다".into());
    }
    let game = find_game(&Paths::default().game_exe_names).ok_or("게임을 찾지 못했다")?;
    let client = client_rect(game.hwnd)?;
    let size = (client.width, client.height);
    let scale = dpi_scale(game.hwnd);
    let hdr = hdr_active(game.hwnd)?;
    println!("client={}x{} scale={scale} hdr={hdr}", size.0, size.1);
    if args.rect.x as u64 + args.rect.width as u64 > size.0 as u64
        || args.rect.y as u64 + args.rect.height as u64 > size.1 as u64
    {
        return Err("--rect가 게임 클라이언트 밖입니다".into());
    }
    let trigger = CaptureTrigger::register(&args.key_name, &args.key)?;
    println!(
        "Alt+Tab으로 게임에 돌아가 대상 창을 여세요. 상인은 이름이 아닌 공통 고정 영역을 고릅니다."
    );
    println!("화면 단위 캡처에 콘솔이 겹치지 않게 놓고, 같은 환경과 창 위치를 유지하세요.");
    let region = search_region(args.rect, size);
    let crop = PhysicalRect {
        x: args.rect.x - region.x,
        y: args.rect.y - region.y,
        ..args.rect
    };
    let mut steps = measurement_steps(args.count);
    trigger.wait_step(steps.next().expect("표본 단계"), args.count, game.pid)?;
    let mut runs = Vec::with_capacity(args.methods.len());
    for method in args.methods {
        let start = Instant::now();
        let capturer = Capturer::new(method);
        let setup_time = start.elapsed();
        if capturer.is_ok() {
            trigger.ensure_foreground(game.pid)?;
        }
        let start = Instant::now();
        let first = capturer.and_then(|mut capturer| {
            let image = capturer.capture(game.hwnd, region)?;
            Ok((capturer, image))
        });
        let first_ms = (setup_time + start.elapsed()).as_secs_f64() * 1000.0;
        let folder = args.out.join(method_name(method)).join(&args.id);
        let mut stats = Stats::default();
        let active = match first {
            Ok((capturer, image)) => {
                let mut template = image.crop(crop)?;
                std::fs::create_dir_all(folder.join("samples"))?;
                save_png(&folder.join("template.png"), &mut template)?;
                let context = CaptureContext {
                    method: capturer.method(),
                    hdr,
                    client_size: size,
                    scale,
                };
                serde_json::to_writer_pretty(
                    std::fs::File::create(folder.join("context.json"))?,
                    &context,
                )?;
                Some((capturer, template))
            }
            Err(error) => {
                stats.errors += 1;
                println!("method={} phase=first error={error}", method_name(method));
                None
            }
        };
        runs.push(MethodRun {
            method,
            first_ms,
            active,
            folder,
            stats,
        });
    }
    for step in steps {
        let CaptureStep::Sample { round, open } = step else {
            play_beeps(step.beeps());
            continue;
        };
        trigger.wait_step(step, args.count, game.pid)?;
        for run in &mut runs {
            let Some((capturer, template)) = &mut run.active else {
                continue;
            };
            trigger.ensure_foreground(game.pid)?;
            let start = Instant::now();
            let result = capturer.capture(game.hwnd, region).map(|image| {
                let hit = find(template, &image, args.tolerance).is_some();
                (image, hit)
            });
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            run.stats
                .record(ms, open, result.as_ref().ok().map(|(_, hit)| *hit));
            match result {
                Ok((mut image, _)) => save_png(
                    &run.folder.join("samples").join(format!(
                        "{round}-{}.png",
                        if open { "open" } else { "closed" }
                    )),
                    &mut image,
                )?,
                Err(error) => println!(
                    "method={} round={round} state={} error={error}",
                    method_name(run.method),
                    if open { "open" } else { "closed" }
                ),
            }
        }
    }
    for run in &runs {
        let avg = run
            .stats
            .average()
            .map(|v| format!("{v:.3}"))
            .unwrap_or_else(|| "미확인".into());
        let max = if run.stats.calls == 0 {
            "미확인".into()
        } else {
            format!("{:.3}", run.stats.max_ms)
        };
        println!(
            "method={} first_ms={:.3} avg_ms={avg} max_ms={max} open_hits={}/{} closed_false={}/{} streak={} errors={}",
            method_name(run.method),
            run.first_ms,
            run.stats.open_hits,
            args.count,
            run.stats.closed_false,
            args.count,
            run.stats.streak,
            run.stats.errors
        );
    }
    println!(
        "avg_ms/max_ms는 첫 호출을 제외한 캡처와 find 시간입니다. PNG 저장과 사용자 대기는 제외합니다."
    );
    println!(
        "세션을 유지한 지금 작업 관리자에서 세션형 방식의 대기 중 GPU 사용을 따로 기록하세요."
    );
    println!(
        "오버레이 섞임은 exile-gpui를 켠 채 저장한 표본 PNG로 확인하세요. 다른 상인에서도 공통 영역을 확인하세요."
    );
    prompt("GPU 기록을 마쳤으면 Enter로 종료합니다")?;
    Ok(())
}

fn main() {
    let result = Args::parse(std::env::args().skip(1))
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })
        .and_then(run);
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(extra: &[&str]) -> Result<Args, String> {
        Args::parse(extra.iter().map(|s| s.to_string()))
    }

    #[test]
    fn accepts_user_list_and_defaults() {
        let a = args(&["--id", "항해", "--rect", "3,4,10,12", "--out", "build/p03"]).unwrap();
        assert_eq!(a.id, "항해");
        assert_eq!(
            (a.rect.x, a.rect.y, a.rect.width, a.rect.height),
            (3, 4, 10, 12)
        );
        assert_eq!((a.count, a.tolerance), (20, 15));
        assert_eq!(a.key_name, "F9");
        assert_eq!(a.key, Hotkey::parse("F9").unwrap());
        assert_eq!(
            a.methods,
            [
                CaptureMethod::PrintWindow,
                CaptureMethod::BitBlt,
                CaptureMethod::DxgiDuplication,
                CaptureMethod::GraphicsCapture,
            ]
        );
    }

    #[test]
    fn accepts_trigger_key_and_reports_invalid_key() {
        let parsed = args(&[
            "--id",
            "vendor",
            "--rect",
            "0,0,10,10",
            "--out",
            "build/p03",
            "--key",
            "Ctrl+F10",
        ]);
        assert!(parsed.is_ok(), "{}", parsed.err().unwrap_or_default());
        let parsed = parsed.unwrap();
        assert_eq!(parsed.key_name, "Ctrl+F10");
        assert_eq!(parsed.key, Hotkey::parse("Ctrl+F10").unwrap());
        for key in ["Foo", "Ctrl+", ""] {
            let error = args(&[
                "--id",
                "vendor",
                "--rect",
                "0,0,10,10",
                "--out",
                "build/p03",
                "--key",
                key,
            ])
            .err()
            .unwrap();
            assert!(error.contains("--key") && error.contains(key));
        }
    }

    #[test]
    fn steps_start_open_then_alternate_and_end_with_three_beeps() {
        let steps: Vec<_> = measurement_steps(2)
            .map(|step| (step.round(), step.open(), step.beeps()))
            .collect();
        assert_eq!(
            steps,
            [
                (None, Some(true), 2),
                (Some(1), Some(false), 1),
                (Some(1), Some(true), 2),
                (Some(2), Some(false), 1),
                (Some(2), Some(true), 2),
                (None, None, 3),
            ]
        );
    }

    #[test]
    fn accepts_method_selection_and_rejects_unknown_methods() {
        let single = args(&[
            "--id",
            "vendor",
            "--rect",
            "0,0,10,10",
            "--out",
            "build/p03",
            "--method",
            "dxgi_dup",
        ])
        .unwrap();
        assert_eq!(single.methods, [CaptureMethod::DxgiDuplication]);
        let multiple = args(&[
            "--id",
            "vendor",
            "--rect",
            "0,0,10,10",
            "--out",
            "build/p03",
            "--method",
            "print_window,bitblt",
            "--method",
            "wgc,bitblt",
        ])
        .unwrap();
        assert_eq!(
            multiple.methods,
            [
                CaptureMethod::PrintWindow,
                CaptureMethod::BitBlt,
                CaptureMethod::GraphicsCapture
            ]
        );
        assert!(
            args(&[
                "--id",
                "vendor",
                "--rect",
                "0,0,10,10",
                "--out",
                "build/p03",
                "--method",
                "unknown"
            ])
            .is_err()
        );
        assert!(
            args(&[
                "--id",
                "vendor",
                "--rect",
                "0,0,10,10",
                "--out",
                "build/p03",
                "--method",
                ""
            ])
            .is_err()
        );
    }

    #[test]
    fn rejects_invalid_arguments() {
        for (id, rect) in [
            ("universal", "0,0,10,10"),
            ("vendor", "0,0,10"),
            ("../vendor", "0,0,10,10"),
            ("vendor", "-1,0,10,10"),
            ("vendor", "0,0,0,10"),
        ] {
            assert!(args(&["--id", id, "--rect", rect, "--out", "build/p03"]).is_err());
        }
        assert!(
            args(&[
                "--id",
                "vendor",
                "--rect",
                "0,0,10,10",
                "--out",
                "build/p03",
                "--unknown",
                "1"
            ])
            .is_err()
        );
        assert!(
            args(&[
                "--id",
                "vendor",
                "--rect",
                "0,0,10,10",
                "--out",
                "build/p03",
                "--count",
                "0"
            ])
            .is_err()
        );
        assert!(
            args(&[
                "--id",
                "vendor",
                "--rect",
                "0,0,10,10",
                "--out",
                "build/p03",
                "--tolerance",
                "256"
            ])
            .is_err()
        );
        assert!(args(&["--id"]).is_err());
    }

    #[test]
    fn statistics_exclude_first_and_require_both_states_for_streak() {
        let mut stats = Stats::default();
        stats.record(4.0, false, Some(false));
        stats.record(6.0, true, Some(true));
        stats.record(8.0, false, Some(true));
        stats.record(10.0, true, Some(true));
        stats.record(12.0, false, None);
        stats.record(14.0, true, Some(true));
        stats.record(16.0, false, Some(false));
        stats.record(18.0, true, Some(true));
        assert_eq!(stats.average(), Some(11.0));
        assert_eq!(stats.max_ms, 18.0);
        assert_eq!(
            (
                stats.open_hits,
                stats.closed_false,
                stats.streak,
                stats.errors
            ),
            (4, 1, 1, 1)
        );
    }
}
