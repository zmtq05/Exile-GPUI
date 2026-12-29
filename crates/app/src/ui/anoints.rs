use crate::ui::widgets::Pressable as _;
use exile_core::input::scene::{Surface, SurfaceKind, TextTarget};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

use exile_core::{
    anoints::{self, AnointDatabase, AnointRecipe, KEYWORDS},
    datapack::DataPack,
    game::Game,
    geometry::PhysicalRect,
    input::Mode,
    settings::OverlayKind,
    state::store::to_json_bytes,
    typed_text::{Reading, TypedField, TypedText},
};
use exile_platform::hook::TextKey;
use gpui::{
    AsyncApp, Context, Div, Entity, EventEmitter, FontWeight, MouseButton, Render, ScrollEvent,
    ScrollHandle, Subscription, Window, WindowId, div, point, prelude::*, px,
};

use super::{
    theme::{self, Theme},
    widgets::{self, ButtonKind, OverlayMessage},
};
use crate::copy::feature;
use crate::overlay::{
    OverlayWindow, TransientPlacement, WindowTheme, open_hidden_overlay, open_subscribed,
};
use crate::save_queue::{SaveQueue, SaveTarget};
use crate::session::NoticeLevel;

#[derive(Clone, Copy)]
pub enum AnointsEvent {
    Close,
    /// 검색칸이 글쇠를 받기 시작하거나(ID) 끝냈다.
    TextKeys(Option<u64>),
}

fn recipe_tab(db: &AnointDatabase, rings: bool) -> &[AnointRecipe] {
    if rings { &db.rings } else { &db.amulets }
}

/// 조합마다 검색할 글: 한국어 이름, 영어 이름, 효과.
fn search_fields(recipes: &[AnointRecipe], pack: Option<&DataPack>) -> Vec<Vec<TypedField>> {
    recipes
        .iter()
        .map(|recipe| {
            let en = recipe.name.as_deref();
            let ko = en.and_then(|en| pack?.passive_names.get(en));
            ko.map(String::as_str)
                .into_iter()
                .chain(en)
                .chain(recipe.stats.iter().map(String::as_str))
                .map(TypedField::new)
                .collect()
        })
        .collect()
}

fn stock_text(theme: &Theme, available: bool) -> gpui::Rgba {
    if available {
        theme.colors.text
    } else {
        theme.colors.muted_text
    }
}

