use exile_app::ui::theme::{self, Radius, Theme};
use exile_app::ui::widgets::Pressable as _;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use exile_app::overlay::{open_overlay, request_place};
use exile_core::geometry::{PhysicalRect, clamp_into};
use exile_core::settings::Paths;
use exile_platform::Hwnd;
use exile_platform::diag::{click_at, ex_style, foreground_window, root_window_at, window_rect};
use exile_platform::dpi::{enable_per_monitor_v2, is_per_monitor_v2};
use exile_platform::game::{client_rect, dpi_scale, find_game};
use exile_platform::window::{self, WindowMode};
use gpui::{AsyncApp, Context, IntoElement, ParentElement, Render, Styled, Window, div, rgb, rgba};
use gpui_platform::application;

const WS_EX_LAYERED: u32 = 0x0008_0000;
const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

const SENTENCE: &str = "라이온아이 초소에서 시작한다";
const CLICKS: usize = 20;

static FAILED: AtomicBool = AtomicBool::new(false);

enum Content {
    Sentence,
    Button,
    Schematic,
}

struct Panel {
    content: Content,
    clicks: u32,
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let base = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family("Malgun Gothic")
            .text_color(rgb(0xffffff))
            .bg(rgba(0x000000b0));
        match self.content {
            Content::Sentence => base.text_xl().child(SENTENCE),
            Content::Button => base.child(
                div()
                    .px_4()
                    .py_2()
                    .bg(rgb(0x2255aa))
                    .rounded(theme.radius(Radius::Control, scale))
                    .child(format!("버튼 {}", self.clicks))
                    .pressable(
                        "button",
                        true,
                        cx.listener(|this, _event, _window, cx| {
                            this.clicks += 1;
                            cx.notify();
                        }),
                    ),
            ),
            Content::Schematic => base
                .border(theme::border_width(scale))
                .border_color(rgb(0x00ff00))
                .child("도식 크기 창"),
        }
    }
}

struct Args {
    exe_names: Vec<String>,
    duration: Duration,
}

fn parse_args() -> Result<Args, String> {
    let mut exe = None;
    let mut seconds = 600u64;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--exe" => exe = Some(args.next().ok_or("--exe needs a value")?),
            "--duration-secs" => {
                seconds = args
                    .next()
                    .ok_or("--duration-secs needs a value")?
                    .parse()
                    .map_err(|error| format!("--duration-secs: {error}"))?;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Args {
        exe_names: exe.map_or_else(|| Paths::default().game_exe_names, |name| vec![name]),
        duration: Duration::from_secs(seconds),
    })
}

fn report(check: u8, result: Result<(), String>) {
    match result {
        Ok(()) => println!("PASS check {check}"),
        Err(reason) => {
            FAILED.store(true, Ordering::Relaxed);
            println!("FAIL check {check}: {reason}");
        }
    }
}

fn rect_text(rect: PhysicalRect) -> String {
    format!("{},{} {}x{}", rect.x, rect.y, rect.width, rect.height)
}

fn check_passive(passive: Hwnd, target: Hwnd) -> Result<(), String> {
    let wanted = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
    let style = ex_style(passive);
    if style & wanted != wanted {
        return Err(format!(
            "ex_style {style:#010x} lacks {:#010x}",
            wanted & !style
        ));
    }
    let center = window_rect(passive).center();
    match root_window_at(center) {
        Some(hit) if hit == target => Ok(()),
        hit => Err(format!(
            "root window at ({},{}) is {hit:?}, not target {target:?}",
            center.x, center.y
        )),
    }
}

