//! PoE1 에센스 위에서 Omni를 누르는 동안 띄우는 장비별 효과 표.
//! 상류 Exile-UI `qol tools.ahk:392` `EssenceTooltip`를 옮겼다. 칸 위에 커서를 두면 다음 등급
//! 값을 등급 표시와 함께 중립 글자로 한 줄 더 보이고, 다음 등급에만 있는 장비 줄은 흐리게 둔다.

use exile_core::input::scene::{Surface, SurfaceKind};
use std::{cell::Cell, rc::Rc};

use exile_core::{
    essence::{EssenceRow, EssenceTable},
    geometry::{PhysicalPoint, PhysicalRect, PhysicalSize, clamp_into, physical_height_ceil},
    settings::OverlayKind,
};
use exile_platform::{
    Hwnd, game,
    window::{self, WindowMode},
};
use gpui::{
    AnyElement, App, AsyncApp, Bounds, Context, ElementId, Pixels, Render, ScrollHandle, Window,
    div, prelude::*,
};

use super::{
    keep_all::keep_all,
    theme::{self, Theme},
    widgets,
};
use crate::overlay::{
    OverlayWindow, WindowTheme, adopt_overlay, check_initial_overlay_placement,
    open_hidden_overlay, place_overlay_and_measure,
};

/// 상류 자리: 커서 오른쪽으로 게임 창 폭의 1%, 세로로는 커서가 표 가운데에 오게 둔다.
fn first_rect(client: PhysicalRect, cursor: PhysicalPoint, size: PhysicalSize) -> PhysicalRect {
    clamp_into(
        PhysicalRect {
            x: cursor.x.saturating_add_unsigned(client.width / 100),
            y: cursor.y.saturating_sub_unsigned(size.height / 2),
            width: size.width,
            height: size.height,
        },
        client,
    )
}

/// 커서를 둔 줄이 늘어나 크기가 바뀌어도 상류처럼 자리를 지킨다.
fn resized_rect(client: PhysicalRect, placed: PhysicalRect, size: PhysicalSize) -> PhysicalRect {
    clamp_into(
        PhysicalRect {
            width: size.width,
            height: size.height,
            ..placed
        },
        client,
    )
}

#[derive(Clone, Copy)]
struct Placed {
    hwnd: Hwnd,
    client: PhysicalRect,
    rect: PhysicalRect,
    confirmed: bool,
    pending: Option<PhysicalRect>,
}

impl Placed {
    fn initial(hwnd: Hwnd, client: PhysicalRect, rect: PhysicalRect) -> Self {
        Self {
            hwnd,
            client,
            rect,
            confirmed: true,
            pending: None,
        }
    }
}

pub struct EssenceTableView {
    rows: Vec<EssenceRow>,
    next_tier: Option<u8>,
    hovered: Option<usize>,
    /// 표 크기의 상한(물리 픽셀). 게임보다 넓으면 값 열을 줄바꿈하고, 높으면 스크롤한다.
    max_size: Option<PhysicalSize>,
    scroll: ScrollHandle,
    measured: Rc<Cell<PhysicalSize>>,
    placed: Rc<Cell<Option<Placed>>>,
    resized: Option<Rc<dyn Fn()>>,
}

impl EssenceTableView {
    pub fn new(table: EssenceTable) -> Self {
        let next_tier = table.next_tier();
        Self {
            rows: table.rows,
            next_tier,
            hovered: None,
            max_size: None,
            scroll: ScrollHandle::new(),
            measured: Rc::default(),
            placed: Rc::default(),
            resized: None,
        }
    }

    pub fn with_max_size(mut self, max_size: PhysicalSize) -> Self {
        self.max_size = Some(max_size);
        self
    }

    pub fn hover(&mut self, index: usize, hovered: bool, cx: &mut Context<Self>) {
        let next = if hovered {
            Some(index)
        } else if self.hovered == Some(index) {
            None
        } else {
            self.hovered
        };
        if next != self.hovered {
            self.hovered = next;
            cx.notify();
        }
    }

