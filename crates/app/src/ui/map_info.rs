use crate::ui::widgets::{HintInput, MousePart, Pressable as _};
use exile_core::input::scene::{DigitRow, DigitTarget, Digits, Surface, SurfaceKind};
use std::{cell::Cell, rc::Rc};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, physical_height_ceil},
    item_text::Rarity,
    map_info::{MapInfoSettings, MapReport, MatchedMod, ModDanger},
    settings::OverlayKind,
};
use exile_platform::{hook::HookHandle, window};
use gpui::{
    AsyncApp, Context, Div, ElementId, EventEmitter, FontWeight, MouseButton, Point, Render, Rgba,
    ScrollHandle, SharedString, Subscription, Window, WindowId, div, prelude::*,
};

use super::{
    keep_all::keep_all,
    rank_digit::RankDigit,
    theme::{self, Theme},
    widgets::{self, ButtonKind, StatTone, single_line},
};
use crate::copy::{action, feature, status};
use crate::overlay::{
    OverlayWindow, item_tooltip_rect, open_subscribed, place_overlay_and_measure,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapInfoEvent {
    SelectPreset(String),
    Close,
    OpenItemLinks,
    Copy(u32),
    DigitKeys(Option<u64>),
    Reset { id: &'static str, revision: u64 },
}

pub const RANK_KEYS: [ModDanger; 4] = [
    ModDanger::Critical,
    ModDanger::Warn,
    ModDanger::Info,
    ModDanger::Safe,
];

/// 창 위에서 게임에 넘기지 않는 키 `1`~`5`. 위험도에 쓰지 않는 `5`도 플라스크 키라 막는다.
const BLOCKED_DIGITS: u8 = 5;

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

#[derive(Default)]
struct PanelSize {
    limits: Cell<Option<(u32, u32)>>,
    height: Cell<u32>,
}

pub struct MapInfoView {
    presets: Vec<crate::presets::PresetChip>,
    thresholds: MapRollThresholds,
    report: MapReport,
    has_item_links: bool,
    ignores_outside_clicks: bool,
    show_all_mods: bool,
    /// 행 편집은 GPUI의 호버를 따르고, 플라스크 차단은 훅의 커서 위치를 따른다.
    row_hover: Option<&'static str>,
    ranked: Option<RankDigit<&'static str>>,
    /// 줄 밖에서 누른 숫자의 ID. 아무 모드도 가리키지 않는다.
    idle_digit: u64,
    claimed_digits: Option<u64>,
    preset_revision: u64,
    scroll: ScrollHandle,
    size: Rc<PanelSize>,
}

impl MapInfoView {
    fn rank_digit_id(&self) -> Option<u64> {
        self.ranked.as_ref().map(|digit| digit.id)
    }

    fn visible_hover(&self) -> Option<&'static str> {
        let id = self.row_hover?;
        let compact = !self.show_all_mods && self.report.mods.iter().any(is_dangerous);
        self.report
            .mods
            .iter()
            .any(|m| m.id == id && (!compact || is_dangerous(m)))
            .then_some(id)
    }

    fn resolve_rank_digit(&self, id: u64, preset: &str, revision: u64) -> Option<&'static str> {
        self.ranked
            .as_ref()?
            .resolve(id, self.visible_hover(), preset, revision)
    }

    pub fn with_presets(mut self, presets: Vec<crate::presets::PresetChip>, revision: u64) -> Self {
        self.presets = presets;
        self.preset_revision = revision;
        self
    }

    fn set_presets(
        &mut self,
        presets: Vec<crate::presets::PresetChip>,
        revision: u64,
        report: MapReport,
    ) {
        let release_digit = self.preset_revision != revision
            || self
                .report
                .mods
                .iter()
                .map(|m| m.id)
                .ne(report.mods.iter().map(|m| m.id));
        self.presets = presets;
        self.preset_revision = revision;
        self.report = report;
        if release_digit {
            self.ranked = None;
        }
    }

    pub fn new(report: MapReport, has_item_links: bool) -> Self {
        Self {
            report,
            presets: Vec::new(),
            has_item_links,
            thresholds: MapRollThresholds::default(),
            ignores_outside_clicks: false,
            show_all_mods: false,
            row_hover: None,
            ranked: None,
            idle_digit: super::next_digit_id(),
            claimed_digits: None,
            preset_revision: 0,
            scroll: ScrollHandle::new(),
            size: Rc::default(),
        }
    }
    pub fn with_thresholds(mut self, thresholds: MapRollThresholds) -> Self {
        self.thresholds = thresholds;
        self
    }

    pub fn with_ignores_outside_clicks(mut self, ignores_outside_clicks: bool) -> Self {
        self.ignores_outside_clicks = ignores_outside_clicks;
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

    fn sync_digits(&mut self, window_hovered: bool, cx: &mut Context<Self>) {
        self.row_hover = self.visible_hover();
        let ranked = self.row_hover.filter(|_| window_hovered);
        if self.ranked.as_ref().map(|digit| digit.target) != ranked {
            self.arm_rank_digit(ranked);
        }
        let digits = window_hovered.then(|| self.rank_digit_id().unwrap_or(self.idle_digit));
        if self.claimed_digits != digits {
            self.claimed_digits = digits;
            cx.emit(MapInfoEvent::DigitKeys(digits));
        }
    }

    fn arm_rank_digit(&mut self, ranked: Option<&'static str>) {
        self.ranked = ranked.and_then(|id| RankDigit::new(id, &self.presets, self.preset_revision));
    }
}

impl EventEmitter<MapInfoEvent> for MapInfoView {}

fn tag(label: impl Into<SharedString>, color: Rgba, theme: &Theme, scale: f32) -> Div {
    widgets::ledger_tag(label, color, theme, scale)
}

fn risk_badge(label: &'static str, color: Rgba, theme: &Theme, scale: f32) -> Div {
    tag(label, color, theme, scale)
        .px(theme.px(6., scale))
        .rounded(theme.radius(theme::Radius::Key, scale))
        .bg(theme.colors.background)
        .border(theme::border_width(scale))
        .border_color(color)
}

pub(crate) fn preset_report(
    raw: &MapReport,
    overrides: &exile_core::map_info::MapModOverrides,
) -> MapReport {
    let mut report = raw.clone();
    report.apply_overrides_and_sort(overrides);
    report
}

pub fn map_summary(report: &MapReport) -> String {
    let mut title = report.title.clone();
    if let Some(tier) = report.tier {
        title.push_str(&format!(" T{tier}"));
    }
    let mut lines = vec![title];
    let stats = match &report.waystone {
        None => vec![
            ("수량", report.quantity),
            ("희귀도", report.rarity),
            ("무리", report.pack_size),
            ("아틀라스 획득물", report.atlas_loot),
        ],
        Some(rolls) => vec![
            ("희귀도", report.rarity),
            ("무리", report.pack_size),
            ("경로석", rolls.waystone_chance),
            ("몬스터 희귀도", rolls.monster_rarity),
            ("몬스터 효율", rolls.monster_effectiveness),
        ],
    }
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
        .debug_selector(move || selector)
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .px(theme.px(6., scale))
        .py(theme.px(5., scale))
        .when(!first, |cell| {
            cell.border_l(theme::border_width(scale))
                .border_color(theme.colors.line)
        })
        .child(
            widgets::stat_value(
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
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .line_height(theme.px(14., scale))
                .text_color(theme.colors.muted_text)
                .child(state.map_or_else(
                    || short_label.to_owned(),
                    |_| format!("{short_label} ≥{threshold}%"),
                )),
        )
}

fn mod_row(modifier: &MatchedMod, colors: &theme::Palette, theme: &Theme, scale: f32) -> Div {
    let danger = modifier.danger;
    let (rail, sev_label, sev_color) = match danger {
        ModDanger::Critical => (
            theme.colors.danger,
            status::RISK_CRITICAL,
            colors.danger_text,
        ),
        ModDanger::Warn => (theme.colors.warning, status::RISK_WARN, colors.warning_text),
        ModDanger::Info => (theme.colors.info, status::RISK_INFO, theme.colors.info_text),
        ModDanger::Safe => (
            theme.colors.muted_text,
            status::RISK_SAFE,
            theme.colors.muted_text,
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
        .border_b(theme::border_width(scale))
        .border_color(theme.colors.line)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(theme::px(3., scale))
                .bg(rail),
        )
        .child(
            div()
                .w(theme.px(46., scale))
                .flex_shrink_0()
                .pt(theme.px(1., scale))
                .flex()
                .child(match danger {
                    ModDanger::Critical | ModDanger::Warn => {
                        risk_badge(sev_label, sev_color, theme, scale)
                    }
                    ModDanger::Info | ModDanger::Safe => div()
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .line_height(theme.px(15., scale))
                        .font_weight(FontWeight::BOLD)
                        .text_color(sev_color)
                        .child(sev_label),
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.colors.text)
                        .text_size(theme.px(theme::FONT_SIZE, scale))
                        .child(keep_all(modifier.label)),
                )
                .child(
                    div()
                        .debug_selector(move || format!("map-info-mod-raw-{id}"))
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .line_height(theme.px(15., scale))
                        .text_color(theme.colors.muted_text)
                        .child(keep_all(&modifier.raw_line)),
                ),
        )
        .child(
            div()
                .debug_selector(move || cat_label.to_owned())
                .flex_shrink_0()
                .pt(theme.px(1., scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text)
                .child(cat_label),
        )
}

/// 모드 하나를 칸 하나로 그려 지도 난이도를 한눈에 보여 준다.
/// 위험한 칸이 왼쪽에 오고, 무해와 인식하지 못한 모드는 테두리만 그려 오른쪽 끝에 둔다.
fn difficulty_bar(report: &MapReport, theme: &Theme, scale: f32) -> Option<Div> {
    let count = |danger| report.mods.iter().filter(|m| m.danger == danger).count();
    let segments = [
        (
            status::RISK_CRITICAL,
            count(ModDanger::Critical),
            theme.colors.danger,
            true,
        ),
        (
            status::RISK_WARN,
            count(ModDanger::Warn),
            theme.colors.warning,
            true,
        ),
        (
            status::RISK_INFO,
            count(ModDanger::Info),
            theme.colors.info,
            true,
        ),
        (
            status::RISK_SAFE,
            count(ModDanger::Safe),
            theme.colors.muted_text,
            false,
        ),
        (
            "미확인",
            report.unknown_mods.len(),
            theme.colors.warning,
            false,
        ),
    ];
    if segments.iter().all(|(_, n, _, _)| *n == 0) {
        return None;
    }
    let selector = segments
        .iter()
        .filter(|(_, n, _, _)| *n > 0)
        .map(|(label, n, _, _)| format!("{label} {n}"))
        .collect::<Vec<_>>()
        .join(" ");
    Some(
        div()
            .debug_selector(move || format!("map-info-difficulty:{selector}"))
            .flex()
            .flex_shrink_0()
            .gap(theme.px(2., scale))
            .h(theme.px(6., scale))
            .children(
                segments
                    .into_iter()
                    .flat_map(|(_, n, color, filled)| std::iter::repeat_n((color, filled), n))
                    .map(|(color, filled)| {
                        let cell = div()
                            .flex_1()
                            .border(theme::border_width(scale))
                            .border_color(color);
                        if filled { cell.bg(color) } else { cell }
                    }),
            ),
    )
}

impl Render for MapInfoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 창을 벗어나면 편집할 줄을 해제한다.
        self.sync_digits(window.is_window_hovered(), cx);
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::MapInfo);
        let report = &self.report;
        let critical = report.critical_count();
        let warn = report.warn_count();
        let info = report.info_count();
        let rarity_cell = (
            "희귀도",
            "아이템 희귀도",
            report.rarity,
            self.thresholds.min_rarity,
        );
        let pack_cell = (
            "무리 규모",
            "몬스터 무리 규모",
            report.pack_size,
            self.thresholds.min_pack_size,
        );
        let metric_values: Vec<(&'static str, &'static str, Option<i32>, u32)> =
            match &report.waystone {
                None => [
                    (
                        "수량",
                        "아이템 수량",
                        report.quantity,
                        self.thresholds.min_quantity,
                    ),
                    rarity_cell,
                    pack_cell,
                ]
                .into_iter()
                .chain(
                    report
                        .atlas_loot
                        .map(|loot| ("아틀라스 획득물", "아틀라스 획득물", Some(loot), 0)),
                )
                .collect(),
                Some(rolls) => vec![
                    (rarity_cell.0, "희귀도", rarity_cell.2, rarity_cell.3),
                    (pack_cell.0, "무리", pack_cell.2, pack_cell.3),
                    ("경로석 출현", "경로석", rolls.waystone_chance, 0),
                    ("몬스터 희귀도", "몬스터 희귀", rolls.monster_rarity, 0),
                    ("몬스터 효율", "몬스터 효율", rolls.monster_effectiveness, 0),
                ],
            };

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
                    .text_size(theme.px(theme::TEXT_SUB, scale))
                    .children(
                        [
                            Some((status::RISK_CRITICAL, critical, theme.colors.danger_text)),
                            Some((status::RISK_WARN, warn, theme.colors.warning_text)),
                            (info > 0).then_some((status::RISK_INFO, info, theme.colors.info_text)),
                            Some((status::RISK_SAFE, report.safe_count(), theme.colors.text)),
                        ]
                        .into_iter()
                        .flatten()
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
                                .child(div().text_color(theme.colors.muted_text).child(label))
                        }),
                    )
                    .when(uncertain, |counts| {
                        counts.child(
                            div()
                                .debug_selector(|| "위험도 미확인".into())
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.colors.warning_text)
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
                    widgets::button(label.clone(), ButtonKind::Normal, theme, scale)
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .debug_selector(move || format!("map-info-toggle-mods:{label}"))
                        .pressable(
                            "map-info-toggle-mods",
                            true,
                            cx.listener(|view, _, _, cx| {
                                view.show_all_mods = !view.show_all_mods;
                                view.scroll.set_offset(Point::default());
                                cx.notify();
                            }),
                        ),
                )
            });

        let close = widgets::OverlayTitleBar::new(
            feature::MAP_INFO,
            widgets::CloseAction::new(
                "map-info-close",
                cx.listener(|_, _, _, cx| cx.emit(MapInfoEvent::Close)),
            ),
        );

        let badge_colors = theme::Palette::of(theme.preset);
        let waystone = report.waystone.is_some();
        let rarity = match (report.item_rarity.as_ref(), waystone) {
            (Some(Rarity::Rare), false) => Some("희귀 지도"),
            (Some(Rarity::Magic), false) => Some("마법 지도"),
            (Some(Rarity::Normal), false) => Some("일반 지도"),
            (Some(Rarity::Unique), false) => Some("고유 지도"),
            (Some(Rarity::Rare), true) => Some("희귀 경로석"),
            (Some(Rarity::Magic), true) => Some("마법 경로석"),
            (Some(Rarity::Normal), true) => Some("일반 경로석"),
            (Some(Rarity::Unique), true) => Some("고유 경로석"),
            _ => None,
        };
        let revives = report.waystone.as_ref().and_then(|rolls| rolls.revives);
        let lines = (!report.unidentified || report.explicit_lines > 0)
            .then(|| format!("속성 {}줄", report.explicit_lines));
        let subtitle = rarity
            .into_iter()
            .chain(lines.as_deref())
            .collect::<Vec<_>>()
            .join(" | ");
        let preset_row = (self.presets.len() >= 2).then(|| {
            div()
                .flex()
                .flex_shrink_0()
                .flex_wrap()
                .gap(theme.px(4., scale))
                .children(self.presets.iter().map(|chip| {
                    let id = chip.id.clone();
                    let active = chip.active;
                    let selector = format!("map-info-preset-{id}");
                    widgets::filter_chip(
                        chip.name.clone(),
                        widgets::ChipState::on(active),
                        true,
                        widgets::Surface::Overlay,
                        theme,
                        scale,
                    )
                    .pressable(
                        SharedString::from(selector.clone()),
                        true,
                        cx.listener(move |_, _, _, cx| {
                            if !active {
                                cx.emit(MapInfoEvent::SelectPreset(id.clone()));
                            }
                        }),
                    )
                    .debug_selector(move || selector)
                }))
        });
        let top = div()
            .flex()
            .flex_col()
            .gap(theme.px(6., scale))
            .children(preset_row)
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
                            .text_size(theme.px(theme::TEXT_HEAD, scale))
                            .line_height(theme.px(24., scale))
                            .text_color(theme.colors.text)
                            .child(report.title.clone()),
                    )
                    .when_some(report.tier, |row, tier| {
                        row.child(tag(format!("T{tier}"), theme.colors.text, theme, scale))
                    })
                    .when_some(revives, |row, revives| {
                        row.child(tag(
                            format!("부활 {revives}"),
                            if revives == 0 {
                                theme.colors.warning_text
                            } else {
                                theme.colors.text
                            },
                            theme,
                            scale,
                        ))
                    })
                    .when(report.corrupted, |row| {
                        row.child(risk_badge("타락", badge_colors.danger_text, theme, scale))
                    })
                    .when(report.unidentified, |row| {
                        row.child(risk_badge(
                            "미확인",
                            badge_colors.warning_text,
                            theme,
                            scale,
                        ))
                    }),
            )
            .when(!subtitle.is_empty(), |body| {
                body.child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .text_color(theme.colors.muted_text)
                        .child(subtitle),
                )
            })
            .child(risk)
            .children(difficulty_bar(report, theme, scale))
            .when(uncertain, |body| {
                let mut lines = Vec::new();
                if report.unidentified {
                    lines.push(
                        if waystone {
                            "미확인 경로석: 모드가 보이지 않아 위험도를 판정할 수 없습니다"
                        } else {
                            "미확인 지도: 모드가 보이지 않아 위험도를 판정할 수 없습니다"
                        }
                        .to_owned(),
                    );
                }
                if !report.unknown_mods.is_empty() {
                    lines.push(format!(
                        "인식하지 못한 모드가 {}개 있습니다. 직접 확인하세요",
                        report.unknown_mods.len()
                    ));
                }
                body.child(
                    widgets::warning_banner(lines.join("\n"), theme, scale)
                        .debug_selector(|| "map-info-uncertain".into()),
                )
            });

        let hint_row = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap(theme.px(8., scale))
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .text_color(theme.colors.muted_text)
            .child(
                widgets::input_hint(
                    Some("커서를 둔 모드"),
                    &[
                        (&[HintInput::Key("1")], status::RISK_CRITICAL),
                        (&[HintInput::Key("2")], status::RISK_WARN),
                        (&[HintInput::Key("3")], status::RISK_INFO),
                        (&[HintInput::Key("4")], status::RISK_SAFE),
                        (&[HintInput::Mouse(MousePart::Right)], "기본값"),
                    ],
                    theme,
                    scale,
                )
                .flex_1()
                .debug_selector(|| "map-info-rank-hint".into()),
            )
            .when(hidden_mods > 0, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .debug_selector(move || format!("map-info-hidden-mods:{hidden_mods}"))
                        .child(format!("모드 {hidden_mods}개 숨김")),
                )
            });
        let metrics_row = div()
            .flex()
            .flex_shrink_0()
            .pt(theme.px(4., scale))
            .border_t(theme::border_width(scale))
            .border_color(theme.colors.line)
            .children(metric_values.into_iter().enumerate().map(
                |(idx, (label, short, value, threshold))| {
                    stat_cell(label, short, value, threshold, idx == 0, theme, scale)
                },
            ));
        let bottom = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(4., scale))
            .child(hint_row)
            .child(metrics_row);

        let body =
            if !report.mods.is_empty() || !report.unknown_mods.is_empty() {
                let list =
                    div()
                        .id("map-info-mods")
                        .debug_selector(|| "map-info-mods".into())
                        .flex_1()
                        .children(report.unknown_mods.iter().enumerate().map(
                            |(index, raw_line)| {
                                div()
                                    .debug_selector(move || format!("map-info-unknown-mod-{index}"))
                                    .px(theme.px(6., scale))
                                    .py(theme.px(3., scale))
                                    .text_size(theme.px(theme::TEXT_SUB, scale))
                                    .text_color(theme.colors.muted_text)
                                    .child(single_line(raw_line))
                            },
                        ))
                        .children(listed_mods.into_iter().map(|modifier| {
                            let id = modifier.id;
                            let revision = self.preset_revision;
                            mod_row(modifier, &badge_colors, theme, scale)
                                .id((ElementId::from("map-info-mod"), id))
                                .hover(|style| style.bg(theme.colors.fill_strong))
                                .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
                                    view.hover(id, *hovered, cx);
                                }))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |_, _, _, cx| {
                                        cx.emit(MapInfoEvent::Reset { id, revision });
                                    }),
                                )
                        }));
                widgets::OverlayBody::Scroll(
                    widgets::OverlayScroll::new(
                        list,
                        &self.scroll,
                        "map-info",
                        widgets::OverlayScrollbar::InGutter,
                    )
                    .top(top)
                    .bottom(bottom)
                    .padding(12., 7., 7.)
                    .gap(6.),
                )
            } else {
                widgets::OverlayBody::Fixed(
                    top.flex_1()
                        .min_h_0()
                        .px(theme.px(12., scale))
                        .py(theme.px(7., scale))
                        .child(bottom),
                )
            };

        let footer = widgets::OverlayFooter::row(theme, scale, |footer| {
            footer
                .gap(theme.px(6., scale))
                .flex_wrap()
                .justify_end()
                .child(
                    widgets::button(action::COPY, ButtonKind::Normal, theme, scale)
                        .px(theme.px(8., scale))
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .debug_selector(|| "map-info-copy".into())
                        .pressable(
                            "map-info-copy",
                            true,
                            cx.listener(|_, _, _, cx| {
                                cx.emit(MapInfoEvent::Copy(exile_platform::clipboard::sequence()));
                            }),
                        ),
                )
                .when(self.has_item_links, |footer| {
                    footer.child(
                        widgets::button("아이템 링크 열기", ButtonKind::Normal, theme, scale)
                            .px(theme.px(8., scale))
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .debug_selector(|| "map-info-item-links".into())
                            .pressable(
                                "map-info-item-links",
                                true,
                                cx.listener(|_, _, _, cx| {
                                    cx.emit(MapInfoEvent::OpenItemLinks);
                                }),
                            ),
                    )
                })
        });
        let panel = widgets::overlay_panel(close, body, Some(footer), theme, scale)
            .debug_selector(|| "map-info-panel".into())
            .flex_shrink_0()
            .w_full()
            .max_h_full()
            .when_some(self.size.limits.get(), |panel, (width, max_height)| {
                panel
                    .w(theme::px(width as f32, scale))
                    .max_h(theme::px(max_height as f32, scale))
            });
        let size = Rc::clone(&self.size);
        widgets::measured_viewport(panel, move |panel, _, _| {
            size.height
                .set(physical_height_ceil(panel.size.height.into(), scale));
        })
    }
}

