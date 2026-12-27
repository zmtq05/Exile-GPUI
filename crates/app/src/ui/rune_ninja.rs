use super::{icon_set::IconSet, theme, widgets};
use crate::{
    copy,
    overlay::{
        OverlayWindow, WindowTheme, adopt_overlay, check_initial_overlay_placement,
        open_hidden_overlay, place_overlay_and_measure,
    },
    rune_ninja::scan::DebugScan,
};
use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    rune_ninja::*,
    settings::{OverlayKind, RuneNinjaSettings},
    stash_ninja::Unit,
};
use exile_platform::{
    game,
    window::{self, WindowMode},
};
use gpui::{AsyncApp, Context, RenderImage, ScrollHandle, Window, div, img, prelude::*, px};
use std::sync::Arc;

fn open<V: Render + 'static>(
    cx: &mut AsyncApp,
    rect: PhysicalRect,
    scale: f32,
    pid: u32,
    mode: WindowMode,
    view: V,
) -> anyhow::Result<OverlayWindow<V>> {
    let window = cx.update(|cx| {
        open_hidden_overlay(
            cx,
            WindowTheme::Overlay(OverlayKind::PriceCheck),
            rect,
            scale,
            |_, _| view,
        )
    })?;
    let hwnd = window.hwnd();
    let show = || -> anyhow::Result<()> {
        adopt_overlay(hwnd, mode, None)?;
        let measured = place_overlay_and_measure(hwnd, rect);
        anyhow::ensure!(
            check_initial_overlay_placement(rect, measured, game::foreground_pid() == Some(pid))?,
            "게임 포커스 변경"
        );
        window::try_show(hwnd)?;
        Ok(())
    };
    if let Err(e) = show() {
        window.close(cx);
        return Err(e);
    }
    Ok(window)
}

/// 배지 글자의 좌우 여백. 논리 픽셀이라 화면 배율만큼 커진다.
const BADGE_PADDING: f32 = 8.;

/// 그림이 없는 옛 데이터 팩에서 엑잘티드 오브 그림 대신 적는다.
const UNIT_LABEL: &str = "엑잘";

/// 배지 안 글자와 단위 사이. 글자 크기에 곱한다.
const BADGE_GAP: f32 = 0.2;

fn badge_note(row: &PricedRow) -> Option<&'static str> {
    row.total_price?;
    // 이전 시세는 수량을 못 읽어도 Unknown으로 분류된다.
    match row.parsed.stack {
        ParsedStack::Missing => Some("개당"),
        ParsedStack::Count(_) => (row.highlight == RowHighlight::High).then_some("최고"),
    }
}

