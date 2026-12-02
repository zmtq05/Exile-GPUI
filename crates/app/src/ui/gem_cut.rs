use exile_core::{
    datapack::{DataPack, GemKind},
    gem_cut,
    geometry::PhysicalRect,
    guide::SpanKind,
    pob::Pob,
    regex::RegexError,
};
use exile_platform::{
    hook::HookHandle,
    send,
    window::{self, WindowMode},
};
use gpui::{
    AsyncApp, Context, Div, FontWeight, Render, Rgba, ScrollHandle, SharedString, Window, WindowId,
    div, point, prelude::*, px,
};

use super::{
    map_info::{is_left_click, scroll_page_buttons},
    theme::{self, Theme},
};
use crate::overlay::{
    OverlayWindow, adopt_overlay, gem_cut_rect, open_hidden_overlay, place_overlay_and_measure,
};

struct Group {
    label: SharedString,
    patterns: Vec<String>,
    gems: Vec<(SharedString, Rgba)>,
}

struct Set {
    title: SharedString,
    all_patterns: Vec<String>,
    groups: Vec<Group>,
}

pub(crate) struct GemCutView {
    sets: Vec<Set>,
    selected: usize,
    all_label: &'static str,
    scroll: ScrollHandle,
    on_search: Box<dyn Fn(WindowId, String)>,
}

impl GemCutView {
    pub(crate) fn new(
        pob: &Pob,
        selection: &[bool],
        kind: GemKind,
        pack: &DataPack,
        on_search: impl Fn(WindowId, String) + 'static,
    ) -> Result<Self, RegexError> {
        let sets = pob
            .skill_sets
            .iter()
            .map(|set| {
                let cut = gem_cut::for_set(set, kind, pack)?;
                let groups = cut.groups.into_iter().map(|group| Group {
                    label: group.label.into(),
                    patterns: group.patterns,
                    gems: group
                        .gems
                        .into_iter()
                        .map(|gem| (gem.name.into(), theme::span_color(SpanKind::Gem(gem.color))))
                        .collect(),
                });
                Ok(Set {
                    title: set.title.as_str().into(),
                    all_patterns: cut.all_patterns,
                    groups: groups.collect(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let selected = selection
            .iter()
            .take(sets.len())
            .position(|&selected| selected)
            .or_else(|| {
                let id = pob.active_skill_set?;
                pob.skill_sets.iter().position(|set| set.id == id)
            })
            .unwrap_or(0);
        let all_label = match kind {
            GemKind::Skill => "모든 스킬 젬",
            GemKind::Support => "모든 보조 젬",
            GemKind::Spirit => "모든 정신력 젬",
        };
        Ok(Self {
            sets,
            selected,
            all_label,
            scroll: ScrollHandle::new(),
            on_search: Box::new(on_search),
        })
    }

    fn search(&self, window: &Window, target: (usize, Option<usize>), page: usize) {
        let (selected, group) = target;
        if self.selected != selected {
            return;
        }
        let set = &self.sets[selected];
        let patterns = group.map_or(&set.all_patterns, |index| &set.groups[index].patterns);
        (self.on_search)(window.window_handle().window_id(), patterns[page].clone());
    }

    fn search_row(
        &self,
        group: Option<usize>,
        theme: &Theme,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let target = (self.selected, group);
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
            .id("search")
            .debug_selector(|| format!("gem-cut-search-{label}"))
            .w_full()
            .flex_shrink_0()
            .px(theme.px(5., scale))
            .py(theme.px(2., scale))
            .child(div().font_weight(FontWeight::BOLD).child(label.clone()))
            .when(!gems.is_empty(), |row| {
                row.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(theme.px(8., scale))
                        .children(gems.iter().map(|(name, color)| {
                            div().max_w_full().text_color(*color).child(name.clone())
                        })),
                )
            });
        let preview = if batch_count == 0 {
            preview.text_color(theme::MUTED_TEXT)
        } else {
            preview
                .cursor_pointer()
                .hover(|row| row.bg(theme::BUTTON_BORDER))
                .on_click(cx.listener(move |view, event, window, _| {
                    if is_left_click(event) {
                        view.search(window, target, 0);
                    }
                }))
        };
        div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .gap(theme.px(4., scale))
            .border_t(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::BUTTON_BORDER)
            .child(preview)
            .children((0..batch_count).map(|page| {
                let button_label = if batch_count == 1 {
                    "검색".into()
                } else {
                    format!("검색 {}/{batch_count}", page + 1)
                };
                theme::selectable(false, theme, scale)
                    .id(("search-page", page))
                    .debug_selector(|| format!("gem-cut-button-{label}:{button_label}"))
                    .whitespace_nowrap()
                    .child(button_label)
                    .cursor_pointer()
                    .hover(|row| row.bg(theme::BUTTON_BORDER))
                    .on_click(cx.listener(move |view, event, window, _| {
                        if is_left_click(event) {
                            view.search(window, target, page);
                        }
                    }))
            }))
    }
}

impl Render for GemCutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let body = div()
            .id("gem-cut-scroll")
            .debug_selector(|| "gem-cut-scroll".into())
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(theme.px(3., scale))
                    .flex_shrink_0()
                    .children(self.sets.iter().enumerate().map(|(index, set)| {
                        theme::selectable(index == self.selected, theme, scale)
                            .id(("skill-set", index))
                            .debug_selector(move || format!("gem-cut-set-{index}"))
                            .max_w_full()
                            .child(set.title.clone())
                            .cursor_pointer()
                            .hover(|row| row.bg(theme::BUTTON_BORDER))
                            .on_click(cx.listener(move |view, event, _, cx| {
                                if is_left_click(event) && view.selected != index {
                                    view.selected = index;
                                    view.scroll.set_offset(point(px(0.), px(0.)));
                                    cx.notify();
                                }
                            }))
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
                body.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .child("이 종류의 젬이 없습니다"),
                )
            })
        } else {
            body.child(
                div()
                    .text_color(theme::MUTED_TEXT)
                    .child("PoB 스킬 세트가 없습니다"),
            )
        };
        theme::panel(theme, scale)
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.px(4., scale))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::BOLD)
                            .child("젬 세공"),
                    )
                    .children(scroll_page_buttons(
                        &self.scroll,
                        "gem-cut",
                        theme,
                        scale,
                        cx,
                    )),
            )
            .child(body)
    }
}

