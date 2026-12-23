use std::{path::PathBuf, sync::Arc};

use exile_core::{
    anoints::{self, AnointDatabase, AnointRecipe, KEYWORDS},
    datapack::DataPack,
    game::Game,
    geometry::PhysicalRect,
    settings::OverlayKind,
};
use gpui::{
    AsyncApp, Context, Div, EventEmitter, FontWeight, MouseButton, Render, ScrollHandle,
    Subscription, Window, WindowId, div, point, prelude::*, px,
};

use super::{
    theme::{self, Theme},
    widgets::{self, ButtonKind, is_left_click},
};
use crate::copy::{feature, notice};
use crate::overlay::{OverlayWindow, TransientPlacement, open_subscribed};

#[derive(Clone, Copy)]
pub(crate) struct AnointsClose;

fn short_names(names: impl Iterator<Item = String>) -> Vec<String> {
    names
        .map(|name| match name.strip_suffix(" 성유") {
            Some(short) if !short.is_empty() => short.to_owned(),
            _ => name,
        })
        .collect()
}

#[derive(Clone, Default)]
pub(crate) struct AnointsSearch {
    rings: bool,
    upgrade: bool,
    stock_only: bool,
    descending: bool,
    /// 노터블 이름의 일부나 초성. 목걸이 조합에만 쓴다.
    name: String,
    include: Vec<usize>,
    exclude: Vec<usize>,
}

pub struct AnointsView {
    game: Game,
    db: Arc<AnointDatabase>,
    names: Vec<String>,
    stock: Vec<u32>,
    inventory: Option<(Arc<DataPack>, PathBuf, anoints::StockLoadStatus)>,
    search: AnointsSearch,
    keywords: [Vec<usize>; 2],
    status: Option<&'static str>,
    body_scroll: ScrollHandle,
    results_scroll: ScrollHandle,
}

impl EventEmitter<AnointsClose> for AnointsView {}

impl AnointsView {
    pub fn new(game: Game, db: Arc<AnointDatabase>, mut stock: Vec<u32>) -> Self {
        stock.resize(anoints::tiers(game).len(), 0);
        let keywords = [
            anoints::available_keywords(&db.amulets),
            anoints::available_keywords(&db.rings),
        ];
        Self {
            game,
            db,
            names: short_names(anoints::tiers(game).iter().map(|&tier| tier.to_owned())),
            stock,
            inventory: None,
            search: AnointsSearch::default(),
            keywords,
            status: None,
            body_scroll: ScrollHandle::new(),
            results_scroll: ScrollHandle::new(),
        }
    }

    pub(crate) fn with_search(mut self, search: AnointsSearch) -> Self {
        self.search = search;
        self
    }

    pub fn with_inventory(
        mut self,
        pack: Arc<DataPack>,
        path: PathBuf,
        status: anoints::StockLoadStatus,
    ) -> Self {
        self.names = short_names(anoints::tier_names(&pack, self.game).into_iter());
        self.inventory = Some((pack, path, status));
        self
    }

    fn results(&self) -> Vec<&AnointRecipe> {
        let search = &self.search;
        let recipes = if search.rings {
            &self.db.rings
        } else {
            &self.db.amulets
        };
        let mut rows: Vec<_> = recipes
            .iter()
            .filter(|recipe| {
                self.matches_name(recipe)
                    && anoints::matches_keywords(recipe, &search.include, &search.exclude)
                    && (!search.stock_only
                        || anoints::can_craft(
                            &recipe.oils,
                            &self.stock,
                            search.upgrade,
                            anoints::max_craftable_tier(self.game),
                        ))
            })
            .collect();
        rows.sort_by_key(|recipe| {
            let cost = anoints::recipe_cost(&recipe.oils);
            if search.descending {
                u64::MAX - cost
            } else {
                cost
            }
        });
        rows
    }

    fn matches_name(&self, recipe: &AnointRecipe) -> bool {
        match (&recipe.name, &self.inventory) {
            (Some(en), Some((pack, _, _))) => anoints::name_matches(&self.search.name, en, pack),
            _ => true,
        }
    }

    fn push_initial(&mut self, initial: char) {
        // 클립보드로 넣은 이름 뒤에 초성을 이으면 아무것도 맞지 않는다.
        if !self
            .search
            .name
            .chars()
            .all(|c| anoints::INITIALS.contains(&c))
        {
            self.search.name.clear();
        }
        self.search.name.push(initial);
        self.reset_scroll();
    }

