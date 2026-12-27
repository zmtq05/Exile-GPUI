use crate::ui::widgets::Pressable as _;
use exile_core::input::scene::{Surface, SurfaceKind, Wheel};
use std::{cell::Cell, rc::Rc};

use exile_core::{
    datapack::{DataPack, GemColor, GemKind},
    gem_links::{LinkSet, LinkTarget},
    geometry::{PhysicalPoint, PhysicalRect, PhysicalSize, physical_height_ceil},
    guide::SpanKind,
    ids::GemId,
    pob::gems,
    settings::OverlayKind,
};
use exile_platform::window::WindowMode;
use gpui::{
    AsyncApp, Context, Div, Entity, EventEmitter, FontWeight, Render, ScrollDelta, ScrollEvent,
    ScrollHandle, SharedString, Subscription, Window, WindowId, div, point, prelude::*,
};

use super::{
    SessionModel,
    theme::{self, Theme},
    widgets::{self},
};
use crate::overlay::{
    OverlayWindow, TransientPlacement, WindowTheme, item_tooltip_rect, open_hidden_overlay,
};

struct GemLabel {
    name: SharedString,
    color: GemColor,
    target: bool,
    indented: bool,
    required_level: u32,
}

impl GemLabel {
    fn new(pack: &DataPack, gem: Option<&GemId>, name_spec: &str, target: bool) -> Self {
        let entry = gem.and_then(|gem| pack.gems.get(gem));
        Self {
            name: match gem.and_then(|gem| pack.names.gems.get(gem)) {
                Some(name) if gems::is_transfigured(pack.meta.game, name_spec, &name.en) => {
                    format!("{} ({name_spec})", name.ko).into()
                }
                Some(name) => name.ko.as_str().into(),
                None => name_spec.into(),
            },
            color: entry.map_or(GemColor::White, |gem| gem.color),
            target,
            indented: entry.is_some_and(|gem| gem.support),
            required_level: entry.map_or(0, |gem| gem.required_level),
        }
    }

    /// 묶음의 한 줄. `tie`는 묶음을 잇는 세로선이 이 줄의 위아래로 이어지는지다.
    fn row(&self, level: Option<u32>, tie: Tie, theme: &Theme, scale: f32) -> Div {
        let name = self.name.clone();
        let locked = level.is_some_and(|level| self.required_level > level);
        let indent = if self.indented { GEM_INDENT } else { 0. };
        let half = ROW_HEIGHT / 2.;
        let rule = |selector: &'static str| {
            let name = self.name.clone();
            div()
                .absolute()
                .left(theme.px(TRUNK_X, scale))
                .bg(theme.colors.line)
                .debug_selector(move || format!("gem-links-{selector}-{name}"))
        };
        let line = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .ml(theme.px(indent, scale))
            .pl(theme.px(DOT_X, scale))
            .pr(theme.px(4., scale))
            .gap(theme.px(6., scale))
            .rounded(theme.radius(theme::Radius::Control, scale))
            .debug_selector(move || format!("gem-links-gem-{name}"))
            .when(self.target, |line| {
                line.bg(widgets::Surface::Overlay.fills(theme).rest)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.colors.text)
            })
            .child({
                let name = self.name.clone();
                div()
                    .flex_shrink_0()
                    .size(theme.px(DOT_SIZE, scale))
                    .rounded_full()
                    .bg(theme.span_color(SpanKind::Gem(self.color)))
                    .debug_selector(move || format!("gem-links-dot-{name}"))
            })
            .child(
                div()
                    .min_w_0()
                    .whitespace_nowrap()
                    .truncate()
                    .when(locked, |name| name.text_color(theme.colors.muted_text))
                    .child(self.name.clone()),
            )
            .when(locked, |line| {
                let required = self.required_level;
                line.child(
                    widgets::level_label(required, theme, scale)
                        .debug_selector(move || format!("gem-links-required-{required}")),
                )
            });
        // 선을 먼저 그려 점이 선 위에 놓인다.
        div()
            .relative()
            .flex()
            .flex_shrink_0()
            .h(theme.px(ROW_HEIGHT, scale))
            .when(tie.up, |row| {
                row.child(
                    rule("trunk-up")
                        .top_0()
                        .h(theme.px(half, scale))
                        .w(theme::border_width(scale)),
                )
            })
            .when(tie.down, |row| {
                row.child(
                    rule("trunk-down")
                        .top(theme.px(half, scale))
                        .bottom_0()
                        .w(theme::border_width(scale)),
                )
            })
            .when(self.indented && (tie.up || tie.down), |row| {
                row.child(
                    rule("branch")
                        .top(theme.px(half, scale))
                        .h(theme::border_width(scale))
                        .w(theme.px(indent + DOT_X - TRUNK_X, scale)),
                )
            })
            .child(line)
    }
}