fn short_names(names: impl Iterator<Item = String>) -> Vec<String> {
    names
        .map(|name| match name.strip_suffix(" 성유") {
            Some(short) if !short.is_empty() => short.to_owned(),
            _ => name,
        })
        .collect()
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct AnointsSearch {
    rings: bool,
    upgrade: bool,
    stock_only: bool,
    descending: bool,
    typed: TypedText,
    include: Vec<usize>,
    exclude: Vec<usize>,
    /// 우클릭으로 목록에서 치운 조합.
    hidden: Vec<AnointRecipe>,
}

struct CachedResults {
    db: Arc<AnointDatabase>,
    game: Game,
    search: AnointsSearch,
    stock: Vec<u32>,
    reading: Reading,
    rows: Rc<Vec<usize>>,
}

pub struct AnointsView {
    game: Game,
    db: Arc<AnointDatabase>,
    recipe_status: anoints::LoadStatus,
    names: Vec<String>,
    stock: Vec<u32>,
    inventory: Option<(Arc<DataPack>, PathBuf, anoints::StockLoadStatus)>,
    queue: Option<Rc<RefCell<Option<SaveQueue>>>>,
    search: AnointsSearch,
    fields: [Option<Vec<Vec<TypedField>>>; 2],
    cached: Option<CachedResults>,
    input: widgets::SearchInput,
    pointer_inside: bool,
    keywords: [Vec<usize>; 2],
    save_failed: bool,
    body_scroll: ScrollHandle,
    results_scroll: ScrollHandle,
}

impl EventEmitter<AnointsEvent> for AnointsView {}

impl AnointsView {
    pub fn new(
        game: Game,
        (db, recipe_status): (Arc<AnointDatabase>, anoints::LoadStatus),
        mut stock: Vec<u32>,
    ) -> Self {
        stock.resize(anoints::tiers(game).len(), 0);
        let keywords = [
            anoints::available_keywords(&db.amulets),
            anoints::available_keywords(&db.rings),
        ];
        Self {
            game,
            db,
            recipe_status,
            fields: Default::default(),
            cached: None,
            input: widgets::SearchInput::Ready,
            pointer_inside: false,
            names: short_names(anoints::tiers(game).iter().map(|&tier| tier.to_owned())),
            stock,
            inventory: None,
            queue: None,
            search: AnointsSearch::default(),
            keywords,
            save_failed: false,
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
        self.fields = Default::default();
        self.cached = None;
        self.inventory = Some((pack, path, status));
        self
    }

    pub(crate) fn with_save_queue(mut self, queue: Rc<RefCell<Option<SaveQueue>>>) -> Self {
        self.queue = Some(queue);
        self
    }

    /// 저장 큐에 맡긴 재고를 파일에 쓰지 못했는지.
    pub fn set_save_failed(&mut self, failed: bool) {
        self.save_failed = failed;
    }

    fn results(&mut self) -> (Reading, Rc<Vec<usize>>) {
        let search = &self.search;
        if let Some(cached) = &self.cached {
            if !Arc::ptr_eq(&cached.db, &self.db) {
                self.fields = Default::default();
            } else if cached.game == self.game
                && cached.search == *search
                && (!search.stock_only || cached.stock == self.stock)
            {
                return (cached.reading, Rc::clone(&cached.rows));
            }
        }
        let recipes = recipe_tab(&self.db, search.rings);
        let fields = if search.typed.is_blank() {
            None
        } else {
            let pack = self.inventory.as_ref().map(|(pack, _, _)| pack.as_ref());
            let fields = self.fields[usize::from(search.rings)]
                .get_or_insert_with(|| search_fields(recipes, pack));
            Some(fields.as_slice())
        };
        let reading = fields.map_or(Reading::Hangul, |fields| {
            Reading::of(fields.iter().flatten(), &search.typed)
        });
        let mut rows: Vec<_> = (0..recipes.len())
            .filter(|&index| {
                let recipe = &recipes[index];
                !search.hidden.contains(recipe)
                    && anoints::matches_keywords(recipe, &search.include, &search.exclude)
                    && fields.is_none_or(|fields| {
                        fields[index]
                            .iter()
                            .any(|field| reading.matches(field, &search.typed))
                    })
                    && (!search.stock_only
                        || anoints::can_craft(
                            &recipe.oils,
                            &self.stock,
                            search.upgrade,
                            anoints::max_craftable_tier(self.game),
                        ))
            })
            .collect();
        rows.sort_by_cached_key(|&index| {
            let cost = anoints::recipe_cost(&recipes[index].oils);
            if search.descending {
                u64::MAX - cost
            } else {
                cost
            }
        });
        let rows = Rc::new(rows);
        self.cached = Some(CachedResults {
            db: Arc::clone(&self.db),
            game: self.game,
            search: search.clone(),
            stock: self.stock.clone(),
            reading,
            rows: Rc::clone(&rows),
        });
        (reading, rows)
    }

    pub fn set_search_input(
        &mut self,
        mode: Option<Mode>,
        quick_note: bool,
        cx: &mut Context<Self>,
    ) {
        let typing = self.input.id().is_some();
        if self.input.sync(mode, quick_note) {
            if typing {
                cx.emit(AnointsEvent::TextKeys(None));
            }
            cx.notify();
        }
    }

    /// 검색칸을 누른 것과 같다. 이미 받는 중이면 그 ID를 그대로 돌려준다.
    pub fn start_typing(&mut self, cx: &mut Context<Self>) -> Option<u64> {
        if self.input == widgets::SearchInput::Ready {
            self.input = widgets::SearchInput::Typing(super::next_digit_id());
            cx.emit(AnointsEvent::TextKeys(self.input.id()));
            cx.notify();
        }
        self.input.id()
    }

    fn stop_typing(&mut self, cx: &mut Context<Self>) {
        if self.input.id().is_some() {
            self.input = widgets::SearchInput::Ready;
            cx.emit(AnointsEvent::TextKeys(None));
            cx.notify();
        }
    }

    /// 훅이 `id`번 입력에 보낸 글쇠. 끝난 입력에 늦게 온 글쇠는 버린다.
    pub fn type_key(&mut self, id: u64, key: TextKey, cx: &mut Context<Self>) {
        if self.input.id() != Some(id) {
            return;
        }
        match key {
            TextKey::Char(key) => self.search.typed.push(key),
            TextKey::Backspace => self.search.typed.pop(),
            TextKey::Enter | TextKey::Escape => return self.stop_typing(cx),
            TextKey::Language => return,
        }
        self.reset_scroll();
        cx.notify();
    }

    /// 커서가 창을 나가면 글쇠를 게임에 돌려준다.
    fn sync_typing(&mut self, window: &Window, cx: &mut Context<Self>) {
        let inside = window.is_window_hovered();
        if std::mem::replace(&mut self.pointer_inside, inside) && !inside {
            self.stop_typing(cx);
        }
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

    fn stock_writable(&self) -> bool {
        self.inventory
            .as_ref()
            .is_none_or(|(_, _, status)| status.writable())
    }

    fn change_stock(&mut self, tier: usize, count: u32) -> bool {
        if !self.stock_writable() {
            return false;
        }
        self.stock[tier] = count;
        if let Some((_, path, _)) = &self.inventory
            && let Some(queue) = &self.queue
            && let Some(queue) = queue.borrow().as_ref()
        {
            queue.write(SaveTarget::Stock, path.clone(), to_json_bytes(&self.stock));
        }
        true
    }

    pub fn set_stock(&mut self, tier: usize, count: u32) -> Result<Vec<u32>, &'static str> {
        if tier >= self.stock.len() {
            return Err("알 수 없는 조합 등급입니다");
        }
        if self.change_stock(tier, count) {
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

    fn step_stock(&mut self, tier: usize, add: bool) {
        let stock = self.stock[tier];
        let count = if add {
            stock.saturating_add(1)
        } else {
            stock.saturating_sub(1)
        };
        if count != stock {
            self.change_stock(tier, count);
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
        self.sync_typing(window, cx);
        let (reading, rows) = self.results();
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Anoints);
        let tiers = &self.names;
        let control = |id: &'static str, label, active, chip: bool, action: fn(&mut Self)| {
            if chip {
                widgets::filter_chip(
                    label,
                    widgets::ChipState::on(active),
                    true,
                    widgets::Surface::Overlay,
                    theme,
                    scale,
                )
            } else {
                widgets::ledger_tab(label, active, true, theme, scale)
            }
            .debug_selector(move || id.into())
            .pressable(
                id,
                true,
                cx.listener(move |view, _, _, cx| {
                    action(view);
                    view.reset_scroll();
                    cx.notify();
                }),
            )
        };
        let rings = self.search.rings;
        let recipes = recipe_tab(&self.db, rings);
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
                        .w(theme::border_width(scale))
                        .h(theme.px(16., scale))
                        .bg(theme.colors.line_strong),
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
                .debug_selector(|| "anoints-cost".into())
                .pressable(
                    "anoints-cost",
                    true,
                    cx.listener(|view, _, _, cx| {
                        view.search.descending = !view.search.descending;
                        view.reset_scroll();
                        cx.notify();
                    }),
                ),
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
                let state = if excluded {
                    widgets::ChipState::Excluded
                } else {
                    widgets::ChipState::on(included)
                };
                widgets::exclusion_chip(label, state, theme, scale)
                    .debug_selector(move || format!("anoints-keyword-{index}-{marker}"))
                    .pressable(
                        ("anoints-keyword", index),
                        true,
                        cx.listener(move |view, _, _, cx| {
                            view.toggle_keyword(index, false);
                            cx.notify();
                        }),
                    )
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
                        .debug_selector(|| "anoints-reset".into())
                        .pressable(
                            "anoints-reset",
                            true,
                            cx.listener(|view, _, _, cx| {
                                view.reset_keywords();
                                cx.notify();
                            }),
                        ),
                )
            });
        let search = widgets::typed_search(
            "anoints-search",
            (!self.search.typed.is_empty()).then(|| reading.label(&self.search.typed)),
            self.input,
            cx.listener(|view, _, _, cx| {
                view.start_typing(cx);
            }),
            cx.listener(|view, _, _, cx| {
                view.search.typed = TypedText::default();
                view.reset_scroll();
                cx.notify();
            }),
            theme,
            scale,
        );
        let track_stock = self.stock.iter().any(|&count| count > 0);
        let pack = self.inventory.as_ref().map(|(pack, _, _)| pack.as_ref());
        let result_header = if self.db.amulets.is_empty() && self.db.rings.is_empty() {
            self.recipe_status.label()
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
            .children(rows.iter().enumerate().flat_map(|(index, &id)| {
                let recipe = &recipes[id];
                let missing = track_stock.then(|| anoints::missing_oils(&recipe.oils, &self.stock));
                let oils: Vec<_> = recipe
                    .oils
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &tier)| {
                        let name = tiers.get(usize::from(tier.saturating_sub(1)))?.clone();
                        Some((name, missing.as_ref().is_some_and(|missing| missing[i])))
                    })
                    .collect();
                let key = recipe.name.clone().unwrap_or_else(|| {
                    oils.iter()
                        .map(|(name, _)| name.as_str())
                        .collect::<Vec<_>>()
                        .join(" + ")
                });
                let title = match (&recipe.name, pack) {
                    (Some(en), Some(pack)) => anoints::notable_title(en, pack),
                    _ => key.clone(),
                };
                let divider = (index > 0).then(|| {
                    widgets::divider(theme, scale)
                        .debug_selector(move || format!("anoints-divider-{index}"))
                        .into_any_element()
                });
                let card = div()
                    .flex()
                    .flex_col()
                    .gap(theme.px(4., scale))
                    .flex_shrink_0()
                    .p(theme.px(7., scale))
                    .rounded(theme.radius(theme::Radius::Card, scale))
                    .debug_selector(move || format!("anoints-recipe-{key}"))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |view, _, _, cx| {
                            let recipe = &recipe_tab(&view.db, rings)[id];
                            view.search.hidden.push(recipe.clone());
                            cx.notify();
                        }),
                    )
                    .child(div().font_weight(FontWeight::BOLD).child(title))
                    .child(
                        wrap(theme, scale).children(oils.into_iter().map(|(oil, missing)| {
                            div()
                                .bg(theme.colors.fill_strong)
                                .text_color(stock_text(theme, !missing))
                                .px(theme.px(5., scale))
                                .rounded(theme.radius(theme::Radius::Key, scale))
                                .child(oil)
                        })),
                    )
                    .children(recipe.stats.iter().cloned().map(|stat| div().child(stat)));
                divider.into_iter().chain([card.into_any_element()])
            }));
        let close = widgets::OverlayTitleBar::new(
            feature::anoints(self.game),
            widgets::CloseAction::new(
                "anoints-close",
                cx.listener(|_, _, _, cx| cx.emit(AnointsEvent::Close)),
            ),
        );
        let body = div()
            .id("anoints-body")
            .flex()
            .flex_col()
            .flex_1()
            .p(theme.px(12., scale))
            .gap(theme.px(7., scale))
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .child(options)
            .child(search)
            .child(chips)
            .child(widgets::divider(theme, scale))
            .child(
                wrap(theme, scale)
                    .child(
                        widgets::section_title(result_header.clone(), theme, scale).debug_selector(
                            move || format!("anoints-result-status:{result_header}"),
                        ),
                    )
                    .when(!self.search.hidden.is_empty(), |row| {
                        row.child(
                            widgets::button(
                                format!("숨긴 조합 {}개 되돌리기", self.search.hidden.len()),
                                ButtonKind::Normal,
                                theme,
                                scale,
                            )
                            .debug_selector(|| "anoints-unhide".into())
                            .pressable(
                                "anoints-unhide",
                                true,
                                cx.listener(|view, _, _, cx| {
                                    view.search.hidden.clear();
                                    cx.notify();
                                }),
                            ),
                        )
                    }),
            )
            .child(
                widgets::scroll_area(results, &self.results_scroll, "anoints-results", scale)
                    .flex_1()
                    .min_h(theme.px(100., scale)),
            );
        let message = self
            .save_failed
            .then_some((NoticeLevel::Error, "재고를 저장하지 못했습니다"))
            .or_else(|| {
                self.stock_load_notice()
                    .map(|notice| (NoticeLevel::Warning, notice))
            })
            .map(|(level, text)| OverlayMessage {
                level,
                text: text.into(),
            });
        let footer = widgets::OverlayFooter::row(theme, scale, |footer| {
            footer
                .debug_selector(|| "anoints-footer".into())
                .child(widgets::footer_line(
                    message,
                    widgets::input_hint(
                        None,
                        &[(
                            &[widgets::HintInput::Mouse(widgets::MousePart::Right)],
                            "조합 숨기기",
                        )],
                        theme,
                        scale,
                    )
                    .debug_selector(|| "anoints-hint".into()),
                    theme,
                    scale,
                ))
        });
        widgets::overlay_panel(
            close,
            widgets::OverlayBody::Scroll(widgets::OverlayScroll::new(
                body,
                &self.body_scroll,
                "anoints",
                widgets::OverlayScrollbar::Overlay,
            )),
            Some(footer),
            theme,
            scale,
        )
        .size_full()
    }
}

