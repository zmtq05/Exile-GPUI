use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use exile_core::{
    cheatsheets::{
        Highlight, RewardRank, RewardRanks, SheetColumn, SheetRow, SheetTab, cell_rank,
        filter_tab_rows, quick_filters, reward_key, sheet,
    },
    game::Game,
    geometry::PhysicalRect,
};
use exile_platform::{
    hook::HookHandle,
    window::{self, WindowMode},
};
use gpui::{
    AnyElement, AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, MouseButton, Render,
    Rgba, ScrollHandle, Subscription, Task, Window, WindowId, div, img, point, prelude::*, px,
};

use super::{
    guide_hint::{DecodedPicture, load_picture},
    keep_all::keep_all,
    map_info::is_left_click,
    scrollbar::vertical_scrollbar_in_gutter,
    theme::{self, ButtonKind, Theme},
};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

pub struct UserSheetEntry {
    pub name: String,
    pub path: PathBuf,
}

pub fn scan_user_sheets(dir: &Path) -> Vec<UserSheetEntry> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|ext| {
                ["png", "jpg", "jpeg"]
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            }) && fs::symlink_metadata(path)
                .is_ok_and(|meta| meta.file_type().is_file() && meta.len() <= 16 * 1024 * 1024)
        })
        .collect();
    paths.sort_unstable_by(|a, b| {
        a.file_stem()
            .cmp(&b.file_stem())
            .then_with(|| a.file_name().cmp(&b.file_name()))
    });
    paths
        .into_iter()
        .take(16)
        .map(|path| UserSheetEntry {
            name: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path,
        })
        .collect()
}

fn user_sheet_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    limits
}

/// First hook digit id for Betrayal rewards, below map info's. Each reward gets its own id so a
/// digit carries the reward that was armed when the key went down, however late it is handled.
const BETRAYAL_RANK_DIGITS: u64 = u64::MAX >> 5;
const RANK_CELL_COLUMNS: usize = 8;

/// A Betrayal reward cell: member row and division column in the built-in sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RankCell {
    pub row: usize,
    pub col: usize,
}

impl RankCell {
    pub fn digit_id(self) -> u64 {
        BETRAYAL_RANK_DIGITS + (self.row * RANK_CELL_COLUMNS + self.col) as u64
    }

    pub fn from_digit_id(id: u64) -> Option<Self> {
        let offset = usize::try_from(id.checked_sub(BETRAYAL_RANK_DIGITS)?).ok()?;
        let cell = Self {
            row: offset / RANK_CELL_COLUMNS,
            col: offset % RANK_CELL_COLUMNS,
        };
        cell.key().is_some().then_some(cell)
    }