    fn search_clipboard_name(&mut self, cx: &mut Context<Self>) {
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        let name = text.trim();
        if name.is_empty() || name.contains('\n') {
            self.status = Some("클립보드에 이름 한 줄을 복사하세요");
            return;
        }
        self.search.name = name.to_owned();
        self.status = None;
        self.reset_scroll();
    }

    fn reset_scroll(&self) {
        self.results_scroll.set_offset(point(px(0.), px(0.)));
    }

    fn toggle_keyword(&mut self, index: usize, exclude: bool) {
        let (active, other) = if exclude {
            (&mut self.search.exclude, &mut self.search.include)
        } else {
            (&mut self.search.include, &mut self.search.exclude)
        };
        other.retain(|&value| value != index);
        if let Some(pos) = active.iter().position(|&value| value == index) {
            active.remove(pos);
        } else {
            active.push(index);
        }
        self.reset_scroll();
    }

    fn reset_keywords(&mut self) {
        self.search.include.clear();
        self.search.exclude.clear();
        self.reset_scroll();
    }

    fn change_stock(&mut self, tier: usize, count: u32, status: Option<&'static str>) -> bool {
        let mut stock = self.stock.clone();
        stock[tier] = count;
        if let Some((_, path, load_status)) = &self.inventory
            && let Err(error) = load_status.save(path, &stock)
        {
            log::warn!("성유 / 감정 재고 저장 실패: {error}");
            self.status = Some("재고를 저장할 수 없습니다");
            return false;
        }
        self.stock = stock;
        self.status = status;
        true
    }

    pub fn set_stock(&mut self, tier: usize, count: u32) -> Result<Vec<u32>, &'static str> {
        if tier >= self.stock.len() {
            return Err("알 수 없는 성유 / 감정 등급입니다");
        }
        if self.change_stock(tier, count, Some("옴니 키로 재고를 반영했습니다")) {
            Ok(self.stock.clone())
        } else {
            Err("재고를 저장할 수 없습니다")
        }
    }

    fn stock_load_notice(&self) -> Option<&'static str> {
        use anoints::StockLoadStatus;

        match &self.inventory.as_ref()?.2 {
            StockLoadStatus::ReadError(_) => Some("재고 파일을 읽지 못해 저장할 수 없습니다"),
            StockLoadStatus::Corrupt {
                backup_saved: false,
                ..
            } => Some("손상된 재고 파일을 백업하지 못해 저장할 수 없습니다"),
            StockLoadStatus::Corrupt {
                backup_saved: true, ..
            } => Some("손상된 재고를 anoints_stock.json.corrupt에 백업했습니다"),
            StockLoadStatus::Loaded | StockLoadStatus::Missing => None,
        }
    }

    fn clipboard(&mut self, cx: &mut Context<Self>) {
        let parsed = self.inventory.as_ref().and_then(|(pack, _, _)| {
            let text = cx.read_from_clipboard()?.text()?;
            anoints::clipboard_stock(&text, pack)
        });
        match parsed {
            Some((tier, Some(amount))) => {
                self.change_stock(tier, amount, Some("클립보드 재고를 반영했습니다"));
            }
            Some((_, None)) => self.status = Some(notice::STACK_COUNT_UNREAD),
            None => self.status = Some("클립보드에 성유 / 감정 아이템이 없습니다"),
        }
    }
}

fn wrap(theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme.px(5., scale))
}

