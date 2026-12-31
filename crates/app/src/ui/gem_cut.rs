use crate::ui::widgets::Pressable as _;
use exile_core::input::scene::{Surface, SurfaceKind};
use std::rc::{Rc, Weak};

use exile_core::{
    datapack::{DataPack, GemColor, GemKind},
    gem_cut,
    geometry::PhysicalRect,
    guide::SpanKind,
    ids::GemId,
    pob::Pob,
    regex::RegexError,
    settings::OverlayKind,
    state::SlotState,
};
use exile_platform::{hook::HookHandle, send, window::WindowMode};
use gpui::{
    AsyncApp, Context, Div, Entity, EventEmitter, FontWeight, Render, ScrollHandle, SharedString,
    Subscription, Window, WindowId, div, point, prelude::*, px,
};

use super::{
    SessionModel,
    theme::{self, Theme},
    widgets::{self, OverlayMessage, TRACK_WIDTH},
};
use crate::copy::{display, feature};
use crate::overlay::{
    OverlayWindow, TransientPlacement, WindowTheme, gem_cut_rect, open_hidden_overlay_with,
};
use crate::session::{NoticeLevel, Session};

pub(super) fn attribute_summary_text(summary: &gem_cut::AttributeSummary) -> Option<SharedString> {
    let levels = [
        ("힘", &summary.strength),
        ("민", &summary.dexterity),
        ("지", &summary.intelligence),
    ]
    .into_iter()
    .filter(|(_, demand)| demand.max_required_level > 0 || demand.max_target_gem_level.is_some())
    .map(|(label, demand)| {
        let required =
            (demand.max_required_level > 0).then(|| demand.max_required_level.to_string());
        let target = demand.max_target_gem_level.map(|level| level.to_string());
        format!(
            "{label} {}/{}",
            required.as_deref().unwrap_or("—"),
            target.as_deref().unwrap_or("—")
        )
    })
    .collect::<Vec<_>>();
    let concentrated = match summary.concentrated() {
        Some(GemColor::Str) => Some("힘 집중"),
        Some(GemColor::Dex) => Some("민첩 집중"),
        Some(GemColor::Int) => Some("지능 집중"),
        _ => None,
    };
    let mut text = if levels.is_empty() {
        String::new()
    } else {
        format!("Lv. 요구/젬 목표: {}", levels.join(", "))
    };
    if let Some(label) = concentrated {
        if !text.is_empty() {
            text.push_str(" | ");
        }
        text.push_str(label);
    }
    (!text.is_empty()).then(|| text.into())
}

struct GemRow {
    id: Option<GemId>,
    name: SharedString,
    color: GemColor,
    acquired: bool,
    cuttable: bool,
}

impl GemRow {
    fn item(&self, can_toggle: bool, theme: &Theme, scale: f32) -> Div {
        div()
            .debug_selector(|| format!("gem-cut-gem-{}", self.name))
            .max_w_full()
            .text_color(theme.span_color(SpanKind::Gem(self.color)))
            .when(self.cuttable, |item| item.font_weight(FontWeight::SEMIBOLD))
            .flex()
            .items_center()
            .gap(theme.px(4., scale))
            .when_some(self.checkbox_state(can_toggle), |item, checked| {
                item.child(widgets::checkbox(checked, theme, scale))
            })
            .child(div().min_w_0().child(self.name.clone()))
    }

    fn checkbox_state(&self, can_toggle: bool) -> Option<bool> {
        can_toggle.then_some(self.acquired)
    }
}

fn first_batch_label(batch_count: usize) -> Option<String> {
    (batch_count > 1).then(|| format!("첫 묶음 검색 | 1/{batch_count}"))
}

struct Group {
    label: SharedString,
    patterns: Vec<String>,
    gems: Vec<GemRow>,
}

struct Set {
    title: SharedString,
    all_patterns: Vec<String>,
    groups: Vec<Group>,
    attribute_summary: Option<SharedString>,
    has_candidates_of_kind: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GemCutEvent {
    Close,
}

pub struct GemCutView {
    sets: Vec<Set>,
    selected: usize,
    list_revision: u64,
    model: Option<(Entity<SessionModel>, u64)>,
    kind: GemKind,
    uncut_level: Option<u32>,
    only_eligible: bool,
    error: Option<SharedString>,
    all_label: &'static str,
    scroll: ScrollHandle,
    on_search: Box<dyn Fn(WindowId, String)>,
}

impl EventEmitter<GemCutEvent> for GemCutView {}

impl GemCutView {
    pub fn new(
        pob: &Pob,
        state: &SlotState,
        (level, acquired): (Option<u32>, &[GemId]),
        kind: GemKind,
        pack: &DataPack,
        uncut_level: Option<u32>,
        on_search: impl Fn(WindowId, String) + 'static,
    ) -> Result<Self, RegexError> {
        let only_eligible = state.gem_cut_only_eligible;
        let sets = Self::build_sets(pob, kind, pack, acquired, uncut_level, only_eligible)?;
        let selection = &state.skill_set_selection;
        let current = level
            .filter(|_| selection.len() == sets.len())
            .and_then(|level| pob.skill_set_for_level(level, selection));
        let fallback = selection
            .iter()
            .take(sets.len())
            .position(|&checked| checked)
            .or_else(|| {
                let id = pob.active_skill_set?;
                pob.skill_sets.iter().position(|set| set.id == id)
            });
        let selected = current
            .or(fallback)
            .filter(|&index| !sets[index].groups.is_empty())
            .or_else(|| {
                let mut candidates = sets.iter().zip(&pob.skill_sets).zip(selection);
                candidates.position(|((set, source), &checked)| {
                    checked
                        && !set.groups.is_empty()
                        && pob
                            .skill_set_start_level(source)
                            .zip(level)
                            .is_none_or(|(start, level)| start <= level)
                })
            })
            .or(fallback)
            .unwrap_or(0);
        let all_label = match kind {
            GemKind::Skill => "모든 스킬 젬",
            GemKind::Support => "모든 보조 젬",
            GemKind::Spirit => "모든 정신력 젬",
        };
        Ok(Self {
            sets,
            selected,
            list_revision: 0,
            model: None,
            kind,
            uncut_level,
            only_eligible,
            error: None,
            all_label,
            scroll: ScrollHandle::new(),
            on_search: Box::new(on_search),
        })
    }

    fn build_sets(
        pob: &Pob,
        kind: GemKind,
        pack: &DataPack,
        acquired: &[GemId],
        uncut_level: Option<u32>,
        only_eligible: bool,
    ) -> Result<Vec<Set>, RegexError> {
        pob.skill_sets
            .iter()
            .enumerate()
            .map(|(index, set)| {
                let cut = gem_cut::for_set(set, kind, pack, acquired, uncut_level, only_eligible)?;
                let groups = cut.groups.into_iter().map(|group| Group {
                    label: group.label.into(),
                    patterns: group.patterns,
                    gems: group
                        .gems
                        .into_iter()
                        .map(|gem| GemRow {
                            id: gem.id.cloned(),
                            name: gem.name.into(),
                            color: gem.color,
                            acquired: gem.acquired,
                            cuttable: gem.cuttable,
                        })
                        .collect(),
                });
                Ok(Set {
                    title: display::skill_set_title(&set.title, index).as_ref().into(),
                    all_patterns: cut.all_patterns,
                    has_candidates_of_kind: cut.has_candidates_of_kind,
                    groups: groups.collect(),
                    attribute_summary: attribute_summary_text(&gem_cut::attribute_summary(
                        [set],
                        pack,
                    )),
                })
            })
            .collect()
    }

