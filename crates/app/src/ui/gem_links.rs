use std::{cell::Cell, rc::Rc};

use exile_core::{
    datapack::{DataPack, GemKind},
    gem_links::{LinkSet, LinkTarget},
    geometry::{PhysicalPoint, PhysicalRect, physical_height_ceil},
    guide::SpanKind,
    ids::GemId,
};
use exile_platform::{
    hook::HookHandle,
    window::{self, WindowMode},
};
use gpui::{
    AsyncApp, Context, Div, FontWeight, Render, Rgba, ScrollDelta, ScrollEvent, ScrollHandle,
    SharedString, Window, div, point, prelude::*, transparent_black,
};

use super::{
    theme::{self, Theme},
    widgets::{self, is_left_click, vertical_scrollbar_in_gutter},
};
use crate::overlay::{
    OverlayWindow, adopt_overlay, item_tooltip_rect, open_hidden_overlay, place_overlay_and_measure,
};

struct GemLabel {
    name: SharedString,
    color: Rgba,
    target: bool,
    indented: bool,
    required_level: u32,
}

impl GemLabel {
    fn new(pack: &DataPack, gem: Option<&GemId>, name_spec: &str, target: bool) -> Self {
        let entry = gem.and_then(|gem| pack.gems.get(gem));
        Self {
            name: gem
                .and_then(|gem| pack.names.gems.get(gem))
                .map_or_else(|| name_spec.into(), |name| name.ko.as_str().into()),
            color: entry.map_or(theme::TEXT, |gem| {
                theme::span_color(SpanKind::Gem(gem.color))
            }),
            target,
            indented: entry.is_some_and(|gem| gem.support),
            required_level: entry.map_or(0, |gem| gem.required_level),
        }
    }

    /// 보조 젬은 한 단 들여 세로선을 긋고, 조회 대상은 굵게·옅은 바탕·왼쪽 막대로 표시한다.
    fn row(&self, level: Option<u32>, theme: &Theme, scale: f32) -> Div {
        let name = self.name.clone();
        let locked = level.is_some_and(|level| self.required_level > level);
        let line = div()
            .flex()
            .min_w_0()
            .border_l(theme::px(2., scale))
            .border_color(if self.target {
                theme::ACCENT.into()
            } else {
                transparent_black()
            })
            .px(theme.px(4., scale))
            .py(theme.px(1., scale))
            .debug_selector(move || format!("gem-links-gem-{name}"))
            .when(self.target, |line| {
                line.bg(theme::FILL_STRONG)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .child(
                div()
                    .min_w_0()
                    .whitespace_nowrap()
                    .truncate()
                    .text_color(self.color)
                    .when(locked, |name| name.text_color(theme::BODY_TEXT))
                    .child(self.name.clone()),
            )
            .when(locked, |line| {
                let required = self.required_level;
                line.gap(theme.px(6., scale)).child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(move || format!("gem-links-required-{required}"))
                        .text_size(theme.px(theme::TEXT_SM, scale))
                        .text_color(theme::MUTED_TEXT)
                        .child(format!("Lv.{required}")),
                )
            });
        if self.indented {
            div()
                .ml(theme.px(10., scale))
                .border_l(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::LINE)
                .pl(theme.px(4., scale))
                .child(line)
        } else {
            line
        }
    }
}

struct Group {
    heading: Option<SharedString>,
    gems: Vec<GemLabel>,
}

struct SetView {
    /// 원본 PoB `skill_sets` 위치.
    set_index: usize,
    title: SharedString,
    groups: Vec<Group>,
}

fn truncate(text: &str) -> &str {
    const LIMIT: usize = 80;
    let end = text
        .char_indices()
        .nth(LIMIT)
        .map_or(text.len(), |(byte, _)| byte);
    &text[..end]
}

fn slot_name(slot: &str) -> &str {
    match slot {
        "Body Armour" => "몸통 갑옷",
        "Helmet" => "투구",
        "Gloves" => "장갑",
        "Boots" => "신발",
        "Weapon 1" => "무기 1",
        "Weapon 2" => "무기 2",
        "Weapon 1 Swap" => "무기 1 교체",
        "Weapon 2 Swap" => "무기 2 교체",
        "Amulet" => "목걸이",
        "Ring 1" => "반지 1",
        "Ring 2" => "반지 2",
        "Belt" => "허리띠",
        other => other,
    }
}

/// 슬롯·라벨 중 있는 것만 잇는다. 모두 없으면 머리줄을 두지 않는다.
fn group_heading(slot: Option<&str>, label: &str) -> Option<SharedString> {
    let parts = [
        slot.map(|slot| truncate(slot_name(slot))),
        Some(truncate(label)),
    ];
    let heading = parts
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" | ");
    (!heading.is_empty()).then(|| heading.into())
}

