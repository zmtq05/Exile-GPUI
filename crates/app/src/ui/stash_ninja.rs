//! 창고 시세 오버레이: 게임 창 전체를 덮는 클릭 통과 창에 배지, 하위 탭 버튼, 프로필 막대,
//! 리그 줄, 커서 아래 아이템의 시세 상자를 그린다(상류 `Stash`, `Stash_PriceInfo`).

mod detail;

use super::{icon_set::IconSet, text_input::TextInputClipboard, theme, widgets};
use crate::{
    overlay::{OverlayWindow, WindowTheme, open_hidden_overlay, try_initial_show},
    poe_ninja,
};
use exile_core::input::scene::{Escape, Surface, SurfaceKind};
use exile_core::{
    geometry::PhysicalRect,
    settings::OverlayKind,
    stash_ninja::{
        NoPrice, Unit,
        config::bookmark_regex,
        view::{BookmarkPanel, BookmarkRow, Detail, Frame, ProfileCell, Rect},
    },
};
use exile_platform::window::WindowMode;
use gpui::{AnyElement, AsyncApp, Context, FontWeight, Task, Window, div, prelude::*, px};
use std::{sync::Arc, time::Duration};

/// 단위 이름. 데이터 팩에 화폐 그림이 없을 때(옛 팩, 변동률) 그림 대신 적는다.
fn unit_label(unit: Unit) -> &'static str {
    match unit {
        Unit::Chaos => "카오스",
        Unit::Exalted => "엑잘",
        Unit::Divine => "디바인",
        Unit::Trend => "%",
    }
}

/// 시세 상자에 적는 시세 없는 까닭.
fn no_price_text(missing: NoPrice, failed: bool) -> &'static str {
    match missing {
        NoPrice::NotListed => "시세 없음 (poe.ninja에 없음)",
        NoPrice::NotFetched if failed => "시세 불러오기 실패",
        NoPrice::NotFetched => "시세 확인 중…",
    }
}

#[cfg(test)]
#[test]
fn cold_stash_does_not_report_a_failed_fetch() {
    assert_eq!(no_price_text(NoPrice::NotFetched, false), "시세 확인 중…");
    assert_eq!(
        no_price_text(NoPrice::NotFetched, true),
        "시세 불러오기 실패"
    );
}

struct View {
    frame: Frame,
    scale: f32,
    on_copied: Option<Arc<dyn Fn(bool) + Send + Sync>>,
}

impl View {
    fn px(&self, v: i32) -> gpui::Pixels {
        px(v as f32 / self.scale)
    }

    fn text(&self, size: f32) -> gpui::Pixels {
        px(size / self.scale)
    }

    fn boxed(&self, x: i32, y: i32, w: i32, h: i32) -> gpui::Div {
        div()
            .absolute()
            .left(self.px(x))
            .top(self.px(y))
            .w(self.px(w))
            .h(self.px(h))
            .border(theme::border_width(self.scale))
    }

    /// 오른쪽에 맞춘 시세의 부호나 앞자리가 잘리지 않게 한다.
    fn fit_font(
        size: gpui::Pixels,
        scale: f32,
        text: &str,
        width: i32,
        font: gpui::Font,
        window: &Window,
    ) -> gpui::Pixels {
        let run = gpui::TextRun {
            len: text.len(),
            font,
            ..Default::default()
        };
        // GPUI는 글자 폭을 논리 픽셀로 올림한다. 양쪽 테두리를 뺀 너비에 맞춘다.
        let room = (px(width as f32 / scale) - theme::border_width(scale) * 2.).floor();
        let width = window
            .text_system()
            .layout_line(text, size, &[run], None)
            .width
            .ceil();
        if width > room {
            size * (room / width)
        } else {
            size
        }
    }

    /// 단위 그림(상류 `img/GUI/currency/`), 없으면 단위 이름.
    fn unit(&self, icons: Option<&IconSet>, unit: Unit, row: i32) -> AnyElement {
        match icons.and_then(|icons| icons.currency_in_price(unit, self.px(row - 2), self.px(row)))
        {
            Some(icon) => icon.into_any_element(),
            None => div().child(unit_label(unit)).into_any_element(),
        }
    }

    fn profiles(&self, icons: Option<&IconSet>, theme: &theme::Theme) -> gpui::Div {
        let f = &self.frame;
        let (x, y) = f.profile_bar;
        let line = theme::border_width(self.scale);
        div()
            .debug_selector(|| "stash-profiles".into())
            .absolute()
            .left(self.px(x))
            .top(self.px(y))
            .w(self.px(f.profile_column * f.profiles.len() as i32))
            .h(self.px(f.line() + f.profile_column))
            .rounded(theme.radius(theme::Radius::Control, self.scale))
            .bg(theme.background())
            .flex()
            .children(f.profiles.iter().enumerate().map(|(i, cell)| {
                self.profile(icons, cell, theme).when(i > 0, |column| {
                    column.child(
                        div()
                            .absolute()
                            .top(self.px(3))
                            .bottom(self.px(3))
                            .left_0()
                            .w(line)
                            .bg(theme.colors.line),
                    )
                })
            }))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .rounded(theme.radius(theme::Radius::Control, self.scale))
                    .border(line)
                    .border_color(theme.colors.line_strong),
            )
    }

    fn profile(
        &self,
        icons: Option<&IconSet>,
        cell: &ProfileCell,
        theme: &theme::Theme,
    ) -> gpui::Div {
        let f = &self.frame;
        let w = f.profile_column;
        let number = cell.number;
        let background = theme.background();
        let colors = &theme.colors;
        let limit = |value: Option<f64>| {
            value.map(|v| {
                div()
                    .px(self.px(2))
                    .line_height(self.px(f.small_line()))
                    .rounded(theme.radius(theme::Radius::Key, self.scale))
                    .bg(background)
                    .border(theme::border_width(self.scale))
                    .border_color(colors.line_strong)
                    .child(format!("{v}"))
            })
        };
        // 상류는 칸 너비만 한 화폐 그림을 깔고 한도 글자를 배경색 상자로 얹는다.
        let icon = icons.and_then(|icons| icons.currency_in_cell(cell.unit, self.px(w - 2)));
        let center = if icon.is_some() {
            div()
        } else {
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(unit_label(cell.unit))
        };
        // 보관함 전용 글자 크기는 공용 키캡의 기준 크기와 다를 수 있다.
        let height = (f.line() - 4).max(9).min(w - 6);
        let width = (height * 4 / 3).min(w - 6);
        let size = f.font.min((height - 2) as f32).min((width - 4) as f32);
        let key = widgets::keycap(number.to_string(), theme, self.scale)
            .debug_selector(move || format!("keycap:{number}:{number}"))
            .w(self.px(width))
            .min_w_0()
            .h(self.px(height))
            .px_0()
            .text_size(self.text(size))
            .line_height(self.px(height - 2))
            .text_color(colors.muted_text)
            .when(cell.active, |key| {
                let (ink, fill) = theme.stash_badge(f.text_color, f.fill_color);
                key.bg(fill)
                    .text_color(ink)
                    .border_color(colors.accent_border)
            });
        div()
            .debug_selector(move || format!("stash-profile-{number}"))
            .relative()
            .w(self.px(w))
            .flex_shrink_0()
            .when(cell.active, |column| {
                column.child(
                    div()
                        .absolute()
                        .inset(theme::border_width(self.scale))
                        .rounded(theme.radius(theme::Radius::Control, self.scale))
                        .bg(colors.accent_bg)
                        .border(theme::border_width(self.scale))
                        .border_color(colors.accent_border),
                )
            })
            .child(
                div()
                    .h(self.px(f.line()))
                    .pt(self.px((f.line() - height).min(4)))
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(key),
            )
            .child(
                div()
                    .relative()
                    .h(self.px(w))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .items_start()
                    .p(theme::border_width(self.scale))
                    .text_size(self.text(f.small_font()))
                    .children(icon.map(|icon| {
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon)
                    }))
                    .child(limit(cell.top).unwrap_or_else(div))
                    .child(center)
                    .child(limit(cell.bot).unwrap_or_else(div)),
            )
    }
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx
            .global::<theme::Theme>()
            .for_overlay(OverlayKind::PriceCheck);
        let background = theme.background();
        let colors = &theme.colors;
        let font = theme.font();
        let icons = cx.try_global::<IconSet>();
        let f = &self.frame;
        let small = f.small_line();
        let (bar_x, bar_y) = f.profile_bar;
        let column = f.profile_column;
        let mut root = div()
            .size_full()
            .relative()
            .text_color(colors.text)
            .text_size(self.text(f.small_font()))
            .line_height(self.px(small));
        let badge = theme.stash_badge(f.text_color, f.fill_color);
        let bookmark = theme.stash_bookmark(f.bookmark_text_color, f.bookmark_fill_color);
        for b in &f.buttons {
            let inset = 4.min(b.width.min(b.height) / 4);
            root = root.child(
                // 상류처럼 테두리 띠만 칠해 게임의 하위 탭 그림과 글자를 가리지 않는다.
                self.boxed(b.x, b.y, b.width, b.height)
                    .border_color(if b.active {
                        colors.accent_border
                    } else {
                        colors.line_strong
                    })
                    .child(
                        div()
                            .size_full()
                            .border(theme::px(inset as f32, self.scale))
                            .border_color(if b.active { badge.1 } else { background })
                            .child(
                                div()
                                    .size_full()
                                    .border(theme::border_width(self.scale))
                                    .border_color(colors.line_strong),
                            ),
                    ),
            );
        }
        for b in &f.badges {
            let (text, fill) = if b.bookmarked {
                bookmark
            } else if b.missing {
                (colors.muted_text, background)
            } else {
                badge
            };
            // 아이템 칸은 정사각형이거나 세로로 길다. 큰 글씨도 칸 아랫변에 맞춘다.
            let height = small.min(b.width);
            let font_size = f.small_font() * height as f32 / small as f32;
            root = root.child(
                self.boxed(b.x, b.y + small - height, b.width, height)
                    .line_height(self.px(height))
                    .rounded(theme.radius(theme::Radius::Key, self.scale))
                    .border_color(if b.missing {
                        colors.line_strong
                    } else {
                        colors.background
                    })
                    .bg(fill)
                    .text_color(text)
                    .flex()
                    .items_center()
                    .justify_end()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(Self::fit_font(
                        self.text(font_size),
                        self.scale,
                        &b.text,
                        b.width,
                        font.clone(),
                        window,
                    ))
                    .child(b.text.clone()),
            );
        }
        if !f.profiles.is_empty() {
            root = root.child(self.profiles(icons, &theme));
        }
        root = root.child(
            div()
                .absolute()
                .left(self.px(bar_x))
                .top(self.px(bar_y + f.line() + column))
                .px(self.px(6))
                .rounded(theme.radius(theme::Radius::Key, self.scale))
                .line_height(self.px(f.line()))
                .bg(background)
                .border(theme::border_width(self.scale))
                .border_color(colors.line_strong)
                .text_color(if f.league.failed {
                    theme.colors.warning_text
                } else {
                    colors.muted_text
                })
                .text_size(self.text(f.font))
                .child(f.league.text.clone()),
        );
        if let Some(panel) = &f.bookmarks {
            root = root.children(self.bookmarks(panel, &theme, font, icons, window));
        }
        if let Some(detail) = &f.detail {
            // 상세 뒤로 인접한 칸의 숫자가 비치면 두 가격을 구별하기 어렵다.
            let (detail_theme, _) = theme.history_surface();
            root = root.child(self.detail(icons, detail, &detail_theme, window));
        }
        root
    }
}