/// 게임 창고의 제목 자리에 놓는 재고 한 줄. 수량은 `AnointsView`가 가진다.
pub struct StockStrip {
    anoints: Entity<AnointsView>,
}

impl StockStrip {
    pub fn new(anoints: Entity<AnointsView>, cx: &mut Context<Self>) -> Self {
        cx.observe(&anoints, |_, _, cx| cx.notify()).detach();
        Self { anoints }
    }

    fn step(&mut self, tier: usize, add: bool, cx: &mut Context<Self>) {
        self.anoints.update(cx, |view, cx| {
            view.step_stock(tier, add);
            cx.notify();
        });
    }
}

struct StockHint {
    name: String,
    stock: Option<(Entity<AnointsView>, usize)>,
}

impl Render for StockHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Anoints);
        let count = self
            .stock
            .as_ref()
            .map(|(view, tier)| view.read(cx).stock[*tier]);
        let label = match count {
            Some(count) => format!("{} {count}개", self.name),
            None => format!("{} (재고 잠김)", self.name),
        };
        let selector = if count.is_some() {
            label.clone()
        } else {
            "anoints-stock-hint-locked".into()
        };
        let unit = window.viewport_size().height / STRIP_HEIGHT as f32;
        widgets::panel_frame(theme, scale)
            .font(theme.font())
            .px(unit * theme::PADDING)
            .py(unit * theme::PANEL_PADDING_Y)
            .line_height(unit * theme::LINE_HEIGHT)
            .text_size(unit * 13.)
            .bg(theme.colors.settings_chrome)
            .text_color(theme.colors.text)
            .whitespace_nowrap()
            .debug_selector(move || selector.clone())
            .child(label)
    }
}

