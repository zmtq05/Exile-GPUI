use super::theme;
use crate::{
    copy,
    overlay::{
        OverlayWindow, adopt_overlay, check_initial_overlay_placement, open_hidden_overlay,
        place_overlay_and_measure,
    },
    rune_ninja::scan::DebugScan,
};
use exile_core::{
    geometry::PhysicalRect,
    rune_ninja::*,
    settings::{OverlayKind, RuneNinjaSettings},
};
use exile_platform::{
    game,
    window::{self, WindowMode},
};
use gpui::{AsyncApp, Context, MouseButton, RenderImage, Window, div, img, prelude::*, px};
use std::sync::Arc;

fn open<V: Render + 'static>(
    cx: &mut AsyncApp,
    rect: PhysicalRect,
    scale: f32,
    pid: u32,
    mode: WindowMode,
    view: V,
) -> anyhow::Result<OverlayWindow<V>> {
    let window = cx.update(|cx| open_hidden_overlay(cx, rect, scale, |_, _| view))?;
    let hwnd = window.hwnd();
    let show = || -> anyhow::Result<()> {
        adopt_overlay(hwnd, mode)?;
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

fn badge_width(rows: &[PricedRow], font_size: u32, scale: f32) -> u32 {
    // 숫자와 기호는 글자 크기의 0.7배, 한글은 1배 폭으로 잡는다.
    let tenths = |text: &str| -> u32 {
        text.chars()
            .map(|c| if c.is_ascii() { 7 } else { 10 })
            .sum()
    };
    let widest = rows.iter().map(|r| tenths(&r.display_price)).max();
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
fn row_height(h: u32, row: &PricedRow) -> u32 {
    if row.parsed.high_tier {
        RuneshapeGeometry::high_tier_row_height(h)
    } else {
        RuneshapeGeometry::standard_row_height(h)
    }
}
impl Render for Badges {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let background = cx
            .global::<theme::Theme>()
            .for_overlay(OverlayKind::PriceCheck)
            .background();
        let s = &self.settings;
        div()
            .flex()
            .flex_col()
            .gap(px(4. / self.scale))
            .children(self.rows.iter().map(|row| {
                let color = match row.highlight {
                    RowHighlight::High => parse_hex_rgb(&s.color_high),
                    RowHighlight::StackIssue => parse_hex_rgb(&s.color_stack),
                    RowHighlight::Unknown => parse_hex_rgb(&s.color_unknown),
                    RowHighlight::Normal => None,
                }
                .map(theme::color)
                .unwrap_or(theme::BONE);
                div()
                    .w_full()
                    .h(px(
                        row_height(self.height, row).saturating_sub(4) as f32 / self.scale
                    ))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .px(px(BADGE_PADDING))
                    .whitespace_nowrap()
                    .bg(background)
                    .border_1()
                    .border_color(color)
                    .text_color(color)
                    .text_size(px(s.font_size as f32 / self.scale))
                    .child(row.display_price.clone())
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
        scroll_offset: u32,
        rows: Vec<PricedRow>,
    ) -> anyhow::Result<Self> {
        let origin = RuneshapeGeometry::overlay_origin(client, s.controller_mode);
        let rect = PhysicalRect {
            x: origin.x,
            y: origin.y.saturating_add(scroll_offset as i32),
            width: badge_width(&rows, s.font_size, scale),
            height: rows.iter().map(|r| row_height(client.height, r)).sum(),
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
}
impl Render for DebugView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let close = self.close.clone();
        div()
            .size_full()
            .bg(theme::INK)
            .border_1()
            .border_color(theme::LINE_STRONG)
            .text_color(theme::BONE)
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(format!("{} OCR 문제 해결", copy::feature::RUNE_NINJA))
                    .child(format!("{} ms", self.elapsed))
                    .child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .border_1()
                            .border_color(theme::LINE_STRONG)
                            .child(copy::action::CLOSE)
                            .on_mouse_down(MouseButton::Left, move |_, _, _| close()),
                    ),
            )
            .child(
                div()
                    .id("rune-ocr")
                    .flex_1()
                    .overflow_y_scroll()
                    .when(self.rows.is_empty(), |d| {
                        d.child("인식된 보상 줄이 없습니다")
                    })
                    .children(self.images.iter().enumerate().map(|(i, image)| {
                        let mut line = div().py_2().border_t_1().border_color(theme::LINE).child(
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
                                .child(div().text_color(theme::ACCENT).child(format!(
                                    "{count} × {}    {}",
                                    r.parsed.item_name, r.display_price
                                )));
                        }
                        line
                    })),
            )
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
    };
    (
        RuneNinjaOverlayWindow(OverlayWindow::test_window(cx, badges)),
        RuneNinjaDebugWindow(OverlayWindow::test_window(cx, debug)),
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
