use std::{cell::Cell, rc::Rc};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, physical_height_ceil},
    map_info::{MapReport, MatchedMod, ModDanger},
};
use exile_platform::{
    hook::HookHandle,
    window::{self, WindowMode},
};
use gpui::{
    AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, MouseButton, Pixels, Point,
    Render, Rgba, ScrollHandle, SharedString, Stateful, Subscription, Window, WindowId, div, point,
    prelude::*, px, rgb,
};

use super::theme::{self, ButtonKind, Theme};
use crate::overlay::{
    OverlayWindow, adopt_overlay, gem_links_rect, open_hidden_overlay, place_overlay_and_measure,
};

const CRITICAL: Rgba = Rgba {
    r: 1.,
    g: 0.44,
    b: 0.41,
    a: 1.,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapInfoEvent {
    Close,
    OpenItemLinks,
}

pub struct MapInfoView {
    report: MapReport,
    has_item_links: bool,
    show_all_mods: bool,
    scroll: ScrollHandle,
    limits: Option<(u32, u32)>,
    measured: Rc<Cell<u32>>,
}

impl MapInfoView {
    pub fn new(report: MapReport, has_item_links: bool) -> Self {
        Self {
            report,
            has_item_links,
            show_all_mods: false,
            scroll: ScrollHandle::new(),
            limits: None,
            measured: Rc::default(),
        }
    }
}

impl EventEmitter<MapInfoEvent> for MapInfoView {}

fn badge(label: impl Into<SharedString>, color: Rgba, theme: &Theme, scale: f32) -> Div {
    let label = label.into();
    div()
        .debug_selector({
            let label = label.clone();
            move || label.to_string()
        })
        .max_w_full()
        .px(theme.px(5., scale))
        .rounded(theme.px(3., scale))
        .border(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(theme::BUTTON_BORDER)
        .text_color(color)
        .child(label)
}

fn mod_row(modifier: &MatchedMod, theme: &Theme, scale: f32) -> Div {
    let danger = modifier.danger;
    let color = match danger {
        ModDanger::Critical => CRITICAL,
        ModDanger::Warn => theme::WARNING,
        ModDanger::Info => theme::ACCENT_TEXT,
        ModDanger::Safe => theme::MUTED_TEXT,
    };
    let id = modifier.id;
    div()
        .debug_selector(move || format!("map-info-mod-{danger:?}-{id}"))
        .flex()
        .items_start()
        .gap(theme.px(6., scale))
        .border_t(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(rgb(0x3A3A3A))
        .py(theme.px(4., scale))
        .child(badge(modifier.category.label(), color, theme, scale).flex_shrink_0())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(color)
                        .child(modifier.label),
                )
                .child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .child(modifier.raw_line.clone()),
                ),
        )
}

