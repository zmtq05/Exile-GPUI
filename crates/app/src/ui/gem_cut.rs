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
        let selector = label.clone();
        let row = div()
            .id("search")
            .debug_selector(move || format!("gem-cut-search-{selector}"))
            .px(theme.px(5., scale))
            .py(theme.px(2., scale))
            .child(div().font_weight(FontWeight::BOLD).child(label))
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
        let row = if patterns.is_empty() {
            row.text_color(theme::MUTED_TEXT)
        } else {
            row.cursor_pointer()
                .hover(|row| row.bg(theme::BUTTON_BORDER))
                .on_click(cx.listener(move |view, event, window, _| {
                    if is_left_click(event) {
                        view.search(window, target, 0);
                    }
                }))
        };
        div()
            .flex_shrink_0()
            .border_t(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::BUTTON_BORDER)
            .child(row)
            .when(patterns.len() > 1, |row| {
                row.child(div().flex().flex_wrap().gap(theme.px(4., scale)).children(
                    (1..patterns.len()).map(|page| {
                        theme::selectable(false, theme, scale)
                            .id(("search-page", page))
                            .child(format!("검색 {}/{}", page + 1, patterns.len()))
                            .cursor_pointer()
                            .hover(|row| row.bg(theme::BUTTON_BORDER))
                            .on_click(cx.listener(move |view, event, window, _| {
                                if is_left_click(event) {
                                    view.search(window, target, page);
                                }
                            }))
                    }),
                ))
            })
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
    fn gem_cut_page_buttons_reach_the_last_search_group_without_wheel_input() {
        let picked = Rc::new(RefCell::new(Vec::new()));
        let callback = Rc::clone(&picked);
        let mut app = test_app();
        let (_, cx) = app.add_window_view(|_, _| GemCutView {
            sets: vec![Set {
                title: "세트 1".into(),
                all_patterns: vec![".*".into()],
                groups: (0..12)
                    .map(|index| Group {
                        label: format!("Group {index}").into(),
                        patterns: vec![format!("^group {index}$")],
                        gems: vec![],
                    })
                    .collect(),
            }],
            selected: 0,
            all_label: "모든 스킬 젬",
            scroll: ScrollHandle::new(),
            on_search: Box::new(move |_, pattern| callback.borrow_mut().push(pattern)),
        });
        cx.simulate_resize(size(px(360.), px(120.)));
        cx.run_until_parked();
        let list = cx.debug_bounds("gem-cut-scroll").unwrap();
        let down = cx.debug_bounds("gem-cut-page-down").unwrap();
        let last = "gem-cut-search-Group 11";
        let is_visible = |cx: &mut VisualTestContext| {
            cx.debug_bounds(last)
                .is_some_and(|row| list.contains(&row.center()))
        };
        assert!(down.bottom() <= list.top());
        assert!(!is_visible(cx));

        for _ in 0..12 {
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
        assert_eq!(*picked.borrow(), ["^group 11$"]);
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
