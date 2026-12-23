use std::{cell::Cell, rc::Rc};

use exile_core::{
    datapack::{DataPack, GemKind},
    gem_links::{LinkSet, LinkTarget},
    geometry::{PhysicalPoint, PhysicalRect, PhysicalSize, physical_height_ceil},
    guide::SpanKind,
    ids::GemId,
    settings::OverlayKind,
};
use exile_platform::{
    hook::{HookHandle, ScrollRegion},
    window::{self, WindowMode},
};
use gpui::{
    AsyncApp, Context, Div, FontWeight, Render, Rgba, ScrollDelta, ScrollEvent, ScrollHandle,
    SharedString, Window, div, point, prelude::*, transparent_black,
};

use super::{
    theme::{self, Theme},
    widgets::{self, is_left_click},
};
use crate::overlay::{
    OverlayWindow, TransientPlacement, WindowTheme, item_tooltip_rect, open_hidden_overlay,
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
                    widgets::level_label(required, theme, scale)
                        .debug_selector(move || format!("gem-links-required-{required}")),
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

const WHEEL_STEP: f32 = 24.;

pub struct GemLinksView {
    title: GemLabel,
    sets: Vec<SetView>,
    selected: usize,
    seen: Rc<Cell<usize>>,
    wheel: f32,
    width: u32,
    level: Option<u32>,
    max_height: Option<u32>,
    scroll: ScrollHandle,
    measured: Rc<Cell<PhysicalSize>>,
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
                title: if set.set_title.trim().is_empty() {
                    format!("스킬 세트 {}", set.set_index + 1).into()
                } else {
                    truncate(&set.set_title).into()
                },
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
                if event.modifiers.modified() {
                    return;
                }
                view.wheel_tabs(event.delta, cx);
                cx.stop_propagation();
            }))
            .children(self.sets.iter().enumerate().map(|(index, set)| {
                widgets::ledger_tab(
                    set.title.clone(),
                    index == self.selected,
                    true,
                    theme,
                    scale,
                )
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
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::ItemMenu);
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
                            widgets::section_title(heading, theme, scale)
                                .debug_selector(move || format!("gem-links-group-{selector}"))
                                .text_size(theme.px(theme::TEXT_SM, scale))
                                .text_color(theme::BODY_TEXT)
                                .whitespace_nowrap()
                                .truncate(),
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
            .flex()
            .flex_col()
            .child(content);
        let tabs = (self.sets.len() >= 2).then(|| self.tabs(theme, scale, cx));
        let header =
            widgets::overlay_header_tinted(self.title.name.clone(), self.title.color, theme, scale);
        let content = widgets::padded(div(), theme, scale)
            .flex()
            .flex_col()
            .min_h_0()
            .gap(theme.px(6., scale))
            .children(tabs)
            .child(if scrollable {
                widgets::scroll_area_in_gutter(body, &self.scroll, "gem-links", scale)
            } else {
                div().flex().flex_col().min_h_0().child(
                    body.min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll),
                )
            });
        let panel = widgets::overlay_panel(header, content, None, theme, scale)
            .flex_shrink_0()
            .w(theme::px(self.width as f32, scale))
            .when_some(self.max_height, |panel, height| {
                panel.max_h(theme::px(height as f32, scale))
            });
        let measured = Rc::clone(&self.measured);
        let scroll = self.scroll.clone();
        let width = self.width;
        widgets::measured_viewport(panel, move |panel, _, _| {
            let height = panel.size.height + scroll.max_offset().y;
            measured.set(PhysicalSize {
                width,
                height: physical_height_ceil(height.into(), scale),
            });
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
struct LinksLayout {
    max_height: Option<u32>,
    interactive: bool,
}

fn links_layout(content_height: u32, max_height: u32, many_sets: bool) -> LinksLayout {
    let applied = (content_height > max_height).then_some(max_height);
    LinksLayout {
        max_height: applied,
        interactive: many_sets || applied.is_some(),
    }
}

pub(crate) struct GemLinksWindow {
    window: OverlayWindow<GemLinksView>,
    measured: Rc<Cell<PhysicalSize>>,
    font_size: u8,
    cursor: Option<PhysicalPoint>,
    width: u32,
    interactive: bool,
    applied_max_height: Option<u32>,
    many_sets: bool,
    placement: TransientPlacement,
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
            let font_size = cx.global::<Theme>().font_sizes().of(OverlayKind::ItemMenu);
            let initial = item_tooltip_rect(client, font_size, 1, cursor);
            view.width = initial.width;
            open_hidden_overlay(
                cx,
                WindowTheme::Overlay(OverlayKind::ItemMenu),
                initial,
                scale,
                |_, _| view,
            )
            .map(|opened| (opened, font_size, initial.width))
        })?;
        let mode = if interactive {
            WindowMode::Interactive
        } else {
            WindowMode::Passive
        };
        let opened = opened.adopt(cx, mode)?;
        if measured.get().height == 0 {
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
            placement: TransientPlacement::Hidden,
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
        let PhysicalSize {
            width: measured_width,
            height: content_height,
        } = self.measured.get();
        if measured_width != width {
            return false;
        }
        let LinksLayout {
            max_height: applied,
            interactive,
        } = links_layout(content_height, max_height, self.many_sets);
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
        self.placement.place(self.window.hwnd(), rect, foreground)
    }

    /// 게임 위 맨 휠로 세트를 넘긴다. 위는 -1(이전), 아래는 +1(다음)이다.
    pub fn step_set(&mut self, cx: &mut AsyncApp, delta: isize) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.step_set(delta, cx);
        });
    }

    /// 보이는 다중 세트 창의 실측 영역만 맨 휠 훅에 알린다.
    pub fn wheel_watch(&self) -> Option<ScrollRegion> {
        self.cover()
            .filter(|_| self.many_sets)
            .map(|rect| ScrollRegion {
                rect,
                scrollable: self.applied_max_height.is_some(),
            })
    }

    /// 세트 수와 상관없이 지금 보이는 창의 실측 화면 영역.
    pub fn cover(&self) -> Option<PhysicalRect> {
        self.placement.rect()
    }

    pub fn close(mut self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if let Some(hook) = hook {
            hook.set_links_wheel(None);
            hook.set_links_cover(None);
        }
        self.placement.hide(self.window.hwnd());
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unmeasurable_links_window(
        app: &mut gpui::TestAppContext,
        client: PhysicalRect,
    ) -> GemLinksWindow {
        app.update(|cx| {
            cx.set_global(super::super::fonts::resolve_theme(&Default::default(), &[]));
        });
        let width = item_tooltip_rect(client, 14, 1, None).width;
        let window = OverlayWindow::test_window(
            app,
            WindowTheme::Overlay(OverlayKind::ItemMenu),
            GemLinksView {
                title: GemLabel {
                    name: "Synthetic gem".into(),
                    color: theme::TEXT,
                    target: true,
                    indented: false,
                    required_level: 0,
                },
                sets: Vec::new(),
                selected: 0,
                seen: Rc::default(),
                wheel: 0.,
                width,
                level: None,
                max_height: None,
                scroll: ScrollHandle::new(),
                measured: Rc::default(),
            },
        );
        GemLinksWindow {
            window,
            measured: Rc::new(Cell::new(PhysicalSize { width, height: 100 })),
            font_size: 14,
            cursor: None,
            width,
            interactive: true,
            applied_max_height: None,
            many_sets: true,
            placement: TransientPlacement::Hidden,
        }
    }

    const PLACEMENT_CLIENT: PhysicalRect = PhysicalRect {
        x: 20,
        y: 30,
        width: 800,
        height: 600,
    };

    #[test]
    fn gem_placement_failure_links_never_reaches_first_show_gate() {
        let mut app = gpui::TestAppContext::single();
        let mut popup = unmeasurable_links_window(&mut app, PLACEMENT_CLIENT);
        assert!(!popup.place(&mut app.to_async(), PLACEMENT_CLIENT, || {
            panic!("first show attempted without a verified links rectangle")
        }));
        assert!(popup.cover().is_none());
    }

    #[test]
    fn gem_placement_failure_links_does_not_publish_unmeasured_wheel_area() {
        let mut app = gpui::TestAppContext::single();
        let mut popup = unmeasurable_links_window(&mut app, PLACEMENT_CLIENT);
        let before = item_tooltip_rect(PLACEMENT_CLIENT, 14, 100, None);
        popup.placement = TransientPlacement::Shown(Some(before));
        let moved = PhysicalRect {
            x: PLACEMENT_CLIENT.x + 200,
            ..PLACEMENT_CLIENT
        };
        assert!(!popup.place(&mut app.to_async(), moved, || true));
        assert_eq!(popup.wheel_watch().map(|watch| watch.rect), None);
        assert_eq!(popup.cover(), None);
    }

    #[test]
    fn layout_follows_overflow_both_ways() {
        for (height, limit, many_sets, max_height, interactive) in [
            (500, 600, false, None, false),
            (500, 360, false, Some(360), true),
            (900, 600, false, Some(600), true),
            (900, 360, false, Some(360), true),
            (500, 600, true, None, true),
            (600, 600, true, None, true),
        ] {
            assert_eq!(
                links_layout(height, limit, many_sets),
                LinksLayout {
                    max_height,
                    interactive
                }
            );
        }
    }

    #[test]
    fn blank_tab_titles_use_original_skill_set_numbers() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../core/tests/fixtures/datapack-mini");
        let pack = DataPack::load(&root, exile_core::game::Game::Poe1).unwrap();
        let sets = [(1, ""), (2, "보스전"), (3, "   ")]
            .map(|(set_index, title)| LinkSet {
                set_index,
                set_title: title.into(),
                groups: Vec::new(),
            })
            .into();
        let view = GemLinksView::new(&pack, &LinkTarget::Uncut(GemKind::Skill), sets);

        let titles: Vec<_> = view.sets.iter().map(|set| &*set.title).collect();
        assert_eq!(titles, ["스킬 세트 2", "보스전", "스킬 세트 4"]);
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