/// 탭 줄 휠을 픽셀로 받을 때 세트 하나를 넘기는 누적량(논리 픽셀).
const WHEEL_STEP: f32 = 24.;

pub struct GemLinksView {
    title: GemLabel,
    sets: Vec<SetView>,
    /// 보이는 세트의 `sets` 위치.
    selected: usize,
    /// 마지막으로 본 세트의 원본 `set_index`. 창을 연 쪽과 나눠 다음 조회에 쓴다.
    seen: Rc<Cell<usize>>,
    wheel: f32,
    width: u32,
    /// 캐릭터 레벨. 있으면 요구 레벨이 더 높은 젬을 흐리게 한다.
    level: Option<u32>,
    /// 물리 픽셀 높이 상한. 있으면 본문을 스크롤한다.
    max_height: Option<u32>,
    scroll: ScrollHandle,
    /// (측정한 폭, 스크롤 없이 필요한 전체 높이)
    measured: Rc<Cell<(u32, u32)>>,
}

impl GemLinksView {
    pub fn new(pack: &DataPack, target: &LinkTarget, sets: Vec<LinkSet>) -> Self {
        let title = match target {
            LinkTarget::Cut(gem) => GemLabel::new(pack, Some(gem), gem.as_str(), true),
            LinkTarget::Uncut(kind) => {
                let name = match kind {
                    GemKind::Skill => "미가공 스킬 젬",
                    GemKind::Support => "미가공 보조 젬",
                    GemKind::Spirit => "미가공 정신력 젬",
                };
                GemLabel::new(pack, None, name, false)
            }
        };
        let sets = sets
            .into_iter()
            .map(|set| SetView {
                set_index: set.set_index,
                title: truncate(&set.set_title).into(),
                groups: set
                    .groups
                    .into_iter()
                    .map(|group| {
                        let mut gems = group
                            .gems
                            .into_iter()
                            .map(|gem| {
                                GemLabel::new(pack, gem.gem.as_ref(), &gem.name_spec, gem.target)
                            })
                            .collect::<Vec<_>>();
                        if gems.iter().all(|gem| gem.indented) {
                            for gem in &mut gems {
                                gem.indented = false;
                            }
                        }
                        Group {
                            heading: group_heading(group.slot.as_deref(), &group.label),
                            gems,
                        }
                    })
                    .collect(),
            })
            .collect::<Vec<_>>();
        let seen = Rc::new(Cell::new(sets.first().map_or(0, |set| set.set_index)));
        Self {
            title,
            sets,
            selected: 0,
            seen,
            wheel: 0.,
            width: 0,
            level: None,
            max_height: None,
            scroll: ScrollHandle::new(),
            measured: Rc::default(),
        }
    }

    pub fn with_level(mut self, level: Option<u32>) -> Self {
        self.level = level;
        self
    }

    pub fn with_width(mut self, width: u32) -> Self {
        self.width = width;
        self
    }

    /// 창 높이 상한(물리 픽셀). 내용이 넘치면 본문을 스크롤한다.
    pub fn with_max_height(mut self, max_height: u32) -> Self {
        self.max_height = Some(max_height);
        self
    }

    /// 열린 창의 본문 높이 상한을 바꾼다. `None`이면 스크롤하지 않는다.
    pub fn set_max_height(&mut self, max_height: Option<u32>, cx: &mut Context<Self>) {
        if self.max_height != max_height {
            self.max_height = max_height;
            cx.notify();
        }
    }

    /// 처음 보일 세트의 `sets` 위치. 범위를 벗어나면 첫 세트다.
    pub fn with_selected(mut self, position: usize) -> Self {
        if let Some(set) = self.sets.get(position) {
            self.selected = position;
            self.seen.set(set.set_index);
        }
        self
    }