fn badge_width(rows: &[PricedRow], font_size: u32, scale: f32) -> u32 {
    // 숫자와 기호는 글자 크기의 0.7배, 한글은 1배 폭으로 잡는다.
    let tenths = |text: &str| -> u32 {
        text.chars()
            .map(|c| if c.is_ascii() { 7 } else { 10 })
            .sum()
    };
    // 단위는 그림이면 1배, 글자면 2배 폭이다. 팩이 바뀌어도 맞게 늘 글자 폭을 잡는다.
    let gap = (BADGE_GAP * 10.) as u32;
    let unit = tenths(UNIT_LABEL) + gap;
    let widest = rows
        .iter()
        .map(|r| {
            let note = badge_note(r).map_or(0, |label| tenths(label) + gap);
            note + tenths(&r.display_price) + r.total_price.map_or(0, |_| unit)
        })
        .max();
    (widest.unwrap_or(0).max(35) * font_size / 10
        + (2. * (BADGE_PADDING + 1.) * scale).ceil() as u32
        + 2)
    .max(64)
}
struct Badges {
    rect: PhysicalRect,
    rows: Vec<PricedRow>,
    settings: RuneNinjaSettings,
    height: u32,
    scale: f32,
}
/// 각 배지의 윗변과 높이. 첫 배지의 윗변이 0이다.
fn badge_spans(h: u32, rows: &[PricedRow]) -> Vec<(u32, u32)> {
    let mut top = 0.;
    rows.iter()
        .map(|row| {
            let (height, pitch) = RuneshapeGeometry::card(h, row.parsed.high_tier);
            // 간격을 반올림해 더하면 아래로 갈수록 게임 줄과 어긋난다.
            let (from, to) = (f64::round(top), f64::round(top + height));
            top += pitch;
            (from as u32, (to - from) as u32)
        })
        .collect()
}
impl Render for Badges {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx
            .global::<theme::Theme>()
            .for_overlay(OverlayKind::PriceCheck);
        let background = theme.background();
        let icons = cx.try_global::<IconSet>();
        let s = &self.settings;
        let size = px(s.font_size as f32 / self.scale);
        let unit = || match icons.and_then(|icons| icons.currency(Unit::Exalted, size)) {
            Some(icon) => icon.into_any_element(),
            None => div().child(UNIT_LABEL).into_any_element(),
        };
        let spans = badge_spans(self.height, &self.rows);
        let rows = self.rows.iter().zip(spans).enumerate();
        div()
            .relative()
            .size_full()
            .children(rows.map(|(index, (row, (top, height)))| {
                let color = match row.highlight {
                    RowHighlight::High => parse_hex_rgb(&s.color_high),
                    RowHighlight::StackIssue => parse_hex_rgb(&s.color_stack),
                    RowHighlight::Unknown => parse_hex_rgb(&s.color_unknown),
                    RowHighlight::Normal => None,
                }
                .map(theme::color)
                .unwrap_or(theme.colors.text);
                div()
                    .absolute()
                    .top(px(top as f32 / self.scale))
                    .w_full()
                    .h(px(height as f32 / self.scale))
                    .flex()
                    .items_center()
                    .justify_end()
                    .px(px(BADGE_PADDING))
                    .whitespace_nowrap()
                    .bg(background)
                    .border(theme::border_width(self.scale))
                    .border_color(color)
                    .text_color(color)
                    .text_size(size)
                    .gap(size * BADGE_GAP)
                    .children(badge_note(row).map(|label| {
                        div()
                            .mr_auto()
                            .text_color(theme.colors.text)
                            .debug_selector(move || format!("rune-note-{index}:{label}"))
                            .child(label)
                    }))
                    .child(row.display_price.clone())
                    .children(row.total_price.map(|_| unit()))
            }))
    }
}
pub(crate) struct RuneNinjaOverlayWindow(OverlayWindow<Badges>);
impl RuneNinjaOverlayWindow {
    pub fn open(
        cx: &mut AsyncApp,
        client: PhysicalRect,
        scale: f32,
        pid: u32,
        s: &RuneNinjaSettings,
        origin: PhysicalPoint,
        rows: Vec<PricedRow>,
    ) -> anyhow::Result<Self> {
        let rect = PhysicalRect {
            x: origin.x,
            y: origin.y,
            width: badge_width(&rows, s.font_size, scale),
            height: badge_spans(client.height, &rows)
                .last()
                .map_or(0, |(top, height)| top + height),
        };
        open(
            cx,
            rect,
            scale,
            pid,
            WindowMode::Passive,
            Badges {
                rect,
                rows,
                settings: s.clone(),
                height: client.height,
                scale,
            },
        )
        .map(Self)
    }
    pub fn update_rows(&self, cx: &mut AsyncApp, rows: Vec<PricedRow>) {
        let _ = self.0.handle().update(cx, |view, _, cx| {
            let width = badge_width(&rows, view.settings.font_size, view.scale);
            if width > view.rect.width {
                view.rect.width = width;
                crate::overlay::request_place(cx, self.0.hwnd(), view.rect);
            }
            view.rows = rows;
            cx.notify();
        });
    }
    pub fn close(self, cx: &mut AsyncApp) {
        self.0.close(cx)
    }
}
struct DebugView {
    images: Vec<Arc<RenderImage>>,
    rows: Vec<PricedRow>,
    elapsed: u64,
    close: Arc<dyn Fn() + Send + Sync>,
    scroll: ScrollHandle,
}
impl Render for DebugView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx
            .global::<theme::Theme>()
            .for_overlay(OverlayKind::PriceCheck);
        let close = self.close.clone();
        let header = widgets::OverlayTitleBar::new(
            format!("{} OCR 문제 해결", copy::feature::RUNE_PRICES),
            widgets::CloseAction::new("rune-ocr-close", move |_, _, _| close()),
        )
        .subtitle(format!("{} ms", self.elapsed));
        let padding = theme.px(12., scale);
        let rows = div()
            .id("rune-ocr")
            .flex()
            .flex_col()
            .flex_1()
            .pl(padding)
            .pr(padding.max(theme::px(widgets::TRACK_WIDTH, scale)))
            .py(theme.px(8., scale))
            .when(self.rows.is_empty(), |d| {
                d.child(widgets::empty_state(
                    "인식된 보상 줄이 없습니다",
                    theme,
                    scale,
                ))
            })
            .children(self.images.iter().enumerate().map(|(i, image)| {
                let mut line = div()
                    .py(theme.px(8., scale))
                    // 첫 줄 위에는 머리줄의 구분선이 이미 있다.
                    .when(i > 0, |line| {
                        line.border_t(theme::border_width(scale))
                            .border_color(theme.colors.line)
                    })
                    .child(
                        img(image.clone())
                            .w_full()
                            .h(px(if self.rows.is_empty() { 350. } else { 56. }))
                            .object_fit(gpui::ObjectFit::Contain),
                    );
                if let Some(r) = self.rows.get(i) {
                    let count = match r.parsed.stack {
                        ParsedStack::Count(n) => n.to_string(),
                        ParsedStack::Missing => "?".into(),
                    };
                    line = line
                        .child(format!("원문  {}", r.parsed.raw))
                        .child(format!("교정  {}", r.parsed.corrected))
                        .child(format!(
                            "{count} × {}    {}{}",
                            r.parsed.item_name,
                            r.display_price,
                            r.total_price
                                .map_or(String::new(), |_| format!(" {UNIT_LABEL}")),
                        ));
                }
                line
            }));
        widgets::overlay_panel(
            header,
            widgets::OverlayBody::Scroll(widgets::OverlayScroll::new(
                rows,
                &self.scroll,
                "rune-ocr",
                widgets::OverlayScrollbar::Overlay,
            )),
            None,
            theme,
            scale,
        )
        .size_full()
    }
}
pub(crate) struct RuneNinjaDebugWindow(OverlayWindow<DebugView>);
impl RuneNinjaDebugWindow {
    pub fn refresh_prices(&self, cx: &mut AsyncApp, index: &PriceIndex) {
        let _ = self.0.handle().update(cx, |view, _, cx| {
            let rows = std::mem::take(&mut view.rows);
            view.rows = evaluate_rewards(rows.into_iter().map(|row| row.parsed), index);
            cx.notify();
        });
    }