    fn subscribe(
        &self,
        id: WindowId,
        on_close: impl Fn(WindowId) + 'static,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let close = cx.subscribe(&cx.entity(), move |_, _, &GemCutEvent::Close, _| {
            on_close(id)
        });
        let Some((model, _)) = &self.model else {
            return close;
        };
        let context = |s: &Session| (s.character_unconfirmed(), s.area_generation());
        let opened = context(&model.read(cx).session);
        let changes = cx.observe(model, move |view, model, cx| {
            if context(&model.read(cx).session) != opened && view.model.take().is_some() {
                cx.emit(GemCutEvent::Close);
            }
        });
        Subscription::join(close, changes)
    }

    pub(crate) fn bind(&mut self, model: Entity<SessionModel>, generation: u64) {
        self.model = Some((model, generation));
    }

    fn update_gems(&mut self, gem: Option<&GemId>, cx: &mut Context<Self>) {
        let Some((model, generation)) = &self.model else {
            return;
        };
        let updated: Result<_, String> = model.update(cx, |model, cx| {
            let session = &mut model.session;
            if session.view_generation() != *generation {
                return Ok(None);
            }
            if let Some(gem) = gem {
                if session.character_unconfirmed() {
                    return Err(crate::copy::notice::CONFIRM_ACQUISITION_SLOT.into());
                }
                session.toggle_purchase(gem).map_err(|notice| notice.text)?;
                cx.notify();
            }
            let only_eligible = if gem.is_some() {
                self.only_eligible
            } else {
                !self.only_eligible
            };
            let Some(pob) = session.active_pob() else {
                return Ok(None);
            };
            let (_, acquired) = session.gem_cut_character();
            let sets = Self::build_sets(
                pob,
                self.kind,
                session.pack(),
                acquired,
                self.uncut_level,
                only_eligible,
            )
            .map_err(|error| error.to_string())?;
            if gem.is_none()
                && !session.character_unconfirmed()
                && session.set_gem_cut_only_eligible(only_eligible)
            {
                cx.notify();
            }
            Ok(Some((sets, only_eligible)))
        });
        self.error = match updated {
            Ok(Some((sets, only_eligible))) => {
                self.sets = sets;
                // 필터를 끈 채 획득만 바꾸면 행과 검색 묶음은 그대로다.
                if gem.is_none() || only_eligible {
                    self.list_revision += 1;
                }
                self.only_eligible = only_eligible;
                None
            }
            Ok(None) => Some("표시할 정보가 바뀌었습니다. 세공 창을 다시 여세요".into()),
            Err(error) => Some(error.into()),
        };
        cx.notify();
    }

    fn search(&self, window: &Window, revision: u64, group: Option<usize>, page: usize) {
        // 다시 그리기 전에는 이전 목록의 클릭이 들어올 수 있다.
        if self.list_revision != revision {
            return;
        }
        let set = &self.sets[self.selected];
        let patterns = group.map_or(&set.all_patterns, |index| &set.groups[index].patterns);
        (self.on_search)(window.window_handle().window_id(), patterns[page].clone());
    }

    fn search_row(
        &self,
        group: Option<usize>,
        theme: &Theme,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let revision = self.list_revision;
        let set = &self.sets[self.selected];
        let (label, patterns, gems) = match group {
            Some(index) => {
                let group = &set.groups[index];
                (
                    group.label.clone(),
                    group.patterns.as_slice(),
                    group.gems.as_slice(),
                )
            }
            None => (self.all_label.into(), set.all_patterns.as_slice(), &[][..]),
        };
        let batch_count = patterns.len();
        let preview = div()
            .debug_selector(|| format!("gem-cut-search-{label}"))
            .w_full()
            .flex_shrink_0()
            .px(theme.px(5., scale))
            .py(theme.px(2., scale))
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(theme.px(6., scale))
            .child(div().font_weight(FontWeight::BOLD).child(label.clone()))
            .when_some(first_batch_label(batch_count), |heading, suffix| {
                heading.child(
                    div()
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .text_color(theme.colors.muted_text)
                        .child(suffix),
                )
            });
        let preview = preview
            .when(batch_count == 0, |preview| {
                preview.text_color(theme.colors.muted_text)
            })
            .rounded(theme.radius(theme::Radius::Control, scale))
            .pressable_fill(
                "search",
                batch_count != 0,
                theme,
                cx.listener(move |view, _, window, _| view.search(window, revision, group, 0)),
            );
        div()
            // 누른 사이에 목록이 바뀌면 같은 자리의 다른 항목으로 클릭이 이어지지 않는다.
            .id(("gem-cut-row", revision))
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .gap(theme.px(4., scale))
            .border_t(theme::border_width(scale))
            .border_color(theme.colors.line)
            .pt(theme.px(4., scale))
            .child(preview)
            .when(!gems.is_empty(), |row| {
                row.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .gap_x(theme.px(8., scale))
                        .children(gems.iter().enumerate().map(|(index, gem)| {
                            let toggle_id = gem.id.as_ref().filter(|_| self.model.is_some());
                            let id = toggle_id.cloned();
                            gem.item(toggle_id.is_some(), theme, scale)
                                .when(toggle_id.is_some(), |item| {
                                    item.hover(|style| {
                                        style.bg(widgets::Surface::Overlay.fills(theme).rest)
                                    })
                                })
                                .pressable(
                                    ("gem-acquired", index),
                                    toggle_id.is_some(),
                                    cx.listener(move |view, event: &gpui::ClickEvent, _, cx| {
                                        if view.list_revision != revision
                                            || (view.only_eligible && event.click_count() != 1)
                                        {
                                            return;
                                        }
                                        if let Some(id) = &id {
                                            view.update_gems(Some(id), cx);
                                        }
                                    }),
                                )
                        })),
                )
            })
            .children((0..batch_count).map(|page| {
                let button_label = if batch_count == 1 {
                    "검색".into()
                } else {
                    format!("검색 {}/{batch_count}", page + 1)
                };
                widgets::button(
                    button_label.clone(),
                    widgets::ButtonKind::Normal,
                    theme,
                    scale,
                )
                .debug_selector(|| format!("gem-cut-button-{label}:{button_label}"))
                .whitespace_nowrap()
                .pressable(
                    ("search-page", page),
                    true,
                    cx.listener(move |view, _, window, _| {
                        view.search(window, revision, group, page);
                    }),
                )
            }))
    }
}

