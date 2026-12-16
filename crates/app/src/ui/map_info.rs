use std::{cell::Cell, rc::Rc};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, physical_height_ceil},
    item_text::Rarity,
    map_info::{MapInfoSettings, MapReport, MatchedMod, ModDanger},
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
    keep_all::keep_all,
    scrollbar::vertical_scrollbar_in_gutter,
    theme::{self, ButtonKind, StatTone, Theme},
};
use crate::copy::{action, feature, status};
use crate::overlay::{
    OverlayWindow, adopt_overlay, item_tooltip_rect, open_hidden_overlay, place_overlay_and_measure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapInfoEvent {
    Close,
    OpenItemLinks,
    Copy,
    Hover(Option<&'static str>),
    Rank(&'static str, Option<ModDanger>),
}

pub const MAP_RANK_DIGITS: u64 = u64::MAX >> 4;

pub const RANK_KEYS: [ModDanger; 4] = [
    ModDanger::Safe,
    ModDanger::Info,
    ModDanger::Warn,
    ModDanger::Critical,
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MapRollThresholds {
    pub min_quantity: u32,
    pub min_rarity: u32,
    pub min_pack_size: u32,
}

impl MapRollThresholds {
    pub fn from_settings(settings: &MapInfoSettings) -> Self {
        Self {
            min_quantity: settings.min_quantity,
            min_rarity: settings.min_rarity,
            min_pack_size: settings.min_pack_size,
        }
    }
}

pub struct MapInfoView {
    thresholds: MapRollThresholds,
    report: MapReport,
    has_item_links: bool,
    show_all_mods: bool,
    /// Row hover as GPUI reports it. It survives leaving the window, so `ranked` also
    /// requires the window to be hovered before number keys are taken.
    row_hover: Option<&'static str>,
    ranked: Option<&'static str>,
    scroll: ScrollHandle,
    limits: Option<(u32, u32)>,
    measured: Rc<Cell<u32>>,
}

impl MapInfoView {
    pub fn new(report: MapReport, has_item_links: bool) -> Self {
        Self {
            report,
            has_item_links,
            thresholds: MapRollThresholds::default(),
            show_all_mods: false,
            row_hover: None,
            ranked: None,
            scroll: ScrollHandle::new(),
            limits: None,
            measured: Rc::default(),
        }
    }
    pub fn with_thresholds(mut self, thresholds: MapRollThresholds) -> Self {
        self.thresholds = thresholds;
        self
    }

    fn hover(&mut self, id: &'static str, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.row_hover = Some(id);
        } else if self.row_hover == Some(id) {
            self.row_hover = None;
        } else {
            return;
        }
        cx.notify();
    }

    fn sync_ranked(&mut self, window: &Window, cx: &mut Context<Self>) {
        let ranked = self.row_hover.filter(|_| window.is_window_hovered());
        if self.ranked != ranked {
            self.ranked = ranked;
            cx.emit(MapInfoEvent::Hover(ranked));
        }
    }
}

impl EventEmitter<MapInfoEvent> for MapInfoView {}

fn tag(label: impl Into<SharedString>, color: Rgba, theme: &Theme, scale: f32) -> Div {
    theme::ledger_tag(label, color, theme, scale)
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
        lines.push(stats.join(" | "));
    }
    for (danger, label) in [
        (ModDanger::Critical, status::RISK_CRITICAL),
        (ModDanger::Warn, status::RISK_WARN),
    ] {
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
    threshold: u32,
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
    let (tone, state) = if threshold > 0 {
        if value.is_some_and(|v| v >= threshold as i32) {
            (StatTone::Met, Some("met"))
        } else {
            (StatTone::Below, Some("below"))
        }
    } else if first {
        (StatTone::Highlight, None)
    } else {
        (StatTone::Normal, None)
    };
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
        .child(
            theme::stat_value(
                number,
                unit,
                if matches!(tone, StatTone::Met) {
                    StatTone::Highlight
                } else {
                    tone
                },
                theme,
                scale,
            )
            .items_baseline()
            .when_some(state, |stat, state| {
                stat.debug_selector(move || format!("map-info-threshold-{label}-{state}"))
            }),
        )
        .child(
            div()
                .text_size(theme.px(theme::TEXT_SM, scale))
                .line_height(theme.px(14., scale))
                .text_color(theme::DIM_TEXT)
                .child(state.map_or_else(
                    || short_label.to_owned(),
                    |_| format!("{short_label} ≥{threshold}%"),
                )),
        )
}

fn mod_row(modifier: &MatchedMod, theme: &Theme, scale: f32) -> Div {
    let danger = modifier.danger;
    let (rail, sev_label, sev_color) = match danger {
        ModDanger::Critical => (theme::DANGER, status::RISK_CRITICAL, theme::DANGER),
        ModDanger::Warn => (theme::WARNING, status::RISK_WARN, theme::WARNING),
        ModDanger::Info => (theme::INFO, status::RISK_INFO, theme::INFO),
        ModDanger::Safe => (theme::DIM_TEXT, status::RISK_SAFE, theme::DIM_TEXT),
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
        .border_b(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(theme::LINE)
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
                .text_size(theme.px(theme::TEXT_XS, scale))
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
                        .text_size(theme.px(theme::FONT_SIZE, scale))
                        .child(keep_all(modifier.label)),
                )
                .child(
                    div()
                        .debug_selector(move || format!("map-info-mod-raw-{id}"))
                        .text_size(theme.px(theme::TEXT_MD, scale))
                        .line_height(theme.px(15., scale))
                        .text_color(theme::BODY_TEXT)
                        .child(keep_all(&modifier.raw_line)),
                ),
        )
        .child(
            div()
                .debug_selector(move || cat_label.to_owned())
                .flex_shrink_0()
                .pt(theme.px(1., scale))
                .text_size(theme.px(theme::TEXT_SM, scale))
                .text_color(theme::MUTED_TEXT)
                .child(cat_label),
        )
}

impl Render for MapInfoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Leaving the window refreshes it, so this also releases the keys then.
        self.sync_ranked(window, cx);
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let report = &self.report;
        let critical = report.critical_count();
        let warn = report.warn_count();
        let metric_values = [
            (
                "수량",
                "아이템 수량",
                report.quantity,
                self.thresholds.min_quantity,
            ),
            (
                "희귀도",
                "아이템 희귀도",
                report.rarity,
                self.thresholds.min_rarity,
            ),
            (
                "무리 규모",
                "몬스터 무리 규모",
                report.pack_size,
                self.thresholds.min_pack_size,
            ),
            ("아틀라스 획득물", "아틀라스 획득물", report.atlas_loot, 0),
        ];

        let has_danger = critical > 0 || warn > 0;
        let can_filter_mods = has_danger && critical + warn < report.mods.len();
        let compact = can_filter_mods && !self.show_all_mods;
        let (listed_mods, hidden_mods) = listed_mods(&report.mods, compact);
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
                    .text_size(theme.px(theme::TEXT_MD, scale))
                    .children(
                        [
                            (status::RISK_CRITICAL, critical, theme::DANGER),
                            (status::RISK_WARN, warn, theme::WARNING),
                            (status::RISK_SAFE, report.safe_count(), theme::BONE),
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
                    theme::button(label.clone(), ButtonKind::Normal, theme, scale)
                        .text_size(theme.px(theme::TEXT_MD, scale))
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

        let header = theme::overlay_header(feature::MAP_INFO, None, theme, scale)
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
            .join(" | ");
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
                            .text_size(theme.px(theme::TEXT_LG, scale))
                            .line_height(theme.px(24., scale))
                            .text_color(theme::BONE)
                            .child(report.title.clone()),
                    )
                    .when_some(report.tier, |row, tier| {
                        row.child(tag(format!("T{tier}"), theme::BONE, theme, scale))
                    })
                    .when(report.corrupted, |row| {
                        row.child(tag("타락", theme::DANGER, theme, scale))
                    })
                    .when(report.unidentified, |row| {
                        row.child(tag("미확인", theme::WARNING, theme, scale))
                    }),
            )
            .when(!subtitle.is_empty(), |body| {
                body.child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.px(theme::TEXT_SM, scale))
                        .text_color(theme::DIM_TEXT)
                        .child(subtitle),
                )
            })
            .child(
                div().flex().flex_shrink_0().children(
                    metric_values
                        .into_iter()
                        .take(if report.atlas_loot.is_some() { 4 } else { 3 })
                        .enumerate()
                        .map(|(idx, (label, short, value, threshold))| {
                            stat_cell(label, short, value, threshold, idx == 0, theme, scale)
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
                        .rounded(theme.px(theme::RADIUS, scale))
                        .bg(theme::WARNING_BG)
                        .text_size(theme.px(theme::TEXT_MD, scale))
                        .text_color(theme::WARNING_TEXT)
                        .when(report.unidentified, |warning| {
                            warning.child(div().child(
                                "미확인 지도: 모드가 보이지 않아 위험도를 판정할 수 없습니다",
                            ))
                        })
                        .when(!report.unknown_mods.is_empty(), |warning| {
                            warning.child(div().child(format!(
                                "인식하지 못한 모드가 {}개 있습니다. 직접 확인하세요",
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
                                                .text_size(theme.px(theme::TEXT_MD, scale))
                                                .text_color(theme::MUTED_TEXT)
                                                .child(raw_line.replace(['\r', '\n'], " "))
                                        },
                                    ))
                                    .children(listed_mods.into_iter().enumerate().map(
                                        |(index, modifier)| {
                                            let id = modifier.id;
                                            mod_row(modifier, theme, scale)
                                                .id(("map-info-mod", index))
                                                .on_hover(cx.listener(
                                                    move |view, hovered: &bool, _, cx| {
                                                        view.hover(id, *hovered, cx);
                                                    },
                                                ))
                                                .on_mouse_down(
                                                    MouseButton::Right,
                                                    cx.listener(move |_, _, _, cx| {
                                                        cx.emit(MapInfoEvent::Rank(id, None));
                                                    }),
                                                )
                                        },
                                    ))
                                    .when(hidden_mods > 0, |list| {
                                        list.child(
                                            div()
                                                .px(theme.px(6., scale))
                                                .py(theme.px(3., scale))
                                                .text_size(theme.px(theme::TEXT_MD, scale))
                                                .text_color(theme::MUTED_TEXT)
                                                .child(format!("모드 {hidden_mods}개 숨김")),
                                        )
                                    }),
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
                            .flex_1()
                            .debug_selector(|| "map-info-rank-hint".into())
                            .text_size(theme.px(theme::TEXT_SM, scale))
                            .text_color(theme::MUTED_TEXT)
                            .child("모드 위 1 무해 | 2 참고 | 3 주의 | 4 치명 | 우클릭 기본값"),
                    )
                    .child(
                        theme::button(action::COPY, ButtonKind::Normal, theme, scale)
                            .px(theme.px(8., scale))
                            .text_size(theme.px(theme::TEXT_MD, scale))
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
                            theme::button(
                                format!("아이템 링크 열기 {}", theme::glyph::EXTERNAL),
                                ButtonKind::Normal,
                                theme,
                                scale,
                            )
                            .px(theme.px(8., scale))
                            .text_size(theme.px(theme::TEXT_MD, scale))
                            .id("map-info-item-links")
                            .debug_selector(|| "map-info-item-links".into())
                            .on_click(cx.listener(
                                |_, event: &ClickEvent, _, cx| {
                                    if is_left_click(event) {
                                        cx.emit(MapInfoEvent::OpenItemLinks);
                                    }
                                },
                            )),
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

/// 목록에 그릴 모드와 숨긴 모드 수. 간략 보기에서는 치명·주의 모드만 그린다.
fn listed_mods(mods: &[MatchedMod], compact: bool) -> (Vec<&MatchedMod>, usize) {
    let listed: Vec<_> = mods
        .iter()
        .filter(|modifier| {
            !compact || matches!(modifier.danger, ModDanger::Critical | ModDanger::Warn)
        })
        .collect();
    let hidden = mods.len() - listed.len();
    (listed, hidden)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClickWatch {
    Unarmed,
    Armed,
    Off,
}

pub(crate) struct MapInfoWindow {
    window: OverlayWindow<MapInfoView>,
    _subscription: Subscription,
    hook: Option<Rc<HookHandle>>,
    rank_hover: Option<&'static str>,
    dismiss_id: u64,
    click_watch: ClickWatch,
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
            let initial = item_tooltip_rect(client, font_size, max_height(font_size), cursor);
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
            rank_hover: None,
            click_watch: if hook.is_some() {
                ClickWatch::Unarmed
            } else {
                ClickWatch::Off
            },
            hook,
            dismiss_id,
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

    pub(crate) fn rank_hover(&self) -> Option<&'static str> {
        self.rank_hover
    }

    pub(crate) fn hover_rank(&mut self, id: Option<&'static str>) {
        let was = std::mem::replace(&mut self.rank_hover, id);
        if let Some(hook) = &self.hook {
            if id.is_some() {
                hook.set_acquire_digits(RANK_KEYS.len() as u8, MAP_RANK_DIGITS);
            } else if was.is_some() {
                hook.set_acquire_digits(0, 0);
            }
        }
    }

    pub(crate) fn set_danger(&self, cx: &mut AsyncApp, id: &str, danger: ModDanger) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            if view.report.set_danger_in_place(id, danger) {
                cx.notify();
            }
        });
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
        // 젬 링크와 같은 아이템 툴팁 배치: 인벤토리 아이템이면 커서 왼쪽에 연다.
        let rect = item_tooltip_rect(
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
        let rect = item_tooltip_rect(
            client,
            self.font_size,
            self.measured.get().min(limits.1),
            self.cursor,
        );
        let hwnd = self.window.hwnd();
        let moved = self.placed != Some(rect);
        if rect.width == 0
            || rect.height == 0
            || (!moved && self.click_watch != ClickWatch::Unarmed)
            || !foreground()
        {
            return MapInfoPlacement::Unchanged;
        }
        if self.click_watch != ClickWatch::Off
            && let Some(hook) = &self.hook
        {
            if moved && self.click_watch == ClickWatch::Armed {
                // The hook has a single rectangle. Disarm it before moving the window.
                self.click_watch = ClickWatch::Unarmed;
                hook.clear_item_menu();
                hook.prepare_item_menu(self.dismiss_id);
            }
            match hook.item_menu_mouse_prepared(self.dismiss_id) {
                None => return MapInfoPlacement::Waiting,
                Some(false) => {
                    log::warn!("지도 정보 창 바깥 클릭 감시를 시작하지 못했습니다");
                    hook.clear_item_menu();
                    self.click_watch = ClickWatch::Off;
                }
                Some(true) => {}
            }
        }
        if place_overlay_and_measure(hwnd, rect) != Some(rect) || !foreground() {
            return MapInfoPlacement::Unchanged;
        }
        let first = self.placed.is_none();
        if first && let Err(error) = window::try_show(hwnd) {
            log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
            return MapInfoPlacement::Unchanged;
        }
        if self.click_watch != ClickWatch::Off
            && let Some(hook) = &self.hook
        {
            hook.activate_item_menu(self.dismiss_id, rect);
            self.click_watch = ClickWatch::Armed;
        }
        self.placed = Some(rect);
        if first {
            MapInfoPlacement::Shown
        } else {
            MapInfoPlacement::Unchanged
        }
    }

    pub fn close(mut self, cx: &mut AsyncApp) {
        self.hover_rank(None);
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        if self.click_watch != ClickWatch::Off
            && let Some(hook) = &self.hook
        {
            hook.clear_item_menu();
        }
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use exile_core::map_info::{MatchedMod, ModCategory, ModDanger};

    use super::listed_mods;

    fn modifier(id: &'static str, danger: ModDanger) -> MatchedMod {
        MatchedMod {
            id,
            label: id,
            category: ModCategory::Monsters,
            danger,
            raw_line: String::new(),
        }
    }

    #[test]
    fn compact_list_counts_every_hidden_mod_including_info() {
        let mods = [
            modifier("critical", ModDanger::Critical),
            modifier("info", ModDanger::Info),
        ];
        let (listed, hidden) = listed_mods(&mods, true);
        assert_eq!(
            listed
                .iter()
                .map(|modifier| modifier.id)
                .collect::<Vec<_>>(),
            ["critical"]
        );
        assert_eq!(hidden, 1);

        let (listed, hidden) = listed_mods(&mods, false);
        assert_eq!(listed.len(), 2);
        assert_eq!(hidden, 0);
    }
}
