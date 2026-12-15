use std::{path::PathBuf, sync::Arc};

use exile_core::{
    anoints::{self, AnointDatabase, AnointRecipe, KEYWORDS},
    datapack::DataPack,
    game::Game,
    geometry::PhysicalRect,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, MouseButton, Render,
    ScrollHandle, SharedString, Subscription, Window, WindowId, div, point, prelude::*, px,
};

use super::{
    map_info::is_left_click,
    theme::{self, ButtonKind, Theme},
};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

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

pub struct AnointsView {
    game: Game,
    db: Arc<AnointDatabase>,
    /// Oil labels without the shared ` 성유` suffix, Korean once the pack is known.
    names: Vec<String>,
    stock: Vec<u32>,
    inventory: Option<(Arc<DataPack>, PathBuf, anoints::StockLoadStatus)>,
    rings: bool,
    upgrade: bool,
    stock_only: bool,
    descending: bool,
    include: Vec<usize>,
    exclude: Vec<usize>,
    keywords: [Vec<usize>; 2],
    status: Option<&'static str>,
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
            rings: false,
            upgrade: false,
            stock_only: false,
            descending: false,
            include: Vec::new(),
            exclude: Vec::new(),
            keywords,
            status: None,
            results_scroll: ScrollHandle::new(),
        }
    }

    pub(crate) fn with_inventory(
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
        let recipes = if self.rings {
            &self.db.rings
        } else {
            &self.db.amulets
        };
        let mut rows: Vec<_> = recipes
            .iter()
            .filter(|recipe| {
                anoints::matches_keywords(recipe, &self.include, &self.exclude)
                    && (!self.stock_only
                        || anoints::can_craft(
                            &recipe.oils,
                            &self.stock,
                            self.upgrade,
                            anoints::max_craftable_tier(self.game),
                        ))
            })
            .collect();
        rows.sort_by_key(|recipe| {
            let cost = anoints::recipe_cost(&recipe.oils);
            if self.descending {
                u64::MAX - cost
            } else {
                cost
            }
        });
        rows
    }

    fn reset_scroll(&self) {
        self.results_scroll.set_offset(point(px(0.), px(0.)));
    }

    fn toggle_keyword(&mut self, index: usize, exclude: bool) {
        let (active, other) = if exclude {
            (&mut self.exclude, &mut self.include)
        } else {
            (&mut self.include, &mut self.exclude)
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
        self.include.clear();
        self.exclude.clear();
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
        if let Some((tier, amount)) = parsed {
            self.change_stock(tier, amount, Some("클립보드 재고를 반영했습니다"));
        } else {
            self.status = Some("클립보드에 성유 / 감정 아이템이 없습니다");
        }
    }
}

/// 구역 제목·결과 개수 같은 작은 흐린 글자.
fn caption(text: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .text_size(theme.px(theme::TEXT_SM, scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::MUTED_TEXT)
        .child(text.into())
}

fn wrap(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme.px(5., scale))
}