fn is_dangerous(modifier: &MatchedMod) -> bool {
    matches!(modifier.danger, ModDanger::Critical | ModDanger::Warn)
}

fn listed_mods(mods: &[MatchedMod], compact: bool) -> (Vec<&MatchedMod>, usize) {
    let listed: Vec<_> = mods
        .iter()
        .filter(|modifier| !compact || is_dangerous(modifier))
        .collect();
    let hidden = mods.len() - listed.len();
    (listed, hidden)
}

pub(crate) enum MapInfoPlacement {
    Waiting,
    Shown,
    Unchanged,
}

struct ClickWatch {
    hook: Rc<HookHandle>,
    armed: bool,
}

pub(crate) struct MapInfoWindow {
    window: OverlayWindow<MapInfoView>,
    _subscription: Subscription,
    /// 바깥 클릭에 닫지 않고 `Esc`만 감시한다.
    ignores_outside_clicks: bool,
    /// 창이 요청한 숫자 키의 ID. 실제 위치를 확인한 동안만 훅에 게시한다.
    pub(crate) digits: Option<u64>,
    idle_digit: u64,
    watch: Option<ClickWatch>,
    size: Rc<PanelSize>,
    font_size: u8,
    cursor: Option<PhysicalPoint>,
    placed: Option<PhysicalRect>,
}