pub(crate) struct GemCutWindow {
    window: OverlayWindow<GemCutView>,
    font_size: u8,
    placed: Option<PhysicalRect>,
    pub(crate) alt_held: bool,
    pub(crate) generation: u64,
}

impl GemCutWindow {
    pub(crate) fn open(
        cx: &mut AsyncApp,
        view: GemCutView,
        client: PhysicalRect,
        scale: f32,
        hook: &HookHandle,
        generation: u64,
    ) -> anyhow::Result<Self> {
        let (window, font_size) = cx.update(|cx| {
            let font_size = cx.global::<Theme>().font_size;
            open_hidden_overlay(cx, gem_cut_rect(client, font_size), scale, |_, _| view)
                .map(|window| (window, font_size))
        })?;
        if let Err(error) = adopt_overlay(window.hwnd(), WindowMode::Interactive) {
            window.close(cx);
            return Err(error);
        }
        hook.watch_gem_cut(Some(window.handle().window_id().as_u64()));
        Ok(Self {
            window,
            font_size,
            placed: None,
            alt_held: send::alt_held(),
            generation,
        })
    }

    pub(crate) fn place(&mut self, client: PhysicalRect, foreground: impl Fn() -> bool) -> bool {
        let hwnd = self.window.hwnd();
        if self.alt_held {
            if self.placed.take().is_some() {
                window::hide(hwnd);
            }
            return false;
        }
        let rect = gem_cut_rect(client, self.font_size);
        if self.placed == Some(rect) {
            return false;
        }
        place_overlay_and_measure(hwnd, rect);
        if !foreground() {
            return false;
        }
        if self.placed.replace(rect).is_none() {
            window::show(hwnd);
            return true;
        }
        false
    }

    pub(crate) fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub(crate) fn visible(&self) -> bool {
        self.placed.is_some() && !self.alt_held
    }

    pub(crate) fn close(self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if let Some(hook) = hook {
            hook.watch_gem_cut(None);
        }
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, path::Path, rc::Rc};