impl Render for GemCutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::GemCut);
        let body = div()
            .id("gem-cut-scroll")
            .debug_selector(|| "gem-cut-scroll".into())
            .flex()
            .flex_col()
            .flex_1()
            .pr(theme::px(TRACK_WIDTH, scale))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(theme.px(3., scale))
                    .flex_shrink_0()
                    .children(self.sets.iter().enumerate().map(|(index, set)| {
                        widgets::ledger_tab(
                            set.title.clone(),
                            index == self.selected,
                            true,
                            theme,
                            scale,
                        )
                        .debug_selector(move || format!("gem-cut-set-{index}"))
                        .max_w_full()
                        .pressable(
                            ("skill-set", index),
                            true,
                            cx.listener(move |view, _, _, cx| {
                                if view.selected != index {
                                    view.selected = index;
                                    view.list_revision += 1;
                                    view.scroll.set_offset(point(px(0.), px(0.)));
                                    cx.notify();
                                }
                            }),
                        )
                    })),
            );
        let body = if let Some(set) = self.sets.get(self.selected) {
            body.child(
                div()
                    .id("all-gems")
                    .flex_shrink_0()
                    .child(self.search_row(None, theme, scale, cx)),
            )
            .children((0..set.groups.len()).map(|index| {
                div()
                    .id(("socket-group", index))
                    .flex_shrink_0()
                    .child(self.search_row(Some(index), theme, scale, cx))
            }))
            .when(set.groups.is_empty(), |body| {
                if self.only_eligible && set.has_candidates_of_kind {
                    body.child(widgets::empty_state(
                        "필터로 젬이 모두 숨겨졌습니다",
                        theme,
                        scale,
                    ))
                    .child(
                        div().flex().flex_shrink_0().justify_center().child(
                            widgets::button("모두 보기", widgets::ButtonKind::Normal, theme, scale)
                                .debug_selector(|| "gem-cut-show-all".into())
                                .pressable(
                                    "show-all",
                                    true,
                                    cx.listener(|view, _, _, cx| {
                                        view.update_gems(None, cx);
                                    }),
                                ),
                        ),
                    )
                } else {
                    body.child(widgets::empty_state(
                        "이 종류의 젬이 없습니다",
                        theme,
                        scale,
                    ))
                }
            })
        } else {
            body.child(widgets::empty_state_with_hint(
                "PoB 스킬 세트가 없습니다",
                "설정 > 액트 가이드 > 슬롯에서 PoB를 가져오세요",
                theme,
                scale,
            ))
        };
        let close = widgets::OverlayTitleBar::new(
            feature::GEM_CUT,
            widgets::CloseAction::new(
                "gem-cut-close",
                cx.listener(|_, _, _, cx| cx.emit(GemCutEvent::Close)),
            ),
        );
        let summary = self
            .sets
            .get(self.selected)
            .and_then(|set| set.attribute_summary.clone());
        let has_top = summary.is_some() || self.model.is_some();
        let mut scroll_body = widgets::OverlayScroll::new(
            body,
            &self.scroll,
            "gem-cut",
            widgets::OverlayScrollbar::Overlay,
        )
        .padding(
            theme::PADDING,
            theme::PANEL_PADDING_Y,
            theme::PANEL_PADDING_Y,
        )
        .gap(6.);
        if has_top {
            scroll_body = scroll_body.top(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.px(6., scale))
                    .when_some(summary, |panel, summary| {
                        panel.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.colors.muted_text)
                                .text_size(theme.px(theme::TEXT_SUB, scale))
                                .debug_selector(|| format!("gem-attributes-{summary}"))
                                .child(summary),
                        )
                    })
                    .when(self.model.is_some(), |panel| {
                        panel.child(
                            widgets::filter_chip(
                                "미획득, 세공 가능만 보기",
                                widgets::ChipState::on(self.only_eligible),
                                true,
                                widgets::Surface::Overlay,
                                theme,
                                scale,
                            )
                            .debug_selector(|| "gem-cut-eligible-gems".into())
                            .pressable(
                                "eligible-gems",
                                true,
                                cx.listener(|view, _, _, cx| {
                                    view.update_gems(None, cx);
                                }),
                            ),
                        )
                    }),
            );
        }
        // 목록을 밀지 않도록 바닥줄에 둔다.
        let footer = self.error.clone().map(|error| {
            widgets::OverlayFooter::row(theme, scale, |footer| {
                footer.child(widgets::footer_line(
                    Some(OverlayMessage {
                        level: NoticeLevel::Error,
                        text: error,
                    }),
                    gpui::Empty,
                    theme,
                    scale,
                ))
            })
        });
        widgets::overlay_panel(
            close,
            widgets::OverlayBody::Scroll(scroll_body),
            footer,
            theme,
            scale,
        )
        .size_full()
    }
}

pub(crate) struct GemCutWindow {
    window: OverlayWindow<GemCutView>,
    _subscription: Subscription,
    hook: Weak<HookHandle>,
    font_size: u8,
    placement: TransientPlacement,
    pub(crate) alt_held: bool,
    pub(crate) generation: u64,
}

impl GemCutWindow {
    pub(crate) fn surface(&self) -> Option<Surface> {
        self.window.surface()
    }

    pub(crate) async fn open(
        cx: &mut AsyncApp,
        view: GemCutView,
        client: PhysicalRect,
        scale: f32,
        hook: &Rc<HookHandle>,
        generation: u64,
        on_close: impl Fn(WindowId) + 'static,
    ) -> anyhow::Result<Self> {
        let font_size = cx.update(|cx| cx.global::<Theme>().font_sizes().of(OverlayKind::GemCut));
        let (window, subscription) = open_hidden_overlay_with(
            cx,
            WindowTheme::Overlay(OverlayKind::GemCut),
            gem_cut_rect(client, font_size),
            scale,
            move |window, cx| {
                let id = window.window_handle().window_id();
                let subscription = view.subscribe(id, on_close, cx);
                (view, subscription)
            },
        )
        .await?;
        let window = window.adopt(cx, WindowMode::Interactive, Some(SurfaceKind::GemCut))?;
        Ok(Self {
            window,
            _subscription: subscription,
            hook: Rc::downgrade(hook),
            font_size,
            placement: TransientPlacement::Hidden,
            alt_held: send::alt_held(),
            generation,
        })
    }

    pub(crate) fn place(&mut self, client: PhysicalRect, foreground: impl Fn() -> bool) -> bool {
        let hwnd = self.window.hwnd();
        if !self.placement.is_visible() {
            self.alt_held = send::alt_held();
        }
        if self.alt_held {
            if self.placement.is_visible()
                && let Some(hook) = self.hook.upgrade()
            {
                hook.watch_gem_cut(None);
            }
            self.placement.hide(hwnd);
            return false;
        }
        let rect = gem_cut_rect(client, self.font_size);
        let first = self.placement.place(hwnd, rect, foreground);
        if first {
            if let Some(hook) = self.hook.upgrade() {
                hook.watch_gem_cut(Some(self.id().as_u64()));
            }
            self.alt_held = send::alt_held();
        }
        first
    }

    pub(crate) fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub(crate) fn visible(&self) -> bool {
        self.placement.is_visible() && !self.alt_held
    }