    pub fn open(
        cx: &mut AsyncApp,
        client: PhysicalRect,
        scale: f32,
        pid: u32,
        scan: DebugScan,
        rows: Vec<PricedRow>,
        close: impl Fn() + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        let width = client.width.min((670. * scale) as u32);
        let height = client.height.min((680. * scale) as u32);
        let rect = PhysicalRect {
            x: client.x + ((client.width - width) / 2) as i32,
            y: client.y + ((client.height - height) / 2) as i32,
            width,
            height,
        };
        // GPUI RenderImage consumes BGRA bytes directly.
        let images = scan
            .images
            .into_iter()
            .filter_map(|im| image::RgbaImage::from_raw(im.width, im.height, im.bgra))
            .map(|im| Arc::new(RenderImage::new([image::Frame::new(im)])))
            .collect();
        open(
            cx,
            rect,
            scale,
            pid,
            WindowMode::Interactive,
            DebugView {
                images,
                rows,
                elapsed: scan.elapsed_ms,
                close: Arc::new(close),
                scroll: ScrollHandle::new(),
            },
        )
        .map(Self)
    }
    pub fn close(self, cx: &mut AsyncApp) {
        let _ = self.0.handle().update(cx, |view, window, cx| {
            for image in view.images.drain(..) {
                cx.drop_image(image, Some(window));
            }
        });
        self.0.close(cx)
    }
}
#[cfg(test)]
pub(crate) fn test_windows(
    cx: &mut gpui::TestAppContext,
) -> (RuneNinjaOverlayWindow, RuneNinjaDebugWindow) {
    cx.update(|cx| cx.set_global(super::fonts::resolve_theme(&Default::default(), &[])));
    let badges = Badges {
        rows: vec![],
        settings: Default::default(),
        height: 900,
        scale: 1.,
        rect: PhysicalRect {
            x: 10,
            y: 20,
            width: 64,
            height: 30,
        },
    };
    let debug = DebugView {
        images: vec![],
        rows: vec![],
        elapsed: 0,
        close: Arc::new(|| {}),
        scroll: ScrollHandle::new(),
    };
    (
        RuneNinjaOverlayWindow(OverlayWindow::test_window(
            cx,
            WindowTheme::Overlay(OverlayKind::PriceCheck),
            badges,
        )),
        RuneNinjaDebugWindow(OverlayWindow::test_window(
            cx,
            WindowTheme::Overlay(OverlayKind::PriceCheck),
            debug,
        )),
    )
}
#[test]
fn rune_price_transition_debug_preserves_ocr_and_row_order() {
    let mut app = gpui::TestAppContext::single();
    let mut cx = app.to_async();
    let (window, debug) = test_windows(&mut app);
    let rewards = [
        parse_reward_line(
            "ix Iron Rune",
            false,
            &[AutocorrectRule::parse("ix =>1x ").unwrap()],
        ),
        parse_reward_line("3x Gold Rune", true, &[]),
    ];
    debug
        .0
        .handle()
        .update(&mut cx, |view, _, _| {
            view.rows = rewards
                .iter()
                .cloned()
                .map(|parsed| PricedRow {
                    parsed,
                    unit_price: Some(5.),
                    total_price: Some(5.),
                    display_price: "5.0".into(),
                    highlight: RowHighlight::High,
                })
                .collect();
        })
        .unwrap();
    debug.refresh_prices(&mut cx, &PriceIndex::default());
    debug
        .0
        .handle()
        .update(&mut cx, |view, _, _| {
            assert_eq!(view.rows.len(), rewards.len());
            for (row, reward) in view.rows.iter().zip(&rewards) {
                assert_eq!(&row.parsed, reward);
                assert_eq!(row.display_price, "???");
                assert_eq!(row.highlight, RowHighlight::Unknown);
            }
        })
        .unwrap();
    window.close(&mut cx);
    debug.close(&mut cx);
}