    /// 사용자가 마지막으로 본 세트의 원본 `set_index`.
    pub fn seen(&self) -> Rc<Cell<usize>> {
        Rc::clone(&self.seen)
    }

    fn select(&mut self, position: usize, cx: &mut Context<Self>) {
        let Some(set) = self.sets.get(position) else {
            return;
        };
        if position == self.selected {
            return;
        }
        self.selected = position;
        self.seen.set(set.set_index);
        self.scroll.set_offset(point(gpui::px(0.), gpui::px(0.)));
        cx.notify();
    }

    /// 탭 줄 위 휠: 줄 단위는 한 번에 한 세트, 픽셀 단위는 누적해 넘긴다. 끝에서 멈춘다.
    fn wheel_tabs(&mut self, delta: ScrollDelta, cx: &mut Context<Self>) {
        let step = match delta {
            ScrollDelta::Lines(lines) => {
                self.wheel = 0.;
                let y = if lines.y != 0. { lines.y } else { lines.x };
                -y.signum() as isize * (y != 0.) as isize
            }
            ScrollDelta::Pixels(pixels) => {
                let y = if pixels.y != gpui::px(0.) {
                    pixels.y
                } else {
                    pixels.x
                };
                self.wheel += f32::from(y);
                if self.wheel.abs() < WHEEL_STEP {
                    return;
                }
                let step = -self.wheel.signum() as isize;
                self.wheel = 0.;
                step
            }
        };
        self.step_set(step, cx);
    }

    /// 세트를 `delta`만큼 넘긴다(음수는 이전). 끝에서 멈춘다.
    pub fn step_set(&mut self, delta: isize, cx: &mut Context<Self>) {
        let last = self.sets.len().saturating_sub(1) as isize;
        let position = (self.selected as isize)
            .saturating_add(delta)
            .clamp(0, last) as usize;
        self.select(position, cx);
    }

    fn tabs(&self, theme: &Theme, scale: f32, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("gem-links-sets")
            .debug_selector(|| "gem-links-sets".into())
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .gap(theme.px(3., scale))
            .on_scroll(cx.listener(|view, event: &ScrollEvent, _, cx| {
                // 수정키 휠은 세트 넘김이 아니므로 건드리지 않고 흘려보낸다.
                if event.modifiers.modified() {
                    return;
                }
                view.wheel_tabs(event.delta, cx);
                cx.stop_propagation();
            }))
            .children(self.sets.iter().enumerate().map(|(index, set)| {
                widgets::ledger_tab(set.title.clone(), index == self.selected, theme, scale)
                    .id(("gem-links-set", index))
                    .debug_selector(move || format!("gem-links-set-{index}"))
                    .min_w_0()
                    .max_w_full()
                    .whitespace_nowrap()
                    .truncate()
                    .on_click(cx.listener(move |view, event, _, cx| {
                        if is_left_click(event) {
                            view.select(index, cx);
                        }
                    }))
            }))
    }
}