impl Render for AnointsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let tiers = &self.names;
        let inventory =
            wrap(theme, scale).children(tiers.iter().enumerate().map(|(index, name)| {
                // `key`는 테스트 선택자용 ASCII, `label`은 화면에 보이는 기호(설정 숫자 칸과 같은 −).
                let step = |key: &'static str, label: &'static str, add| {
                    theme::button(label, ButtonKind::Normal, theme, scale)
                        .w(theme.px(21., scale))
                        .px_0()
                        .id((key, index))
                        .debug_selector(move || format!("anoints-{index}-{key}"))
                        .on_click(cx.listener(move |view, click, _, cx| {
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
                };
                div()
                    .flex()
                    .items_center()
                    .w(theme.px(166., scale))
                    .flex_shrink_0()
                    .gap(theme.px(3., scale))
                    .py(theme.px(3., scale))
                    .rounded(theme.px(4., scale))
                    .bg(theme::FILL)
                    .px(theme.px(5., scale))
                    .child(div().flex_1().min_w_0().child(name.clone()))
                    .child(step("-", "−", false))
                    .child(
                        div()
                            .w(theme.px(33., scale))
                            .flex_shrink_0()
                            .text_center()
                            .child(self.stock[index].to_string())
                            .debug_selector(move || format!("anoints-stock-{index}")),
                    )
                    .child(step("+", "+", true))
            }));
        // 둘 중 하나만 고르는 장신구는 탭, 켜고 끄는 거르기는 칩이다.
        let control = |id: &'static str, label, active, chip: bool, action: fn(&mut Self)| {
            if chip {
                theme::filter_chip(label, active, theme, scale)
            } else {
                theme::ledger_tab(label, active, theme, scale)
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
        let options = wrap(theme, scale)
            .when(self.game == Game::Poe1, |bar| {
                bar.child(control(
                    "anoints-amulets",
                    "목걸이",
                    !self.rings,
                    false,
                    |v| {
                        if v.rings {
                            v.rings = false;
                            v.reset_keywords();
                        }
                    },
                ))
                .child(control("anoints-rings", "반지", self.rings, false, |v| {
                    if !v.rings {
                        v.rings = true;
                        v.reset_keywords();
                    }
                }))
                // 둘 중 하나만 고르는 장신구 탭과 켜고 끄는 거르기를 나눈다.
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
                self.upgrade,
                true,
                |v| v.upgrade = !v.upgrade,
            ))
            .child(control(
                "anoints-stock-only",
                "보유 재고만 보기",
                self.stock_only,
                true,
                |v| v.stock_only = !v.stock_only,
            ))
            // 정렬은 켜짐/꺼짐이 아니라 누를 때마다 바뀌는 동작이라 탭이 아닌 버튼으로 둔다.
            .child(
                theme::button(
                    if self.descending {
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
                        view.descending = !view.descending;
                        view.reset_scroll();
                        cx.notify();
                    }
                })),
            );
        let chips = wrap(theme, scale)
            .children(self.keywords[usize::from(self.rings)].iter().map(|&index| {
                let included = self.include.contains(&index);
                let excluded = self.exclude.contains(&index);
                let marker = if included {
                    "include"
                } else if excluded {
                    "exclude"
                } else {
                    "off"
                };
                let label = KEYWORDS[index].label;
                let label = if excluded {
                    format!("− {label}")
                } else {
                    label.to_owned()
                };
                theme::filter_chip(label, included, theme, scale)
                    .id(("anoints-keyword", index))
                    .debug_selector(move || format!("anoints-keyword-{index}-{marker}"))
                    .when(excluded, |chip| {
                        chip.bg(theme::DANGER_BG)
                            .border_color(theme::DANGER_BORDER)
                            .text_color(theme::DANGER_TEXT)
                    })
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
            .when(!self.keywords[usize::from(self.rings)].is_empty(), |bar| {
                bar.child(
                    theme::button("초기화", ButtonKind::Normal, theme, scale)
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
        let rows = self.results();
        // With no stock entered every oil would read as missing, so mark nothing.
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
            .min_h(theme.px(100., scale))
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.results_scroll)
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
                    .bg(theme::FILL)
                    .p(theme.px(7., scale))
                    .rounded(theme.px(4., scale))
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
                                .rounded(theme.px(3., scale))
                                .child(oil)
                        })),
                    )
                    .children(recipe.stats.iter().cloned().map(|stat| div().child(stat)))
            }));
        theme::panel_frame(theme, scale)
            .gap_0()
            .size_full()
            .overflow_hidden()
            .child(
                theme::overlay_header("성유 / 감정", None, theme, scale)
                    .child(div().flex_1())
                    .child(
                        theme::header_close(theme, scale)
                            .id("anoints-close")
                            .on_click(cx.listener(|_, click: &ClickEvent, _, cx| {
                                if is_left_click(click) {
                                    cx.emit(AnointsClose);
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .id("anoints-body")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(theme.px(12., scale))
                    .gap(theme.px(7., scale))
                    .text_size(theme.px(theme::TEXT_MD, scale))
                    .child(
                        wrap(theme, scale)
                            .child(caption("보유 재고", theme, scale))
                            .child(
                                theme::button("클립보드 반영", ButtonKind::Normal, theme, scale)
                                    .id("anoints-clipboard")
                                    .on_click(cx.listener(|view, click, _, cx| {
                                        if is_left_click(click) {
                                            view.clipboard(cx);
                                            cx.notify();
                                        }
                                    })),
                            )
                            .children(
                                self.stock_load_notice().into_iter().chain(self.status).map(
                                    |status| div().text_color(theme::MUTED_TEXT).child(status),
                                ),
                            ),
                    )
                    .child(inventory)
                    .child(theme::divider(scale))
                    .child(options)
                    .child(chips)
                    .child(theme::divider(scale))
                    .child(
                        caption(result_header.clone(), theme, scale).debug_selector(move || {
                            format!("anoints-result-status:{result_header}")
                        }),
                    )
                    .child(results),
            )
    }
}

pub(crate) struct AnointsWindow {
    window: OverlayWindow<AnointsView>,
    _subscription: Subscription,
    pub(crate) generation: u64,
    placed: Option<PhysicalRect>,
}

fn anoints_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    let width = (780 * u32::from(font_size)).div_ceil(14).min(client.width);
    let height = (620 * u32::from(font_size)).div_ceil(14).min(client.height);
    PhysicalRect {
        x: client.x.saturating_add_unsigned((client.width - width) / 2),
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
        let mut subscription = None;
        let opened = cx.update(|cx| {
            let font_size = cx.global::<Theme>().font_size;
            let rect = anoints_rect(client, font_size);
            open_hidden_overlay(cx, rect, scale, |window, cx| {
                let id = window.window_handle().window_id();
                subscription = Some(cx.subscribe(&cx.entity(), move |_, _, &event, _| {
                    on_event(id, event);
                }));
                view
            })
        })?;
        if let Err(error) = adopt_overlay(opened.hwnd(), WindowMode::Interactive) {
            opened.close(cx);
            return Err(error);
        }
        Ok(Self {
            window: opened,
            _subscription: subscription.expect("성유 / 감정 창 이벤트 구독"),
            generation,
            placed: None,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub fn stock(&self, cx: &mut AsyncApp) -> Option<Vec<u32>> {
        self.window
            .handle()
            .update(cx, |view, _, _| view.stock.clone())
            .ok()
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
        _cx: &mut AsyncApp,
        client: PhysicalRect,
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let rect = anoints_rect(client, font_size);
        let hwnd = self.window.hwnd();
        if rect.width == 0
            || rect.height == 0
            || self.placed == Some(rect)
            || !foreground()
            || place_overlay_and_measure(hwnd, rect) != Some(rect)
        {
            return false;
        }
        if self.placed.is_some() {
            self.placed = Some(rect);
            return false;
        }
        if !foreground() {
            return false;
        }
        if let Err(error) = window::try_show(hwnd) {
            log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
            return false;
        }
        self.placed = Some(rect);
        true
    }

    pub fn close(self, cx: &mut AsyncApp) {
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn oil_labels_drop_only_the_shared_suffix() {
        let names = ["투명한 성유", "Sepia", " 성유"].map(String::from);
        assert_eq!(
            super::short_names(names.into_iter()),
            ["투명한", "Sepia", " 성유"]
        );
    }
}