fn max_height(font_size: u8) -> u32 {
    (480 * u32::from(font_size)).div_ceil(14)
}

impl MapInfoWindow {
    pub(crate) fn surface(&self) -> Option<Surface> {
        let mut surface = self.window.surface()?;
        surface.digits = self.digit_keys();
        Some(surface)
    }

    pub(crate) fn summary(&self, cx: &mut AsyncApp) -> Option<String> {
        self.window
            .handle()
            .update(cx, |view, _, _| map_summary(&view.report))
            .ok()
    }

    pub fn open(
        cx: &mut AsyncApp,
        view: MapInfoView,
        client: PhysicalRect,
        scale: f32,
        cursor: Option<PhysicalPoint>,
        mut on_event: impl FnMut(WindowId, MapInfoEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let size = Rc::clone(&view.size);
        let idle_digit = view.idle_digit;
        let ignores_outside_clicks = view.ignores_outside_clicks;
        let (opened, subscription, font_size) = open_subscribed(
            cx,
            OverlayKind::MapInfo,
            SurfaceKind::MapInfo,
            scale,
            |font| {
                let initial = item_tooltip_rect(client, font, max_height(font), cursor);
                size.limits.set(Some((initial.width, initial.height)));
                initial
            },
            |_| view,
            move |id, event: &MapInfoEvent| on_event(id, event.clone()),
        )?;
        if size.height.get() == 0 {
            opened.close(cx);
            anyhow::bail!("맵 정보 창의 내용 높이를 측정하지 못했습니다");
        }
        Ok(Self {
            window: opened,
            _subscription: subscription,
            ignores_outside_clicks,
            digits: None,
            idle_digit,
            watch: None,
            size,
            font_size,
            cursor,
            placed: None,
        })
    }

    pub(crate) fn watch(&mut self, hook: Rc<HookHandle>) {
        if !self.ignores_outside_clicks {
            hook.prepare_item_menu(self.id().as_u64());
        }
        self.watch = Some(ClickWatch { hook, armed: false });
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub(crate) fn digit_keys(&self) -> Option<Digits> {
        self.placed?;
        Some(Digits {
            keys: DigitRow::first(BLOCKED_DIGITS),
            target: DigitTarget::Rank(self.digits.unwrap_or(self.idle_digit)),
            needs_cursor: true,
        })
    }

    pub(crate) fn set_presets(
        &self,
        cx: &mut AsyncApp,
        presets: Vec<crate::presets::PresetChip>,
        revision: u64,
        report: MapReport,
    ) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.set_presets(presets, revision, report);
            cx.notify();
        });
    }

    pub(crate) fn resolve_rank_digit(
        &self,
        cx: &gpui::App,
        id: u64,
        preset: &str,
        revision: u64,
    ) -> Option<&'static str> {
        self.window
            .handle()
            .read_with(cx, |view, _| view.resolve_rank_digit(id, preset, revision))
            .ok()
            .flatten()
    }

    pub fn place(
        &mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        foreground: impl Fn() -> bool,
    ) -> MapInfoPlacement {
        let rect = item_tooltip_rect(
            client,
            self.font_size,
            max_height(self.font_size),
            self.cursor,
        );
        let limits = (rect.width, rect.height);
        if self.size.limits.replace(Some(limits)) != Some(limits) {
            let _ = self.window.handle().update(cx, |_, _, cx| cx.notify());
        }
        let rect = item_tooltip_rect(
            client,
            self.font_size,
            self.size.height.get().min(limits.1),
            self.cursor,
        );
        let hwnd = self.window.hwnd();
        let moved = self.placed != Some(rect);
        if rect.width == 0
            || rect.height == 0
            || (!moved && self.watch.as_ref().is_none_or(|watch| watch.armed))
            || !foreground()
        {
            return MapInfoPlacement::Unchanged;
        }
        let id = self.id().as_u64();
        if !self.ignores_outside_clicks
            && let Some(watch) = &mut self.watch
        {
            if moved && watch.armed {
                watch.armed = false;
                watch.hook.clear_item_menu();
                watch.hook.prepare_item_menu(id);
            }
            match watch.hook.item_menu_mouse_prepared(id) {
                None => return MapInfoPlacement::Waiting,
                Some(false) => {
                    log::warn!("맵 정보 창 바깥 클릭 감시를 시작하지 못했습니다");
                    watch.hook.clear_item_menu();
                    self.watch = None;
                }
                Some(true) => {}
            }
        }
        // 이전 장면이 아직 게시된 동안에도 이동한 창 아래의 창고 입력을 막는다.
        if let Some(watch) = &self.watch
            && watch.armed
        {
            watch.hook.update_item_menu_rect(id, rect);
        }
        let measured = place_overlay_and_measure(hwnd, rect);
        if measured != Some(rect) || !foreground() {
            if let Some(watch) = &self.watch
                && watch.armed
                && let Some(actual) = measured.or(self.placed)
            {
                watch.hook.update_item_menu_rect(id, actual);
            }
            return MapInfoPlacement::Unchanged;
        }
        let first = self.placed.is_none();
        if first
            && self.ignores_outside_clicks
            && let Some(watch) = &mut self.watch
        {
            watch.hook.activate_item_menu(id, None);
            watch.hook.update_item_menu_rect(id, rect);
            watch.armed = true;
        }
        if first && let Err(error) = window::try_show(hwnd) {
            if let Some(watch) = &mut self.watch
                && watch.armed
            {
                watch.hook.clear_item_menu();
                watch.armed = false;
            }
            log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
            return MapInfoPlacement::Unchanged;
        }
        if let Some(watch) = &mut self.watch
            && !watch.armed
        {
            watch.hook.activate_item_menu(id, rect);
            watch.armed = true;
        }
        self.placed = Some(rect);
        if first {
            MapInfoPlacement::Shown
        } else {
            MapInfoPlacement::Unchanged
        }
    }

    pub fn close(self, cx: &mut AsyncApp) {
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        if let Some(watch) = self.watch {
            watch.hook.clear_item_menu();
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
    fn rows_are_keyed_by_mod_id_so_hover_follows_a_reorder() {
        use gpui::{Modifiers, TestAppContext, px, size};
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(super::Theme::new(
                super::theme::FONT_FAMILY.into(),
                &Default::default(),
            ))
        });
        let report = |mods: Vec<MatchedMod>| super::MapReport {
            title: String::new(),
            item_rarity: None,
            tier: None,
            quantity: None,
            atlas_loot: None,
            rarity: None,
            pack_size: None,
            waystone: None,
            unidentified: false,
            corrupted: false,
            explicit_lines: 2,
            mods,
            unknown_mods: vec![],
        };
        let (a, b) = (
            modifier("a", ModDanger::Critical),
            modifier("b", ModDanger::Critical),
        );
        let (view, cx) = app.add_window_view(|_, _| {
            super::MapInfoView::new(report(vec![a.clone(), b.clone()]), false)
        });
        cx.simulate_resize(size(px(400.), px(480.)));
        cx.run_until_parked();
        let first = cx.debug_bounds("map-info-mod-Critical-a").unwrap().center();
        cx.simulate_mouse_move(first, None, Modifiers::default());
        assert_eq!(view.read_with(cx, |view, _| view.row_hover), Some("a"));

        view.update(cx, |view, cx| {
            view.set_presets(Vec::new(), 0, report(vec![b, a]));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |view, _| view.row_hover), Some("b"));
    }

    #[test]
    fn the_row_under_a_still_cursor_takes_the_next_digit_after_an_edit() {
        use gpui::{Modifiers, TestAppContext, px, size};
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(super::Theme::new(
                super::theme::FONT_FAMILY.into(),
                &Default::default(),
            ))
        });
        let report = |danger| super::MapReport {
            title: String::new(),
            item_rarity: None,
            tier: None,
            quantity: None,
            atlas_loot: None,
            rarity: None,
            pack_size: None,
            waystone: None,
            unidentified: false,
            corrupted: false,
            explicit_lines: 1,
            mods: vec![modifier("a", danger)],
            unknown_mods: vec![],
        };
        let chips = vec![crate::presets::PresetChip {
            id: "p".into(),
            name: "p".into(),
            active: true,
        }];
        let presets = chips.clone();
        let (view, cx) = app.add_window_view(|_, _| {
            super::MapInfoView::new(report(ModDanger::Critical), false).with_presets(presets, 0)
        });
        cx.simulate_resize(size(px(400.), px(480.)));
        cx.run_until_parked();
        let row = cx.debug_bounds("map-info-mod-Critical-a").unwrap().center();
        cx.simulate_mouse_move(row, None, Modifiers::default());
        // 시험 창은 창 호버를 알리지 않으므로 그리기가 하는 호출을 직접 한다.
        let armed = |view: &gpui::Entity<super::MapInfoView>, cx: &mut gpui::VisualTestContext| {
            view.update(cx, |view, cx| {
                view.sync_digits(true, cx);
                view.rank_digit_id()
            })
        };
        let first = armed(&view, cx).unwrap();
        view.update(cx, |view, cx| {
            view.set_presets(chips, 1, report(ModDanger::Warn));
            assert_eq!(view.resolve_rank_digit(first, "p", 1), None);
            cx.notify();
        });
        cx.run_until_parked();
        let next = armed(&view, cx).expect("커서가 그대로인 줄은 다음 숫자도 받아야 합니다");
        view.read_with(cx, |view, _| {
            assert_eq!(view.resolve_rank_digit(first, "p", 1), None);
            assert_eq!(view.resolve_rank_digit(next, "p", 1), Some("a"));
        });
        view.update(cx, |view, cx| view.sync_digits(false, cx));
        view.read_with(cx, |view, _| {
            assert_eq!((view.claimed_digits, view.rank_digit_id()), (None, None));
        });

        // 줄 밖이어도 창 위면 키를 막지만 어느 모드도 바꾸지 않는다.
        let title = cx.debug_bounds("map-info-title").unwrap().center();
        cx.simulate_mouse_move(title, None, Modifiers::default());
        assert_eq!(armed(&view, cx), None);
        view.read_with(cx, |view, _| {
            let idle = view.claimed_digits.unwrap();
            assert_eq!(view.resolve_rank_digit(idle, "p", 1), None);
        });
    }

    impl super::MapInfoWindow {
        pub(crate) fn test_open(app: &mut gpui::TestAppContext) -> Self {
            app.update(|cx| {
                cx.set_global(super::Theme::new(
                    super::theme::FONT_FAMILY.into(),
                    &Default::default(),
                ))
            });
            let view = super::MapInfoView::new(
                super::MapReport {
                    title: String::new(),
                    item_rarity: None,
                    tier: None,
                    quantity: None,
                    atlas_loot: None,
                    rarity: None,
                    pack_size: None,
                    waystone: None,
                    unidentified: false,
                    corrupted: false,
                    explicit_lines: 0,
                    mods: vec![],
                    unknown_mods: vec![],
                },
                false,
            );
            Self {
                idle_digit: view.idle_digit,
                size: super::Rc::clone(&view.size),
                window: super::OverlayWindow::test_window(
                    app,
                    crate::overlay::WindowTheme::Overlay(super::OverlayKind::MapInfo),
                    view,
                ),
                _subscription: gpui::Subscription::new(|| {}),
                ignores_outside_clicks: false,
                digits: None,
                watch: None,
                font_size: 14,
                cursor: None,
                placed: None,
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn visible_map_accepts_escape_without_a_mouse_watch() {
        use exile_core::input::scene::{Scene, SurfaceKind};
        use exile_platform::window;
        let mut app = gpui::TestAppContext::single();
        let mut popup = super::MapInfoWindow::test_open(&mut app);
        let native = crate::overlay::TestHwnd::hidden();
        popup.window = popup.window.with_test_hwnd(native.hwnd());
        window::adopt(
            native.hwnd(),
            window::WindowMode::Passive,
            Some(SurfaceKind::MapInfo),
        )
        .unwrap();
        let rect = super::PhysicalRect {
            x: 10,
            y: 20,
            width: 400,
            height: 300,
        };
        window::place_now(native.hwnd(), rect).unwrap();
        window::try_show(native.hwnd()).unwrap();
        let map = popup.surface().unwrap();
        assert_eq!(Scene::new(vec![map]).escape(false), Some(map.id));
    }

    #[test]
    fn flask_keys_are_blocked_only_over_the_placed_window() {
        use exile_core::input::scene::{DigitRow, DigitTarget, Digits};
        let mut app = gpui::TestAppContext::single();
        let mut popup = super::MapInfoWindow::test_open(&mut app);
        let rect = super::PhysicalRect {
            x: 10,
            y: 20,
            width: 400,
            height: 300,
        };
        popup.digits = Some(7);
        assert_eq!(popup.digit_keys(), None);
        popup.placed = Some(rect);
        assert_eq!(
            popup.digit_keys(),
            Some(Digits {
                keys: DigitRow::first(5),
                target: DigitTarget::Rank(7),
                needs_cursor: true,
            })
        );
        popup.digits = None;
        assert_eq!(
            popup.digit_keys(),
            Some(Digits {
                keys: DigitRow::first(5),
                target: DigitTarget::Rank(popup.idle_digit),
                needs_cursor: true
            })
        );
        popup.placed = None;
        assert_eq!(popup.digit_keys(), None);
    }

    #[test]
    fn delayed_rank_digit_cannot_follow_a_map_reorder() {
        let raw = super::MapReport {
            title: String::new(),
            item_rarity: None,
            tier: None,
            quantity: None,
            atlas_loot: None,
            rarity: None,
            pack_size: None,
            waystone: None,
            unidentified: false,
            corrupted: false,
            explicit_lines: 2,
            mods: vec![
                modifier("a", ModDanger::Critical),
                modifier("b", ModDanger::Warn),
            ],
            unknown_mods: vec![],
        };
        let mut view = super::MapInfoView::new(raw.clone(), false).with_presets(
            vec![crate::presets::PresetChip {
                id: "p".into(),
                name: "p".into(),
                active: true,
            }],
            0,
        );
        view.row_hover = Some("a");
        view.arm_rank_digit(Some("a"));
        let digit = view.rank_digit_id().unwrap();
        assert_eq!(view.resolve_rank_digit(digit, "p", 0), Some("a"));
        let mut safe = raw.clone();
        safe.mods[0].danger = ModDanger::Safe;
        view.set_presets(view.presets.clone(), 0, safe);
        assert_eq!(view.resolve_rank_digit(digit, "p", 0), None);
        view.set_presets(view.presets.clone(), 0, raw.clone());
        assert_eq!(view.resolve_rank_digit(digit, "p", 0), Some("a"));
        view.set_presets(
            view.presets.clone(),
            0,
            super::preset_report(&raw, &[("b".into(), ModDanger::Warn)].into()),
        );
        assert_eq!(view.report.mods[0].id, "b");
        assert_eq!(view.rank_digit_id(), None);
        assert_eq!(view.resolve_rank_digit(digit, "p", 0), None);
        view.row_hover = Some("b");
        view.arm_rank_digit(Some("b"));
        assert_eq!(view.resolve_rank_digit(digit, "p", 0), None);
        assert_eq!(
            view.resolve_rank_digit(view.rank_digit_id().unwrap(), "p", 0),
            Some("b")
        );
    }

    #[test]
    fn switching_presets_restores_raw_danger_and_releases_digit_target() {
        let id = "reflect_phys";
        let original = exile_core::map_info::default_danger(id).unwrap();
        let raw = super::MapReport {
            title: String::new(),
            item_rarity: None,
            tier: None,
            quantity: None,
            atlas_loot: None,
            rarity: None,
            pack_size: None,
            waystone: None,
            unidentified: false,
            corrupted: false,
            explicit_lines: 1,
            mods: vec![modifier(id, original)],
            unknown_mods: vec![],
        };
        let chip = |id: &str| crate::presets::PresetChip {
            id: id.into(),
            name: id.into(),
            active: true,
        };
        let mut view = super::MapInfoView::new(
            super::preset_report(&raw, &[(id.into(), ModDanger::Safe)].into()),
            false,
        )
        .with_presets(vec![chip("a")], 0);
        assert_eq!(view.report.mods[0].danger, ModDanger::Safe);
        assert_eq!(raw.mods[0].danger, original);
        view.arm_rank_digit(Some(id));
        view.row_hover = Some(id);
        view.set_presets(
            vec![chip("b")],
            1,
            super::preset_report(&raw, &Default::default()),
        );
        assert_eq!(view.report.mods[0].danger, original);
        assert_eq!(view.ranked, None);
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