impl Render for MapInfoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let report = &self.report;
        let critical = report.critical_count();
        let warn = report.warn_count();
        let properties = div()
            .flex()
            .flex_wrap()
            .gap(theme.px(4., scale))
            .when_some(report.tier, |row, tier| {
                row.child(badge(format!("T{tier}"), theme::ACCENT_TEXT, theme, scale))
            })
            .children(
                [
                    ("수량", report.quantity),
                    ("희귀도", report.rarity),
                    ("무리 규모", report.pack_size),
                    ("아틀라스 획득물", report.atlas_loot),
                ]
                .into_iter()
                .filter_map(|(label, value)| {
                    value.map(|value| {
                        badge(format!("{label} {value:+}%"), theme::TEXT, theme, scale)
                    })
                }),
            )
            .when(report.unidentified, |row| {
                row.child(badge("미확인", theme::WARNING, theme, scale))
            })
            .when(report.corrupted, |row| {
                row.child(badge("타락", CRITICAL, theme, scale))
            });

        let has_danger = critical > 0 || warn > 0;
        let can_filter_mods = has_danger && critical + warn < report.mods.len();
        let compact = can_filter_mods && !self.show_all_mods;
        let uncertain = report.is_uncertain();
        let risk = div()
            .debug_selector(|| "map-info-risk".into())
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .gap(theme.px(4., scale))
            .when(has_danger, |risk| {
                risk.child(badge(
                    format!("치명적 {critical}"),
                    if critical > 0 {
                        CRITICAL
                    } else {
                        theme::MUTED_TEXT
                    },
                    theme,
                    scale,
                ))
                .child(badge(
                    format!("주의 {warn}"),
                    if warn > 0 {
                        theme::WARNING
                    } else {
                        theme::MUTED_TEXT
                    },
                    theme,
                    scale,
                ))
            })
            .when(uncertain, |risk| {
                risk.child(badge("위험도 미확인", theme::WARNING, theme, scale))
            })
            .when(!has_danger && !uncertain, |risk| {
                risk.child(badge("위험 모드 없음", theme::TEXT, theme, scale))
            })
            .when(can_filter_mods, |risk| {
                let label: SharedString = if compact {
                    format!("모든 모드 ({})", report.mods.len()).into()
                } else {
                    "위험 모드만".into()
                };
                risk.child(
                    theme::settings_button(label.clone(), ButtonKind::Normal, theme, scale)
                        .id("map-info-toggle-mods")
                        .debug_selector(move || format!("map-info-toggle-mods:{label}"))
                        .on_click(cx.listener(|view, event: &ClickEvent, _, cx| {
                            if is_left_click(event) {
                                view.show_all_mods = !view.show_all_mods;
                                view.scroll.set_offset(Point::default());
                                cx.notify();
                            }
                        })),
                )
            });

        let panel = theme::panel(theme, scale)
            .debug_selector(|| "map-info-panel".into())
            .flex_shrink_0()
            .w_full()
            .max_h_full()
            .when_some(self.limits, |panel, (width, max_height)| {
                // Measure against the placement limit so expansion can outgrow the current window.
                panel
                    .w(theme::px(width as f32, scale))
                    .max_h(theme::px(max_height as f32, scale))
            })
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_start()
                    .gap(theme.px(6., scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .debug_selector(|| "map-info-title".into())
                                    .font_weight(FontWeight::BOLD)
                                    .child(report.title.clone()),
                            )
                            .child(properties),
                    )
                    .children(scroll_page_buttons(
                        &self.scroll,
                        "map-info",
                        theme,
                        scale,
                        cx,
                    ))
                    .child(
                        theme::settings_button("✕", ButtonKind::Normal, theme, scale)
                            .id("map-info-close")
                            .debug_selector(|| "map-info-close".into())
                            .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                                if is_left_click(event) {
                                    cx.emit(MapInfoEvent::Close);
                                }
                            })),
                    ),
            )
            .child(risk)
            .when(uncertain, |panel| {
                panel.child(
                    div()
                        .debug_selector(|| "map-info-uncertain".into())
                        .flex_shrink_0()
                        .text_color(theme::WARNING)
                        .when(report.unidentified, |warning| {
                            warning.child(div().child(
                                "미확인 지도: 모드가 보이지 않아 위험도를 판정할 수 없습니다",
                            ))
                        })
                        .when(!report.unknown_mods.is_empty(), |warning| {
                            warning.child(div().child(format!(
                                "인식하지 못한 모드 {}개 — 직접 확인하세요",
                                report.unknown_mods.len()
                            )))
                        }),
                )
            })
            .when(
                !report.mods.is_empty() || !report.unknown_mods.is_empty(),
                |panel| {
                    panel.child(
                        div()
                            .id("map-info-mods")
                            .debug_selector(|| "map-info-mods".into())
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .children(report.unknown_mods.iter().enumerate().map(
                                |(index, raw_line)| {
                                    div()
                                        .debug_selector(move || {
                                            format!("map-info-unknown-mod-{index}")
                                        })
                                        .text_color(theme::MUTED_TEXT)
                                        .truncate()
                                        .child(raw_line.replace(['\r', '\n'], " "))
                                },
                            ))
                            .children(
                                report
                                    .mods
                                    .iter()
                                    .filter(|modifier| {
                                        !compact
                                            || matches!(
                                                modifier.danger,
                                                ModDanger::Critical | ModDanger::Warn
                                            )
                                    })
                                    .map(|modifier| mod_row(modifier, theme, scale)),
                            ),
                    )
                },
            )
            .when(self.has_item_links, |panel| {
                panel.child(
                    theme::settings_button("아이템 링크 열기", ButtonKind::Primary, theme, scale)
                        .id("map-info-item-links")
                        .debug_selector(|| "map-info-item-links".into())
                        .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                            if is_left_click(event) {
                                cx.emit(MapInfoEvent::OpenItemLinks);
                            }
                        })),
                )
            });
        let measured = Rc::clone(&self.measured);
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_children_prepainted(move |bounds, _, _| {
                measured.set(physical_height_ceil(bounds[0].size.height.into(), scale));
            })
            .child(panel)
    }
}

