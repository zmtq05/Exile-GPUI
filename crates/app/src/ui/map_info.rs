use std::{cell::Cell, rc::Rc};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, physical_height_ceil},
    item_text::Rarity,
    map_info::{MapReport, MatchedMod, ModDanger},
};
use exile_platform::{
    hook::HookHandle,
    window::{self, WindowMode},
};
use gpui::{
    AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, MouseButton, Point, Render, Rgba,
    ScrollHandle, SharedString, Subscription, Window, WindowId, div, prelude::*,
};

use super::{
    scrollbar::vertical_scrollbar_in_gutter,
    theme::{self, ButtonKind, Theme},
};
use crate::overlay::{
    OverlayWindow, adopt_overlay, gem_links_rect, open_hidden_overlay, place_overlay_and_measure,
};

pub(super) fn action_button(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let selected = kind == ButtonKind::Primary;
    theme::settings_button(label, kind, theme, scale)
        .px(theme.px(9., scale))
        .py(theme.px(3., scale))
        .rounded(theme.px(theme::CONTROL_RADIUS, scale))
        .border(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(if selected {
            theme::ACCENT
        } else {
            theme::LINE_STRONG
        })
        .bg(if selected { theme::ACCENT } else { theme::FILL })
        .when(selected, |btn| {
            btn.text_color(theme::INK).font_weight(FontWeight::BOLD)
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapInfoEvent {
    Close,
    OpenItemLinks,
    Copy,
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

fn tag(
    label: impl Into<SharedString>,
    color: Rgba,
    bg: Rgba,
    border: Rgba,
    theme: &Theme,
    scale: f32,
) -> Div {
    theme::ledger_tag(label, color, bg, border, theme, scale)
}

pub fn map_summary(report: &MapReport) -> String {
    let mut title = report.title.clone();
    if let Some(tier) = report.tier {
        title.push_str(&format!(" T{tier}"));
    }
    let mut lines = vec![title];
    let stats = [
        ("수량", report.quantity),
        ("희귀도", report.rarity),
        ("무리", report.pack_size),
        ("아틀라스 획득물", report.atlas_loot),
    ]
    .into_iter()
    .filter_map(|(label, value)| value.map(|v| format!("{label} {v:+}%")))
    .collect::<Vec<_>>();
    if !stats.is_empty() {
        lines.push(stats.join(" · "));
    }
    for (danger, label) in [(ModDanger::Critical, "치명적"), (ModDanger::Warn, "주의")] {
        let mods = report
            .mods
            .iter()
            .filter(|m| m.danger == danger)
            .map(|m| m.label)
            .collect::<Vec<_>>();
        if !mods.is_empty() {
            lines.push(format!("{label}: {}", mods.join(", ")));
        }
    }
    if report.is_uncertain() {
        lines.push("위험도 미확인".into());
    }
    lines.join("\n")
}

fn stat_cell(
    label: &'static str,
    short_label: &'static str,
    value: Option<i32>,
    highlight: bool,
    first: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let selector = value.map_or_else(
        || format!("{label} —"),
        |value| format!("{label} {value:+}%"),
    );
    let unit = value.map(|_| "%");
    let number = value.map_or_else(|| "—".into(), |value| format!("{value:+}"));
    div()
        .debug_selector(move || selector.clone())
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .px(theme.px(6., scale))
        .py(theme.px(5., scale))
        .when(!first, |cell| {
            cell.border_l(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::LINE)
        })
        .child(theme::stat_value(number, unit, highlight, theme, scale))
        .child(
            div()
                .text_size(theme.px(11., scale))
                .line_height(theme.px(14., scale))
                .text_color(theme::DIM_TEXT)
                .child(short_label),
        )
}

fn mod_row(modifier: &MatchedMod, theme: &Theme, scale: f32) -> Div {
    let danger = modifier.danger;
    let (rail, sev_label, sev_color, bg, border) = match danger {
        ModDanger::Critical => (
            theme::DANGER,
            "치명적",
            theme::DANGER,
            theme::DANGER_BG,
            theme::DANGER_BORDER,
        ),
        ModDanger::Warn => (
            theme::WARNING,
            "주의",
            theme::WARNING,
            theme::FILL,
            theme::LINE,
        ),
        ModDanger::Info => (theme::INFO, "참고", theme::INFO, theme::FILL, theme::LINE),
        ModDanger::Safe => (
            theme::DIM_TEXT,
            "무해",
            theme::DIM_TEXT,
            theme::FILL,
            theme::LINE,
        ),
    };
    let id = modifier.id;
    let cat_label = modifier.category.label();
    div()
        .debug_selector(move || format!("map-info-mod-{danger:?}-{id}"))
        .relative()
        .overflow_hidden()
        .flex()
        .items_start()
        .gap(theme.px(10., scale))
        .mb(theme.px(4., scale))
        .px(theme.px(12., scale))
        .py(theme.px(10., scale))
        .rounded(theme.px(8., scale))
        .bg(bg)
        .border(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(border)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(theme.px(3., scale))
                .bg(rail),
        )
        .child(
            div()
                .w(theme.px(46., scale))
                .flex_shrink_0()
                .pt(theme.px(1., scale))
                .text_size(theme.px(10.5, scale))
                .line_height(theme.px(15., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(sev_color)
                .child(sev_label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::BONE)
                        .text_size(theme.px(14., scale))
                        .child(modifier.label),
                )
                .child(
                    div()
                        .debug_selector(move || format!("map-info-mod-raw-{id}"))
                        .text_size(theme.px(11.5, scale))
                        .line_height(theme.px(15., scale))
                        .text_color(theme::BODY_TEXT)
                        .child(modifier.raw_line.clone()),
                ),
        )
        .child(
            div()
                .debug_selector(move || cat_label.to_owned())
                .flex_shrink_0()
                .pt(theme.px(1., scale))
                .text_size(theme.px(11., scale))
                .text_color(theme::DIM_TEXT)
                .child(cat_label),
        )
}

impl Render for MapInfoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let report = &self.report;
        let critical = report.critical_count();
        let warn = report.warn_count();
        let metric_values = [
            ("수량", "아이템 수량", report.quantity, true),
            ("희귀도", "아이템 희귀도", report.rarity, false),
            ("무리 규모", "몬스터 무리 규모", report.pack_size, false),
            (
                "아틀라스 획득물",
                "아틀라스 획득물",
                report.atlas_loot,
                false,
            ),
        ];

        let has_danger = critical > 0 || warn > 0;
        let can_filter_mods = has_danger && critical + warn < report.mods.len();
        let compact = can_filter_mods && !self.show_all_mods;
        let uncertain = report.is_uncertain();
        let risk = div()
            .debug_selector(|| "map-info-risk".into())
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap(theme.px(8., scale))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(theme.px(12., scale))
                    .text_size(theme.px(12., scale))
                    .children(
                        [
                            ("치명적", critical, theme::DANGER),
                            ("주의", warn, theme::WARNING),
                            ("무해", report.safe_count(), theme::BONE),
                        ]
                        .into_iter()
                        .map(|(label, count, color)| {
                            div()
                                .debug_selector(move || format!("{label} {count}"))
                                .flex()
                                .items_baseline()
                                .gap(theme.px(3., scale))
                                .child(
                                    div()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(color)
                                        .child(count.to_string()),
                                )
                                .child(div().text_color(theme::BODY_TEXT).child(label))
                        }),
                    )
                    .when(uncertain, |counts| {
                        counts.child(
                            div()
                                .debug_selector(|| "위험도 미확인".into())
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::WARNING)
                                .child("위험도 미확인"),
                        )
                    }),
            )
            .when(can_filter_mods, |risk| {
                let label: SharedString = if compact {
                    format!("모든 모드 ({})", report.mods.len()).into()
                } else {
                    "위험 모드만".into()
                };
                risk.child(
                    action_button(label.clone(), ButtonKind::Normal, theme, scale)
                        .text_size(theme.px(11.5, scale))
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

        let header = theme::ledger_header_sub("04", "지도 정보", None, theme, scale)
            .child(div().flex_1())
            .child(
                theme::header_close(theme, scale)
                    .id("map-info-close")
                    .debug_selector(|| "map-info-close".into())
                    .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                        if is_left_click(event) {
                            cx.emit(MapInfoEvent::Close);
                        }
                    })),
            );

        let rarity = match report.item_rarity.as_ref() {
            Some(Rarity::Rare) => Some("희귀 지도"),
            Some(Rarity::Magic) => Some("마법 지도"),
            Some(Rarity::Normal) => Some("일반 지도"),
            Some(Rarity::Unique) => Some("고유 지도"),
            _ => None,
        };
        let lines = (!report.unidentified || report.explicit_lines > 0)
            .then(|| format!("속성 {}줄", report.explicit_lines));
        let subtitle = rarity
            .into_iter()
            .chain(lines.as_deref())
            .collect::<Vec<_>>()
            .join(" · ");
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(theme.px(12., scale))
            .py(theme.px(7., scale))
            .gap(theme.px(6., scale))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .flex_wrap()
                    .gap(theme.px(6., scale))
                    .child(
                        div()
                            .debug_selector(|| "map-info-title".into())
                            .font_weight(FontWeight::BOLD)
                            .text_size(theme.px(20., scale))
                            .line_height(theme.px(24., scale))
                            .text_color(theme::BONE)
                            .child(report.title.clone()),
                    )
                    .when_some(report.tier, |row, tier| {
                        row.child(tag(
                            format!("T{tier}"),
                            theme::ACCENT,
                            theme::ACCENT_BG,
                            theme::ACCENT_BORDER,
                            theme,
                            scale,
                        ))
                    })
                    .when(report.corrupted, |row| {
                        row.child(tag(
                            "타락",
                            theme::DANGER,
                            theme::DANGER_BG,
                            theme::DANGER_BORDER,
                            theme,
                            scale,
                        ))
                    })
                    .when(report.unidentified, |row| {
                        row.child(tag(
                            "미확인",
                            theme::WARNING,
                            theme::WARNING_BG,
                            theme::WARNING_BORDER,
                            theme,
                            scale,
                        ))
                    }),
            )
            .when(!subtitle.is_empty(), |body| {
                body.child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.px(11., scale))
                        .text_color(theme::DIM_TEXT)
                        .child(subtitle),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .rounded(theme.px(8., scale))
                    .border(theme::px(theme::BORDER_WIDTH, scale))
                    .border_color(theme::LINE)
                    .overflow_hidden()
                    .children(
                        metric_values
                            .into_iter()
                            .take(if report.atlas_loot.is_some() { 4 } else { 3 })
                            .enumerate()
                            .map(|(idx, (label, short, value, hi))| {
                                stat_cell(label, short, value, hi, idx == 0, theme, scale)
                            }),
                    ),
            )
            .child(risk)
            .when(uncertain, |body| {
                body.child(
                    div()
                        .debug_selector(|| "map-info-uncertain".into())
                        .flex_shrink_0()
                        .px(theme.px(10., scale))
                        .py(theme.px(6., scale))
                        .rounded(theme.px(6., scale))
                        .bg(theme::WARNING_BG)
                        .border(theme::px(theme::BORDER_WIDTH, scale))
                        .border_color(theme::WARNING_BORDER)
                        .text_size(theme.px(12., scale))
                        .text_color(theme::WARNING_TEXT)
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
                |body| {
                    body.child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .child(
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
                                                .px(theme.px(6., scale))
                                                .py(theme.px(3., scale))
                                                .text_size(theme.px(12., scale))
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
                            .child(vertical_scrollbar_in_gutter(
                                &self.scroll,
                                "map-info",
                                scale,
                            )),
                    )
                },
            );

        let panel = theme::panel_frame(theme, scale)
            .gap_0()
            .overflow_hidden()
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
            .child(header)
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .flex_wrap()
                    .justify_end()
                    .px(theme.px(12., scale))
                    .py(theme.px(6., scale))
                    .border_t(theme::px(theme::BORDER_WIDTH, scale))
                    .border_color(theme::LINE)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .items_center()
                            .gap(theme.px(5., scale))
                            .text_size(theme.px(11., scale))
                            .text_color(theme::DIM_TEXT)
                            .child(theme::key_combo("Esc", true, theme, scale))
                            .child("닫기"),
                    )
                    .child(
                        theme::button("복사", ButtonKind::Normal, theme, scale)
                            .h(theme.px(26., scale))
                            .px(theme.px(8., scale))
                            .text_size(theme.px(11.5, scale))
                            .id("map-info-copy")
                            .debug_selector(|| "map-info-copy".into())
                            .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                                if is_left_click(event) {
                                    cx.emit(MapInfoEvent::Copy);
                                }
                            })),
                    )
                    .when(self.has_item_links, |footer| {
                        footer.child(
                            theme::button("아이템 링크 열기 ↗", ButtonKind::Primary, theme, scale)
                                .h(theme.px(26., scale))
                                .px(theme.px(8., scale))
                                .text_size(theme.px(11.5, scale))
                                .id("map-info-item-links")
                                .debug_selector(|| "map-info-item-links".into())
                                .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                                    if is_left_click(event) {
                                        cx.emit(MapInfoEvent::OpenItemLinks);
                                    }
                                })),
                        )
                    }),
            );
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
    pub(crate) fn summary(&self, cx: &mut AsyncApp) -> Option<String> {
        self.window
            .handle()
            .update(cx, |view, _, _| map_summary(&view.report))
            .ok()
    }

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