#[derive(Clone, Copy)]
struct Tie {
    up: bool,
    down: bool,
}

const ROW_HEIGHT: f32 = 22.;
const DOT_SIZE: f32 = 8.;
/// 점의 왼쪽 여백.
const DOT_X: f32 = 6.;
/// 묶음을 잇는 세로선. 들여쓰지 않은 젬의 점 가운데를 지난다.
const TRUNK_X: f32 = DOT_X + DOT_SIZE / 2. - 1.;
const GEM_INDENT: f32 = 18.;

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

fn group_heading(label: &str) -> Option<SharedString> {
    let label = truncate(label).trim();
    (!label.is_empty()).then(|| label.to_owned().into())
}

const WHEEL_STEP: f32 = 24.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GemLinksEvent {
    Close,
}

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

impl EventEmitter<GemLinksEvent> for GemLinksView {}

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
                            heading: group_heading(&group.label),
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
            .border_b(theme::border_width(scale))
            .border_color(theme.colors.line)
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
                .debug_selector(move || format!("gem-links-set-{index}"))
                .min_w_0()
                .max_w_full()
                .whitespace_nowrap()
                .truncate()
                .pressable(
                    ("gem-links-set", index),
                    true,
                    cx.listener(move |view, _, _, cx| {
                        view.select(index, cx);
                    }),
                )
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
        let content =
            div()
                .flex()
                .flex_col()
                .gap(theme.px(12., scale))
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
                                    .text_size(theme.px(theme::TEXT_SUB, scale))
                                    .text_color(theme.colors.muted_text)
                                    .whitespace_nowrap()
                                    .truncate(),
                            )
                        })
                        .children(group.gems.iter().enumerate().map(|(index, gem)| {
                            let tie = Tie {
                                up: index > 0,
                                down: index + 1 < group.gems.len(),
                            };
                            gem.row(self.level, tie, theme, scale)
                        }))
                }));
        let scrollable = self.max_height.is_some();
        let body = div()
            .id("gem-links-scroll")
            .debug_selector(|| "gem-links-scroll".into())
            .flex()
            .flex_col()
            .child(content);
        let close = widgets::OverlayTitleBar::new(
            self.title.name.clone(),
            widgets::CloseAction::new(
                "gem-links-close",
                cx.listener(|_, _, _, cx| cx.emit(GemLinksEvent::Close)),
            ),
        )
        .title_color(theme.span_color(SpanKind::Gem(self.title.color)));
        let scrollbar = if scrollable {
            widgets::OverlayScrollbar::InGutter
        } else {
            widgets::OverlayScrollbar::Bare
        };
        let mut scroll_body =
            widgets::OverlayScroll::new(body, &self.scroll, "gem-links", scrollbar)
                .padding(
                    theme::PADDING,
                    theme::PANEL_PADDING_Y,
                    theme::PANEL_PADDING_Y,
                )
                .gap(6.);
        if let Some(tabs) = (self.sets.len() >= 2).then(|| self.tabs(theme, scale, cx)) {
            scroll_body = scroll_body.top(div().child(tabs));
        }
        let panel = widgets::overlay_panel(
            close,
            widgets::OverlayBody::Scroll(scroll_body),
            None,
            theme,
            scale,
        )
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

pub(crate) struct GemLinksWindow {
    window: OverlayWindow<GemLinksView>,
    _subscription: Subscription,
    measured: Rc<Cell<PhysicalSize>>,
    font_size: u8,
    cursor: Option<PhysicalPoint>,
    width: u32,
    applied_max_height: Option<u32>,
    many_sets: bool,
    placement: TransientPlacement,
}

impl GemLinksWindow {
    fn subscribe(
        cx: &mut Context<GemLinksView>,
        model: &Entity<SessionModel>,
        id: WindowId,
        on_close: impl Fn(WindowId) + 'static,
    ) -> Subscription {
        let close = cx.subscribe(&cx.entity(), move |_, _, &event, _| match event {
            GemLinksEvent::Close => on_close(id),
        });
        let generation = model.read(cx).session.view_generation();
        let level = cx.observe(model, move |view, model, cx| {
            let session = &model.read(cx).session;
            let level = session.search_context().level;
            if session.view_generation() == generation && view.level != level {
                view.level = level;
                cx.notify();
            }
        });
        Subscription::join(close, level)
    }