/// 게임 화면에서 잰 값: 화면 높이 2160에서 줄의 높이는 79, 간격은 95다. 두 줄짜리는 146과 162다.
#[test]
fn badges_cover_the_game_rows_from_first_to_last() {
    let row = |high_tier| PricedRow {
        parsed: parse_reward_line("1x 철 룬", high_tier, &[]),
        unit_price: None,
        total_price: None,
        display_price: "1.0".into(),
        highlight: RowHighlight::Normal,
    };
    let rows = vec![row(false); 11];
    let expected: Vec<_> = (0..11).map(|i| (95 * i, 79)).collect();
    assert_eq!(badge_spans(2160, &rows), expected);
    // 줄 간격이 정수가 아닌 해상도에서도 아래로 갈수록 밀리지 않는다.
    for h in [1080, 1440, 1600] {
        for (i, (top, height)) in badge_spans(h, &rows).into_iter().enumerate() {
            let scaled = |n: usize| (n * h as usize) as f64 / 2160.;
            assert!((f64::from(top) - scaled(95 * i)).abs() <= 0.5, "{h}: {i}");
            assert!(
                (f64::from(top + height) - scaled(95 * i + 79)).abs() <= 0.5,
                "{h}: {i}"
            );
        }
    }
    assert_eq!(
        badge_spans(2160, &[row(true), row(false)]),
        [(0, 146), (162, 79)]
    );
}
#[test]
fn rune_ninja_wider_prices() {
    let mut app = gpui::TestAppContext::single();
    let mut cx = app.to_async();
    let (window, debug) = test_windows(&mut app);
    let row = PricedRow {
        parsed: parse_reward_line("Rune", false, &[]),
        unit_price: None,
        total_price: None,
        display_price: "123456789.55 ex".into(),
        highlight: RowHighlight::Normal,
    };
    window.update_rows(&mut cx, vec![row.clone()]);
    let rect = window
        .0
        .handle()
        .update(&mut cx, |view, _, _| view.rect)
        .unwrap();
    assert!(rect.width > 64);
    assert_eq!((rect.x, rect.y, rect.height), (10, 20, 30));
    let unpriced = [PricedRow {
        display_price: exile_core::rune_ninja::NO_PRICE.into(),
        ..row
    }];
    for (scale, font_size) in [(1., 20), (2., 20), (1.5, 10)] {
        let text =
            badge_width(&unpriced, font_size, scale) as f32 - 2. * (BADGE_PADDING + 1.) * scale;
        assert!(text >= 4.4 * font_size as f32, "{scale}배에서 줄바꿈된다");
    }
    window.close(&mut cx);
    debug.close(&mut cx);
}