    fn cells(
        &self,
        index: usize,
        row: &EssenceRow,
        theme: &Theme,
        scale: f32,
        cx: &Context<Self>,
    ) -> [AnyElement; 2] {
        let border = theme::border_width(scale);
        let cell = |right_col: bool| {
            div()
                .px(theme.px(6., scale))
                .py(theme.px(2., scale))
                .when(index > 0, |cell| cell.border_t(border))
                .when(right_col, |cell| cell.border_l(border))
                .border_color(theme.colors.line)
        };
        let Some(current) = row.current.as_deref() else {
            let next = row.next.as_deref().unwrap_or_default();
            return [
                cell(false)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.colors.muted_text)
                    .child(keep_all(&row.label))
                    .into_any_element(),
                cell(true)
                    .debug_selector(move || format!("essence-value-{index}"))
                    .text_color(theme.colors.muted_text)
                    .child(keep_all(next))
                    .into_any_element(),
            ];
        };
        let expanded = self.hovered == Some(index);
        let label = cell(false)
            .flex()
            .items_center()
            .justify_center()
            .when(expanded, |cell| cell.bg(theme.colors.fill_strong))
            .child(keep_all(&row.label));
        let label = if row.next.is_some() {
            label
                .id(ElementId::NamedInteger("essence-row".into(), index as u64))
                .debug_selector(move || format!("essence-row-{index}"))
                .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
                    view.hover(index, *hovered, cx);
                }))
                .into_any_element()
        } else {
            label.into_any_element()
        };
        let next_tier_label = self
            .next_tier
            .map_or_else(|| "다음 등급".to_owned(), |tier| format!("다음 {tier}등급"));
        let value = cell(true)
            .debug_selector(move || format!("essence-value-{index}"))
            .flex()
            .flex_col()
            .when(expanded, |cell| cell.bg(theme.colors.fill_strong))
            .child(keep_all(current))
            .when_some(row.next.as_deref().filter(|_| expanded), |value, next| {
                value.child(
                    div()
                        .debug_selector(move || format!("essence-next-{index}"))
                        .flex()
                        .items_baseline()
                        .gap(theme.px(5., scale))
                        .pt(theme.px(2., scale))
                        .child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .debug_selector(move || format!("essence-next-tier-{index}"))
                                .text_size(theme.px(theme::TEXT_SUB, scale))
                                .text_color(theme.colors.muted_text)
                                .child(next_tier_label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(theme.colors.text)
                                .child(keep_all(next)),
                        ),
                )
            });
        [label, value.into_any_element()]
    }
}

impl Render for EssenceTableView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::EssenceTable);
        let scale = window.scale_factor();
        let table = div()
            .grid()
            .grid_cols_max_content(2)
            .border(theme::border_width(scale))
            .border_color(theme.colors.line)
            .children(
                self.rows
                    .iter()
                    .enumerate()
                    .flat_map(|(index, row)| self.cells(index, row, theme, scale, cx)),
            );
        let body = div()
            .id("essence-table-scroll")
            .debug_selector(|| "essence-table-scroll".into())
            .pr(theme.px(4., scale))
            .child(table);
        // 창이 표 크기로 줄어들어도 표가 따라 눌리지 않아야 커진 줄을 잴 수 있다.
        let panel = widgets::overlay_panel(
            widgets::OverlayClose::NoTitleBar,
            widgets::OverlayBody::Scroll(
                widgets::OverlayScroll::new(
                    body,
                    &self.scroll,
                    "essence-table",
                    widgets::OverlayScrollbar::InGutter,
                )
                .frame_padding(4., 4., 4.)
                .extra_gutter(),
            ),
            None,
            theme,
            scale,
        )
        .debug_selector(|| "essence-table".into())
        .flex_shrink_0()
        .when_some(self.max_size, |panel, max| {
            panel
                .max_w(theme::px(max.width as f32, scale))
                .max_h(theme::px(max.height as f32, scale))
        });
        let measured = Rc::clone(&self.measured);
        let placed = Rc::clone(&self.placed);
        let resized = self.resized.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .on_children_prepainted(move |bounds: Vec<Bounds<Pixels>>, _, cx: &mut App| {
                let Some(panel) = bounds.first() else { return };
                let size = PhysicalSize {
                    width: physical_height_ceil(panel.size.width.into(), scale),
                    height: physical_height_ceil(panel.size.height.into(), scale),
                };
                measured.set(size);
                if let Some(rect) = request_resize(&placed, size) {
                    let placed = Rc::clone(&placed);
                    let resized = resized.clone();
                    cx.spawn(async move |_| {
                        apply_resize(&placed, rect);
                        if let Some(resized) = resized {
                            resized();
                        }
                    })
                    .detach();
                }
            })
            .child(panel)
    }
}