impl View {
    /// 상류 북마크 목록: 머리 줄, "개수x 이름"과 가격 줄, 합계와 정규식 칸.
    fn bookmarks(
        &self,
        p: &BookmarkPanel,
        theme: &theme::Theme,
        font: gpui::Font,
        icons: Option<&IconSet>,
        window: &Window,
    ) -> Vec<AnyElement> {
        let f = &self.frame;
        let background = theme.background();
        let colors = &theme.colors;
        let row = f.small_line();
        let cell = |x: i32, y: i32, w: i32| {
            self.boxed(x, y, w, row)
                .border_color(colors.line)
                .bg(background)
                .flex()
                .items_center()
                .overflow_hidden()
                .whitespace_nowrap()
        };
        let trend = p.unit == Unit::Trend;
        let unit = if trend {
            crate::copy::stash_history::TITLE
        } else {
            unit_label(p.unit)
        };
        let heading = self.text(f.font.min(p.width as f32 / 12.));
        let icon =
            icons.and_then(|icons| icons.currency_in_price(p.unit, heading, self.px(f.line())));
        let mut out = vec![
            self.boxed(p.x, p.y, p.width, f.line())
                .border_color(colors.line_strong)
                .rounded_t(theme.radius(theme::Radius::Control, self.scale))
                .bg(theme.tint(colors.accent, 0.06))
                .flex()
                .items_center()
                .justify_between()
                .px(heading * 0.4)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(heading)
                .child(format!("북마크 {}", p.set))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(heading * 0.25)
                        .text_size(heading * 0.85)
                        .children(icon)
                        .child(unit),
                )
                .into_any_element(),
        ];
        let label_width = p.width - p.price_width;
        let price = |y, text: &str| {
            cell(p.x + label_width, y, p.price_width)
                .justify_end()
                .text_size(Self::fit_font(
                    self.text(self.frame.small_font()),
                    self.scale,
                    text,
                    p.price_width,
                    font.clone(),
                    window,
                ))
                .child(text.to_owned())
                .into_any_element()
        };
        let mut y = p.y + f.line();
        for r in p.rows.iter() {
            let text = format!(" {}", r.label);
            let mut label = cell(p.x, y, label_width)
                .text_size(Self::fit_font(
                    self.text(self.frame.small_font()),
                    self.scale,
                    &text,
                    label_width,
                    font.clone(),
                    window,
                ))
                .child(text);
            if r.hovered {
                let (ink, fill) =
                    theme.stash_bookmark(f.bookmark_text_color, f.bookmark_fill_color);
                label = label.bg(fill).text_color(ink);
            }
            out.push(label.into_any_element());
            out.push(price(y, &r.price));
            y += row;
        }
        if let Some(total) = &p.total {
            let copy_width = p.regex.map_or(0, |rect| rect.width);
            let width = label_width - copy_width;
            let label = if trend {
                crate::copy::stash_bookmark::AVERAGE
            } else {
                crate::copy::stash_bookmark::TOTAL
            };
            out.push(
                cell(p.x + copy_width, y, width)
                    .debug_selector(|| format!("stash-summary-{label}"))
                    .justify_end()
                    .text_color(colors.muted_text)
                    .text_size(Self::fit_font(
                        self.text(f.small_font()),
                        self.scale,
                        label,
                        width - 4,
                        font.clone(),
                        window,
                    ))
                    .pr(self.px(3))
                    .child(label)
                    .into_any_element(),
            );
            out.push(price(y, total));
        }
        // 갤러리는 창 하나에 그린다. 게임에서는 이 칸만 별도 입력 창에 그린다.
        if self.on_copied.is_none()
            && let Some(button) = self.button()
        {
            out.push(button.element(theme, window, true));
        }
        out
    }

    fn button(&self) -> Option<RegexButton> {
        let panel = self.frame.bookmarks.as_ref()?;
        Some(RegexButton {
            rect: panel.regex?,
            rows: panel.rows.clone(),
            done: self.on_copied.clone(),
            scale: self.scale,
            font: self.frame.small_font(),
            fill: self.frame.bookmark_fill_color,
            text: self.frame.bookmark_text_color,
        })
    }
}