impl Render for GemLinksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let groups = self
            .sets
            .get(self.selected)
            .map_or(&[][..], |set| &set.groups[..]);
        let content = div()
            .flex()
            .flex_col()
            .gap(theme.px(6., scale))
            .children(groups.iter().map(|group| {
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .when_some(group.heading.clone(), |block, heading| {
                        let selector = heading.clone();
                        block.child(
                            div()
                                .debug_selector(move || format!("gem-links-group-{selector}"))
                                .text_size(theme.px(theme::TEXT_SM, scale))
                                .text_color(theme::BODY_TEXT)
                                .font_weight(FontWeight::SEMIBOLD)
                                .whitespace_nowrap()
                                .truncate()
                                .child(heading),
                        )
                    })
                    .children(
                        group
                            .gems
                            .iter()
                            .map(|gem| gem.row(self.level, theme, scale)),
                    )
            }));
        let scrollable = self.max_height.is_some();
        let body = div()
            .id("gem-links-scroll")
            .debug_selector(|| "gem-links-scroll".into())
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .child(content);
        let tabs = (self.sets.len() >= 2).then(|| self.tabs(theme, scale, cx));
        // 게임 툴팁처럼 커서 옆에 뜨는 창이라 닫기 버튼이 없다. 세트가 하나면 클릭을 통과시키고,
        // 다음 옴니 키나 게임 창 전환으로 닫힌다(젬 컷 창과 같다).
        let panel = widgets::panel_frame(theme, scale)
            .gap_0()
            .flex_shrink_0()
            .w(theme::px(self.width as f32, scale))
            .when_some(self.max_height, |panel, height| {
                panel.max_h(theme::px(height as f32, scale))
            })
            .child(widgets::overlay_header_tinted(
                self.title.name.clone(),
                self.title.color,
                theme,
                scale,
            ))
            .child(
                widgets::padded(div(), theme, scale)
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .gap(theme.px(6., scale))
                    .children(tabs)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .child(body)
                            .when(scrollable, |body| {
                                body.child(vertical_scrollbar_in_gutter(
                                    &self.scroll,
                                    "gem-links",
                                    scale,
                                ))
                            }),
                    ),
            );
        let measured = Rc::clone(&self.measured);
        let scroll = self.scroll.clone();
        let width = self.width;
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_children_prepainted(move |bounds, _, _| {
                // 높이 상한으로 잘린 본문도 펼친 전체 높이로 잰다.
                let height = bounds[0].size.height + scroll.max_offset().y;
                measured.set((width, physical_height_ceil(height.into(), scale)));
            })
            .child(panel)
    }
}

/// 측정한 내용 높이와 상한으로 (본문 높이 상한, 클릭·휠을 받는지)를 정한다.
/// 넘칠 때만 상한을 걸고, 세트가 여럿이거나 스크롤이 필요할 때만 입력을 받는다.
fn links_layout(content_height: u32, max_height: u32, many_sets: bool) -> (Option<u32>, bool) {
    let applied = (content_height > max_height).then_some(max_height);
    (applied, many_sets || applied.is_some())
}

pub(crate) struct GemLinksWindow {
    window: OverlayWindow<GemLinksView>,
    measured: Rc<Cell<(u32, u32)>>,
    font_size: u8,
    cursor: Option<PhysicalPoint>,
    width: u32,
    /// 클릭·휠을 받는지. 세트가 여럿이면 늘, 하나면 스크롤이 필요한 동안만 켠다.
    interactive: bool,
    /// 지금 뷰에 건 본문 높이 상한. 있으면 본문을 스크롤한다.
    applied_max_height: Option<u32>,
    /// 세트가 둘 이상이라 게임 위 맨 휠로 세트를 넘길 수 있는지.
    many_sets: bool,
    placed: Option<PhysicalRect>,
}

impl GemLinksWindow {
    pub fn open(
        cx: &mut AsyncApp,
        mut view: GemLinksView,
        client: PhysicalRect,
        scale: f32,
        cursor: Option<PhysicalPoint>,
    ) -> anyhow::Result<Self> {
        let measured = Rc::clone(&view.measured);
        let interactive = view.sets.len() >= 2;
        let (opened, font_size, width) = cx.update(|cx| {
            let font_size = cx.global::<Theme>().font_size;
            let initial = item_tooltip_rect(client, font_size, 1, cursor);
            view.width = initial.width;
            open_hidden_overlay(cx, initial, scale, |_, _| view)
                .map(|opened| (opened, font_size, initial.width))
        })?;
        let mode = if interactive {
            WindowMode::Interactive
        } else {
            WindowMode::Passive
        };
        if let Err(error) = adopt_overlay(opened.hwnd(), mode) {
            opened.close(cx);
            return Err(error);
        }
        if measured.get().1 == 0 {
            opened.close(cx);
            anyhow::bail!("젬 링크 창의 내용 높이를 측정하지 못했습니다");
        }
        Ok(Self {
            window: opened,
            measured,
            font_size,
            cursor,
            width,
            interactive,
            applied_max_height: None,
            many_sets: interactive,
            placed: None,
        })
    }