fn request_resize(placed: &Cell<Option<Placed>>, size: PhysicalSize) -> Option<PhysicalRect> {
    let mut now = placed.get()?;
    let rect = resized_rect(now.client, now.rect, size);
    let pending = (!now.confirmed || rect != now.rect).then_some(rect);
    if pending == now.pending {
        return None;
    }
    now.pending = pending;
    placed.set(Some(now));
    pending
}

/// 배치 중 다시 그릴 수 있으므로 같은 요청은 측정이 끝날 때까지 대기 중으로 둔다.
/// 측정에 실패하면 마지막 위치를 기준으로 다음 레이아웃에서만 다시 시도한다.
fn apply_resize(placed: &Cell<Option<Placed>>, rect: PhysicalRect) {
    let Some(mut now) = placed.get().filter(|now| now.pending == Some(rect)) else {
        return;
    };
    now.confirmed = false;
    placed.set(Some(now));
    if let Err(error) = window::place_now(now.hwnd, rect) {
        log::warn!("에센스 표 배치 실패: {error}");
    }
    let Some(mut latest) = placed.get() else {
        return;
    };
    let actual = window::outer_rect(now.hwnd);
    if let Some(actual) = actual {
        latest.rect = actual;
        latest.confirmed = true;
    }
    if latest.pending == Some(rect) || latest.pending == actual {
        latest.pending = None;
    }
    placed.set(Some(latest));
}

pub(crate) struct EssenceTableWindow {
    window: OverlayWindow<EssenceTableView>,
    placed: Rc<Cell<Option<Placed>>>,
}

impl EssenceTableWindow {
    #[cfg(all(test, windows))]
    pub(crate) fn test_open(app: &mut gpui::TestAppContext) -> Self {
        let table = exile_core::essence::poe1_table_for("Shrieking Essence of Zeal").unwrap();
        let view = EssenceTableView::new(table);
        Self {
            placed: Rc::clone(&view.placed),
            window: OverlayWindow::test_window(app, WindowTheme::Global, view),
        }
    }

    #[cfg(all(test, windows))]
    pub(crate) fn test_popup(app: &mut gpui::TestAppContext, hwnd: Hwnd) -> Self {
        let table = exile_core::essence::poe1_table_for("Shrieking Essence of Contempt").unwrap();
        let view = EssenceTableView::new(table);
        let placed = Rc::clone(&view.placed);
        let window =
            OverlayWindow::test_window(app, WindowTheme::Overlay(OverlayKind::EssenceTable), view)
                .with_test_hwnd(hwnd);
        adopt_overlay(hwnd, WindowMode::Interactive, Some(SurfaceKind::Essence)).unwrap();
        window::try_show(hwnd).unwrap();
        Self { window, placed }
    }

    /// 표를 열고 바로 보인다. 커서를 둔 칸을 알아야 하므로 마우스를 받는 창이다.
    pub(crate) async fn open(
        cx: &mut AsyncApp,
        view: EssenceTableView,
        client: PhysicalRect,
        scale: f32,
        cursor: PhysicalPoint,
        pid: u32,
        resized: impl Fn() + 'static,
    ) -> anyhow::Result<Self> {
        let mut view = view.with_max_size(PhysicalSize {
            width: client.width,
            height: client.height,
        });
        view.resized = Some(Rc::new(resized));
        let measured = Rc::clone(&view.measured);
        let placed = Rc::clone(&view.placed);
        let opened = open_hidden_overlay(
            cx,
            WindowTheme::Overlay(OverlayKind::EssenceTable),
            client,
            scale,
            move |_, _| view,
        )
        .await?;
        let hwnd = opened.hwnd();
        let show = || -> anyhow::Result<()> {
            adopt_overlay(hwnd, WindowMode::Interactive, Some(SurfaceKind::Essence))?;
            let size = measured.get();
            anyhow::ensure!(size.height != 0, "에센스 표의 크기를 측정하지 못했습니다");
            let rect = first_rect(client, cursor, size);
            let measured_rect = place_overlay_and_measure(hwnd, rect);
            anyhow::ensure!(
                check_initial_overlay_placement(
                    rect,
                    measured_rect,
                    game::foreground_pid() == Some(pid)
                )?,
                "게임 포커스 변경"
            );
            placed.set(Some(Placed::initial(hwnd, client, rect)));
            window::try_show(hwnd)?;
            Ok(())
        };
        if let Err(error) = show() {
            placed.set(None);
            opened.close(cx);
            return Err(error);
        }
        Ok(Self {
            window: opened,
            placed,
        })
    }