impl Render for StockStrip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 게임 창고 제목은 화면 높이에 비례하므로 글자도 글꼴 설정이 아니라 줄 높이를 따른다.
        let scale = window.scale_factor();
        let unit = window.viewport_size().height / STRIP_HEIGHT as f32;
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Anoints);
        let view = self.anoints.read(cx);
        let writable = view.stock_writable();
        let cells: Vec<_> = view
            .names
            .iter()
            .cloned()
            .zip(view.stock.iter().copied())
            .zip(theme::oil_colors(view.game))
            .enumerate()
            .collect();
        let gap = unit * 2.;
        let cell_width = (window.viewport_size().width - gap) / cells.len().max(1) as f32 - gap;
        let mut text = window.text_style();
        text.font_family = theme.font_family.clone();
        div()
            .size_full()
            .flex()
            .p(unit * 2.)
            .gap(unit * 2.)
            .bg(theme.background())
            .text_size(unit * 12.)
            .line_height(unit * 18.)
            .when(!writable, |strip| {
                strip.child(
                    div()
                        .debug_selector(|| "anoints-stock-locked".into())
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .px(unit * 4.)
                        .gap(unit * 3.)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.colors.warning_text)
                        .child(widgets::icon(widgets::Icon::Alert, unit * 16.))
                        .child(crate::copy::status::STOCK_LOCKED),
                )
            })
            .children(cells.into_iter().map(|(tier, ((name, count), color))| {
                let width = window
                    .text_system()
                    .shape_line(
                        name.clone().into(),
                        unit * 12.,
                        &[text.to_run(name.len())],
                        None,
                    )
                    .width;
                div()
                    .id(("anoints-stock", tier))
                    .when(!writable || width > cell_width, |cell| {
                        let name = name.clone();
                        let stock = writable.then(|| (self.anoints.clone(), tier));
                        cell.tooltip(move |_, cx| {
                            cx.new(|_| StockHint {
                                name: name.clone(),
                                stock: stock.clone(),
                            })
                            .into()
                        })
                    })
                    .debug_selector(move || format!("anoints-stock-{tier}:{count}"))
                    .w(width.max(unit * 32.) + unit * 2.)
                    .flex_grow(1.)
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .rounded(theme.radius(theme::Radius::Control, scale))
                    .text_color(stock_text(theme, writable && count > 0))
                    .child(div().max_w_full().truncate().child(name))
                    .child(
                        div()
                            .text_size(unit * 18.)
                            .line_height(unit * 24.)
                            .font_weight(FontWeight::BOLD)
                            .child(if writable {
                                count.to_string()
                            } else {
                                "—".into()
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(unit * 5.)
                            .border(theme::border_width(scale))
                            .border_color(theme.colors.line_strong)
                            .bg(gpui::rgb(*color)),
                    )
                    .when(writable, |cell| {
                        cell.cursor_pointer()
                            .hover(|cell| cell.bg(theme.colors.fill_strong))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |strip, _, _, cx| strip.step(tier, true, cx)),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |strip, _, _, cx| strip.step(tier, false, cx)),
                            )
                            .on_scroll(cx.listener(move |strip, event: &ScrollEvent, _, cx| {
                                let notch = px(1.);
                                let delta =
                                    event.delta.pixel_delta(notch, gpui::size(notch, notch)).y;
                                if delta != px(0.) {
                                    strip.step(tier, delta > px(0.), cx);
                                }
                            }))
                    })
            }))
    }
}