#[cfg(all(test, debug_assertions))]
#[gpui::test]
fn rune_badges_distinguish_highest_totals_from_unit_prices(app: &mut gpui::TestAppContext) {
    use gpui::size;

    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let prices = [
        ("1x 철 룬", "5.0", Some(5.), RowHighlight::Normal),
        ("1x 금 룬", "9.0", Some(9.), RowHighlight::High),
        ("1x 불 룬", "9.0", Some(9.), RowHighlight::High),
        ("x 얼음 룬", "5.0", Some(5.), RowHighlight::StackIssue),
        ("x 번개 룬", "이전 9.0", Some(9.), RowHighlight::Unknown),
        ("x 미가공 정신력 젬", NO_PRICE, None, RowHighlight::Unknown),
    ];
    let rows = prices.map(|(raw, price, total, highlight)| PricedRow {
        parsed: parse_reward_line(raw, false, &[]),
        unit_price: total,
        total_price: total,
        display_price: price.into(),
        highlight,
    });
    let (dimensions, badges) = gallery(rows.to_vec(), 1080);
    let (_, cx) = app.add_window_view(|_, _| badges);
    cx.simulate_resize(size(px(dimensions.0 as f32), px(dimensions.1 as f32)));
    cx.run_until_parked();
    for label in [
        "rune-note-1:최고",
        "rune-note-2:최고",
        "rune-note-3:개당",
        "rune-note-4:개당",
    ] {
        assert!(cx.debug_bounds(label).is_some(), "{label}");
    }
    for label in ["rune-note-0:최고", "rune-note-0:개당", "rune-note-5:개당"] {
        assert!(cx.debug_bounds(label).is_none(), "{label}");
    }
    for (scale, font_size) in [(1., 20), (1.5, 10), (2., 48)] {
        let width =
            |index: usize| badge_width(std::slice::from_ref(&rows[index]), font_size, scale);
        for index in [1, 3] {
            assert!(width(index) >= width(0) + font_size, "표시 공간 부족");
        }
        assert!(width(4) > width(3), "이전 시세 표시 공간 부족");
    }
}

#[cfg(test)]
#[gpui::test]
fn rune_badges_use_theme_font(app: &mut gpui::TestAppContext) {
    use gpui::{PlatformTextSystem as _, VisualTestContext, size};

    theme::install_test_theme(app, "Georgia", 14);
    let badges = Badges {
        rows: vec![PricedRow {
            parsed: parse_reward_line("1x Iron Rune", false, &[]),
            unit_price: Some(5.),
            total_price: Some(5.),
            display_price: "5.0".into(),
            highlight: RowHighlight::Normal,
        }],
        settings: Default::default(),
        height: 900,
        scale: 1.,
        rect: PhysicalRect {
            x: 10,
            y: 20,
            width: 120,
            height: 60,
        },
    };
    let window =
        OverlayWindow::test_window(app, WindowTheme::Overlay(OverlayKind::PriceCheck), badges);
    let cx = VisualTestContext::from_window(window.handle().into(), app);
    cx.simulate_resize(size(px(120.), px(60.)));
    cx.run_until_parked();

    let id = gpui::NoopTextSystem
        .font_id(&gpui::font("Georgia"))
        .unwrap();
    let font = app.read(|cx| cx.text_system().get_font_for_id(id));
    assert_eq!(font.map(|font| font.family), Some("Georgia".into()));
}