async fn check_clicks(cx: &mut AsyncApp, interactive: Hwnd, target: Hwnd) -> Result<(), String> {
    if foreground_window() != Some(target) {
        return Err(format!(
            "target is not foreground before the clicks (foreground {:?})",
            foreground_window()
        ));
    }
    let center = window_rect(interactive).center();
    if root_window_at(center) != Some(interactive) {
        return Err(format!(
            "interactive window is not under its center ({},{})",
            center.x, center.y
        ));
    }
    for _ in 0..CLICKS {
        click_at(center);
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
    cx.background_executor()
        .timer(Duration::from_millis(300))
        .await;
    match foreground_window() {
        Some(front) if front == target => Ok(()),
        front => Err(format!(
            "foreground is {front:?} after {CLICKS} clicks, not target {target:?}"
        )),
    }
}

async fn check_place(cx: &mut AsyncApp, hwnd: Hwnd, wanted: PhysicalRect) -> Result<(), String> {
    cx.update(|cx| request_place(cx, hwnd, wanted));
    cx.background_executor()
        .timer(Duration::from_millis(300))
        .await;
    let actual = window_rect(hwnd);
    if actual == wanted {
        Ok(())
    } else {
        Err(format!(
            "window rect {} != requested {}",
            rect_text(actual),
            rect_text(wanted)
        ))
    }
}

async fn check_hide_show(cx: &mut AsyncApp, windows: &[(Hwnd, PhysicalRect)], duration: Duration) {
    let started = Instant::now();
    let mut hidden = false;
    while started.elapsed() < duration {
        if hidden {
            if let Err(error) = show_all(windows) {
                report(6, Err(error));
                return;
            }
        } else {
            for &(hwnd, _) in windows {
                window::hide(hwnd);
            }
        }
        hidden = !hidden;
        cx.background_executor().timer(Duration::from_secs(1)).await;
    }
    report(6, if hidden { show_all(windows) } else { Ok(()) });
}

fn show_all(windows: &[(Hwnd, PhysicalRect)]) -> Result<(), String> {
    for &(hwnd, rect) in windows {
        window::place(hwnd, rect);
        window::flush_deferred();
        window::try_show(hwnd)
            .map_err(|error| format!("SetWindowPos(topmost, {hwnd:?}) failed: {error}"))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    env_logger::init();
    let args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let enabled = enable_per_monitor_v2();
    if let Err(error) = &enabled {
        eprintln!("enable_per_monitor_v2 failed: {error}");
    }
    if is_per_monitor_v2() {
        println!("PASS dpi per-monitor-v2");
    } else {
        FAILED.store(true, Ordering::Relaxed);
        println!("FAIL dpi not per-monitor-v2 (set: {enabled:?})");
    }
    let Some(game) = find_game(&args.exe_names) else {
        println!("FAIL target not found");
        return ExitCode::FAILURE;
    };
    let target = game.hwnd;
    let client = match client_rect(target) {
        Ok(client) => client,
        Err(error) => {
            println!("FAIL target client rect: {error}");
            return ExitCode::FAILURE;
        }
    };
    let scale = dpi_scale(target);
    println!(
        "target {target:?} pid {} client {} scale {scale}",
        game.pid,
        rect_text(client)
    );

    let at = |dx: i32, dy: i32, width: u32, height: u32| {
        clamp_into(
            PhysicalRect {
                x: client.x + dx,
                y: client.y + dy,
                width,
                height,
            },
            client,
        )
    };
    let passive_rect = at(0, 0, 640, 240);
    let interactive_rect = at(0, 260, 480, 120);
    let schematic_rect = at(0, 0, client.width.min(1024), client.height.min(768));
    let moved_rect = at(40, 40, 640, 240);
    let duration = args.duration;

    application().run(move |cx| {
        cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default()));
        let opened = (|| -> anyhow::Result<[Hwnd; 3]> {
            let passive = open_overlay(
                cx,
                WindowMode::Passive,
                passive_rect,
                scale,
                true,
                |_, _| Panel {
                    content: Content::Sentence,
                    clicks: 0,
                },
            )?;
            let interactive = open_overlay(
                cx,
                WindowMode::Interactive,
                interactive_rect,
                scale,
                true,
                |_, _| Panel {
                    content: Content::Button,
                    clicks: 0,
                },
            )?;
            let schematic = open_overlay(
                cx,
                WindowMode::Passive,
                schematic_rect,
                scale,
                true,
                |_, _| Panel {
                    content: Content::Schematic,
                    clicks: 0,
                },
            )?;
            Ok([passive.hwnd(), interactive.hwnd(), schematic.hwnd()])
        })();
        let [passive, interactive, schematic] = match opened {
            Ok(hwnds) => hwnds,
            Err(error) => {
                println!("FAIL opening overlay windows: {error:#}");
                FAILED.store(true, Ordering::Relaxed);
                cx.quit();
                return;
            }
        };

        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            for (name, hwnd) in [
                ("passive", passive),
                ("interactive", interactive),
                ("schematic", schematic),
                ("target", target),
            ] {
                println!(
                    "{name} {hwnd:?} rect {} ex {:#010x}",
                    rect_text(window_rect(hwnd)),
                    ex_style(hwnd)
                );
            }
            report(3, check_passive(passive, target));
            report(4, check_clicks(cx, interactive, target).await);
            report(7, check_place(cx, passive, moved_rect).await);
            let windows = [
                (passive, moved_rect),
                (interactive, interactive_rect),
                (schematic, schematic_rect),
            ];
            check_hide_show(cx, &windows, duration).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    if FAILED.load(Ordering::Relaxed) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