    pub(crate) fn close(mut self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if let Some(hook) = hook {
            hook.watch_gem_cut(None);
        }
        self.placement.hide(self.window.hwnd());
        self.window.close(cx);
    }
    #[cfg(test)]
    pub(crate) fn test_popup(
        app: &mut gpui::TestAppContext,
        view: GemCutView,
        rect: PhysicalRect,
        on_close: impl Fn(WindowId) + 'static,
    ) -> Self {
        let window =
            OverlayWindow::test_window(app, WindowTheme::Overlay(OverlayKind::GemCut), view);
        let id = window.handle().window_id();
        let subscription = window
            .handle()
            .update(app, |view, _, cx| view.subscribe(id, on_close, cx))
            .unwrap();
        Self {
            window,
            _subscription: subscription,
            hook: Weak::new(),
            font_size: 14,
            placement: TransientPlacement::Shown(Some(rect)),
            alt_held: false,
            generation: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn test_handle(&self) -> gpui::AnyWindowHandle {
        self.window.handle().into()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{cell::RefCell, path::Path, rc::Rc};

    use exile_core::{
        game::Game,
        guide::Bandit,
        pob::{PobGem, SkillGroup, SkillSet},
    };
    use gpui::{
        Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point,
        TestAppContext, VisualTestContext, size,
    };

    use super::*;

    fn test_app() -> TestAppContext {
        let app = TestAppContext::single();
        app.update(|cx| cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default())));
        app
    }

    fn unmeasurable_cut_window(app: &mut TestAppContext) -> GemCutWindow {
        let window = OverlayWindow::test_window(
            app,
            WindowTheme::Overlay(OverlayKind::GemCut),
            GemCutView {
                sets: vec![],
                selected: 0,
                list_revision: 0,
                all_label: "Synthetic gems",
                model: None,
                kind: GemKind::Skill,
                uncut_level: None,
                only_eligible: false,
                error: None,
                scroll: ScrollHandle::new(),
                on_search: Box::new(|_, _| {}),
            },
        );
        GemCutWindow {
            window,
            _subscription: Subscription::new(|| {}),
            hook: Weak::new(),
            font_size: 14,
            placement: TransientPlacement::Hidden,
            alt_held: false,
            generation: 0,
        }
    }

    const PLACEMENT_CLIENT: PhysicalRect = PhysicalRect {
        x: 20,
        y: 30,
        width: 800,
        height: 600,
    };

    #[test]
    fn gem_placement_failure_cut_never_reaches_first_show_gate() {
        let mut app = test_app();
        let mut popup = unmeasurable_cut_window(&mut app);
        assert!(!popup.place(PLACEMENT_CLIENT, || {
            panic!("first show attempted without a verified cut rectangle")
        }));
        assert!(!popup.visible());
    }

    /// 진짜 창에 붙인 숨은 세공 창.
    #[cfg(windows)]
    pub(crate) fn native_cut_window(hwnd: exile_platform::Hwnd) -> (TestAppContext, GemCutWindow) {
        let mut app = test_app();
        let mut popup = unmeasurable_cut_window(&mut app);
        popup.window = popup
            .window
            .with_test_hwnd(hwnd)
            .adopt(
                &mut app.to_async(),
                WindowMode::Interactive,
                Some(SurfaceKind::GemCut),
            )
            .unwrap();
        (app, popup)
    }

    fn shown_cut_window(client: PhysicalRect) -> (TestAppContext, GemCutWindow) {
        let mut app = test_app();
        let mut popup = unmeasurable_cut_window(&mut app);
        popup.placement = TransientPlacement::Shown(Some(gem_cut_rect(client, popup.font_size)));
        (app, popup)
    }

    #[test]
    fn gem_placement_failure_cut_clears_stale_bounds_without_hiding() {
        let (_app, mut popup) = shown_cut_window(PLACEMENT_CLIENT);
        let moved = PhysicalRect {
            x: PLACEMENT_CLIENT.x + 200,
            ..PLACEMENT_CLIENT
        };
        assert!(!popup.place(moved, || true));
        assert!(popup.visible());
        assert_eq!(popup.placement.rect(), None);
    }

    #[test]
    fn gem_cut_previews_and_explicit_buttons_search_their_exact_batches() {
        let all_buttons = [
            ("gem-cut-button-모든 스킬 젬:검색", "^all single$"),
            ("gem-cut-button-모든 스킬 젬:검색 1/2", "^all first$"),
            ("gem-cut-button-모든 스킬 젬:검색 2/2", "^all second$"),
        ];
        let group_buttons = [
            ("gem-cut-button-Group:검색", "^group single$"),
            ("gem-cut-button-Group:검색 1/2", "^group first$"),
            ("gem-cut-button-Group:검색 2/2", "^group second$"),
        ];
        for batches in [0..0, 0..1, 1..3] {
            let picked = Rc::new(RefCell::new(Vec::new()));
            let callback = Rc::clone(&picked);
            let mut app = test_app();
            let (_, mut cx) = app.add_window_view(|_, _| GemCutView {
                sets: vec![Set {
                    title: "세트 1".into(),
                    attribute_summary: None,
                    has_candidates_of_kind: true,
                    all_patterns: all_buttons[batches.clone()]
                        .iter()
                        .map(|&(_, pattern)| pattern.into())
                        .collect(),
                    groups: vec![Group {
                        label: "Group".into(),
                        patterns: group_buttons[batches.clone()]
                            .iter()
                            .map(|&(_, pattern)| pattern.into())
                            .collect(),
                        gems: vec![],
                    }],
                }],
                selected: 0,
                list_revision: 0,
                all_label: "모든 스킬 젬",
                model: None,
                kind: GemKind::Skill,
                uncut_level: None,
                only_eligible: false,
                error: None,
                scroll: ScrollHandle::new(),
                on_search: Box::new(move |_, pattern| callback.borrow_mut().push(pattern)),
            });
            cx.simulate_resize(size(px(360.), px(360.)));
            cx.run_until_parked_with_frame();

            let mut check_click = |selector, expected: Option<&str>| {
                let center = cx.debug_bounds(selector).unwrap().center();
                let modifiers = Modifiers::default();
                for (down, up) in [
                    (MouseButton::Right, MouseButton::Right),
                    (MouseButton::Left, MouseButton::Right),
                    (MouseButton::Right, MouseButton::Left),
                ] {
                    cx.simulate_mouse_down(center, down, modifiers);
                    cx.simulate_mouse_up(center, up, modifiers);
                    cx.run_until_parked();
                    assert!(picked.borrow().is_empty(), "{selector}");
                }
                cx.simulate_click(center, modifiers);
                cx.run_until_parked();
                let patterns = std::mem::take(&mut *picked.borrow_mut());
                assert!(
                    patterns.iter().map(String::as_str).eq(expected),
                    "{selector}: {patterns:?}"
                );
            };

            for (preview, buttons) in [
                ("gem-cut-search-모든 스킬 젬", all_buttons),
                ("gem-cut-search-Group", group_buttons),
            ] {
                check_click(
                    preview,
                    buttons[batches.clone()]
                        .first()
                        .map(|&(_, pattern)| pattern),
                );
                for &(selector, pattern) in &buttons[batches.clone()] {
                    check_click(selector, Some(pattern));
                }
            }
            for buttons in [all_buttons, group_buttons] {
                for (index, (selector, _)) in buttons.into_iter().enumerate() {
                    assert_eq!(
                        cx.debug_bounds(selector).is_some(),
                        batches.contains(&index),
                        "{selector}"
                    );
                }
            }
        }
    }

    #[test]
    fn narrow_gem_cut_scrollbar_reaches_the_last_wrapped_search_batch() {
        let picked = Rc::new(RefCell::new(Vec::new()));
        let callback = Rc::clone(&picked);
        let mut app = test_app();
        let (_, ref mut cx) = app.add_window_view(|_, _| GemCutView {
            sets: vec![Set {
                title: "세트 1".into(),
                attribute_summary: None,
                has_candidates_of_kind: true,
                all_patterns: vec![],
                groups: vec![Group {
                    label: "Group".into(),
                    patterns: (1..=24).map(|batch| format!("^batch {batch}$")).collect(),
                    gems: vec![],
                }],
            }],
            selected: 0,
            list_revision: 0,
            all_label: "모든 스킬 젬",
            model: None,
            kind: GemKind::Skill,
            uncut_level: None,
            only_eligible: false,
            error: None,
            scroll: ScrollHandle::new(),
            on_search: Box::new(move |_, pattern| callback.borrow_mut().push(pattern)),
        });
        cx.simulate_resize(size(px(130.), px(120.)));
        cx.run_until_parked_with_frame();
        let list = cx.debug_bounds("gem-cut-scroll").unwrap();
        let track = cx.debug_bounds("gem-cut-scrollbar").unwrap();
        let down = point(track.center().x, track.bottom() - px(1.));
        let up = point(track.center().x, track.top() + px(1.));
        let first = cx.debug_bounds("gem-cut-button-Group:검색 1/24").unwrap();
        let last = "gem-cut-button-Group:검색 24/24";
        let is_visible = |cx: &mut VisualTestContext| {
            cx.debug_bounds(last)
                .is_some_and(|row| list.contains(&row.center()))
        };
        assert!(track.right() <= px(130.));
        assert_eq!(track.top(), list.top());
        assert_eq!(track.bottom(), list.bottom());
        assert!(cx.debug_bounds(last).unwrap().top() > first.top());
        assert!(!is_visible(cx));

        cx.simulate_click(down, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(is_visible(cx));
        assert_eq!(cx.debug_bounds("gem-cut-scrollbar").unwrap(), track);
        let target = cx.debug_bounds(last).unwrap().center();
        cx.simulate_click(target, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert_eq!(*picked.borrow(), ["^batch 24$"]);

        let last_at_bottom = cx.debug_bounds(last).unwrap();
        cx.simulate_click(up, Modifiers::default());
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds(last).unwrap().top() > last_at_bottom.top());
    }

    #[test]
    fn gem_cut_starts_on_the_checked_character_stage_and_keeps_manual_tab_changes() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
        pack.meta.game = Game::Poe2;
        let raw = r#"<PathOfBuilding2><Build className="Witch"/><Skills activeSkillSet="9">
            <SkillSet id="7" title="Level 1"><Skill enabled="true">
                <Gem nameSpec="Added Cold Damage Support"/>
            </Skill></SkillSet>
            <SkillSet id="9" title="Level 30"><Skill enabled="true">
                <Gem nameSpec="Added Fire Damage Support"/>
            </Skill></SkillSet>
        </Skills></PathOfBuilding2>"#;
        let pob = exile_core::pob::parse(raw, &pack).unwrap();
        let mut state = SlotState {
            last_level: Some(35),
            skill_set_selection: exile_core::state::initial_skill_selection(&pob),
            gem_cut_only_eligible: true,
            ..Default::default()
        };
        let picked = Rc::new(RefCell::new(Vec::new()));
        let open = |state: &SlotState| {
            let picked = Rc::clone(&picked);
            GemCutView::new(
                &pob,
                state,
                (state.last_level, &state.acquired),
                GemKind::Support,
                &pack,
                Some(3),
                move |_, pattern| {
                    picked.borrow_mut().push(pattern);
                },
            )
            .unwrap()
        };

        let mut app = test_app();
        let (_, mut cx) = app.add_window_view(|_, _| open(&state));
        cx.simulate_resize(size(px(360.), px(440.)));
        cx.run_until_parked_with_frame();
        let search = "gem-cut-search-모든 보조 젬";
        for selector in [search, "gem-cut-set-0", search] {
            let center = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked_with_frame();
        }
        assert_eq!(
            *picked.borrow(),
            ["^(화염.피해.추가.보조)$", "^(냉기.피해.추가.보조)$"]
        );

        state
            .acquired
            .push("Metadata/Items/Gems/SupportGemAddedFireDamage".into());
        assert_eq!(open(&state).selected, 0);
        state.last_level = None;
        state.acquired = vec!["Metadata/Items/Gems/SupportGemAddedColdDamage".into()];
        assert_eq!(open(&state).selected, 1);
        state.gem_cut_only_eligible = false;
        assert_eq!(open(&state).selected, 0);
        state.gem_cut_only_eligible = true;
        state.acquired.clear();
        for (level, checked, expected) in [
            (Some(29), vec![true, true], 0),
            (None, vec![true, true], 0),
            (Some(35), vec![true, false], 0),
            (Some(12), vec![false, true], 1),
            (Some(35), vec![false, false], 1),
            (Some(35), vec![true], 0),
        ] {
            state.last_level = level;
            state.skill_set_selection = checked;
            assert_eq!(open(&state).selected, expected);
        }
    }

    #[test]
    fn gem_cut_opens_a_checked_set_with_results_unless_its_stage_is_in_the_future() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
        pack.meta.game = Game::Poe2;
        let raw = r#"<PathOfBuilding2><Build className="Witch"/><Skills>
            <SkillSet id="1" title="Level 1"><Skill enabled="true">
                <Gem nameSpec="Fireball"/>
            </Skill></SkillSet>
            <SkillSet id="2" title="Level 30"><Skill enabled="true">
                <Gem nameSpec="Added Fire Damage Support"/>
            </Skill></SkillSet>
        </Skills></PathOfBuilding2>"#;
        let pob = exile_core::pob::parse(raw, &pack).unwrap();
        for (last_level, check_second, expected) in [
            (None, true, Some("^(화염.피해.추가.보조)$")),
            (Some(29), true, None),
            (None, false, None),
        ] {
            let state = SlotState {
                last_level,
                skill_set_selection: vec![true, check_second],
                gem_cut_only_eligible: true,
                ..Default::default()
            };
            let view = GemCutView::new(
                &pob,
                &state,
                (state.last_level, &state.acquired),
                GemKind::Support,
                &pack,
                Some(3),
                |_, _| {},
            )
            .unwrap();
            assert_eq!(
                view.sets[view.selected]
                    .all_patterns
                    .first()
                    .map(String::as_str),
                expected,
                "level {last_level:?}, second set checked {check_second}"
            );
        }
    }