    pub(crate) fn surface(&self) -> Option<Surface> {
        self.window.surface()
    }

    pub(crate) fn close(self, cx: &mut AsyncApp) {
        self.placed.set(None);
        window::hide(self.window.hwnd());
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use exile_core::{
        essence::poe1_table_for,
        geometry::{PhysicalPoint, PhysicalRect, PhysicalSize},
    };
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px, size};

    use super::{EssenceTableView, first_rect, resized_rect};
    use crate::ui::theme;

    const MAX: PhysicalSize = PhysicalSize {
        width: 600,
        height: 300,
    };

    fn large_font_app() -> TestAppContext {
        let app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 48);
        app
    }

    #[test]
    fn table_wider_than_the_game_wraps_its_values_inside_the_width_cap() {
        let mut app = large_font_app();
        let table = poe1_table_for("Shrieking Essence of Contempt").unwrap();
        let (_, mut cx) =
            app.add_window_view(|_, _| EssenceTableView::new(table).with_max_size(MAX));
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.run_until_parked_with_frame();
        let panel = cx.debug_bounds("essence-table").unwrap();
        assert!(panel.size.width <= px(600.));
        // 가장 긴 값(방어구 줄)도 패널 안에서 줄바꿈된다.
        let value = cx.debug_bounds("essence-value-2").unwrap();
        assert!(value.right() <= panel.right());
    }

    #[test]
    fn table_taller_than_the_game_scrolls_to_its_last_row() {
        let app = large_font_app();
        let table = poe1_table_for("Shrieking Essence of Zeal").unwrap();
        assert_eq!(table.rows.len(), 11);
        let last = "essence-value-10";
        let mut app = app;
        let (_, ref mut cx) =
            app.add_window_view(|_, _| EssenceTableView::new(table).with_max_size(MAX));
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.run_until_parked_with_frame();
        let panel = cx.debug_bounds("essence-table").unwrap();
        let list = cx.debug_bounds("essence-table-scroll").unwrap();
        let track = cx.debug_bounds("essence-table-scrollbar").unwrap();
        let is_visible = |cx: &mut VisualTestContext| {
            cx.debug_bounds(last)
                .is_some_and(|row| list.contains(&row.center()))
        };
        assert!(panel.size.height <= px(300.));
        assert!(track.right() <= panel.right());
        assert!(!is_visible(cx));

        cx.simulate_click(
            point(track.center().x, track.bottom() - px(1.)),
            Modifiers::default(),
        );
        cx.run_until_parked_with_frame();
        assert!(is_visible(cx));
    }

    const CLIENT: PhysicalRect = PhysicalRect {
        x: 100,
        y: 50,
        width: 2000,
        height: 1000,
    };
    const SIZE: PhysicalSize = PhysicalSize {
        width: 300,
        height: 200,
    };

    #[test]
    fn failed_resize_does_not_suppress_the_same_size_on_next_layout() {
        let mut app = large_font_app();
        let table = poe1_table_for("Shrieking Essence of Contempt").unwrap();
        let view = EssenceTableView::new(table).with_max_size(MAX);
        let placed = view.placed.clone();
        let measured = view.measured.clone();
        let initial = first_rect(CLIENT, PhysicalPoint { x: 500, y: 400 }, SIZE);
        placed.set(Some(super::Placed::initial(
            exile_platform::Hwnd(0),
            CLIENT,
            initial,
        )));
        let (_, cx) = app.add_window_view(|_, _| view);
        cx.run_until_parked_with_frame();
        let requested = resized_rect(CLIENT, initial, measured.get());
        assert_ne!(requested, initial);
        assert_ne!(placed.get().unwrap().rect, requested);
        assert_eq!(
            super::request_resize(&placed, measured.get()),
            Some(requested)
        );
        assert_eq!(super::request_resize(&placed, measured.get()), None);
    }

    #[test]
    fn table_opens_right_of_cursor_centered_vertically() {
        let rect = first_rect(CLIENT, PhysicalPoint { x: 500, y: 400 }, SIZE);
        assert_eq!((rect.x, rect.y), (520, 300));
        let edge = first_rect(CLIENT, PhysicalPoint { x: 2050, y: 60 }, SIZE);
        assert_eq!((edge.x, edge.y), (1800, 50));
    }

    #[test]
    fn essence_table_inner_lines_are_one_border_width() {
        for scale in [1., 2.] {
            let mut app = TestAppContext::single();
            theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
            let table = poe1_table_for("Shrieking Essence of Contempt").unwrap();
            let (_, mut cx) = app.add_window_view(|_, _| EssenceTableView::new(table));
            cx.simulate_scale_factor_change(scale);
            cx.simulate_resize(size(px(800.), px(600.)));
            cx.run_until_parked_with_frame();

            let row0 = cx.debug_bounds("essence-row-0").expect("essence-row-0");
            let val0 = cx.debug_bounds("essence-value-0").expect("essence-value-0");
            assert!(cx.debug_bounds("essence-row-1").is_some());
            assert!(cx.debug_bounds("essence-value-1").is_some());

            let line = cx.update(|_, cx| gpui::Hsla::from(cx.global::<theme::Theme>().colors.line));
            let seam = |window: &gpui::Window, vertical: bool, coord: f32, sample_other: f32| {
                let mut total = 0f32;
                for quad in window.painted_quads() {
                    if quad.border_color != line {
                        continue;
                    }
                    let mask = quad.content_mask.bounds.intersect(&quad.bounds);
                    if mask.is_empty() {
                        continue;
                    }
                    if vertical {
                        let touches = (mask.left().as_f32() - coord).abs() < 0.01
                            || (mask.right().as_f32() - coord).abs() < 0.01;
                        let covers = mask.top().as_f32() <= sample_other
                            && sample_other <= mask.bottom().as_f32();
                        if touches && covers {
                            total += mask.size.width.as_f32();
                        }
                    } else {
                        let touches = (mask.top().as_f32() - coord).abs() < 0.01
                            || (mask.bottom().as_f32() - coord).abs() < 0.01;
                        let covers = mask.left().as_f32() <= sample_other
                            && sample_other <= mask.right().as_f32();
                        if touches && covers {
                            total += mask.size.height.as_f32();
                        }
                    }
                }
                total
            };

            let (vertical_seam, label_seam, value_seam) = cx.update(|window, _| {
                (
                    seam(
                        window,
                        true,
                        f32::from(row0.right()) * scale,
                        f32::from(row0.center().y) * scale,
                    ),
                    seam(
                        window,
                        false,
                        f32::from(row0.bottom()) * scale,
                        f32::from(row0.center().x) * scale,
                    ),
                    seam(
                        window,
                        false,
                        f32::from(val0.bottom()) * scale,
                        f32::from(val0.center().x) * scale,
                    ),
                )
            });

            let expected = theme::BORDER_WIDTH;
            assert_eq!(
                vertical_seam, expected,
                "scale={scale}: inner vertical seam between label and value"
            );
            assert_eq!(
                label_seam, expected,
                "scale={scale}: inner horizontal seam between label rows"
            );
            assert_eq!(
                value_seam, expected,
                "scale={scale}: inner horizontal seam between value rows"
            );
        }
    }

    #[test]
    fn table_keeps_its_place_when_a_row_expands() {
        let placed = first_rect(CLIENT, PhysicalPoint { x: 500, y: 400 }, SIZE);
        let grown = resized_rect(
            CLIENT,
            placed,
            PhysicalSize {
                width: 340,
                height: 230,
            },
        );
        assert_eq!(
            (grown.x, grown.y, grown.width, grown.height),
            (520, 300, 340, 230)
        );
        let bottom = resized_rect(CLIENT, PhysicalRect { y: 900, ..placed }, SIZE);
        assert_eq!(bottom.y, 850);
    }

    #[test]
    fn hovered_essence_row_shows_next_tier_label_and_follows_live_scale() {
        let mut app = TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let table = poe1_table_for("Wailing Essence of Hatred").unwrap();
        let (view, ref mut cx) = app.add_window_view(|_, _| EssenceTableView::new(table));
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.run_until_parked_with_frame();

        view.update(cx, |view, cx| view.hover(2, true, cx));
        cx.run_until_parked_with_frame();
        assert!(
            cx.debug_bounds("essence-next-tier-2").is_some(),
            "호버 확장 줄에 다음 등급 라벨이 보여야 합니다"
        );
        let width_1x = cx.debug_bounds("essence-table").unwrap().size.width;
        cx.simulate_scale_factor_change(2.);
        cx.run_until_parked_with_frame();
        let width_2x = cx.debug_bounds("essence-table").unwrap().size.width;
        assert!(
            width_2x < width_1x * 0.75,
            "실시간 window.scale_factor()를 따라야 합니다: 1x={width_1x:?} 2x={width_2x:?}"
        );
    }
}