struct RegexButton {
    rect: Rect,
    rows: Arc<[BookmarkRow]>,
    done: Option<Arc<dyn Fn(bool) + Send + Sync>>,
    scale: f32,
    font: f32,
    fill: Option<u32>,
    text: Option<u32>,
}

impl RegexButton {
    fn element(&self, theme: &theme::Theme, window: &Window, inline: bool) -> AnyElement {
        let r = self.rect;
        let logical = |v: i32| px(v as f32 / self.scale);
        let size = View::fit_font(
            px(self.font / self.scale),
            self.scale,
            crate::copy::action::COPY_REGEX,
            r.width,
            theme.font(),
            window,
        );
        let (text, hover) = theme.stash_bookmark(self.text, self.fill);
        let rows = self.rows.clone();
        let done = self.done.clone();
        div()
            .absolute()
            .when(inline, |d| d.left(logical(r.x)).top(logical(r.y)))
            .w(logical(r.width))
            .h(logical(r.height))
            .border(theme::border_width(self.scale))
            .border_color(theme.colors.line_strong)
            .rounded(theme.radius(theme::Radius::Key, self.scale))
            .bg(theme.background())
            .text_color(theme.colors.accent_text)
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .id("stash-regex")
            .debug_selector(|| "stash-regex".into())
            .cursor_pointer()
            .hover(move |cell| cell.bg(hover).text_color(text))
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                let Some(done) = done.clone() else {
                    return;
                };
                // 묶음이 바뀌어도 누른 칸에 그린 목록으로 정규식을 만든다.
                let regex = bookmark_regex(rows.iter().map(|r| r.name.as_str()));
                let written = TextInputClipboard::copy_text(regex, cx);
                cx.background_executor()
                    .spawn(async move { done(written.await) })
                    .detach();
            })
            .text_size(size)
            .child(crate::copy::action::COPY_REGEX)
            .into_any_element()
    }

    async fn open(
        cx: &mut AsyncApp,
        rect: PhysicalRect,
        button: Self,
    ) -> anyhow::Result<OverlayWindow<Self>> {
        open_hidden_overlay(
            cx,
            WindowTheme::Overlay(OverlayKind::PriceCheck),
            rect,
            button.scale,
            move |_, _| button,
        )
        .await
    }
}

impl Render for RegexButton {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx
            .global::<theme::Theme>()
            .for_overlay(OverlayKind::PriceCheck);
        self.element(&theme, window, false)
    }
}

pub(crate) struct StashNinjaWindow {
    window: OverlayWindow<View>,
    button: Option<OverlayWindow<RegexButton>>,
    _age_refresh: Option<Task<()>>,
}

impl StashNinjaWindow {
    pub(crate) fn surface(&self) -> Option<Surface> {
        self.window.surface()
    }

    /// ESC는 시세 창이 받는다. 정규식 칸만 따로 닫을 수 없다.
    pub(crate) fn button_surface(&self) -> Option<Surface> {
        let button = self.button.as_ref()?.surface()?;
        Some(Surface {
            escape: Escape::Never,
            ..button
        })
    }