    pub fn key(self) -> Option<String> {
        let row = sheet(SheetTab::Betrayal).rows.get(self.row)?;
        Some(reward_key(row, row.cells.get(self.col)?))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheatSheetEvent {
    Close,
    Hover(Option<RankCell>),
    Rank(RankCell, Option<RewardRank>),
    ResetRanks,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Builtin(SheetTab),
    User(usize),
}

pub struct CheatSheetView {
    game: Game,
    active_tab: ActiveTab,
    last_builtin: SheetTab,
    user_sheets: Vec<UserSheetEntry>,
    picture: Option<anyhow::Result<DecodedPicture>>,
    picture_task: Option<Task<()>>,
    high_only: bool,
    selected_filter: Option<&'static str>,
    scroll: ScrollHandle,
    /// The current character's Betrayal ranking; `None` shows the built-in recommendations.
    ranks: Option<RewardRanks>,
    cell_hover: Option<RankCell>,
    ranked: Option<RankCell>,
}

impl CheatSheetView {
    pub fn new(game: Game, initial_tab: SheetTab) -> Self {
        let tabs = SheetTab::for_game(game);
        let initial_tab = if tabs.contains(&initial_tab) {
            initial_tab
        } else {
            tabs[0]
        };
        Self {
            game,
            active_tab: ActiveTab::Builtin(initial_tab),
            last_builtin: initial_tab,
            user_sheets: Vec::new(),
            picture: None,
            picture_task: None,
            high_only: false,
            selected_filter: None,
            scroll: ScrollHandle::new(),
            ranks: None,
            cell_hover: None,
            ranked: None,
        }
    }

    pub fn with_betrayal_ranks(mut self, ranks: Option<RewardRanks>) -> Self {
        self.ranks = ranks;
        self
    }

    pub fn set_betrayal_ranks(&mut self, ranks: Option<RewardRanks>, cx: &mut Context<Self>) {
        if self.ranks != ranks {
            self.ranks = ranks;
            // Release the keys now, before a digit can reach a reward that just left the list.
            self.drop_hidden_hover(cx);
            cx.notify();
        }
    }

    /// The reward under the cursor that the 1~3 keys would rank, if the sheet still shows it.
    pub fn rank_target(&self) -> Option<RankCell> {
        self.cell_hover.filter(|&cell| self.shows_rank_cell(cell))
    }

    fn shows_rank_cell(&self, cell: RankCell) -> bool {
        let tab = SheetTab::Betrayal;
        let Some(row) = sheet(tab).rows.get(cell.row) else {
            return false;
        };
        let Some(column) = row.cells.get(cell.col) else {
            return false;
        };
        self.active_tab == ActiveTab::Builtin(tab)
            && tab
                .focused_header(self.selected_filter)
                .is_none_or(|header| column.header == header)
            && filter_tab_rows(
                tab,
                self.high_only,
                self.selected_filter,
                self.ranks.as_ref(),
            )
            .into_iter()
            .any(|shown| std::ptr::eq(shown, row))
    }

    fn drop_hidden_hover(&mut self, cx: &mut Context<Self>) {
        if self
            .cell_hover
            .is_some_and(|cell| !self.shows_rank_cell(cell))
        {
            self.cell_hover = None;
            if self.ranked.take().is_some() {
                cx.emit(CheatSheetEvent::Hover(None));
            }
        }
    }

    fn hover_cell(&mut self, cell: RankCell, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.cell_hover = Some(cell);
        } else if self.cell_hover == Some(cell) {
            self.cell_hover = None;
        } else {
            return;
        }
        cx.notify();
    }

    fn sync_ranked(&mut self, window: &Window, cx: &mut Context<Self>) {
        let ranked = self
            .cell_hover
            .filter(|_| self.active_tab == ActiveTab::Builtin(SheetTab::Betrayal))
            .filter(|_| window.is_window_hovered());
        if self.ranked != ranked {
            self.ranked = ranked;
            cx.emit(CheatSheetEvent::Hover(ranked));
        }
    }

    pub fn with_user_sheets(mut self, sheets: Vec<UserSheetEntry>) -> Self {
        self.user_sheets = sheets;
        self
    }

    pub fn active_tab(&self) -> SheetTab {
        self.last_builtin
    }

    pub fn select_tab(&mut self, tab: SheetTab, cx: &mut Context<Self>) {
        if self.active_tab != ActiveTab::Builtin(tab)
            && SheetTab::for_game(self.game).contains(&tab)
        {
            self.active_tab = ActiveTab::Builtin(tab);
            self.last_builtin = tab;
            self.picture_task = None;
            self.picture = None;
            self.selected_filter = None;
            self.reset_scroll();
            cx.notify();
        }
    }

    fn select_user_sheet(&mut self, index: usize, cx: &mut Context<Self>) {
        let tab = ActiveTab::User(index);
        if self.active_tab == tab {
            return;
        }
        self.active_tab = tab;
        self.picture_task = None;
        self.picture = None;
        self.reset_scroll();

        let path = self.user_sheets[index].path.clone();
        let decode = cx.background_executor().spawn(async move {
            load_picture(&path, "사용자 시트 이미지", Some(user_sheet_limits()))
        });
        self.picture_task = Some(cx.spawn(async move |view, cx| {
            let picture = decode.await;
            let _ = view.update(cx, |view, cx| {
                if view.active_tab == tab {
                    view.picture = Some(picture);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn user_sheet_body(&self, index: usize, window: &Window, theme: &Theme) -> Div {
        let scale = window.scale_factor();
        let border = theme::px(theme::BORDER_WIDTH, scale);
        let padding = theme.px(14., scale);
        let gutter = theme::px(4., scale);
        let content_w =
            f32::from(window.viewport_size().width - (border + padding) * 2. - gutter).max(0.);
        let content = match &self.picture {
            Some(Ok(picture)) if picture.width != 0 && picture.height != 0 => {
                let natural_w = (picture.width as f32 / scale).max(1.);
                let draw_w = content_w.min(natural_w);
                let draw_h = draw_w * (picture.height as f32 / picture.width as f32);
                div().child(
                    img(Arc::clone(&picture.image))
                        .w(px(draw_w))
                        .h(px(draw_h))
                        .debug_selector(|| "cheatsheet-user-image".into()),
                )
            }
            Some(result) => {
                let message = result.as_ref().err().map_or_else(
                    || "사용자 시트 이미지 해석 실패".to_owned(),
                    ToString::to_string,
                );
                div()
                    .text_color(theme::DANGER_TEXT)
                    .debug_selector(|| "cheatsheet-user-error".into())
                    .child(div().debug_selector(|| message.clone()).child(message))
            }
            None => div()
                .text_color(theme::MUTED_TEXT)
                .debug_selector(|| "cheatsheet-user-loading".into())
                .child("이미지 불러오는 중…"),
        };
        let filename = self.user_sheets[index]
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(padding)
            .py(theme.px(10., scale))
            .gap(theme.px(8., scale))
            .child(div().truncate().text_color(theme::DIM_TEXT).child(filename))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id(("cheat-sheet-user-scroll", index))
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .pr(gutter)
                            .child(content),
                    )
                    .child(vertical_scrollbar_in_gutter(
                        &self.scroll,
                        "cheatsheet",
                        scale,
                    )),
            )
    }

    fn reset_scroll(&mut self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
    }
}

impl EventEmitter<CheatSheetEvent> for CheatSheetView {}

pub fn rank_color(rank: RewardRank) -> Rgba {
    match rank {
        RewardRank::First => theme::BONE,
        RewardRank::Second => theme::WARNING_TEXT,
        RewardRank::Third => theme::INFO_TEXT,
    }
}

fn cell_value(
    name: &'static str,
    cell: &SheetColumn,
    rank: Option<RewardRank>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let header = cell.header;
    let color = match (rank, cell.highlight) {
        (Some(rank), _) => rank_color(rank),
        (None, Highlight::Muted) => theme::DANGER_TEXT,
        (None, Highlight::High | Highlight::Normal) => theme::MUTED_TEXT,
    };
    div()
        .debug_selector(move || format!("cheatsheet-cell-{name}-{header}"))
        .flex()
        .items_start()
        .flex_1()
        .min_w_0()
        .gap(theme.px(4., scale))
        .text_color(color)
        .when_some(rank, |value, rank| {
            value.font_weight(FontWeight::BOLD).child(
                theme::symbol(theme::glyph::MARK)
                    .debug_selector(move || {
                        format!("cheatsheet-rank-{name}-{header}-{}", rank.number())
                    })
                    .pt(theme.px(3., scale))
                    .text_size(theme.px(theme::TEXT_XS, scale))
                    .line_height(theme.px(10., scale))
                    .text_color(color),
            )
        })
        .child(
            div()
                .min_w_0()
                .text_size(theme.px(theme::TEXT_MD, scale))
                .child(keep_all(cell.text)),
        )
}

/// Cells of the Betrayal sheet answer hover and right-click so the hook's 1~3 keys rank them.
struct RankTarget<'a> {
    row: usize,
    hovered: Option<RankCell>,
    cx: &'a Context<'a, CheatSheetView>,
}

#[allow(clippy::too_many_arguments)]
fn sheet_row(
    row: &SheetRow,
    matrix: bool,
    focus: Option<&str>,
    ranks: Option<&RewardRanks>,
    target: Option<RankTarget<'_>>,
    name_width: gpui::Pixels,
    theme: &Theme,
    scale: f32,
) -> Div {
    let name = row.name;
    let cell_element = |col: usize, cell: &SheetColumn| -> AnyElement {
        let value = cell_value(name, cell, cell_rank(ranks, row, cell), theme, scale);
        let Some(target) = &target else {
            return value.into_any_element();
        };
        let rank_cell = RankCell {
            row: target.row,
            col,
        };
        value
            .when(target.hovered == Some(rank_cell), |value| {
                value.bg(theme::FILL_STRONG)
            })
            .id(("cheatsheet-rank-cell", target.row * 8 + col))
            .on_hover(target.cx.listener(move |view, hovered: &bool, _, cx| {
                view.hover_cell(rank_cell, *hovered, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                target.cx.listener(move |_, _, _, cx| {
                    cx.emit(CheatSheetEvent::Rank(rank_cell, None));
                }),
            )
            .into_any_element()
    };
    let cells = || {
        row.cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| focus.is_none_or(|header| cell.header == header))
    };
    div()
        .flex()
        .items_start()
        .gap(theme.px(10., scale))
        .min_h(theme.px(34., scale))
        .py(theme.px(8., scale))
        .border_b(theme::px(theme::BORDER_WIDTH, scale))
        .border_color(theme::LINE)
        .child(
            div()
                .w(name_width)
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .debug_selector(move || format!("cheat-sheet-row-{name}"))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::BONE)
                        .child(name),
                )
                .when(!row.subtitle.is_empty(), |col| {
                    col.child(
                        div()
                            .text_size(theme.px(theme::TEXT_XS, scale))
                            .text_color(theme::DIM_TEXT)
                            .child(row.subtitle),
                    )
                }),
        )
        .when(matrix, |r| {
            r.children(cells().map(|(col, cell)| cell_element(col, cell)))
        })
        .when(!matrix, |r| {
            r.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.px(4., scale))
                    .children(cells().map(|(col, cell)| {
                        div()
                            .flex()
                            .items_start()
                            .gap(theme.px(10., scale))
                            .child(
                                div()
                                    .w(theme.px(90., scale))
                                    .flex_shrink_0()
                                    .text_size(theme.px(theme::TEXT_SM, scale))
                                    .text_color(theme::DIM_TEXT)
                                    .child(cell.header),
                            )
                            .child(cell_element(col, cell))
                    })),
            )
        })
}

fn legend_mark(
    label: impl Into<gpui::SharedString>,
    color: Rgba,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme.px(4., scale))
        .child(
            theme::symbol(theme::glyph::MARK)
                .text_size(theme.px(theme::TEXT_XS, scale))
                .text_color(color),
        )
        .child(label.into())
}

impl Render for CheatSheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Leaving the window refreshes it, so this also releases the rank keys then. A filter
        // or tab change can hide the hovered reward without a hover-out event.
        self.drop_hidden_hover(cx);
        self.sync_ranked(window, cx);
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let tab = self.active_tab();
        let tabs = div()
            .flex()
            .when(self.user_sheets.is_empty(), |tabs| tabs.flex_shrink_0())
            .when(!self.user_sheets.is_empty(), |tabs| tabs.flex_1().min_w_0())
            .flex_wrap()
            .items_center()
            .gap(theme.px(2., scale))
            .ml(theme.px(4., scale))
            .children(SheetTab::for_game(self.game).iter().copied().map(|choice| {
                let label = choice.label();
                theme::ledger_tab(
                    label,
                    self.active_tab == ActiveTab::Builtin(choice),
                    theme,
                    scale,
                )
                .id(label)
                .debug_selector(move || format!("cheat-sheet-tab-{label}"))
                .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
                    if is_left_click(event) {
                        view.select_tab(choice, cx);
                    }
                }))
            }))
            .children(self.user_sheets.iter().enumerate().map(|(index, sheet)| {
                theme::ledger_tab(
                    sheet.name.clone(),
                    self.active_tab == ActiveTab::User(index),
                    theme,
                    scale,
                )
                .block()
                .max_w(theme.px(160., scale))
                .truncate()
                .id(("cheat-sheet-user-tab", index))
                .debug_selector(move || format!("cheat-sheet-user-tab-{index}"))
                .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
                    if is_left_click(event) {
                        view.select_user_sheet(index, cx);
                    }
                }))
            }));
        let header = theme::overlay_header("치트시트", None, theme, scale)
            .when(self.user_sheets.is_empty(), |header| {
                header.child(div().flex_1())
            })
            .when(!self.user_sheets.is_empty(), |header| {
                header
                    .h_auto()
                    .min_h(theme.px(38., scale))
                    .py(theme.px(4., scale))
            })
            .child(tabs)
            .child(
                theme::header_close(theme, scale)
                    .id("cheat-sheet-close")
                    .debug_selector(|| "cheat-sheet-close".into())
                    .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                        if is_left_click(event) {
                            cx.emit(CheatSheetEvent::Close);
                        }
                    })),
            );
        let frame = theme::panel_frame(theme, scale)
            .gap_0()
            .size_full()
            .overflow_hidden()
            .child(header);
        if let ActiveTab::User(index) = self.active_tab {
            return frame.child(self.user_sheet_body(index, window, theme));
        }
        let sheet = sheet(tab);
        let focus = tab.focused_header(self.selected_filter);
        let mut matrix_headers = sheet.matrix_headers();
        if let (Some(headers), Some(selected)) = (&mut matrix_headers, focus) {
            headers.retain(|&header| header == selected);
        }
        let matrix = matrix_headers.is_some();
        let name_width = theme.px(
            if tab == SheetTab::Betrayal {
                106.
            } else {
                124.
            },
            scale,
        );
        let filters = std::iter::once((None, "전체", "cheatsheet-filter-all".to_owned())).chain(
            quick_filters(tab)
                .iter()
                .enumerate()
                .map(|(idx, &label)| (Some(label), label, format!("cheatsheet-filter-{idx}"))),
        );
        let betrayal = tab == SheetTab::Betrayal;
        let ranks = self.ranks.as_ref().filter(|_| betrayal);
        let rows = filter_tab_rows(tab, self.high_only, self.selected_filter, ranks);
        let customized = betrayal && self.ranks.is_some();
        let hovered = self.cell_hover;
        let cx_ref: &Context<Self> = cx;
        frame.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .px(theme.px(14., scale))
                .py(theme.px(10., scale))
                .gap(theme.px(8., scale))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .flex_shrink_0()
                        .gap_x(theme.px(4., scale))
                        .text_size(theme.px(theme::TEXT_MD, scale))
                        .text_color(theme::MUTED_TEXT)
                        .children(
                            sheet
                                .summary
                                .split_whitespace()
                                .map(|word| div().flex_shrink_0().whitespace_nowrap().child(word)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.px(5., scale))
                        .child(
                            theme::filter_chip("추천만", self.high_only, theme, scale)
                                .id("cheatsheet-filter-high")
                                .debug_selector(|| "cheatsheet-filter-high".into())
                                .on_click(cx.listener(|view, event: &ClickEvent, _, cx| {
                                    if is_left_click(event) {
                                        view.high_only = !view.high_only;
                                        view.reset_scroll();
                                        cx.notify();
                                    }
                                })),
                        )
                        .children(filters.map(|(filter, label, selector)| {
                            theme::filter_chip(label, self.selected_filter == filter, theme, scale)
                                .id(selector.clone())
                                .debug_selector(move || selector)
                                .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
                                    if is_left_click(event) && view.selected_filter != filter {
                                        view.selected_filter = filter;
                                        view.reset_scroll();
                                        cx.notify();
                                    }
                                }))
                        })),
                )
                .when_some(matrix_headers, |body, headers| {
                    body.child(
                        div()
                            .debug_selector(|| "cheatsheet-matrix-header".into())
                            .flex()
                            .flex_shrink_0()
                            .items_start()
                            .gap(theme.px(10., scale))
                            .pr(theme::px(4., scale))
                            .pb(theme.px(5., scale))
                            .border_b(theme::px(theme::BORDER_WIDTH, scale))
                            .border_color(theme::LINE_STRONG)
                            .text_size(theme.px(theme::TEXT_XS, scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::DIM_TEXT)
                            .child(div().w(name_width).flex_shrink_0().child(
                                if tab == SheetTab::Betrayal {
                                    "구성원"
                                } else {
                                    "항목"
                                },
                            ))
                            .children(headers.into_iter().map(|header| {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .debug_selector(move || format!("cheatsheet-column-{header}"))
                                    .child(header)
                            })),
                    )
                })
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .child(
                            div()
                                .id(("cheat-sheet-scroll", tab as usize))
                                .track_scroll(&self.scroll)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .pr(theme::px(4., scale))
                                .when(rows.is_empty(), |list| {
                                    let hint = if self.high_only {
                                        "추천 항목이 없습니다. ‘추천만’을 꺼 보세요."
                                    } else {
                                        "필터 결과가 없습니다"
                                    };
                                    list.child(theme::empty_state(hint, theme, scale))
                                })
                                .children(rows.into_iter().map(|row| {
                                    let target = betrayal
                                        .then(|| {
                                            sheet.rows.iter().position(|r| std::ptr::eq(r, row))
                                        })
                                        .flatten()
                                        .map(|row| RankTarget {
                                            row,
                                            hovered,
                                            cx: cx_ref,
                                        });
                                    sheet_row(
                                        row, matrix, focus, ranks, target, name_width, theme, scale,
                                    )
                                }))
                                .child(div().h(theme.px(10., scale))),
                        )
                        .child(vertical_scrollbar_in_gutter(
                            &self.scroll,
                            "cheatsheet",
                            scale,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(theme.px(14., scale))
                        .pt(theme.px(6., scale))
                        .border_t(theme::px(theme::BORDER_WIDTH, scale))
                        .border_color(theme::LINE)
                        .text_size(theme.px(theme::TEXT_SM, scale))
                        .text_color(theme::DIM_TEXT)
                        .debug_selector(|| "cheatsheet-legend".into())
                        .when(!betrayal, |legend| {
                            legend.child(legend_mark("우선 배치", theme::BONE, theme, scale))
                        })
                        .when(betrayal, |legend| {
                            legend.children(RewardRank::ALL.map(|rank| {
                                legend_mark(
                                    format!("{}순위", rank.number()),
                                    rank_color(rank),
                                    theme,
                                    scale,
                                )
                            }))
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme.px(4., scale))
                                .text_color(theme::DANGER)
                                .child(
                                    theme::symbol(theme::glyph::AVOID)
                                        .text_size(theme.px(theme::TEXT_XS, scale)),
                                )
                                .child("기피"),
                        )
                        .when(betrayal, |legend| {
                            legend.child(
                                div()
                                    .debug_selector(|| "cheatsheet-rank-hint".into())
                                    .child("칸 위 1~3 순위 | 우클릭 해제"),
                            )
                        })
                        .child(div().flex_1())
                        .when(customized, |legend| {
                            legend.child(
                                theme::button("기본 추천으로", ButtonKind::Normal, theme, scale)
                                    .px(theme.px(8., scale))
                                    .id("cheatsheet-rank-reset")
                                    .debug_selector(|| "cheatsheet-rank-reset".into())
                                    .on_click(cx_ref.listener(|_, event: &ClickEvent, _, cx| {
                                        if is_left_click(event) {
                                            cx.emit(CheatSheetEvent::ResetRanks);
                                        }
                                    })),
                            )
                        })
                        .child(
                            div()
                                .debug_selector(move || {
                                    format!("cheatsheet-data-{}", sheet.data_version)
                                })
                                .child(format!("데이터 {}", sheet.data_version)),
                        ),
                ),
        )
    }
}