pub(super) fn is_left_click(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Mouse(event)
        if event.down.button == MouseButton::Left && event.up.button == MouseButton::Left)
}

pub(super) fn page_offset(
    offset_y: Pixels,
    max_y: Pixels,
    viewport_h: Pixels,
    down: bool,
) -> Pixels {
    if max_y <= px(0.) || viewport_h <= px(0.) {
        return px(0.);
    }
    let step = viewport_h * 0.9;
    let next = if down {
        offset_y - step
    } else {
        offset_y + step
    };
    next.clamp(-max_y, px(0.))
}

pub(super) fn scroll_page_buttons<V: 'static>(
    handle: &ScrollHandle,
    prefix: &'static str,
    theme: &Theme,
    scale: f32,
    cx: &Context<V>,
) -> [Stateful<Div>; 2] {
    [(0usize, "▲", "up", false), (1, "▼", "down", true)].map(|(index, label, direction, down)| {
        let handle = handle.clone();
        theme::settings_button(label, ButtonKind::Normal, theme, scale)
            .id((prefix, index))
            .debug_selector(move || format!("{prefix}-page-{direction}"))
            .on_click(cx.listener(move |_, click: &ClickEvent, _, cx| {
                if is_left_click(click) {
                    let off = handle.offset();
                    let next_y = page_offset(
                        off.y,
                        handle.max_offset().y,
                        handle.bounds().size.height,
                        down,
                    );
                    handle.set_offset(point(off.x, next_y));
                    cx.notify();
                }
            }))
    })
}

pub(crate) enum MapInfoPlacement {
    Waiting,
    Shown,
    Unchanged,
}

pub(crate) struct MapInfoWindow {
    window: OverlayWindow<MapInfoView>,
    _subscription: Subscription,
    hook: Option<Rc<HookHandle>>,
    dismiss_id: u64,
    watch_armed: bool,
    measured: Rc<Cell<u32>>,
    font_size: u8,
    cursor: Option<PhysicalPoint>,
    limits: (u32, u32),
    placed: Option<PhysicalRect>,
}

fn max_height(font_size: u8) -> u32 {
    (480 * u32::from(font_size)).div_ceil(14)
}