    fn new(
        window: OverlayWindow<View>,
        cx: &mut AsyncApp,
        now: impl Fn() -> u64 + 'static,
    ) -> Self {
        let view = window.handle().update(cx, |_, _, cx| cx.weak_entity()).ok();
        let age_refresh = view.map(|view| {
            let executor = cx.background_executor().clone();
            cx.spawn(async move |cx| {
                loop {
                    executor.timer(Duration::from_secs(1)).await;
                    if view
                        .update(cx, |view, cx| {
                            if view.frame.league.refresh_age(now()) {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
        });
        Self {
            window,
            button: None,
            _age_refresh: age_refresh,
        }
    }

    /// `client`는 게임 창 바깥 화면 물리 좌표다. 창은 정규식 칸 위가 아니면 클릭을 통과시킨다.
    /// `raised`는 먼저 떠 있던 시세 창의 순서다. 표시 직전에 게임이 전경이 아니면 창을 닫고 `None`을 돌려준다.
    pub async fn open(
        cx: &mut AsyncApp,
        client: PhysicalRect,
        scale: f32,
        frame: Frame,
        raised: Option<u64>,
        foreground: impl Fn() -> bool,
        on_copied: impl Fn(bool) + Send + Sync + 'static,
    ) -> anyhow::Result<Option<Self>> {
        let window = open_hidden_overlay(
            cx,
            WindowTheme::Overlay(OverlayKind::PriceCheck),
            client,
            scale,
            move |_, _| View {
                on_copied: Some(Arc::new(on_copied)),
                frame,
                scale,
            },
        )
        .await?;
        Self::new(window, cx, poe_ninja::unix)
            .show(cx, client, raised, foreground, RegexButton::open)
            .await
    }

    async fn show(
        mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        raised: Option<u64>,
        foreground: impl Fn() -> bool,
        open: impl AsyncFnOnce(
            &mut AsyncApp,
            PhysicalRect,
            RegexButton,
        ) -> anyhow::Result<OverlayWindow<RegexButton>>,
    ) -> anyhow::Result<Option<Self>> {
        // 시세 창을 표시한 뒤 탭 감시를 등록할 때까지 다른 창의 생성을 기다리지 않는다.
        let result = self
            .prepare_button(cx, client, open)
            .await
            .and_then(|rect| {
                if !try_initial_show(
                    self.window.hwnd(),
                    SurfaceKind::Stash,
                    WindowMode::Passive,
                    client,
                    raised,
                    &foreground,
                )? {
                    return Ok(false);
                }
                self.show_button(cx, rect, foreground)
            });
        match result {
            Ok(true) => Ok(Some(self)),
            result => {
                self.close(cx);
                result.map(|_| None)
            }
        }
    }

    #[cfg(all(test, windows))]
    pub(crate) async fn test_open(
        cx: &mut AsyncApp,
        hwnd: exile_platform::Hwnd,
        client: PhysicalRect,
        raised: Option<u64>,
    ) -> Self {
        let view = View {
            on_copied: None,
            frame: test_frame(),
            scale: 1.,
        };
        let window = OverlayWindow::open_async_test_window(
            cx,
            WindowTheme::Overlay(OverlayKind::PriceCheck),
            move |_, _| view,
        )
        .await
        .unwrap()
        .with_test_hwnd(hwnd);
        let window = Self::new(window, cx, poe_ninja::unix);
        window
            .show(cx, client, raised, || true, RegexButton::open)
            .await
            .unwrap()
            .unwrap()
    }

    /// 새로 만든 숨은 창만 표시할 위치를 돌려준다.
    async fn prepare_button(
        &mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        open: impl AsyncFnOnce(
            &mut AsyncApp,
            PhysicalRect,
            RegexButton,
        ) -> anyhow::Result<OverlayWindow<RegexButton>>,
    ) -> anyhow::Result<Option<PhysicalRect>> {
        let button = self.window.handle().read_with(cx, |v, _| v.button())?;
        let Some(button) = button.filter(|b| b.done.is_some()) else {
            self.close_button(cx);
            return Ok(None);
        };
        let r = button.rect;
        let rect = PhysicalRect {
            x: client.x + r.x,
            y: client.y + r.y,
            width: r.width as u32,
            height: r.height as u32,
        };
        if let Some(old) = &self.button
            && old.surface().is_some_and(|s| s.rect == rect)
        {
            old.handle().update(cx, |view, _, cx| {
                *view = button;
                cx.notify();
            })?;
            return Ok(None);
        }
        self.close_button(cx);
        self.button = Some(open(cx, rect, button).await?);
        Ok(Some(rect))
    }

    fn show_button(
        &mut self,
        cx: &mut AsyncApp,
        rect: Option<PhysicalRect>,
        foreground: impl FnOnce() -> bool,
    ) -> anyhow::Result<bool> {
        let Some((target, rect)) = self.button.as_ref().zip(rect) else {
            return Ok(true);
        };
        // 시세 창 위로 연 창보다 앞에 나오지 않게 시세 창의 순서를 잇는다.
        let raised = self.surface().map(|surface| surface.raised);
        let result = try_initial_show(
            target.hwnd(),
            SurfaceKind::Stash,
            WindowMode::Interactive,
            rect,
            raised,
            foreground,
        );
        if !matches!(result, Ok(true)) {
            self.close_button(cx);
        }
        result
    }

    pub async fn update(
        &mut self,
        cx: &mut AsyncApp,
        frame: Frame,
        foreground: impl FnOnce() -> bool,
    ) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            if view.frame != frame {
                view.frame = frame;
                cx.notify();
            }
        });
        if let Some(surface) = self.surface()
            && let Err(error) = self
                .prepare_button(cx, surface.rect, RegexButton::open)
                .await
                .and_then(|rect| self.show_button(cx, rect, foreground))
        {
            log::warn!("북마크 정규식 창: {error:#}");
        }
    }

    fn close_button(&mut self, cx: &mut AsyncApp) {
        if let Some(button) = self.button.take() {
            button.close(cx);
        }
    }

    pub fn close(mut self, cx: &mut AsyncApp) {
        self.close_button(cx);
        self.window.close(cx)
    }
}

#[cfg(test)]
#[test]
fn sub_tab_buttons_leave_their_middle_unpainted() {
    let mut app = gpui::TestAppContext::single();
    app.update(|cx| cx.set_global(super::fonts::resolve_theme(&Default::default(), &[])));
    let button = |x, active| exile_core::stash_ninja::view::TabButton {
        x,
        y: 0,
        width: 54,
        height: 54,
        active,
    };
    let frame = Frame {
        badges: vec![],
        buttons: vec![button(0, true), button(54, false)],
        profiles: vec![],
        league: Default::default(),
        detail: None,
        bookmarks: None,
        profile_bar: (333, 780),
        profile_column: 66,
        font: 14.,
        text_color: None,
        fill_color: None,
        bookmark_text_color: None,
        bookmark_fill_color: None,
    };
    let (_, mut cx) = app.add_window_view(|window, _| View {
        on_copied: None,
        frame,
        scale: window.scale_factor(),
    });
    let quads = cx.update(|window, _| window.painted_quads());
    for x in [27., 81.] {
        // GPUI는 테두리를 변마다 잘라 그리므로 잘린 범위까지 본다.
        let painted = |x| {
            let at = gpui::point(gpui::ScaledPixels(x), gpui::ScaledPixels(27.));
            quads.iter().any(|q| {
                q.bounds.contains(&at)
                    && q.content_mask.bounds.contains(&at)
                    && !q.background.is_transparent()
            })
        };
        assert!(painted(x - 24.), "테두리 띠");
        assert!(!painted(x), "가운데");
    }
}

#[cfg(test)]
#[gpui::test]
fn stash_profiles_share_one_frame_and_keep_their_number_keys(app: &mut gpui::TestAppContext) {
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let profiles = [
        (1, "stash-profile-1"),
        (3, "stash-profile-3"),
        (5, "stash-profile-5"),
    ];
    for keys in [&profiles[..], &profiles[1..2], &[]] {
        let frame = Frame {
            profile_bar: (24, 36),
            profile_column: 60,
            profiles: keys
                .iter()
                .map(|&(number, _)| ProfileCell {
                    number,
                    unit: Unit::Chaos,
                    top: None,
                    bot: None,
                    active: number == 3,
                })
                .collect(),
            bookmarks: None,
            ..test_frame()
        };
        let height = frame.line() + frame.profile_column;
        let (_, mut cx) = app.add_window_view(|_, _| View {
            frame,
            scale: 1.5,
            on_copied: None,
        });
        cx.simulate_scale_factor_change(1.5);
        cx.run_until_parked_with_frame();
        let group = cx.debug_bounds("stash-profiles");
        if keys.is_empty() {
            assert!(group.is_none());
            continue;
        }
        let group = group.unwrap();
        assert_eq!(group.origin, gpui::point(px(16.), px(24.)));
        assert_eq!(
            group.size,
            gpui::size(px(40. * keys.len() as f32), px(height as f32 / 1.5))
        );
        for (index, &(_, selector)) in keys.iter().enumerate() {
            let cell = cx.debug_bounds(selector).unwrap();
            assert_eq!(cell.left(), group.left() + px(index as f32 * 40.));
            assert_eq!(cell.size.width, px(40.));
        }
        assert!(cx.debug_bounds("stash-profile-2").is_none());
        cx.update(|window, _| {
            assert!(
                window
                    .painted_quads()
                    .iter()
                    .any(|q| q.bounds == group.scale(1.5)
                        && q.corner_radii.top_left.0 > 0.
                        && q.corner_radii.bottom_right.0 > 0.)
            );
        });
    }
}

#[cfg(test)]
#[gpui::test]
fn stash_digit_keycaps_fit_their_column_and_only_the_selection_is_framed(
    app: &mut gpui::TestAppContext,
) {
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    for (font, scale) in [(8., 1.), (16., 1.5), (48., 2.)] {
        let frame = Frame {
            font,
            profile_bar: (24, 36),
            profile_column: 44,
            profiles: [1, 5]
                .into_iter()
                .map(|number| ProfileCell {
                    number,
                    unit: Unit::Chaos,
                    top: None,
                    bot: None,
                    active: number == 5,
                })
                .collect(),
            bookmarks: None,
            ..test_frame()
        };
        let line = frame.line() as f32;
        let (_, mut cx) = app.add_window_view(|_, _| View {
            frame,
            scale,
            on_copied: None,
        });
        cx.simulate_scale_factor_change(scale);
        cx.run_until_parked_with_frame();
        for (column, key, selected) in [
            ("stash-profile-1", "keycap:1:1", false),
            ("stash-profile-5", "keycap:5:5", true),
        ] {
            let cell = cx.debug_bounds(column).unwrap();
            let cap = cx.debug_bounds(key).expect("표시한 숫자키마다 키캡이 있다");
            assert!(cap.left() > cell.left() && cap.right() < cell.right());
            assert!(
                cap.top() >= cell.top() && cap.bottom() <= cell.top() + px(line / scale + 0.01)
            );
            assert!((cap.center().x - cell.center().x).abs() < px(0.1));
            cx.update(|window, _| {
                let panel = cell.scale(scale).inset(gpui::ScaledPixels(1.));
                let quads = window.painted_quads();
                let mut layers = quads.iter().filter(|q| q.bounds == panel);
                assert_eq!(
                    layers.clone().any(|q| !q.background.is_transparent()),
                    selected
                );
                assert_eq!(layers.any(|q| q.border_widths.top.0 > 0.), selected);
            });
        }
        assert!(cx.debug_bounds("keycap:2:2").is_none());
    }
}

#[cfg(test)]
#[gpui::test]
fn stash_detail_keeps_the_name_and_hint_inside_one_panel(app: &mut gpui::TestAppContext) {
    use exile_core::settings::{DisplaySettings, ThemePreset};
    for (preset, scale, font) in [
        (ThemePreset::Carbon, 1., 16.),
        (ThemePreset::Obsidian, 1.5, 48.),
        (ThemePreset::Carbon, 2., 8.),
    ] {
        let theme = theme::Theme::new(
            theme::FONT_FAMILY.into(),
            &DisplaySettings {
                theme_preset: preset,
                ..Default::default()
            },
        );
        app.update(|cx| cx.set_global(theme.clone()));
        let theme = theme.for_overlay(OverlayKind::PriceCheck);
        let frame = Frame {
            font,
            bookmarks: None,
            detail: Some(Detail {
                x: 12,
                y: 24,
                name: "분노의 에센스".into(),
                values: vec![(Unit::Chaos, "135 ".into()), (Unit::Divine, "0.91 ".into())],
                trend: vec![Some(-8.), Some(12.), Some(3.)],
                missing: None,
                essence_key: Some(exile_core::settings::Hotkey::parse("`").unwrap()),
            }),
            ..test_frame()
        };
        let small = frame.small_line() as f32;
        let (_, mut cx) = app.add_window_view(|_, _| View {
            frame,
            scale,
            on_copied: None,
        });
        cx.simulate_scale_factor_change(scale);
        cx.simulate_resize(gpui::size(px(960.), px(540.)));
        cx.run_until_parked_with_frame();
        let panel = cx.debug_bounds("stash-detail").unwrap();
        let title = cx.debug_bounds("stash-name").unwrap();
        let prices = cx.debug_bounds("stash-values").unwrap();
        let hint = cx.debug_bounds("stash-hint").unwrap();
        let key = cx.debug_bounds("keycap:`:`").expect("설정된 스마트키");
        let edge = cx.debug_bounds("key-hold:long:`").expect("스마트키 진행선");
        assert!(key.contains(&edge.center()));
        assert!(hint.contains(&key.center()));
        assert!(key.left() >= panel.left() && key.right() <= panel.right());
        assert!(cx.debug_bounds("keycap:CapsLock:CapsLock").is_none());
        assert_eq!(panel.origin, gpui::point(px(12. / scale), px(24. / scale)));
        assert!(panel.top() < title.top() && title.bottom() <= prices.top());
        let trend = cx.debug_bounds("stash-trend").unwrap();
        let chart = cx.debug_bounds("stash-plot").unwrap();
        assert!(prices.bottom() <= trend.top() && trend.bottom() <= hint.top());
        assert!(hint.bottom() < panel.bottom());
        for id in ["stash-latest:+3%", "stash-high:+12%", "stash-low:-8%"] {
            let label = cx.debug_bounds(id).expect(id);
            assert!(trend.contains(&label.center()));
            assert!(!chart.intersects(&label), "{id} {chart:?} {label:?}");
        }
        for child in [prices, trend, chart, hint] {
            assert!(
                child.left() >= panel.left() && child.right() <= panel.right(),
                "{child:?} {panel:?}"
            );
        }
        assert!(title.size.height >= px((small - 1.) / scale));
        cx.update(|window, _| {
            assert!(window.painted_quads().iter().any(|q| {
                q.bounds == panel.scale(scale)
                    && q.border_color == gpui::Hsla::from(theme.colors.line_strong)
                    && q.corner_radii.top_left.0
                        == f32::from(theme.radius(theme::Radius::Card, scale)) * scale
            }));
        });
    }
}

#[cfg(test)]
#[gpui::test]
fn stash_detail_keeps_price_and_trend_columns_still(app: &mut gpui::TestAppContext) {
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let pack = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(pack.path().join("icons")).unwrap();
    let units = [Unit::Chaos, Unit::Exalted, Unit::Divine];
    for unit in units {
        let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([255; 4]));
        image
            .save(pack.path().join(unit.icon_path().unwrap()))
            .unwrap();
    }
    app.update(|cx| cx.set_global(IconSet::load(pack.path())));
    for (scale, font) in [(1., 16.), (1.5, 14.), (2., 32.)] {
        let mut previous = None;
        for (amounts, trend, labels) in [
            (
                ["9", "3", "0.06"],
                [-8., 12., 4.],
                ["stash-low:-8%", "stash-high:+12%", "stash-latest:+4%"],
            ),
            (
                ["135.75", "45.25", "0.91"],
                [-8.7, 12.3, 4.6],
                ["stash-low:-8.7%", "stash-high:+12.3%", "stash-latest:+4.6%"],
            ),
        ] {
            let frame = Frame {
                font,
                bookmarks: None,
                detail: Some(Detail {
                    x: 8,
                    y: 10,
                    name: "완벽한 제왕의 오브".into(),
                    values: units.into_iter().zip(amounts.map(String::from)).collect(),
                    trend: trend.map(Some).to_vec(),
                    missing: None,
                    essence_key: None,
                }),
                ..test_frame()
            };
            let (_, mut cx) = app.add_window_view(|_, _| View {
                frame,
                scale,
                on_copied: None,
            });
            cx.simulate_scale_factor_change(scale);
            cx.simulate_resize(gpui::size(px(960.), px(540.)));
            cx.run_until_parked_with_frame();
            let prices = [
                "stash-price:Chaos",
                "stash-price:Exalted",
                "stash-price:Divine",
            ]
            .map(|id| cx.debug_bounds(id).expect(id));
            assert!(
                prices
                    .windows(2)
                    .all(|pair| pair[0].right() < pair[1].left()),
                "{prices:?}"
            );
            let metrics = labels.map(|id| cx.debug_bounds(id).expect(id));
            let columns = (prices, metrics);
            if let Some(before) = previous {
                assert_eq!(columns, before, "scale {scale}");
            }
            previous = Some(columns);
        }
    }
}

#[cfg(test)]
#[gpui::test]
fn stash_detail_distinguishes_a_flat_week_from_missing_days(app: &mut gpui::TestAppContext) {
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    for (trend, latest, plot) in [
        (vec![], None, false),
        (vec![None; 7], None, false),
        (vec![Some(0.); 7], Some("stash-latest:0%"), false),
        (
            vec![Some(4.), None, Some(8.), None],
            Some("stash-latest:–"),
            true,
        ),
    ] {
        let frame = Frame {
            bookmarks: None,
            profiles: vec![ProfileCell {
                number: 2,
                unit: Unit::Divine,
                top: None,
                bot: None,
                active: true,
            }],
            detail: Some(Detail {
                x: 8,
                y: 10,
                name: "완벽한 제왕의 오브".into(),
                values: vec![
                    (Unit::Chaos, "135.75 ".into()),
                    (Unit::Exalted, "45.25 ".into()),
                    (Unit::Divine, "0.91 ".into()),
                ],
                trend,
                missing: None,
                essence_key: None,
            }),
            ..test_frame()
        };
        let (_, mut cx) = app.add_window_view(|_, _| View {
            frame,
            scale: 1.,
            on_copied: None,
        });
        cx.run_until_parked_with_frame();
        assert_eq!(cx.debug_bounds("stash-trend").is_some(), latest.is_some());
        assert_eq!(cx.debug_bounds("stash-plot").is_some(), plot);
        if let Some(id) = latest {
            assert!(cx.debug_bounds(id).is_some(), "{id}");
        }
        if plot {
            assert!(cx.debug_bounds("stash-low:+4%").is_some());
            assert!(cx.debug_bounds("stash-high:+8%").is_some());
        }
        let chaos = cx.debug_bounds("stash-price:Chaos").unwrap();
        let divine = cx.debug_bounds("stash-price:Divine").unwrap();
        assert!(divine.size.height > chaos.size.height);
    }
}

#[cfg(test)]
#[gpui::test]
fn stash_detail_keeps_long_key_combos_in_view_at_720p(app: &mut gpui::TestAppContext) {
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let frame = Frame {
        font: 48.,
        bookmarks: None,
        detail: Some(Detail {
            x: 1262,
            y: 585,
            name: "Deafening Essence of Contempt".into(),
            values: vec![
                (Unit::Chaos, "135.75 ".into()),
                (Unit::Divine, "0.91 ".into()),
            ],
            trend: vec![Some(-8.), Some(12.), Some(4.6)],
            missing: None,
            essence_key: Some(
                exile_core::settings::Hotkey::parse("Ctrl+Shift+Alt+Win+F12").unwrap(),
            ),
        }),
        ..test_frame()
    };
    let (_, mut cx) = app.add_window_view(|_, _| View {
        frame,
        scale: 1.,
        on_copied: None,
    });
    cx.simulate_resize(gpui::size(px(1280.), px(720.)));
    cx.run_until_parked_with_frame();
    for id in [
        "stash-detail",
        "stash-name",
        "stash-hint",
        "keycap:Ctrl+Shift+Alt+Win+F12:F12",
    ] {
        let b = cx.debug_bounds(id).expect(id);
        assert!(b.top() >= px(0.) && b.bottom() <= px(720.), "{id} {b:?}");
        assert!(b.left() >= px(0.) && b.right() <= px(1280.), "{id} {b:?}");
    }
}

#[cfg(test)]
#[gpui::test]
fn stash_detail_flips_away_from_the_hovered_badge_at_the_window_edge(
    app: &mut gpui::TestAppContext,
) {
    use exile_core::stash_ninja::view::Badge;
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let frame = Frame {
        font: 16.,
        bookmarks: None,
        badges: vec![Badge {
            x: 446,
            y: 310,
            width: 40,
            text: "88.5 ".into(),
            bookmarked: false,
            missing: false,
        }],
        detail: Some(Detail {
            x: 486,
            y: 310,
            name: "Deafening Essence of Contempt".into(),
            values: vec![
                (Unit::Chaos, "88.50 ".into()),
                (Unit::Divine, "0.59 ".into()),
            ],
            trend: vec![Some(-1.), Some(-4.), Some(-9.)],
            missing: None,
            essence_key: Some(exile_core::settings::Hotkey::parse("Ctrl+Shift+`").unwrap()),
        }),
        ..test_frame()
    };
    let (_, mut cx) = app.add_window_view(|_, _| View {
        frame,
        scale: 1.,
        on_copied: None,
    });
    cx.simulate_resize(gpui::size(px(500.), px(340.)));
    cx.run_until_parked_with_frame();
    let panel = cx.debug_bounds("stash-detail").unwrap();
    assert!(
        panel.left() >= px(0.) && panel.right() <= px(446.),
        "{panel:?}"
    );
    assert!(
        panel.top() >= px(0.) && panel.bottom() <= px(340.),
        "{panel:?}"
    );
    for id in [
        "stash-name",
        "stash-values",
        "stash-plot",
        "stash-hint",
        "key-hold:long:`",
        "stash-latest:-9%",
        "stash-high:-1%",
        "stash-low:-9%",
    ] {
        let child = cx.debug_bounds(id).expect(id);
        assert!(
            panel.contains(&child.origin) && panel.contains(&child.bottom_right()),
            "{id} {child:?}"
        );
    }
}

#[cfg(test)]
#[gpui::test]
fn large_stash_prices_stay_within_adjacent_slots(app: &mut gpui::TestAppContext) {
    use exile_core::stash_ninja::view::Badge;
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let mut frame = Frame {
        font: 48.,
        bookmarks: None,
        fill_color: Some(0x244e72),
        bookmark_fill_color: Some(0xffc670),
        ..test_frame()
    };
    let line = frame.small_line();
    frame.badges = [105, 138]
        .into_iter()
        .map(|top| Badge {
            x: 60,
            y: top + 30 - line,
            width: 30,
            text: "12.5 ".into(),
            bookmarked: top == 138,
            missing: false,
        })
        .collect();
    let (_, mut cx) = app.add_window_view(|_, _| View {
        frame,
        scale: 1.,
        on_copied: None,
    });
    cx.simulate_scale_factor_change(1.);
    cx.run_until_parked_with_frame();
    cx.update(|window, _| {
        for (top, rgb) in [(105., 0x244e72), (138., 0xffc670)] {
            let quads = window.painted_quads();
            let price = quads
                .iter()
                .find(|q| q.bounds.left().0 == 60. && q.bounds.top().0 == top)
                .expect("시세 배지는 칸의 윗변을 넘지 않는다");
            assert_eq!(price.bounds.bottom().0, top + 30.);
            assert_eq!(
                price.background.as_solid(),
                Some(gpui::Hsla::from(gpui::rgb(rgb)))
            );
        }
    });
}

#[cfg(test)]
#[gpui::test]
fn large_badge_keeps_the_minus_sign_in_a_monospace_font(app: &mut gpui::TestAppContext) {
    use exile_core::stash_ninja::view::Badge;

    theme::install_test_theme(app, "Courier New", 14);
    let mut cx = app.add_empty_window();
    let mut draw = |text: &str, width, scale| {
        let frame = Frame {
            font: 22.,
            bookmarks: None,
            badges: vec![Badge {
                x: 100,
                y: 0,
                width,
                text: text.into(),
                bookmarked: false,
                missing: false,
            }],
            ..test_frame()
        };
        let bottom = frame.small_line() as f32;
        cx.simulate_scale_factor_change(scale);
        // 밑줄은 글자와 같은 폭으로 그려지므로 잘리기 전의 시작점과 배지의 경계를 비교한다.
        cx.draw(
            Default::default(),
            gpui::size(px(1920. / scale), px(1080. / scale)),
            |_, cx| {
                div().size_full().underline().child(cx.new(|_| View {
                    on_copied: None,
                    frame,
                    scale,
                }))
            },
        );
        let lines = cx.update(|window, _| window.painted_underlines());
        let mut badge = lines.iter().filter(|line| line.bounds.top().0 < bottom);
        let line = badge.next().expect("시세 배지 밑줄");
        assert!(badge.next().is_none(), "시세가 두 줄로 나뉘었다");
        assert!(
            line.bounds.left() >= line.content_mask.bounds.left(),
            "{text} 글자 시작 {}px, 배지 안쪽 시작 {}px",
            line.bounds.left().0,
            line.content_mask.bounds.left().0,
        );
        line.bounds.size.width.0
    };
    draw("-12.34 ", 45, 1.);
    draw("-12.34 ", 54, 1.);
    draw("-12.34 ", 54, 1.5);
    // GPUI 테스트 글꼴은 공백까지 한 글자에 0.6em이다. 짧은 값은 19px 그대로 그린다.
    assert_eq!(draw("12 ", 45, 1.), (19_f32 * 0.6 * 3.).round());
}

#[cfg(test)]
#[gpui::test]
fn bookmark_prices_keep_their_leading_digits_at_720p(app: &mut gpui::TestAppContext) {
    use exile_core::{
        geometry::PhysicalSize,
        settings::StashNinjaSettings,
        stash_ninja::{
            Layout, Price, Tab,
            config::TabConfig,
            view::{self, Bookmarks, Mode, OpenTab, Scene},
        },
    };

    theme::install_test_theme(app, "Courier New", 14);
    let layout = Layout::poe2();
    let config = TabConfig::default();
    let open = OpenTab::new(
        &layout,
        layout.tab(Tab::Breach).unwrap(),
        PhysicalSize {
            width: 1280,
            height: 720,
        },
        false,
        &config,
    );
    let items = [("breach splinter".into(), 3), ("breachstone".into(), 30)].into();
    let frame = view::frame(Scene {
        open: &open,
        profiles: &config.profiles,
        mode: Mode::Prices(Some(1)),
        bookmarks: Some(Bookmarks {
            set: 0,
            items: &items,
        }),
        hover: None,
        league: Default::default(),
        settings: &StashNinjaSettings {
            font_size: 48,
            ..Default::default()
        },
        app_font: 14,
        prices: &|id| {
            let chaos = match id {
                "breachstone" => 40.,
                "breach-splinter" => 0.5,
                _ => return Ok(Price::default()),
            };
            Ok(Price {
                units: [Some(chaos), None, None],
                ..Default::default()
            })
        },
        names: &str::to_owned,
    });
    let panel = frame.bookmarks.as_ref().unwrap();
    assert_eq!(panel.rows[0].price, "1.5 ");
    assert_eq!(panel.rows[1].price, "1200 ");
    assert_eq!(panel.total.as_deref(), Some("1201.5 "));
    let action = panel.regex.unwrap();
    assert_eq!(action.x, panel.x);
    assert!(action.x + action.width < panel.x + panel.width - panel.price_width);
    let top = panel.y as f32;
    let left = (panel.x + panel.width - panel.price_width) as f32 + theme::BORDER_WIDTH;
    let mut cx = app.add_empty_window();
    let size = gpui::size(px(1280.), px(720.));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size);
    cx.draw(Default::default(), size, |_, cx| {
        div()
            .size_full()
            .font(gpui::font("Courier New"))
            .underline()
            .child(cx.new(|_| View {
                on_copied: None,
                frame,
                scale: 1.,
            }))
    });
    let lines = cx.update(|window, _| window.painted_underlines());
    let mut prices = lines
        .iter()
        .filter(|line| line.content_mask.bounds.left().0 == left && line.bounds.top().0 >= top)
        .collect::<Vec<_>>();
    prices.sort_by_key(|line| line.bounds.top().0 as i32);
    assert_eq!(prices.len(), 3);
    for line in &prices {
        assert!(line.bounds.left() >= line.content_mask.bounds.left());
        assert!(line.bounds.right() <= line.content_mask.bounds.right());
    }
    let labels = lines
        .iter()
        .filter(|line| {
            line.content_mask.bounds.right().0 == left - 2. * theme::BORDER_WIDTH
                && line.bounds.top().0 >= top
        })
        .collect::<Vec<_>>();
    assert_eq!(labels.len(), 3);
    assert!(
        labels
            .iter()
            .any(|line| line.bounds.top().0 >= action.y as f32)
    );
    for line in labels {
        assert!(line.bounds.left() >= line.content_mask.bounds.left());
        assert!(line.bounds.right() <= line.content_mask.bounds.right());
    }
    // '1.5 '와 '1200 '은 원래 크기를 유지하고, 긴 합계만 테두리 안쪽을 채운다.
    assert_eq!(prices[0].bounds.size.width.0, 108.);
    assert_eq!(prices[1].bounds.size.width.0, 135.);
    assert_eq!(
        prices[2].bounds.size.width,
        prices[2].content_mask.bounds.size.width
    );
}

#[cfg(test)]
fn test_frame() -> Frame {
    Frame {
        badges: vec![],
        buttons: vec![],
        profiles: vec![],
        league: Default::default(),
        detail: None,
        bookmarks: Some(BookmarkPanel {
            unit: Unit::Chaos,
            x: 0,
            y: 0,
            width: 200,
            set: 1,
            rows: Default::default(),
            price_width: 40,
            total: None,
            regex: Some(Rect {
                x: 10,
                y: 20,
                width: 80,
                height: 24,
            }),
        }),
        profile_bar: (333, 780),
        profile_column: 66,
        font: 14.,
        text_color: None,
        fill_color: None,
        bookmark_text_color: None,
        bookmark_fill_color: None,
    }
}

#[cfg(test)]
#[gpui::test]
fn league_line_uses_selected_font(app: &mut gpui::TestAppContext) {
    use gpui::PlatformTextSystem;

    theme::install_test_theme(app, "Gulim", 14);
    // GPUI의 NoopTextSystem은 모든 글꼴에 같은 ID를 주므로 리그 줄만 그린다.
    let _window = OverlayWindow::test_window(
        app,
        WindowTheme::Overlay(OverlayKind::PriceCheck),
        View {
            on_copied: None,
            frame: Frame {
                bookmarks: None,
                league: exile_core::stash_ninja::PriceCache::default().league_line(
                    exile_core::stash_ninja::GroupId::Runes,
                    "Mirage",
                    0,
                ),
                ..test_frame()
            },
            scale: 1.,
        },
    );
    let id = gpui::NoopTextSystem.font_id(&gpui::font("Gulim")).unwrap();
    let font = app.read(|cx| cx.text_system().get_font_for_id(id));
    assert_eq!(
        font.map(|font| font.family),
        Some("Gulim".into()),
        "보관함 시세의 리그 줄에 설정에서 고른 글꼴을 써야 한다"
    );
}

#[cfg(test)]
#[gpui::test]
fn stationary_stash_window_updates_league_age(app: &mut gpui::TestAppContext) {
    use exile_core::stash_ninja::{GroupId, Price, PriceCache};
    use std::{cell::Cell, rc::Rc};

    app.update(|cx| cx.set_global(super::fonts::resolve_theme(&Default::default(), &[])));
    let now = Rc::new(Cell::new(159));
    let mut prices = PriceCache::default();
    prices.store(
        GroupId::Runes,
        "Mirage",
        100,
        [(
            "test-price".into(),
            Price {
                name: String::new(),
                units: [Some(1.); 3],
                trend: vec![],
            },
        )]
        .into(),
    );
    let mut frame = test_frame();
    frame.league = prices.league_line(GroupId::Runes, "Mirage", now.get());
    let mut cx = app.to_async();
    let source = Rc::clone(&now);
    let reads = Rc::new(Cell::new(0));
    let clock_reads = Rc::clone(&reads);
    let overlay = OverlayWindow::test_window(
        app,
        WindowTheme::Overlay(OverlayKind::PriceCheck),
        View {
            on_copied: None,
            frame,
            scale: 1.,
        },
    );
    let window = StashNinjaWindow::new(overlay, &mut cx, move || {
        clock_reads.set(clock_reads.get() + 1);
        source.get()
    });

    assert!(window.button_surface().is_none());
    app.run_until_parked();
    let handle = window.window.handle();
    let view = handle.root(&mut cx).unwrap();
    let ticks = Rc::new(Cell::new(0));
    let notifications = Rc::clone(&ticks);
    let _subscription = app.update(|cx| {
        cx.observe(&view, move |_, _| {
            notifications.set(notifications.get() + 1);
        })
    });
    drop(view);
    let label = || {
        handle
            .read_with(&cx, |view, _| view.frame.league.text.clone())
            .unwrap()
    };
    assert_eq!(label(), "Mirage(방금)");
    now.set(160);
    app.advance_clock(Duration::from_secs(1));
    app.run_until_parked();
    assert_eq!(label(), "Mirage(1분 전)");
    assert_eq!(ticks.get(), 1);
    now.set(161);
    app.advance_clock(Duration::from_secs(1));
    app.run_until_parked();
    assert_eq!(ticks.get(), 1);

    let total_reads = reads.get();
    window.close(&mut cx);
    now.set(220);
    app.advance_clock(Duration::from_secs(60));
    app.run_until_parked();
    assert_eq!(reads.get(), total_reads);
}

#[cfg(test)]
#[test]
fn window_takes_the_mouse_only_over_the_regex_box() {
    let mut app = gpui::TestAppContext::single();
    theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
    let (_, mut cx) = app.add_window_view(|_, _| View {
        frame: test_frame(),
        scale: 1.,
        on_copied: None,
    });
    cx.run_until_parked_with_frame();
    let cell = cx.debug_bounds("stash-regex").unwrap();
    let at = |x| gpui::point(px(x), px(21.));
    assert!(!cell.contains(&at(9.)));
    assert!(cell.contains(&at(10.)));
    cx.simulate_mouse_down(at(11.), gpui::MouseButton::Left, gpui::Modifiers::default());
    cx.simulate_mouse_move(
        at(200.),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        at(200.),
        gpui::MouseButton::Left,
        gpui::Modifiers::default(),
    );
    cx.run_frame();
    assert!(!cell.contains(&at(200.)));
    assert_eq!(cx.debug_bounds("stash-regex"), Some(cell));
}

#[cfg(test)]
#[test]
fn redraw_removes_old_regex_copy_target() {
    let mut app = gpui::TestAppContext::single();
    theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
    let (view, ref mut cx) = app.add_window_view(|_, _| View {
        frame: test_frame(),
        scale: 1.,
        on_copied: None,
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("stash-regex").is_some());
    view.update(cx, |view, cx| {
        view.frame.bookmarks = None;
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("stash-regex").is_none());
}

#[cfg(all(test, windows))]
#[gpui::test]
async fn regex_has_a_native_target_before_the_first_poll(app: &mut gpui::TestAppContext) {
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let mut cx = app.to_async();
    let native = crate::overlay::TestHwnd::hidden();
    let rect = PhysicalRect {
        x: 20,
        y: 30,
        width: 400,
        height: 300,
    };
    let window = OverlayWindow::open_async_test_window(
        &mut cx,
        WindowTheme::Overlay(OverlayKind::PriceCheck),
        |_, _| View {
            frame: test_frame(),
            scale: 1.,
            on_copied: Some(Arc::new(|_| {})),
        },
    )
    .await
    .unwrap()
    .with_test_hwnd(native.hwnd());
    let target = crate::overlay::TestHwnd::hidden();
    let sheet = crate::overlay::TestHwnd::hidden();
    exile_platform::window::adopt(
        sheet.hwnd(),
        WindowMode::Interactive,
        Some(SurfaceKind::CheatSheet),
    )
    .unwrap();
    exile_platform::window::try_show(sheet.hwnd()).unwrap();
    // 게임으로 돌아와 다시 띄운 때처럼, 먼저 떠 있던 순서를 잇는다.
    let raised = Some(0);
    let mut window = StashNinjaWindow::new(window, &mut cx, poe_ninja::unix)
        .show(
            &mut cx,
            rect,
            raised,
            || true,
            async |cx, _, button| {
                assert!(
                    !native.is_visible(),
                    "정규식 창 준비 중에 시세 창이 먼저 보인다"
                );
                Ok(OverlayWindow::open_async_test_window(
                    cx,
                    WindowTheme::Overlay(OverlayKind::PriceCheck),
                    move |_, _| button,
                )
                .await?
                .with_test_hwnd(target.hwnd()))
            },
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(app.windows().len(), 2, "정규식 칸 전용 입력 창");
    assert!(native.is_visible() && target.is_visible());
    let main = window.surface().unwrap();
    assert_eq!(main.rect, rect);
    assert!(!main.interactive);
    let button = window.button_surface().unwrap();
    assert!(button.interactive);
    assert!(
        target.is_behind(&sheet),
        "뒤에 연 치트시트가 정규식 칸을 가린다"
    );
    assert!(native.is_behind(&target));
    let scene = exile_core::input::scene::Scene::new(vec![main, button]);
    assert_eq!(scene.escape(false), Some(main.id));
    assert_eq!(
        button.rect,
        PhysicalRect {
            x: 30,
            y: 50,
            width: 80,
            height: 24
        }
    );
    for (x, inside) in [
        (29, false),
        (30, true),
        (31, true),
        (109, true),
        (110, false),
        (220, false),
    ] {
        assert_eq!(
            button
                .rect
                .contains(exile_core::geometry::PhysicalPoint { x, y: 51 }),
            inside
        );
    }
    let mut frame = test_frame();
    frame.bookmarks = None;
    window.update(&mut cx, frame, || true).await;
    assert!(window.button_surface().is_none());
    assert_eq!(app.windows().len(), 1);
    window.close(&mut cx);
    assert!(app.windows().is_empty());
}

#[cfg(all(test, windows))]
#[gpui::test]
async fn stash_window_shows_only_at_the_requested_rect_in_foreground(
    app: &mut gpui::TestAppContext,
) {
    app.update(|cx| cx.set_global(super::fonts::resolve_theme(&Default::default(), &[])));
    let mut cx = app.to_async();
    let rect = PhysicalRect {
        x: 0,
        y: 0,
        width: 8,
        height: 8,
    };
    // Win32의 너비는 부호 있는 정수라 이 크기로는 두 번 모두 배치되지 않는다.
    let unplaceable = PhysicalRect {
        width: u32::MAX,
        ..rect
    };
    for (client, foreground, expected) in [
        (rect, true, Some(true)),
        (unplaceable, true, None),
        (rect, false, Some(false)),
    ] {
        let native = crate::overlay::TestHwnd::hidden();
        let window = OverlayWindow::open_async_test_window(
            &mut cx,
            WindowTheme::Overlay(OverlayKind::PriceCheck),
            |_, _| View {
                on_copied: None,
                frame: test_frame(),
                scale: 1.,
            },
        )
        .await
        .unwrap()
        .with_test_hwnd(native.hwnd());
        let shown = StashNinjaWindow::new(window, &mut cx, poe_ninja::unix)
            .show(&mut cx, client, None, || foreground, RegexButton::open)
            .await;

        let visible = native.is_visible();
        assert_eq!(shown.as_ref().map(|window| window.is_some()).ok(), expected);
        assert_eq!(visible, expected == Some(true));
        assert_eq!(app.windows().len(), usize::from(visible));
        if let Ok(Some(window)) = shown {
            window.close(&mut cx);
        }
    }
}

#[cfg(test)]
#[gpui::test]
fn quick_regex_click_copies_the_visible_set_once(app: &mut gpui::TestAppContext) {
    use exile_core::stash_ninja::view::BookmarkRow;

    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let row = |name: &str| BookmarkRow {
        name: name.into(),
        label: format!("2x {name}"),
        price: String::new(),
        hovered: false,
    };
    let mut frame = test_frame();
    let panel = frame.bookmarks.as_mut().unwrap();
    panel.set = 3;
    panel.rows = [row("견본 오브"), row("견본 조각")].into();
    panel.regex.as_mut().unwrap().y = 60;
    let (tx, rx) = async_channel::unbounded();
    app.update(|cx| {
        cx.set_global(TextInputClipboard::new(
            || panic!("unexpected clipboard read"),
            move |text| {
                tx.try_send(text).unwrap();
                async { Some(1) }
            },
        ));
    });
    let (done, results) = async_channel::unbounded();
    let button = View {
        frame,
        scale: 1.,
        on_copied: Some(Arc::new(move |ok| done.try_send(ok).unwrap())),
    }
    .button()
    .unwrap();
    let overlay =
        OverlayWindow::test_window(app, WindowTheme::Overlay(OverlayKind::PriceCheck), button);
    let handle = overlay.handle();
    let mut cx = gpui::VisualTestContext::from_window(*handle, app);
    cx.run_until_parked_with_frame();
    let cell = cx.debug_bounds("stash-regex").unwrap();
    // 새 묶음을 아직 그리지 않았다. 화면에 남은 칸을 누르면 그 칸의 목록이 복사된다.
    handle
        .update(app, |view, _, _| {
            view.rows = [row("다른 오브"), row("다른 조각")].into();
        })
        .unwrap();
    cx.update(|window, cx| {
        let position = cell.center();
        window.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        window.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    });

    app.run_until_parked();
    assert_eq!(rx.try_recv().unwrap(), "^(견본.오브|견본.조각)$");
    assert_eq!(results.try_recv(), Ok(true));
    assert!(rx.is_empty());
    assert!(results.is_empty());
}

#[cfg(test)]
#[test]
fn the_regex_box_fills_under_the_pointer() {
    let mut app = gpui::TestAppContext::single();
    theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
    let (_, ref mut cx) = app.add_window_view(|_, _| View {
        on_copied: None,
        frame: Frame {
            bookmark_fill_color: Some(0x336699),
            ..test_frame()
        },
        scale: 1.,
    });
    cx.run_until_parked_with_frame();
    let bounds = cx.debug_bounds("stash-regex").unwrap();
    let fill = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, _| {
            let scaled = bounds.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.bounds == scaled)
                .filter_map(|quad| quad.background.as_solid())
                .collect::<Vec<_>>()
        })
    };
    let rest = fill(cx);
    cx.simulate_mouse_move(bounds.center(), None, gpui::Modifiers::default());
    cx.run_until_parked_with_frame();
    assert_ne!(fill(cx), rest);
    cx.simulate_mouse_move(
        gpui::point(px(200.), px(200.)),
        None,
        gpui::Modifiers::default(),
    );
    cx.run_until_parked_with_frame();
    assert_eq!(fill(cx), rest);
}

/// `tests/ui_shots.rs`가 게임 없이 그리는 창고 시세.
#[cfg(debug_assertions)]
pub fn gallery(frame: Frame) -> impl Render + use<> {
    View {
        on_copied: None,
        frame,
        scale: 1.,
    }
}