pub(crate) struct AnointsWindow {
    window: OverlayWindow<AnointsView>,
    strip: OverlayWindow<StockStrip>,
    _subscription: Subscription,
    pub(crate) generation: u64,
    pub(crate) text: Option<u64>,
    placement: TransientPlacement,
    strip_placement: TransientPlacement,
}

/// 높이 1080 화면에서 재고 줄의 높이. 창고 제목 띠를 덮고 보관함 탭은 남긴다.
const STRIP_HEIGHT: u32 = 62;

/// 창고와 소지품 사이를 위아래로 채운다. 사이가 글자 크기에 견줘 좁으면 소지품 쪽으로 넓힌다.
fn anoints_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    let em = |width: u32| (width * u32::from(font_size)).div_ceil(14);
    let stash = exile_core::stash_ninja::panel_width(client.height as i32) as u32;
    let width = client
        .width
        .saturating_sub(stash * 2)
        .clamp(em(520), em(780))
        .min(client.width);
    PhysicalRect {
        x: client
            .x
            .saturating_add_unsigned(stash.min(client.width - width)),
        y: client.y,
        width,
        height: client.height,
    }
}

/// 창고 제목 자리. 오른쪽 끝의 닫기 단추는 남긴다.
fn strip_rect(client: PhysicalRect) -> PhysicalRect {
    let stash = exile_core::stash_ninja::panel_width(client.height as i32) as u32;
    PhysicalRect {
        x: client.x,
        y: client.y,
        width: (stash * 37 / 40).min(client.width),
        height: client.height * STRIP_HEIGHT / 1080,
    }
}