    pub fn open(
        cx: &mut AsyncApp,
        mut view: GemLinksView,
        model: &Entity<SessionModel>,
        client: PhysicalRect,
        scale: f32,
        cursor: Option<PhysicalPoint>,
        on_close: impl Fn(WindowId) + 'static,
    ) -> anyhow::Result<Self> {
        let measured = Rc::clone(&view.measured);
        let many_sets = view.sets.len() >= 2;
        let mut subscription = None;
        let (opened, font_size, width) = cx.update(|cx| {
            let font_size = cx.global::<Theme>().font_sizes().of(OverlayKind::ItemMenu);
            let initial = item_tooltip_rect(client, font_size, 1, cursor);
            view.width = initial.width;
            open_hidden_overlay(
                cx,
                WindowTheme::Overlay(OverlayKind::ItemMenu),
                initial,
                scale,
                |window, cx| {
                    let id = window.window_handle().window_id();
                    subscription = Some(Self::subscribe(cx, model, id, on_close));
                    view
                },
            )
            .map(|opened| (opened, font_size, initial.width))
        })?;
        let opened = opened.adopt(cx, WindowMode::Interactive, Some(SurfaceKind::GemLinks))?;
        if measured.get().height == 0 {
            opened.close(cx);
            anyhow::bail!("젬 링크 창의 내용 높이를 측정하지 못했습니다");
        }
        Ok(Self {
            window: opened,
            _subscription: subscription.expect("젬 링크 창 구독"),
            measured,
            font_size,
            cursor,
            width,
            applied_max_height: None,
            many_sets,
            placement: TransientPlacement::Hidden,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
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
        let applied = (content_height > max_height).then_some(max_height);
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

    /// 세트가 여럿이면 창 밖 휠로도 세트를 넘긴다. 본문이 넘치면 창 위 휠은 스크롤 몫이다.
    pub(crate) fn wheel(&self) -> Wheel {
        if self.many_sets {
            Wheel::Sets {
                takes: self.applied_max_height.is_some(),
            }
        } else {
            Wheel::Takes
        }
    }

    pub(crate) fn surface(&self) -> Option<Surface> {
        Some(Surface {
            wheel: self.wheel(),
            ..self.window.surface()?
        })
    }

    pub fn close(mut self, cx: &mut AsyncApp) {
        self.placement.hide(self.window.hwnd());
        self.window.close(cx);
    }
    #[cfg(all(test, windows))]
    pub(crate) fn test_popup(
        app: &mut gpui::TestAppContext,
        hwnd: exile_platform::Hwnd,
        view: GemLinksView,
        model: &Entity<SessionModel>,
        rect: PhysicalRect,
        on_close: impl Fn(WindowId) + 'static,
    ) -> Self {
        let many_sets = view.sets.len() >= 2;
        let measured = Rc::clone(&view.measured);
        let width = view.width;
        let window =
            OverlayWindow::test_window(app, WindowTheme::Overlay(OverlayKind::ItemMenu), view)
                .with_test_hwnd(hwnd);
        let id = window.handle().window_id();
        let subscription = window
            .handle()
            .update(app, |_, _, cx| Self::subscribe(cx, model, id, on_close))
            .unwrap();
        Self {
            window,
            _subscription: subscription,
            measured,
            font_size: 14,
            cursor: None,
            width,
            applied_max_height: None,
            many_sets,
            placement: TransientPlacement::Shown(Some(rect)),
        }
    }

    #[cfg(test)]
    pub(crate) fn test_handle(&self) -> gpui::AnyWindowHandle {
        self.window.handle().into()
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
                    color: GemColor::White,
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
            _subscription: Subscription::new(|| {}),
            measured: Rc::new(Cell::new(PhysicalSize { width, height: 100 })),
            font_size: 14,
            cursor: None,
            width,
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
        assert!(popup.placement.rect().is_none());
    }

    #[test]
    fn gem_placement_failure_links_clears_stale_bounds() {
        let mut app = gpui::TestAppContext::single();
        let mut popup = unmeasurable_links_window(&mut app, PLACEMENT_CLIENT);
        let before = item_tooltip_rect(PLACEMENT_CLIENT, 14, 100, None);
        popup.placement = TransientPlacement::Shown(Some(before));
        let moved = PhysicalRect {
            x: PLACEMENT_CLIENT.x + 200,
            ..PLACEMENT_CLIENT
        };
        assert!(!popup.place(&mut app.to_async(), moved, || true));
        assert_eq!(popup.placement.rect(), None);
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
    fn group_heading_is_the_written_label_within_utf8_limits() {
        let label = "💎".repeat(4_096);
        assert_eq!(
            group_heading(&label).as_deref(),
            Some("💎".repeat(80).as_str())
        );
        assert_eq!(group_heading(" 보조 ").as_deref(), Some("보조"));
        assert_eq!(group_heading("  "), None);
    }
}