pub(crate) struct CheatSheetWindow {
    window: OverlayWindow<CheatSheetView>,
    hook: Option<Rc<HookHandle>>,
    rank_hover: Option<RankCell>,
    _subscription: Subscription,
    pub(crate) generation: u64,
    placed: Option<PhysicalRect>,
}

fn cheat_sheet_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    let width = (760 * u32::from(font_size)).div_ceil(14).min(client.width);
    let height = (540 * u32::from(font_size)).div_ceil(14).min(client.height);
    PhysicalRect {
        x: client.x.saturating_add_unsigned((client.width - width) / 2),
        y: client
            .y
            .saturating_add_unsigned((client.height - height) / 2),
        width,
        height,
    }
}

impl CheatSheetWindow {
    pub fn open(
        cx: &mut AsyncApp,
        view: CheatSheetView,
        client: PhysicalRect,
        scale: f32,
        generation: u64,
        hook: Option<Rc<HookHandle>>,
        mut on_event: impl FnMut(WindowId, CheatSheetEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let mut subscription = None;
        let opened = cx.update(|cx| {
            let font_size = cx.global::<Theme>().font_size;
            let rect = cheat_sheet_rect(client, font_size);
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
            hook,
            rank_hover: None,
            _subscription: subscription.expect("치트시트 창 이벤트 구독"),
            generation,
            placed: None,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    /// True only while `cell` is both shown and still under the pointer, so a digit armed for
    /// one reward never lands on another or on a reward the pointer has already left.
    pub(crate) fn still_targets(&self, cx: &mut AsyncApp, cell: RankCell) -> bool {
        self.window
            .handle()
            .read_with(&*cx, |view, _| view.rank_target() == Some(cell))
            .unwrap_or(false)
    }

    /// Only a hovered reward takes the 1~3 keys from the game.
    pub(crate) fn hover_rank(&mut self, cell: Option<RankCell>) {
        let was = std::mem::replace(&mut self.rank_hover, cell);
        if let Some(hook) = &self.hook {
            if let Some(cell) = cell {
                hook.set_acquire_digits(RewardRank::ALL.len() as u8, cell.digit_id());
            } else if was.is_some() {
                hook.set_acquire_digits(0, 0);
            }
        }
    }

    pub(crate) fn set_ranks(&self, cx: &mut AsyncApp, ranks: Option<RewardRanks>) {
        let _ = self.window.handle().update(cx, |view, _, cx| {
            view.set_betrayal_ranks(ranks, cx);
        });
    }

    pub fn active_tab(&self, cx: &mut AsyncApp) -> Option<SheetTab> {
        self.window
            .handle()
            .update(cx, |view, _, _| view.active_tab())
            .ok()
    }

    pub fn place(
        &mut self,
        _cx: &mut AsyncApp,
        client: PhysicalRect,
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let rect = cheat_sheet_rect(client, font_size);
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

    pub fn close(mut self, cx: &mut AsyncApp) {
        self.hover_rank(None);
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        self.window.close(cx);
    }
}