    #[test]
    fn gem_cut_keeps_the_first_checked_sets_filter_hint_when_no_set_has_results() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
        pack.meta.game = Game::Poe2;
        let raw = r#"<PathOfBuilding2><Build className="Witch"/><Skills>
            <SkillSet id="1" title="Level 1"><Skill enabled="true">
                <Gem nameSpec="Added Cold Damage Support"/>
            </Skill></SkillSet>
            <SkillSet id="2" title="Level 30"><Skill enabled="true">
                <Gem nameSpec="Fireball"/>
            </Skill></SkillSet>
        </Skills></PathOfBuilding2>"#;
        let pob = exile_core::pob::parse(raw, &pack).unwrap();
        let state = SlotState {
            last_level: Some(35),
            skill_set_selection: vec![true, true],
            gem_cut_only_eligible: true,
            acquired: vec!["Metadata/Items/Gems/SupportGemAddedColdDamage".into()],
            ..Default::default()
        };

        let mut app = test_app();
        let (_, mut cx) = app.add_window_view(|_, _| {
            GemCutView::new(
                &pob,
                &state,
                (state.last_level, &state.acquired),
                GemKind::Support,
                &pack,
                Some(3),
                |_, _| {},
            )
            .unwrap()
        });
        cx.simulate_resize(size(px(360.), px(440.)));
        cx.run_until_parked_with_frame();
        assert_eq!(
            (
                cx.debug_bounds("필터로 젬이 모두 숨겨졌습니다").is_some(),
                cx.debug_bounds("이 종류의 젬이 없습니다").is_some(),
            ),
            (true, false),
            "the first checked set has support gems hidden by the filter"
        );
    }

    #[test]
    fn gem_cut_renders_and_searches_the_selected_set_repeatedly() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let pack = DataPack::load(&fixture, Game::Poe1).unwrap();
        let skill_set = |id, label: &str, gem: &str| SkillSet {
            id,
            title: if id == 9 { "   " } else { "첫 세트" }.into(),
            groups: vec![SkillGroup {
                enabled: true,
                label: label.into(),
                slot: None,
                gems: vec![PobGem {
                    level: None,
                    enabled: true,
                    name_spec: String::new(),
                    gem: Some(gem.into()),
                    xml_gem_id: None,
                }],
            }],
        };
        let pob = Pob {
            game: Game::Poe2,
            class: "Sorceress".into(),
            ascendancy: None,
            bandit: Bandit::None,
            active_skill_set: Some(7),
            main_group: None,
            skill_sets: vec![
                skill_set(7, "화염구 묶음", "Metadata/Items/Gems/SkillGemFireball"),
                skill_set(9, "위상 질주 묶음", "Metadata/Items/Gems/SkillGemPhaseRun"),
            ],
            active_spec: None,
            specs: vec![],
            warnings: vec![],
        };
        let picked = Rc::new(RefCell::new(Vec::new()));
        let callback = Rc::clone(&picked);
        let mut app = test_app();
        let (view, ref mut cx) = app.add_window_view(|_, _| {
            GemCutView::new(
                &pob,
                &SlotState {
                    skill_set_selection: vec![false, true],
                    ..Default::default()
                },
                (None, &[]),
                GemKind::Skill,
                &pack,
                None,
                move |_, pattern| {
                    callback.borrow_mut().push(pattern);
                },
            )
            .unwrap()
        });
        view.read_with(cx, |view, _| {
            assert_eq!(view.sets[0].title.as_ref(), "첫 세트");
            assert_eq!(view.sets[1].title.as_ref(), "스킬 세트 2");
        });
        cx.simulate_resize(size(px(360.), px(440.)));
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("gem-cut-search-화염구 묶음").is_none());
        let modifiers = Modifiers::default();
        let mismatched_click = |cx: &mut VisualTestContext, selector| {
            let center = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
            cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
            cx.run_until_parked_with_frame();
        };
        mismatched_click(cx, "gem-cut-search-위상 질주 묶음");
        assert!(picked.borrow().is_empty());
        click(cx, "gem-cut-search-위상 질주 묶음");
        assert_eq!(*picked.borrow(), ["^(위상.질주)$"]);

        mismatched_click(cx, "gem-cut-set-0");
        assert!(cx.debug_bounds("gem-cut-search-화염구 묶음").is_none());
        assert_eq!(*picked.borrow(), ["^(위상.질주)$"]);
        queued_click(cx, "gem-cut-set-0", "gem-cut-search-모든 스킬 젬");
        assert_eq!(*picked.borrow(), ["^(위상.질주)$"]);
        click(cx, "gem-cut-search-화염구 묶음");
        click(cx, "gem-cut-search-모든 스킬 젬");
        assert_eq!(
            *picked.borrow(),
            ["^(위상.질주)$", "^(화염구)$", "^(화염구)$"]
        );
    }

    const LINKED_GEMS: &str = r#"<PathOfBuilding2><Build className="Witch"/><Skills><SkillSet id="1"><Skill label="합성 연결" enabled="true">
            <Gem nameSpec="Fireball" gemId="Metadata/Items/Gems/SkillGemFireball"/>
            <Gem nameSpec="Phase Run" gemId="Metadata/Items/Gems/SkillGemPhaseRun"/>
            </Skill></SkillSet></Skills></PathOfBuilding2>"#;

    const SEPARATE_GEMS: &str = r#"<PathOfBuilding2><Build className="Witch"/><Skills><SkillSet id="1">
            <Skill label="A" enabled="true"><Gem nameSpec="Fireball" gemId="Metadata/Items/Gems/SkillGemFireball"/></Skill>
            <Skill label="B" enabled="true"><Gem nameSpec="Phase Run" gemId="Metadata/Items/Gems/SkillGemPhaseRun"/></Skill>
            </SkillSet></Skills></PathOfBuilding2>"#;

    fn bound_cut(
        app: &mut TestAppContext,
        raw: &str,
        picked: &Rc<RefCell<Vec<String>>>,
    ) -> (Entity<SessionModel>, u64, VisualTestContext) {
        use crate::{session::Session, slots::SlotBank, ui::DebugState};
        use exile_core::{
            guide::Guide,
            settings::Settings,
            state::{Loaded, PobRaw},
        };
        use gpui::AppContext;
        use std::sync::Arc;

        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
        pack.meta.game = Game::Poe2;
        let state = SlotState {
            pob: Some(PobRaw {
                raw: raw.into(),
                imported_at: "synthetic".into(),
            }),
            skill_set_selection: vec![true],
            ..Default::default()
        };
        let second = SlotState {
            gem_cut_only_eligible: true,
            ..state.clone()
        };
        let guide = Guide::new(vec![]);
        let bank = SlotBank::new(
            [(1, state), (2, second)]
                .map(|(slot, value)| {
                    (
                        slot,
                        Loaded {
                            value,
                            writable: true,
                            notices: vec![],
                        },
                    )
                })
                .into(),
            1,
            &pack,
            &guide,
        )
        .unwrap();
        let session = Session::new(Arc::new(pack), guide, bank, &Settings::default()).unwrap();
        let generation = session.view_generation();
        let model = app.new(|_| SessionModel {
            session,
            debug: DebugState::default(),
            force_redraw: false,
        });
        let callback = Rc::clone(picked);
        let (_, cx) = app.add_window_view(|_, cx| {
            let session = &model.read(cx).session;
            let mut view = GemCutView::new(
                session.active_pob().unwrap(),
                session.active_state(),
                session.gem_cut_character(),
                GemKind::Skill,
                session.pack(),
                None,
                move |_, pattern| callback.borrow_mut().push(pattern),
            )
            .unwrap();
            view.bind(model.clone(), generation);
            view
        });
        cx.simulate_resize(size(px(380.), px(440.)));
        cx.run_until_parked_with_frame();
        (model, generation, cx)
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked_with_frame();
    }

    fn click_events(position: Point<Pixels>, click_count: usize) -> [PlatformInput; 2] {
        [
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                click_count,
                ..Default::default()
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                click_count,
                ..Default::default()
            }),
        ]
    }

    // 같은 프레임에 들어온 입력을 모두 처리한 뒤에만 다시 그린다.
    fn dispatch(cx: &mut VisualTestContext, events: impl IntoIterator<Item = PlatformInput>) {
        cx.update(|window, cx| {
            for event in events {
                window.dispatch_event(event, cx);
            }
        });
        cx.run_frame();
    }

    fn queued_click(cx: &mut VisualTestContext, first: &'static str, second: &'static str) {
        let clicks = [first, second].map(|s| click_events(cx.debug_bounds(s).unwrap().center(), 1));
        dispatch(cx, clicks.into_iter().flatten());
    }

    #[test]
    fn filter_change_ignores_queued_searches_from_the_previous_list() {
        for (selector, expected) in [
            ("gem-cut-button-A:검색", "^(화염구)$"),
            ("gem-cut-button-B:검색", "^(위상.질주)$"),
            ("gem-cut-search-A", "^(화염구)$"),
            ("gem-cut-search-B", "^(위상.질주)$"),
            ("gem-cut-search-모든 스킬 젬", "^(화염구|위상.질주)$"),
        ] {
            let mut app = test_app();
            let picked = Rc::new(RefCell::new(Vec::new()));
            let (_, _, ref mut cx) = bound_cut(&mut app, SEPARATE_GEMS, &picked);
            // 필터를 끈 상태에서는 획득해도 같은 자리에서 같은 검색을 할 수 있다.
            queued_click(cx, "gem-cut-gem-화염구", selector);
            assert_eq!(picked.take(), [expected], "{selector}");

            queued_click(cx, "gem-cut-eligible-gems", selector);
            assert!(picked.borrow().is_empty(), "{selector}");
            assert!(cx.debug_bounds("gem-cut-search-A").is_none());
            click(cx, "gem-cut-button-B:검색");
            assert_eq!(*picked.borrow(), ["^(위상.질주)$"]);
        }
    }

    #[test]
    fn filter_change_rejects_gem_clicks_started_on_the_old_list() {
        let mut app = test_app();
        let picked = Rc::new(RefCell::new(Vec::new()));
        let (_, _, ref mut cx) = bound_cut(&mut app, SEPARATE_GEMS, &picked);
        click(cx, "gem-cut-gem-화염구");
        queued_click(cx, "gem-cut-eligible-gems", "gem-cut-gem-화염구");
        assert!(cx.debug_bounds("gem-cut-gem-화염구").is_none());

        // 이번에는 화염구를 누른 채 목록이 바뀌고, 위상 질주 위에서 놓는다.
        click(cx, "gem-cut-eligible-gems");
        let position = cx.debug_bounds("gem-cut-gem-화염구").unwrap().center();
        let filter = cx.debug_bounds("gem-cut-eligible-gems").unwrap().center();
        let [down, up] = click_events(position, 1);
        dispatch(cx, click_events(filter, 1).into_iter().chain([down]));
        let next = cx.debug_bounds("gem-cut-gem-위상 질주").unwrap();
        assert!(next.contains(&position));
        dispatch(cx, [up]);
        click(cx, "gem-cut-search-모든 스킬 젬");
        assert_eq!(*picked.borrow(), ["^(위상.질주)$"]);
    }

    #[test]
    fn filtered_double_click_acquires_only_the_first_gem() {
        let mut app = test_app();
        let picked = Rc::new(RefCell::new(Vec::new()));
        let (model, _, ref mut cx) = bound_cut(&mut app, LINKED_GEMS, &picked);
        click(cx, "gem-cut-eligible-gems");
        let position = cx.debug_bounds("gem-cut-gem-화염구").unwrap().center();
        dispatch(cx, click_events(position, 1));
        let next = cx.debug_bounds("gem-cut-gem-위상 질주").unwrap();
        assert!(next.contains(&position));
        dispatch(cx, click_events(position, 2));
        cx.read(|cx| {
            assert_eq!(
                model.read(cx).session.active_state().acquired,
                [GemId::from("Metadata/Items/Gems/SkillGemFireball")]
            );
        });
        click(cx, "gem-cut-search-모든 스킬 젬");
        assert_eq!(picked.take(), ["^(위상.질주)$"]);
        queued_click(cx, "gem-cut-gem-위상 질주", "gem-cut-search-모든 스킬 젬");
        assert!(cx.debug_bounds("gem-cut-show-all").is_some());
        assert!(picked.borrow().is_empty());
    }

    #[test]
    fn unconfirmed_cut_can_show_all_and_search_without_editing_the_slot() {
        let mut app = test_app();
        let picked = Rc::new(RefCell::new(Vec::new()));
        let (model, _, ref mut cx) = bound_cut(&mut app, LINKED_GEMS, &picked);
        click(cx, "gem-cut-eligible-gems");
        click(cx, "gem-cut-gem-화염구");
        click(cx, "gem-cut-gem-위상 질주");
        model.update(cx, |model, _| model.session.pause_guide());
        click(cx, "gem-cut-show-all");
        assert!(cx.debug_bounds("gem-cut-show-all").is_none());
        click(cx, "gem-cut-search-모든 스킬 젬");
        assert_eq!(picked.borrow().len(), 1);
        click(cx, "gem-cut-gem-화염구");
        assert!(cx.debug_bounds("overlay-message").is_some());
        click(cx, "gem-cut-eligible-gems");
        assert!(cx.debug_bounds("gem-cut-gem-화염구").is_some());
        cx.read(|cx| {
            let state = model.read(cx).session.active_state();
            assert!(state.gem_cut_only_eligible);
            assert_eq!(state.acquired.len(), 2);
        });
    }

    #[test]
    fn reopening_filtered_cut_before_confirmation_shows_the_previous_characters_gems() {
        let mut app = test_app();
        let (model, _, ref mut cx) = bound_cut(&mut app, LINKED_GEMS, &Rc::default());
        click(cx, "gem-cut-eligible-gems");
        click(cx, "gem-cut-gem-화염구");
        assert!(cx.debug_bounds("gem-cut-gem-화염구").is_none());
        model.update(cx, |model, _| model.session.pause_guide());
        let (_, mut cx) = app.add_window_view(|_, cx| {
            let session = &model.read(cx).session;
            GemCutView::new(
                session.active_pob().unwrap(),
                session.active_state(),
                session.gem_cut_character(),
                GemKind::Skill,
                session.pack(),
                None,
                |_, _| {},
            )
            .unwrap()
        });
        cx.simulate_resize(size(px(380.), px(440.)));
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("gem-cut-gem-화염구").is_some());
    }

    #[test]
    fn confirming_the_character_closes_cut_without_unchecking_a_gem() {
        check_stale_cut(true);
    }

    #[test]
    fn generating_an_area_closes_cut_without_unchecking_a_gem() {
        check_stale_cut(false);
    }

    fn check_stale_cut(confirm: bool) {
        use exile_core::log::LogEvent;
        let mut app = test_app();
        let (model, _, ref mut cx) = bound_cut(&mut app, LINKED_GEMS, &Rc::default());
        click(cx, "gem-cut-gem-화염구");
        let event = if confirm {
            model.update(cx, |model, _| {
                model.session.track_character(1, "Fixture").unwrap();
                model.session.disable_guide();
                model.session.pause_guide();
            });
            LogEvent::LevelUp {
                character: "Fixture".into(),
                level: 22,
            }
        } else {
            LogEvent::AreaGenerated {
                area: "G1_2".into(),
                level: 2,
                seed: None,
            }
        };
        let view = app.update(|cx| {
            let session = &model.read(cx).session;
            let mut view = GemCutView::new(
                session.active_pob().unwrap(),
                session.active_state(),
                session.gem_cut_character(),
                GemKind::Skill,
                session.pack(),
                None,
                |_, _| {},
            )
            .unwrap();
            view.bind(model.clone(), session.view_generation());
            view
        });
        let closed = Rc::new(std::cell::Cell::new(false));
        let requested = closed.clone();
        let popup = GemCutWindow::test_popup(&mut app, view, PLACEMENT_CLIENT, move |_| {
            requested.set(true)
        });
        let cx = &mut VisualTestContext::from_window(popup.test_handle(), &app);
        cx.simulate_resize(size(px(380.), px(440.)));
        cx.run_until_parked_with_frame();
        model.update(cx, |model, cx| {
            model.session.apply_log(&event, 1);
            assert!(!model.session.character_unconfirmed());
            cx.notify();
        });
        click(cx, "gem-cut-gem-화염구");
        cx.read(|cx| assert_eq!(model.read(cx).session.active_state().acquired.len(), 1));
        assert!(closed.get(), "이전 세공 창을 닫아야 한다");
    }

    #[test]
    fn consecutive_acquired_clicks_keep_the_same_cut_view_and_refresh_search() {
        let mut app = test_app();
        let picked = Rc::new(RefCell::new(Vec::new()));
        let (model, generation, ref mut cx) = bound_cut(&mut app, LINKED_GEMS, &picked);
        click(cx, "gem-cut-eligible-gems");
        click(cx, "gem-cut-gem-화염구");
        click(cx, "gem-cut-search-모든 스킬 젬");
        assert_eq!(*picked.borrow(), ["^(위상.질주)$"]);
        click(cx, "gem-cut-gem-위상 질주");
        assert!(cx.debug_bounds("gem-cut-search-합성 연결").is_none());
        cx.read(|cx| {
            let session = &model.read(cx).session;
            assert_eq!(session.view_generation(), generation);
            assert_eq!(session.active_state().acquired.len(), 2);
            assert!(session.active_state().gem_cut_only_eligible);
        });
        const FILTERED: &str = "필터로 젬이 모두 숨겨졌습니다";
        const EMPTY: &str = "이 종류의 젬이 없습니다";
        assert!(cx.debug_bounds(FILTERED).is_some());
        assert!(cx.debug_bounds(EMPTY).is_none());

        for (kind, expected, absent) in [
            (GemKind::Support, EMPTY, FILTERED),
            (GemKind::Skill, FILTERED, EMPTY),
        ] {
            let (_, ref mut cx) = app.add_window_view(|_, cx| {
                let session = &model.read(cx).session;
                let mut view = GemCutView::new(
                    session.active_pob().unwrap(),
                    session.active_state(),
                    session.gem_cut_character(),
                    kind,
                    session.pack(),
                    None,
                    |_, _| {},
                )
                .unwrap();
                view.bind(model.clone(), session.view_generation());
                view
            });
            cx.simulate_resize(size(px(380.), px(440.)));
            cx.run_until_parked_with_frame();
            assert!(cx.debug_bounds(expected).is_some());
            assert!(cx.debug_bounds(absent).is_none());
            if kind == GemKind::Skill {
                model.update(cx, |model, _| {
                    let session = &mut model.session;
                    session.select_slot(2).unwrap();
                    assert_ne!(session.view_generation(), generation);
                    assert!(session.active_pob().is_some());
                    assert!(session.active_state().gem_cut_only_eligible);
                });
                let chip = cx.debug_bounds("gem-cut-eligible-gems");
                click(cx, "gem-cut-eligible-gems");
                assert_eq!(
                    cx.debug_bounds("gem-cut-eligible-gems"),
                    chip,
                    "오류가 다른 줄을 밀지 않습니다"
                );
                let message = cx.debug_bounds("overlay-message").expect("message");
                assert!(message.top() > chip.unwrap().bottom());
                assert!(cx.debug_bounds("notice-icon:error").is_some());
                cx.read(|cx| {
                    let session = &model.read(cx).session;
                    assert_eq!(session.active_slot(), 2);
                    assert!(session.active_state().gem_cut_only_eligible);
                    assert!(session.slot_state(1).unwrap().gem_cut_only_eligible);
                });
            }
        }

        app.update(|cx| model.update(cx, |model, _| model.session.select_slot(1).unwrap()));
        let (_, ref mut cx) = app.add_window_view(|_, cx| {
            let session = &model.read(cx).session;
            let mut view = GemCutView::new(
                session.active_pob().unwrap(),
                session.active_state(),
                session.gem_cut_character(),
                GemKind::Skill,
                session.pack(),
                None,
                |_, _| {},
            )
            .unwrap();
            view.bind(model.clone(), session.view_generation());
            view
        });
        cx.simulate_resize(size(px(380.), px(440.)));
        cx.run_until_parked_with_frame();
        let generation = cx.read(|cx| model.read(cx).session.view_generation());
        // 안내 글은 누르는 것이 아니고, 아래 버튼이 필터를 끈다.
        click(cx, FILTERED);
        assert!(cx.debug_bounds(FILTERED).is_some());
        click(cx, "gem-cut-show-all");
        assert!(cx.debug_bounds(FILTERED).is_none());
        assert!(cx.debug_bounds("gem-cut-search-합성 연결").is_some());
        cx.read(|cx| {
            let session = &model.read(cx).session;
            assert_eq!(session.active_slot(), 1);
            assert_eq!(session.view_generation(), generation);
            assert!(!session.active_state().gem_cut_only_eligible);
        });

        model.update(cx, |model, _| model.session.pause_guide());
        click(cx, "gem-cut-gem-화염구");
        click(cx, "gem-cut-eligible-gems");
        cx.read(|cx| {
            let session = &model.read(cx).session;
            assert_eq!(session.active_state().acquired.len(), 2);
            assert!(!session.active_state().gem_cut_only_eligible);
        });
    }

    #[test]
    fn heading_labels_only_multiple_batches() {
        assert_eq!(first_batch_label(0), None);
        assert_eq!(first_batch_label(1), None);
        assert_eq!(first_batch_label(3).as_deref(), Some("첫 묶음 검색 | 1/3"));
    }

    #[test]
    fn cut_gem_keeps_attribute_color_when_unavailable() {
        let theme = Theme::new(theme::FONT_FAMILY.into(), &Default::default())
            .for_overlay(OverlayKind::GemCut);
        for color in [GemColor::Str, GemColor::Dex, GemColor::Int, GemColor::White] {
            let mut gem = GemRow {
                id: Some("gem-id".into()),
                name: "화염구".into(),
                color,
                acquired: false,
                cuttable: true,
            };
            let mut available = gem.item(true, &theme, 1.);
            gem.cuttable = false;
            let mut unavailable = gem.item(true, &theme, 1.);
            let expected = Some(theme.span_color(SpanKind::Gem(color)).into());
            assert_eq!(available.style().text.color, expected);
            assert_eq!(unavailable.style().text.color, expected);
            assert_ne!(
                available.style().text.font_weight,
                unavailable.style().text.font_weight
            );
        }
    }

    #[test]
    fn read_only_gem_name_has_no_checkbox() {
        let mut gem = GemRow {
            id: Some("gem-id".into()),
            name: "화염구".into(),
            color: GemColor::White,
            acquired: false,
            cuttable: false,
        };
        assert_eq!(gem.checkbox_state(false), None);
        assert_eq!(gem.checkbox_state(true), Some(false));
        gem.acquired = true;
        assert_eq!(gem.checkbox_state(false), None);
        assert_eq!(gem.checkbox_state(true), Some(true));
    }

    #[test]
    fn cut_view_distinguishes_the_same_gems_base_and_pob_target_levels() {
        const ID: &str = "Metadata/Items/Gems/SkillGemArcanistBrand";
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
        pack.meta.game = Game::Poe2;
        pack.gems.get_mut(&ID.into()).unwrap().color = GemColor::Int;
        for (level, selector) in [
            (7, "gem-attributes-Lv. 요구/젬 목표: 지 38/7"),
            (19, "gem-attributes-Lv. 요구/젬 목표: 지 38/19"),
        ] {
            let raw = format!(
                r#"<PathOfBuilding2><Build className="Witch"/><Skills><SkillSet id="1"><Skill enabled="true">
                <Gem nameSpec="Arcanist Brand" gemId="{ID}" level="{level}"/>
                </Skill></SkillSet></Skills></PathOfBuilding2>"#
            );
            let pob = exile_core::pob::parse(&raw, &pack).unwrap();
            let mut app = test_app();
            let (_, mut cx) = app.add_window_view(|_, _| {
                GemCutView::new(
                    &pob,
                    &SlotState {
                        skill_set_selection: vec![true],
                        ..Default::default()
                    },
                    (None, &[]),
                    GemKind::Skill,
                    &pack,
                    None,
                    |_, _| {},
                )
                .unwrap()
            });
            cx.simulate_resize(size(px(380.), px(440.)));
            cx.run_until_parked_with_frame();
            assert!(cx.debug_bounds(selector).is_some());
        }
    }

    #[test]
    fn gem_cut_renders_header_close_button() {
        let mut app = test_app();
        let closed = Rc::new(std::cell::Cell::new(false));
        let flag = Rc::clone(&closed);
        let (view, mut cx) = app.add_window_view(|_, _| GemCutView {
            sets: vec![],
            selected: 0,
            list_revision: 0,
            all_label: "모든 스킬 젬",
            model: None,
            kind: GemKind::Skill,
            uncut_level: None,
            only_eligible: false,
            error: None,
            scroll: ScrollHandle::new(),
            on_search: Box::new(|_, _| {}),
        });
        let _sub = cx.update(|_, app| {
            app.subscribe(&view, move |_, event, _| {
                if matches!(event, GemCutEvent::Close) {
                    flag.set(true);
                }
            })
        });
        cx.simulate_resize(size(px(360.), px(300.)));
        cx.run_until_parked_with_frame();
        let close = cx
            .debug_bounds("gem-cut-close")
            .expect("GemCutView must render gem-cut-close");
        cx.simulate_click(close.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(
            closed.get(),
            "clicking gem-cut-close must emit GemCutEvent::Close"
        );
    }
}