impl MapInfoWindow {
    pub fn open(
        cx: &mut AsyncApp,
        mut view: MapInfoView,
        client: PhysicalRect,
        scale: f32,
        cursor: Option<PhysicalPoint>,
        hook: Option<Rc<HookHandle>>,
        mut on_event: impl FnMut(WindowId, MapInfoEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let measured = Rc::clone(&view.measured);
        let mut subscription = None;
        let (opened, font_size, limits) = cx.update(|cx| {
            let font_size = cx.global::<Theme>().font_size;
            let initial = gem_links_rect(client, font_size, max_height(font_size), cursor);
            let limits = (initial.width, initial.height);
            view.limits = Some(limits);
            open_hidden_overlay(cx, initial, scale, |window, cx| {
                let id = window.window_handle().window_id();
                subscription = Some(cx.subscribe(&cx.entity(), move |_, _, &event, _| {
                    on_event(id, event);
                }));
                view
            })
            .map(|opened| (opened, font_size, limits))
        })?;
        if let Err(error) = adopt_overlay(opened.hwnd(), WindowMode::Interactive) {
            opened.close(cx);
            return Err(error);
        }
        if measured.get() == 0 {
            opened.close(cx);
            anyhow::bail!("지도 정보 창의 내용 높이를 측정하지 못했습니다");
        }
        let dismiss_id = opened.handle().window_id().as_u64();
        if let Some(hook) = &hook {
            hook.prepare_item_menu(dismiss_id);
        }
        Ok(Self {
            window: opened,
            _subscription: subscription.expect("지도 정보 창 이벤트 구독"),
            hook,
            dismiss_id,
            watch_armed: false,
            measured,
            font_size,
            cursor,
            limits,
            placed: None,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub fn dismiss_id(&self) -> u64 {
        self.dismiss_id
    }

    pub fn place(
        &mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        foreground: impl Fn() -> bool,
    ) -> MapInfoPlacement {
        let rect = gem_links_rect(
            client,
            self.font_size,
            max_height(self.font_size),
            self.cursor,
        );
        let limits = (rect.width, rect.height);
        if self.limits != limits {
            self.limits = limits;
            let _ = self.window.handle().update(cx, |view, _, cx| {
                view.limits = Some(limits);
                cx.notify();
            });
        }
        let rect = gem_links_rect(
            client,
            self.font_size,
            self.measured.get().min(limits.1),
            self.cursor,
        );
        let hwnd = self.window.hwnd();
        let moved = self.placed != Some(rect);
        if rect.width == 0
            || rect.height == 0
            || (!moved && (self.watch_armed || self.hook.is_none()))
            || !foreground()
        {
            return MapInfoPlacement::Unchanged;
        }
        if let Some(hook) = &self.hook {
            if moved && self.watch_armed {
                // The hook has a single rectangle. Disarm it before moving the window.
                self.watch_armed = false;
                hook.clear_item_menu();
                hook.prepare_item_menu(self.dismiss_id);
            }
            match hook.item_menu_mouse_prepared(self.dismiss_id) {
                None => return MapInfoPlacement::Waiting,
                Some(false) => {
                    log::warn!("지도 정보 창 바깥 클릭 감시를 시작하지 못했습니다");
                    hook.clear_item_menu();
                    self.hook = None;
                }
                Some(true) => {}
            }
        }
        if place_overlay_and_measure(hwnd, rect) != Some(rect) || !foreground() {
            return MapInfoPlacement::Unchanged;
        }
        if let Some(hook) = &self.hook {
            hook.activate_item_menu(self.dismiss_id, rect);
            self.watch_armed = true;
        }
        if self.placed.replace(rect).is_none() {
            window::show(hwnd);
            MapInfoPlacement::Shown
        } else {
            MapInfoPlacement::Unchanged
        }
    }

    pub fn close(self, cx: &mut AsyncApp) {
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        if let Some(hook) = &self.hook {
            hook.clear_item_menu();
        }
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_offset_moves_by_ninety_percent_of_the_viewport() {
        assert_eq!(page_offset(px(-120.), px(400.), px(100.), true), px(-210.));
        assert_eq!(page_offset(px(-120.), px(400.), px(100.), false), px(-30.));
    }

    #[test]
    fn page_offset_clamps_to_the_scroll_range() {
        assert_eq!(page_offset(px(-10.), px(200.), px(100.), false), px(0.));
        assert_eq!(page_offset(px(-190.), px(200.), px(100.), true), px(-200.));
    }

    #[test]
    fn page_offset_returns_to_top_without_scrollable_content_or_viewport() {
        assert_eq!(page_offset(px(-20.), px(0.), px(100.), true), px(0.));
        assert_eq!(page_offset(px(-20.), px(200.), px(0.), false), px(0.));
    }
}