    pub fn place(
        &mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let max_height = (client.height * 3 / 5).max(1);
        let width = item_tooltip_rect(client, self.font_size, 1, self.cursor).width;
        if self.width != width {
            self.width = width;
            let _ = self.window.handle().update(cx, |view, _, cx| {
                view.width = width;
                cx.notify();
            });
        }
        let (measured_width, content_height) = self.measured.get();
        // 최종 폭으로 다시 잰 높이로만 정한다.
        if measured_width != width {
            return false;
        }
        // 탭을 바꿔 내용 높이가 달라지면 상한 안에서 창 높이를 따라가고,
        // 상한을 넘을 때만 본문 스크롤바를 건다.
        let (applied, interactive) = links_layout(content_height, max_height, self.many_sets);
        if interactive != self.interactive {
            let mode = if interactive {
                WindowMode::Interactive
            } else {
                WindowMode::Passive
            };
            match window::set_mode(self.window.hwnd(), mode) {
                Ok(()) => self.interactive = interactive,
                Err(error) => log::warn!("젬 링크 창 입력 모드를 바꾸지 못했습니다: {error}"),
            }
        }
        // 게임 창 높이가 바뀌면 넘친 채로도 상한 값이 달라지므로 값으로 비교한다.
        if applied != self.applied_max_height {
            self.applied_max_height = applied;
            let _ = self.window.handle().update(cx, |view, _, cx| {
                view.set_max_height(applied, cx);
            });
        }
        let rect = item_tooltip_rect(
            client,
            self.font_size,
            content_height.min(max_height),
            self.cursor,
        );
        if self.placed == Some(rect) {
            return false;
        }
        if self.placed.is_some() {
            window::place(self.window.hwnd(), rect);
            window::flush_deferred();
            self.placed = Some(rect);
            return false;
        }
        let _ = place_overlay_and_measure(self.window.hwnd(), rect);
        if !foreground() {
            return false;
        }
        let hwnd = self.window.hwnd();
        if let Err(error) = window::try_show(hwnd) {
            log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
            return false;
        }
        self.placed = Some(rect);
        true
    }

    /// 게임 위 맨 휠로 세트를 넘긴다. 위는 -1(이전), 아래는 +1(다음)이다.
    pub fn step_set(&mut self, cx: &mut AsyncApp, delta: isize) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.step_set(delta, cx);
        });
    }

    /// 훅에 알릴 맨 휠 감시 영역. 보이는 다중 세트 창만 `Some`이다.
    pub fn wheel_watch(&self) -> Option<(PhysicalRect, bool)> {
        self.placed
            .filter(|_| self.many_sets)
            .map(|rect| (rect, self.applied_max_height.is_some()))
    }

    pub fn close(self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if let Some(hook) = hook {
            hook.set_links_wheel(None);
        }
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{group_heading, links_layout, slot_name};

    #[test]
    fn layout_follows_overflow_both_ways() {
        // 단일 세트: 넘치면 상한·입력을 켜고, 다시 맞으면 둘 다 끈다.
        assert_eq!(links_layout(500, 600, false), (None, false));
        assert_eq!(links_layout(500, 360, false), (Some(360), true));
        assert_eq!(links_layout(500, 600, false), (None, false));
        // 넘친 채로 상한만 바뀌어도 새 상한을 건다.
        assert_eq!(links_layout(900, 600, false), (Some(600), true));
        assert_eq!(links_layout(900, 360, false), (Some(360), true));
        // 다중 세트는 맞아도 탭 클릭·휠을 받는다.
        assert_eq!(links_layout(500, 600, true), (None, true));
        assert_eq!(links_layout(600, 600, true), (None, true));
    }

    #[test]
    fn group_heading_joins_only_present_parts_within_utf8_limits() {
        let label = "💎".repeat(4_096);
        assert_eq!(
            group_heading(Some("Boots"), &label).as_deref(),
            Some(format!("신발 | {}", "💎".repeat(80)).as_str())
        );
        assert_eq!(group_heading(None, "보조").as_deref(), Some("보조"));
        assert_eq!(
            group_heading(Some("Body Armour"), "").as_deref(),
            Some("몸통 갑옷")
        );
        assert_eq!(group_heading(None, "  "), None);
        assert_eq!(group_heading(Some(""), ""), None);
    }

    #[test]
    fn slot_names_are_translated_and_unknown_slots_kept() {
        assert_eq!(slot_name("Weapon 1 Swap"), "무기 1 교체");
        assert_eq!(slot_name("Belt"), "허리띠");
        assert_eq!(slot_name("Abyssal Socket"), "Abyssal Socket");
    }
}