#[cfg(test)]
#[gpui::test]
fn rune_debug_view_uses_theme_font(app: &mut gpui::TestAppContext) {
    use gpui::{PlatformTextSystem as _, VisualTestContext, size};

    theme::install_test_theme(app, "Georgia", 14);
    let debug = DebugView {
        images: vec![],
        rows: vec![],
        elapsed: 12,
        close: Arc::new(|| {}),
        scroll: ScrollHandle::new(),
    };
    let window =
        OverlayWindow::test_window(app, WindowTheme::Overlay(OverlayKind::PriceCheck), debug);
    let cx = VisualTestContext::from_window(window.handle().into(), app);
    cx.simulate_resize(size(px(400.), px(300.)));
    cx.run_until_parked();

    let id = gpui::NoopTextSystem
        .font_id(&gpui::font("Georgia"))
        .unwrap();
    let font = app.read(|cx| cx.text_system().get_font_for_id(id));
    assert_eq!(font.map(|font| font.family), Some("Georgia".into()));
}

#[cfg(test)]
#[test]
fn rune_debug_view_closes_with_header_close_button() {
    use gpui::{Modifiers, VisualTestContext, size};
    use std::sync::atomic::{AtomicBool, Ordering};

    let mut app = gpui::TestAppContext::single();
    theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
    let closed = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&closed);
    let debug = DebugView {
        images: vec![],
        rows: vec![],
        elapsed: 12,
        close: Arc::new(move || flag.store(true, Ordering::SeqCst)),
        scroll: ScrollHandle::new(),
    };
    let window = OverlayWindow::test_window(
        &mut app,
        WindowTheme::Overlay(OverlayKind::PriceCheck),
        debug,
    );
    let mut cx = VisualTestContext::from_window(window.handle().into(), &app);
    cx.simulate_resize(size(px(400.), px(300.)));
    cx.run_until_parked();

    let close = cx
        .debug_bounds("rune-ocr-close")
        .expect("DebugView must render rune-ocr-close");
    cx.simulate_click(close.center(), Modifiers::default());
    cx.run_until_parked();
    assert!(closed.load(Ordering::SeqCst));
}

/// `tests/ui_shots.rs`가 게임 없이 그리는 시세 배지와 그 창 크기(물리 픽셀).
#[cfg(debug_assertions)]
pub fn gallery(rows: Vec<PricedRow>, client_height: u32) -> ((u32, u32), impl Render + use<>) {
    let settings = RuneNinjaSettings::default();
    let size = (
        badge_width(&rows, settings.font_size, 1.),
        badge_spans(client_height, &rows)
            .last()
            .map_or(0, |(top, height)| top + height),
    );
    let badges = Badges {
        rect: PhysicalRect {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        },
        rows,
        settings,
        height: client_height,
        scale: 1.,
    };
    (size, badges)
}

/// `tests/ui_shots.rs`가 게임 없이 그리는 OCR 문제 해결 창. 그림은 BGRA다.
#[cfg(debug_assertions)]
pub fn gallery_debug(images: Vec<image::RgbaImage>, rows: Vec<PricedRow>) -> impl Render + use<> {
    DebugView {
        images: images
            .into_iter()
            .map(|image| Arc::new(RenderImage::new([image::Frame::new(image)])))
            .collect(),
        rows,
        elapsed: 128,
        close: Arc::new(|| {}),
        scroll: ScrollHandle::new(),
    }
}