impl AnointsWindow {
    pub(crate) fn surfaces(&self) -> impl Iterator<Item = Surface> {
        self.window
            .surface()
            .map(|mut body| {
                body.text = self
                    .placement
                    .rect()
                    .and(self.text)
                    .map(TextTarget::Anoints);
                body
            })
            .into_iter()
            .chain(self.strip.surface())
    }

    pub async fn open(
        cx: &mut AsyncApp,
        view: AnointsView,
        client: PhysicalRect,
        scale: f32,
        generation: u64,
        mut on_event: impl FnMut(WindowId, AnointsEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let (opened, subscription, _) = open_subscribed(
            cx,
            OverlayKind::Anoints,
            SurfaceKind::Anoints,
            scale,
            move |font| anoints_rect(client, font),
            move |_| view,
            move |id, &event| on_event(id, event),
        )
        .await?;
        let strip = async {
            let anoints = opened.handle().update(cx, |_, _, cx| cx.entity())?;
            let strip = open_hidden_overlay(
                cx,
                WindowTheme::Overlay(OverlayKind::Anoints),
                strip_rect(client),
                scale,
                move |_, cx| StockStrip::new(anoints, cx),
            )
            .await?;
            strip.adopt(
                cx,
                exile_platform::window::WindowMode::Interactive,
                Some(SurfaceKind::Anoints),
            )
        }
        .await;
        let strip = match strip {
            Ok(strip) => strip,
            Err(error) => {
                opened.close(cx);
                return Err(error);
            }
        };
        Ok(Self {
            window: opened,
            strip,
            _subscription: subscription,
            generation,
            text: None,
            placement: TransientPlacement::Hidden,
            strip_placement: TransientPlacement::Hidden,
        })
    }

    #[cfg(all(test, windows))]
    pub(crate) fn test_open(app: &mut gpui::TestAppContext, hwnd: exile_platform::Hwnd) -> Self {
        let theme = || WindowTheme::Overlay(OverlayKind::Anoints);
        let view = AnointsView::new(
            Game::Poe1,
            (
                Arc::new(AnointDatabase::default()),
                anoints::LoadStatus::Missing,
            ),
            Vec::new(),
        );
        let window = OverlayWindow::test_window(app, theme(), view).with_test_hwnd(hwnd);
        let anoints = window.handle().update(app, |_, _, cx| cx.entity()).unwrap();
        Self {
            strip: OverlayWindow::test_window(app, theme(), StockStrip { anoints }),
            window,
            _subscription: Subscription::new(|| {}),
            generation: 0,
            text: None,
            placement: TransientPlacement::Hidden,
            strip_placement: TransientPlacement::Hidden,
        }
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

    pub(crate) fn set_save_failed(&self, cx: &mut AsyncApp, failed: bool) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.set_save_failed(failed);
            cx.notify();
        });
    }

    pub fn type_key(&self, cx: &mut AsyncApp, id: u64, key: TextKey) {
        let _ = self
            .window
            .handle()
            .update(cx, |view, _, cx| view.type_key(id, key, cx));
    }

    pub fn place(
        &mut self,
        cx: &mut AsyncApp,
        mode: Option<Mode>,
        quick_note: bool,
        client: PhysicalRect,
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.set_search_input(mode, quick_note, cx)
        });
        let rect = anoints_rect(client, font_size);
        let shown = self
            .placement
            .place_in_foreground(self.window.hwnd(), rect, &foreground);
        self.strip_placement
            .place_in_foreground(self.strip.hwnd(), strip_rect(client), foreground)
            || shown
    }

    pub fn close(mut self, cx: &mut AsyncApp) -> Option<(Vec<u32>, AnointsSearch)> {
        let state = self
            .window
            .handle()
            .read_with(cx, |view, _| (view.stock.clone(), view.search.clone()))
            .ok();
        self.placement.hide(self.window.hwnd());
        self.window.close(cx);
        self.strip_placement.hide(self.strip.hwnd());
        self.strip.close(cx);
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search_view() -> AnointsView {
        let recipes = r#"{"amulets":[
            {"name":"Ward","oils":[1,1,1],"stats":["마나"]},
            {"name":"Dash","oils":[1,1,2],"stats":["생명력"]}
        ],"rings":[]}"#;
        let db = Arc::new(AnointDatabase::parse(Game::Poe1, recipes).unwrap());
        AnointsView::new(Game::Poe1, (db, anoints::LoadStatus::Loaded(2)), vec![3])
    }

    #[test]
    fn unchanged_search_reuses_rows_until_the_query_or_data_changes() {
        let mut view = search_view();
        assert_eq!(view.results().1.as_slice(), &[0, 1]);
        for key in "aksk".chars() {
            view.search.typed.push(key);
        }
        let (reading, rows) = view.results();
        assert_eq!(rows.as_slice(), &[0]);
        let (again, redraw) = view.results();
        assert!(reading == again);
        assert!(Rc::ptr_eq(&rows, &redraw));

        let mut db = search_view().db;
        Arc::get_mut(&mut db).unwrap().amulets.swap(0, 1);
        view.db = db;
        assert_eq!(view.results().1.as_slice(), &[1]);

        let root =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        let mut pack = DataPack::load(&root, Game::Poe1).unwrap();
        pack.passive_names.insert("Dash".into(), "마나".into());
        view = view.with_inventory(
            Arc::new(pack),
            PathBuf::new(),
            anoints::StockLoadStatus::Missing,
        );
        assert_eq!(view.results().1.as_slice(), &[1, 0]);
    }

    #[test]
    fn filters_order_and_oil_counts_refresh_cached_rows() {
        let mut view = search_view();
        assert_eq!(view.results().1.as_slice(), &[0, 1]);
        view.search.descending = true;
        assert_eq!(view.results().1.as_slice(), &[1, 0]);
        let life = KEYWORDS.iter().position(|k| k.label == "생명력").unwrap();
        view.toggle_keyword(life, false);
        let rows = view.results().1;
        assert_eq!(rows.as_slice(), &[1]);
        assert!(Rc::ptr_eq(&rows, &view.results().1));
        view.toggle_keyword(life, true);
        assert_eq!(view.results().1.as_slice(), &[0]);
        view.reset_keywords();
        assert_eq!(view.results().1.as_slice(), &[1, 0]);
        view.search.stock_only = true;
        assert_eq!(view.results().1.as_slice(), &[0]);
        view.set_stock(1, 1).unwrap();
        assert_eq!(view.results().1.as_slice(), &[1, 0]);
        view.set_stock(1, 0).unwrap();
        view.set_stock(0, 5).unwrap();
        assert_eq!(view.results().1.as_slice(), &[0]);
        view.search.upgrade = true;
        assert_eq!(view.results().1.as_slice(), &[1, 0]);
    }

    #[gpui::test]
    fn typed_search_and_hiding_follow_the_recipe_across_tabs(app: &mut gpui::TestAppContext) {
        theme::install_test_theme(app, theme::FONT_FAMILY, 14);
        let recipes = r#"{
            "amulets":[{"name":"Ward","oils":[1,1,1],"stats":["마나"]}],
            "rings":[
                {"oils":[1,1],"stats":["방어도"]},
                {"oils":[1,2],"stats":["마나"]}
            ]
        }"#;
        let db = Arc::new(AnointDatabase::parse(Game::Poe1, recipes).unwrap());
        let (view, mut cx) = app.add_window_view(|_, _| {
            AnointsView::new(Game::Poe1, (db, anoints::LoadStatus::Loaded(3)), vec![])
        });
        cx.simulate_resize(gpui::size(px(780.), px(620.)));
        view.update(&mut cx, |view, cx| {
            let id = view.start_typing(cx).unwrap();
            for key in "aksk".chars() {
                view.type_key(id, TextKey::Char(key), cx);
            }
            view.type_key(id, TextKey::Enter, cx);
        });
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
        let click = |cx: &mut gpui::VisualTestContext, id: &'static str, button| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_mouse_down(center, button, Default::default());
            cx.simulate_mouse_up(center, button, Default::default());
            cx.run_frame();
        };
        click(&mut cx, "anoints-rings", MouseButton::Left);
        assert!(cx.debug_bounds("anoints-recipe-Clear + Clear").is_none());
        click(&mut cx, "anoints-recipe-Clear + Sepia", MouseButton::Right);
        assert!(cx.debug_bounds("anoints-recipe-Clear + Sepia").is_none());
        click(&mut cx, "anoints-amulets", MouseButton::Left);
        assert!(cx.debug_bounds("anoints-recipe-Ward").is_some());
    }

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
        let view = AnointsView::new(
            Game::Poe1,
            (db.clone(), anoints::LoadStatus::Loaded(5)),
            vec![2, 3],
        );
        let window =
            OverlayWindow::test_window(&mut app, WindowTheme::Overlay(OverlayKind::Anoints), view);
        let anoints = window
            .handle()
            .update(&mut app, |_, _, cx| cx.entity())
            .unwrap();
        let strip = OverlayWindow::open_test_window(
            &app,
            WindowTheme::Overlay(OverlayKind::Anoints),
            |_, cx| StockStrip::new(anoints, cx),
        )
        .unwrap();
        let popup = AnointsWindow {
            window,
            strip,
            strip_placement: TransientPlacement::Hidden,
            _subscription: Subscription::new(|| {}),
            generation: 0,
            text: None,
            placement: TransientPlacement::Hidden,
        };
        let mut cx = VisualTestContext::from_window(popup.window.handle().into(), &app);
        cx.simulate_resize(size(px(780.), px(620.)));
        cx.run_until_parked_with_frame();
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
            cx.run_frame();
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
        let (_, mut reopened) = app.add_window_view(|_, _| {
            AnointsView::new(Game::Poe1, (db, anoints::LoadStatus::Loaded(5)), stock)
                .with_search(search)
        });
        reopened.run_until_parked_with_frame();
        check_results(&mut reopened, "창을 다시 연 뒤");
    }

    #[test]
    fn anoints_leave_the_blight_slots_visible() {
        use exile_core::stash_ninja::{Layout, Tab, config::TabConfig, view::OpenTab};

        let layout = Layout::poe1();
        let blight = layout.tab(Tab::Blight).unwrap();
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
    fn anoints_fill_the_gap_between_stash_and_inventory() {
        let client = PhysicalRect {
            x: 100,
            y: 50,
            width: 1920,
            height: 1080,
        };
        let rect = super::anoints_rect(client, 14);
        assert_eq!((rect.x, rect.y), (766, 50));
        assert_eq!((rect.width, rect.height), (588, 1080));

        // 4:3 화면은 사이가 좁아 소지품 쪽으로 넓어지되 화면을 넘지 않는다.
        let narrow = PhysicalRect {
            x: -1024,
            width: 1024,
            height: 768,
            ..client
        };
        let rect = super::anoints_rect(narrow, 14);
        assert_eq!((rect.x + rect.width as i32, rect.width), (-31, 520));
    }

    #[test]
    fn the_stock_strip_stays_above_the_stash_tabs() {
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let rect = super::strip_rect(client);
        assert_eq!((rect.x, rect.y, rect.width, rect.height), (0, 0, 616, 62));
    }

    #[test]
    fn available_oils_stand_out_from_missing_oils() {
        use exile_core::settings::{DisplaySettings, ThemePreset};

        for theme_preset in ThemePreset::ALL {
            for overlay_opacity in [60, 87, 88, 100] {
                let theme = Theme::new(
                    theme::FONT_FAMILY.into(),
                    &DisplaySettings {
                        theme_preset,
                        overlay_opacity,
                        ..Default::default()
                    },
                )
                .for_overlay(OverlayKind::Anoints);
                let available = stock_text(&theme, true);
                let missing = stock_text(&theme, false);
                assert_ne!(available, missing, "{theme_preset:?} {overlay_opacity}");
                assert_eq!(available, theme.colors.text);
                assert_eq!(missing, theme.colors.muted_text);
            }
        }
    }

    #[test]
    fn oil_labels_drop_only_the_shared_suffix() {
        let names = ["투명한 성유", "Sepia", " 성유"].map(String::from);
        assert_eq!(
            super::short_names(names.into_iter()),
            ["투명한", "Sepia", " 성유"]
        );
    }

    #[gpui::test]
    fn stock_strip_uses_theme_font(app: &mut gpui::TestAppContext) {
        use gpui::{PlatformTextSystem as _, VisualTestContext, size};

        theme::install_test_theme(app, "Georgia", 14);
        let db =
            Arc::new(AnointDatabase::parse(Game::Poe1, r#"{"amulets":[],"rings":[]}"#).unwrap());
        let anoints = app
            .new(|_| AnointsView::new(Game::Poe1, (db, anoints::LoadStatus::Loaded(0)), vec![1]));
        let strip = OverlayWindow::open_test_window(
            app,
            WindowTheme::Overlay(OverlayKind::Anoints),
            |_, cx| StockStrip::new(anoints, cx),
        )
        .unwrap();
        let cx = VisualTestContext::from_window(strip.handle().into(), app);
        cx.simulate_resize(size(px(616.), px(62.)));
        cx.run_until_parked_with_frame();

        let id = gpui::NoopTextSystem
            .font_id(&gpui::font("Georgia"))
            .unwrap();
        let font = app.read(|cx| cx.text_system().get_font_for_id(id));
        assert_eq!(font.map(|font| font.family), Some("Georgia".into()));
    }
}
