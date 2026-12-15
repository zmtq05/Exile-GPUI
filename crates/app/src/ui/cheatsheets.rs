use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use exile_core::{
    cheatsheets::{
        Highlight, SheetColumn, SheetRow, SheetTab, filter_tab_rows, quick_filters, sheet,
    },
    game::Game,
    geometry::PhysicalRect,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, ClickEvent, Context, Div, EventEmitter, FontWeight, Render, ScrollHandle,
    Subscription, Task, Window, WindowId, div, img, point, prelude::*, px,
};

use super::{
    guide_hint::{DecodedPicture, load_picture},
    keep_all::keep_all,
    map_info::is_left_click,
    scrollbar::vertical_scrollbar_in_gutter,
    theme::{self, Theme},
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheatSheetEvent {
    Close,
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

fn cell_value(name: &'static str, cell: &SheetColumn, theme: &Theme, scale: f32) -> Div {
    let header = cell.header;
    let color = match cell.highlight {
        Highlight::High => theme::BONE,
        Highlight::Muted => theme::DANGER_TEXT,
        Highlight::Normal => theme::MUTED_TEXT,
    };
    div()
        .debug_selector(move || format!("cheatsheet-cell-{name}-{header}"))
        .flex()
        .items_start()
        .flex_1()
        .min_w_0()
        .gap(theme.px(4., scale))
        .text_color(color)
        .when(cell.highlight == Highlight::High, |value| {
            value.font_weight(FontWeight::BOLD).child(
                theme::symbol(theme::glyph::MARK)
                    .pt(theme.px(3., scale))
                    .text_size(theme.px(theme::TEXT_XS, scale))
                    .line_height(theme.px(10., scale))
                    .text_color(theme::BONE),
            )
        })
        .child(
            div()
                .min_w_0()
                .text_size(theme.px(theme::TEXT_MD, scale))
                .child(keep_all(cell.text)),
        )
}

fn sheet_row(
    row: &SheetRow,
    matrix: bool,
    focus: Option<&str>,
    name_width: gpui::Pixels,
    theme: &Theme,
    scale: f32,
) -> Div {
    let name = row.name;
    let cells = || {
        row.cells
            .iter()
            .filter(|cell| focus.is_none_or(|header| cell.header == header))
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
            r.children(cells().map(|cell| cell_value(name, cell, theme, scale)))
        })
        .when(!matrix, |r| {
            r.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.px(4., scale))
                    .children(cells().map(|cell| {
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
                            .child(cell_value(name, cell, theme, scale))
                    })),
            )
        })
}

impl Render for CheatSheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let rows = filter_tab_rows(tab, self.high_only, self.selected_filter);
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
                                    sheet_row(row, matrix, focus, name_width, theme, scale)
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
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme.px(4., scale))
                                .child(
                                    theme::symbol(theme::glyph::MARK)
                                        .text_size(theme.px(theme::TEXT_XS, scale))
                                        .text_color(theme::BONE),
                                )
                                .child("우선 배치"),
                        )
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
            _subscription: subscription.expect("치트시트 창 이벤트 구독"),
            generation,
            placed: None,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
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

    pub fn close(self, cx: &mut AsyncApp) {
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        self.window.close(cx);
    }
}