    use exile_core::{
        game::Game,
        guide::Bandit,
        pob::{PobGem, SkillGroup, SkillSet},
    };
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, size};

    use super::*;

    fn test_app() -> TestAppContext {
        let app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: theme::FONT_FAMILY.into(),
                font_size: 14,
            })
        });
        app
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
            let (_, cx) = app.add_window_view(|_, _| GemCutView {
                sets: vec![Set {
                    title: "세트 1".into(),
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
                all_label: "모든 스킬 젬",
                scroll: ScrollHandle::new(),
                on_search: Box::new(move |_, pattern| callback.borrow_mut().push(pattern)),
            });
            cx.simulate_resize(size(px(360.), px(360.)));
            cx.run_until_parked();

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
    fn narrow_gem_cut_page_buttons_reach_the_last_wrapped_search_batch() {
        let picked = Rc::new(RefCell::new(Vec::new()));
        let callback = Rc::clone(&picked);
        let mut app = test_app();
        let (_, cx) = app.add_window_view(|_, _| GemCutView {
            sets: vec![Set {
                title: "세트 1".into(),
                all_patterns: vec![],
                groups: vec![Group {
                    label: "Group".into(),
                    patterns: (1..=24).map(|batch| format!("^batch {batch}$")).collect(),
                    gems: vec![],
                }],
            }],
            selected: 0,
            all_label: "모든 스킬 젬",
            scroll: ScrollHandle::new(),
            on_search: Box::new(move |_, pattern| callback.borrow_mut().push(pattern)),
        });
        cx.simulate_resize(size(px(130.), px(120.)));
        cx.run_until_parked();
        let list = cx.debug_bounds("gem-cut-scroll").unwrap();
        let up = cx.debug_bounds("gem-cut-page-up").unwrap();
        let down = cx.debug_bounds("gem-cut-page-down").unwrap();
        let first = cx.debug_bounds("gem-cut-button-Group:검색 1/24").unwrap();
        let last = "gem-cut-button-Group:검색 24/24";
        let is_visible = |cx: &mut VisualTestContext| {
            cx.debug_bounds(last)
                .is_some_and(|row| list.contains(&row.center()))
        };
        assert!(up.left() >= px(0.) && down.right() <= px(130.));
        assert!(up.right() <= down.left());
        assert!(up.bottom() <= list.top() && down.bottom() <= list.top());
        assert!(cx.debug_bounds(last).unwrap().top() > first.top());
        assert!(!is_visible(cx));

        for _ in 0..24 {
            cx.simulate_click(down.center(), Modifiers::default());
            cx.run_until_parked();
            if is_visible(cx) {
                break;
            }
        }
        assert!(is_visible(cx));
        assert_eq!(cx.debug_bounds("gem-cut-page-down").unwrap(), down);
        let target = cx.debug_bounds(last).unwrap().center();
        cx.simulate_click(target, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(*picked.borrow(), ["^batch 24$"]);

        let last_at_bottom = cx.debug_bounds(last).unwrap();
        cx.simulate_click(up.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds(last).unwrap().top() > last_at_bottom.top());
    }

    #[test]
    fn gem_cut_renders_and_searches_the_selected_set_repeatedly() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let pack = DataPack::load(&fixture, Game::Poe1).unwrap();
        let skill_set = |id, label: &str, gem: &str| SkillSet {
            id,
            title: format!("세트 {id}"),
            groups: vec![SkillGroup {
                enabled: true,
                label: label.into(),
                slot: None,
                gems: vec![PobGem {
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
        let (_, cx) = app.add_window_view(|_, _| {
            GemCutView::new(
                &pob,
                &[false, true],
                GemKind::Skill,
                &pack,
                move |_, pattern| {
                    callback.borrow_mut().push(pattern);
                },
            )
            .unwrap()
        });
        cx.simulate_resize(size(px(360.), px(440.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("gem-cut-search-화염구 묶음").is_none());
        let modifiers = Modifiers::default();
        let mismatched_click = |cx: &mut VisualTestContext, selector| {
            let center = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
            cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
            cx.run_until_parked();
        };
        let click = |cx: &mut VisualTestContext, selector| {
            let center = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(center, modifiers);
            cx.run_until_parked();
        };
        mismatched_click(cx, "gem-cut-search-위상 질주 묶음");
        assert!(picked.borrow().is_empty());
        click(cx, "gem-cut-search-위상 질주 묶음");
        assert_eq!(*picked.borrow(), ["^(위상.질주)$"]);

        mismatched_click(cx, "gem-cut-set-0");
        assert!(cx.debug_bounds("gem-cut-search-화염구 묶음").is_none());
        assert_eq!(*picked.borrow(), ["^(위상.질주)$"]);
        click(cx, "gem-cut-set-0");
        click(cx, "gem-cut-search-화염구 묶음");
        click(cx, "gem-cut-search-모든 스킬 젬");
        assert_eq!(
            *picked.borrow(),
            ["^(위상.질주)$", "^(화염구)$", "^(화염구)$"]
        );
    }
}