impl Render for AnointsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Anoints);
        let tiers = &self.names;
        let inventory =
            wrap(theme, scale).children(tiers.iter().enumerate().map(|(index, name)| {
                let step = |key: &'static str, add| {
                    let stock = self.stock[index];
                    let enabled = if add { stock < u32::MAX } else { stock > 0 };
                    widgets::settings_stepper_button(add, enabled, theme, scale)
                        .w(theme.px(21., scale))
                        .id((key, index))
                        .debug_selector(move || format!("anoints-{index}-{key}"))
                        .when(enabled, |button| {
                            button.on_click(cx.listener(move |view, click, _, cx| {
                                if is_left_click(click) {
                                    let stock = view.stock[index];
                                    let count = if add {
                                        stock.saturating_add(1)
                                    } else {
                                        stock.saturating_sub(1)
                                    };
                                    if count != stock {
                                        view.change_stock(index, count, None);
                                        cx.notify();
                                    }
                                }
                            }))
                        })
                };
                div()
                    .flex()
                    .items_center()
                    .w(theme.px(166., scale))
                    .flex_shrink_0()
                    .gap(theme.px(3., scale))
                    .py(theme.px(2., scale))
                    .rounded(theme.px(theme::RADIUS, scale))
                    .bg(theme::FILL)
                    .px(theme.px(5., scale))
                    .child(div().flex_1().min_w_0().child(name.clone()))
                    .child(widgets::number_stepper(
                        step("-", false),
                        widgets::settings_stepper_value(theme, scale)
                            .w(theme.px(33., scale))
                            .flex_shrink_0()
                            .text_center()
                            .child(self.stock[index].to_string())
                            .debug_selector(move || format!("anoints-stock-{index}")),
                        step("+", true),
                        theme,
                        scale,
                    ))
            }));
        let control = |id: &'static str, label, active, chip: bool, action: fn(&mut Self)| {
            if chip {
                widgets::filter_chip(label, widgets::ChipState::on(active), true, theme, scale)
            } else {
                widgets::ledger_tab(label, active, true, theme, scale)
            }
            .id(id)
            .debug_selector(move || id.into())
            .on_click(cx.listener(move |view, click, _, cx| {
                if is_left_click(click) {
                    action(view);
                    view.reset_scroll();
                    cx.notify();
                }
            }))
        };
        let rings = self.search.rings;
        let options = wrap(theme, scale)
            .when(self.game == Game::Poe1, |bar| {
                bar.child(control(
                    "anoints-amulets",
                    "목걸이",
                    !rings,
                    false,
                    |v| {
                        if v.search.rings {
                            v.search.rings = false;
                            v.reset_keywords();
                        }
                    },
                ))
                .child(control("anoints-rings", "반지", rings, false, |v| {
                    if !v.search.rings {
                        v.search.rings = true;
                        v.reset_keywords();
                    }
                }))
                .child(
                    div()
                        .w(theme::px(theme::BORDER_WIDTH, scale))
                        .h(theme.px(16., scale))
                        .bg(theme::LINE_STRONG),
                )
            })
            .child(control(
                "anoints-upgrade",
                "3:1 업그레이드",
                self.search.upgrade,
                true,
                |v| v.search.upgrade = !v.search.upgrade,
            ))
            .child(control(
                "anoints-stock-only",
                "보유 재고만 보기",
                self.search.stock_only,
                true,
                |v| v.search.stock_only = !v.search.stock_only,
            ))
            .child(
                widgets::button(
                    if self.search.descending {
                        "비용 높은순"
                    } else {
                        "비용 낮은순"
                    },
                    ButtonKind::Normal,
                    theme,
                    scale,
                )
                .id("anoints-cost")
                .debug_selector(|| "anoints-cost".into())
                .on_click(cx.listener(|view, click, _, cx| {
                    if is_left_click(click) {
                        view.search.descending = !view.search.descending;
                        view.reset_scroll();
                        cx.notify();
                    }
                })),
            );
        let keywords = &self.keywords[usize::from(rings)];
        let chips = wrap(theme, scale)
            .children(keywords.iter().map(|&index| {
                let included = self.search.include.contains(&index);
                let excluded = self.search.exclude.contains(&index);
                let marker = if included {
                    "include"
                } else if excluded {
                    "exclude"
                } else {
                    "off"
                };
                let label = KEYWORDS[index].label;
                let label = if excluded {
                    format!("{} {label}", theme::glyph::MINUS)
                } else {
                    label.to_owned()
                };
                let state = if excluded {
                    widgets::ChipState::Excluded
                } else {
                    widgets::ChipState::on(included)
                };
                widgets::filter_chip(label, state, true, theme, scale)
                    .id(("anoints-keyword", index))
                    .debug_selector(move || format!("anoints-keyword-{index}-{marker}"))
                    .on_click(cx.listener(move |view, click, _, cx| {
                        if is_left_click(click) {
                            view.toggle_keyword(index, false);
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |view, _, _, cx| {
                            view.toggle_keyword(index, true);
                            cx.notify();
                        }),
                    )
            }))
            .when(!keywords.is_empty(), |bar| {
                bar.child(
                    widgets::button("필터 해제", ButtonKind::Normal, theme, scale)
                        .id("anoints-reset")
                        .debug_selector(|| "anoints-reset".into())
                        .on_click(cx.listener(|view, click, _, cx| {
                            if is_left_click(click) {
                                view.reset_keywords();
                                view.reset_scroll();
                                cx.notify();
                            }
                        })),
                )
            });
        let name_search = (!rings && self.inventory.is_some()).then(|| {
            let query = self.search.name.clone();
            let has_query = !query.is_empty();
            wrap(theme, scale)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.px(5., scale))
                        .min_w(theme.px(150., scale))
                        .max_w_full()
                        .px(theme.px(7., scale))
                        .py(theme.px(3., scale))
                        .rounded(theme.px(theme::RADIUS, scale))
                        .bg(theme::FILL)
                        .debug_selector({
                            let query = query.clone();
                            move || format!("anoints-name:{query}")
                        })
                        .child(
                            div()
                                .text_color(theme::MUTED_TEXT)
                                .child(theme::glyph::SEARCH),
                        )
                        .child(if has_query {
                            div().min_w_0().truncate().child(query)
                        } else {
                            div()
                                .text_color(theme::MUTED_TEXT)
                                .child("이름 초성을 누르세요")
                        }),
                )
                .children(anoints::INITIALS.map(|initial| {
                    widgets::button(initial.to_string(), ButtonKind::Normal, theme, scale)
                        .px(theme.px(6., scale))
                        .id(("anoints-initial", initial as usize))
                        .debug_selector(move || format!("anoints-initial-{initial}"))
                        .on_click(cx.listener(move |view, click, _, cx| {
                            if is_left_click(click) {
                                view.push_initial(initial);
                                cx.notify();
                            }
                        }))
                }))
                .when(has_query, |row| {
                    row.child(
                        widgets::button("한 글자 지움", ButtonKind::Normal, theme, scale)
                            .id("anoints-name-back")
                            .debug_selector(|| "anoints-name-back".into())
                            .on_click(cx.listener(|view, click, _, cx| {
                                if is_left_click(click) {
                                    view.search.name.pop();
                                    view.reset_scroll();
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        widgets::button("이름 지움", ButtonKind::Normal, theme, scale)
                            .id("anoints-name-clear")
                            .debug_selector(|| "anoints-name-clear".into())
                            .on_click(cx.listener(|view, click, _, cx| {
                                if is_left_click(click) {
                                    view.search.name.clear();
                                    view.reset_scroll();
                                    cx.notify();
                                }
                            })),
                    )
                })
                .child(
                    widgets::button("클립보드 이름으로 찾기", ButtonKind::Normal, theme, scale)
                        .id("anoints-name-clipboard")
                        .debug_selector(|| "anoints-name-clipboard".into())
                        .on_click(cx.listener(|view, click, _, cx| {
                            if is_left_click(click) {
                                view.search_clipboard_name(cx);
                                cx.notify();
                            }
                        })),
                )
        });
        let rows = self.results();
        let track_stock = self.stock.iter().any(|&count| count > 0);
        let pack = self.inventory.as_ref().map(|(pack, _, _)| pack.clone());
        let result_header = if self.db.amulets.is_empty() && self.db.rings.is_empty() {
            "데이터 팩에 성유 / 감정 자료가 없습니다".to_owned()
        } else if rows.is_empty() {
            "조건에 맞는 조합이 없습니다".to_owned()
        } else {
            format!("조합 {}개", rows.len())
        };
        let results = div()
            .id("anoints-results")
            .flex()
            .flex_col()
            .gap(theme.px(5., scale))
            .flex_1()
            .pr(theme::px(widgets::TRACK_WIDTH, scale))
            .children(rows.into_iter().map(|recipe| {
                let missing = if track_stock {
                    anoints::missing_oils(&recipe.oils, &self.stock)
                } else {
                    vec![false; recipe.oils.len()]
                };
                let oils: Vec<_> = recipe
                    .oils
                    .iter()
                    .zip(missing)
                    .filter_map(|(&tier, missing)| {
                        let name = tiers.get(usize::from(tier.saturating_sub(1)))?.clone();
                        Some((name, missing))
                    })
                    .collect();
                let key = recipe.name.clone().unwrap_or_else(|| {
                    oils.iter()
                        .map(|(name, _)| name.as_str())
                        .collect::<Vec<_>>()
                        .join(" + ")
                });
                let title = match (&recipe.name, &pack) {
                    (Some(en), Some(pack)) => anoints::notable_title(en, pack),
                    _ => key.clone(),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.px(4., scale))
                    .flex_shrink_0()
                    .bg(theme::FILL)
                    .p(theme.px(7., scale))
                    .rounded(theme.px(theme::RADIUS, scale))
                    .debug_selector(move || format!("anoints-recipe-{key}"))
                    .child(div().font_weight(FontWeight::BOLD).child(title))
                    .child(
                        wrap(theme, scale).children(oils.into_iter().map(|(oil, missing)| {
                            div()
                                .bg(theme::FILL_STRONG)
                                .text_color(if missing {
                                    theme::DIM_TEXT
                                } else {
                                    theme::BODY_TEXT
                                })
                                .px(theme.px(5., scale))
                                .rounded(theme.px(theme::RADIUS, scale))
                                .child(oil)
                        })),
                    )
                    .children(recipe.stats.iter().cloned().map(|stat| div().child(stat)))
            }));
        let header = widgets::overlay_header(feature::ANOINTS, None, theme, scale)
            .child(div().flex_1())
            .child(widgets::close_button(
                "anoints-close",
                cx.listener(|_, _, _, cx| cx.emit(AnointsClose)),
                theme,
                scale,
            ));
        let body = div()
            .id("anoints-body")
            .flex()
            .flex_col()
            .flex_1()
            .p(theme.px(12., scale))
            .gap(theme.px(7., scale))
            .text_size(theme.px(theme::TEXT_MD, scale))
            .child(
                wrap(theme, scale)
                    .child(widgets::section_title("보유 재고", theme, scale))
                    .child(
                        widgets::button("클립보드 반영", ButtonKind::Normal, theme, scale)
                            .id("anoints-clipboard")
                            .on_click(cx.listener(|view, click, _, cx| {
                                if is_left_click(click) {
                                    view.clipboard(cx);
                                    cx.notify();
                                }
                            })),
                    )
                    .children(
                        self.stock_load_notice()
                            .into_iter()
                            .chain(self.status)
                            .map(|status| div().text_color(theme::MUTED_TEXT).child(status)),
                    ),
            )
            .child(inventory)
            .child(widgets::divider(scale))
            .child(options)
            .children(name_search)
            .child(chips)
            .child(widgets::divider(scale))
            .child(
                widgets::section_title(result_header.clone(), theme, scale)
                    .debug_selector(move || format!("anoints-result-status:{result_header}")),
            )
            .child(
                widgets::scroll_area(results, &self.results_scroll, "anoints-results", scale)
                    .flex_1()
                    .min_h(theme.px(100., scale)),
            );
        widgets::overlay_panel(
            header,
            widgets::scroll_area(body, &self.body_scroll, "anoints", scale).flex_1(),
            None,
            theme,
            scale,
        )
        .size_full()
    }
}

pub(crate) struct AnointsWindow {
    window: OverlayWindow<AnointsView>,
    _subscription: Subscription,
    pub(crate) generation: u64,
    placement: TransientPlacement,
}

fn anoints_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    let width = (780 * u32::from(font_size)).div_ceil(14).min(client.width);
    let height = (620 * u32::from(font_size)).div_ceil(14).min(client.height);
    let available = client.width - width;
    let stash_width = exile_core::stash_ninja::panel_width(client.height as i32) as u32;
    let offset_x = stash_width.clamp(available / 2, available);
    PhysicalRect {
        x: client.x.saturating_add_unsigned(offset_x),
        y: client
            .y
            .saturating_add_unsigned((client.height - height) / 2),
        width,
        height,
    }
}

impl AnointsWindow {
    pub fn open(
        cx: &mut AsyncApp,
        view: AnointsView,
        client: PhysicalRect,
        scale: f32,
        generation: u64,
        mut on_event: impl FnMut(WindowId, AnointsClose) + 'static,
    ) -> anyhow::Result<Self> {
        let (opened, subscription, _) = open_subscribed(
            cx,
            OverlayKind::Anoints,
            scale,
            |font| anoints_rect(client, font),
            |_| view,
            move |id, &event| on_event(id, event),
        )?;
        Ok(Self {
            window: opened,
            _subscription: subscription,
            generation,
            placement: TransientPlacement::Hidden,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub fn set_stock(
        &self,
        cx: &mut AsyncApp,
        tier: usize,
        count: u32,
    ) -> Option<Result<Vec<u32>, &'static str>> {
        self.window
            .handle()
            .update(cx, |view, _, cx| {
                let result = view.set_stock(tier, count);
                cx.notify();
                result
            })
            .ok()
    }

    pub fn place(
        &mut self,
        client: PhysicalRect,
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let rect = anoints_rect(client, font_size);
        self.placement
            .place_in_foreground(self.window.hwnd(), rect, foreground)
    }

    pub fn close(mut self, cx: &mut AsyncApp) -> Option<(Vec<u32>, AnointsSearch)> {
        let state = self
            .window
            .handle()
            .read_with(cx, |view, _| (view.stock.clone(), view.search.clone()))
            .ok();
        self.placement.hide(self.window.hwnd());
        self.window.close(cx);
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_anoints_keeps_the_search() {
        use gpui::{
            MouseButton::{Left, Right},
            VisualTestContext, size,
        };

        let mut app = gpui::TestAppContext::single();
        theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
        let recipes = r#"{"amulets":[],"rings":[
            {"oils":[1,1],"stats":["마나"]},
            {"oils":[1,2],"stats":["생명력"]},
            {"oils":[2,2],"stats":["생명력","방어도"]},
            {"oils":[1,3],"stats":["생명력"]},
            {"oils":[2,3],"stats":["생명력"]}
        ]}"#;
        let db = Arc::new(AnointDatabase::parse(Game::Poe1, recipes).unwrap());
        // 2등급 세 개를 3등급 하나로 바꾸면 1+3은 가능하지만 2+3은 재고가 부족하다.
        let view = AnointsView::new(Game::Poe1, db.clone(), vec![2, 3]);
        let popup = AnointsWindow {
            window: OverlayWindow::test_window(&mut app, view),
            _subscription: Subscription::new(|| {}),
            generation: 0,
            placement: TransientPlacement::Hidden,
        };
        let mut cx = VisualTestContext::from_window(popup.window.handle().into(), &app);
        cx.simulate_resize(size(px(780.), px(620.)));
        cx.run_until_parked();
        for (id, button) in [
            ("anoints-rings", Left),
            ("anoints-keyword-0-off", Left),
            ("anoints-keyword-1-off", Right),
            ("anoints-upgrade", Left),
            ("anoints-stock-only", Left),
            ("anoints-cost", Left),
        ] {
            let center = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} 버튼이 없다"))
                .center();
            cx.simulate_mouse_down(center, button, Default::default());
            cx.simulate_mouse_up(center, button, Default::default());
            cx.run_until_parked();
        }

        let check_results = |cx: &mut VisualTestContext, when: &str| {
            assert!(
                cx.debug_bounds("anoints-result-status:조합 2개").is_some(),
                "{when} 키워드와 재고 조건에 맞는 반지 조합 두 개가 보여야 한다"
            );
            let [high, low] = [
                "anoints-recipe-Clear + Amber",
                "anoints-recipe-Clear + Sepia",
            ]
            .map(|id| cx.debug_bounds(id).expect("반지 조합이 없다").origin.y);
            assert!(
                high < low,
                "{when} 비용이 높은 반지 조합이 먼저 보여야 한다"
            );
        };
        check_results(&mut cx, "창을 닫기 전");
        let (stock, search) = popup.close(&mut app.to_async()).unwrap();
        let (_, reopened) =
            app.add_window_view(|_, _| AnointsView::new(Game::Poe1, db, stock).with_search(search));
        reopened.run_until_parked();
        check_results(reopened, "창을 다시 연 뒤");
    }

    #[test]
    fn anoints_leave_the_blight_slots_visible() {
        use exile_core::stash_ninja::{Layout, config::TabConfig, view::OpenTab};

        let layout = Layout::poe1();
        let blight = layout.tab("blight").unwrap();
        let config = TabConfig::new(layout.game);
        for (width, height, font) in [(1280, 720, 14), (1920, 1080, 21)] {
            let client = PhysicalRect {
                x: 0,
                y: 0,
                width,
                height,
            };
            let rect = super::anoints_rect(client, font);
            let tab = OpenTab::new(&layout, blight, client.size(), false, &config);
            let right = tab.slots.iter().map(|s| s.x + s.width).max().unwrap();
            assert!(
                rect.x >= right,
                "{rect:?}, 역병 탭의 마지막 칸 오른쪽 끝 {right}"
            );
        }
    }

    #[test]
    fn anoints_stop_at_the_right_edge_or_stay_centered_when_clear() {
        let client = PhysicalRect {
            x: -1024,
            y: 0,
            width: 1024,
            height: 768,
        };
        let rect = super::anoints_rect(client, 14);
        assert_eq!(rect.x + rect.width as i32, 0);

        let wide = PhysicalRect {
            width: 1920,
            ..client
        };
        assert_eq!(super::anoints_rect(wide, 14).center(), wide.center());
    }

    #[test]
    fn oil_labels_drop_only_the_shared_suffix() {
        let names = ["투명한 성유", "Sepia", " 성유"].map(String::from);
        assert_eq!(
            super::short_names(names.into_iter()),
            ["투명한", "Sepia", " 성유"]
        );
    }
}
