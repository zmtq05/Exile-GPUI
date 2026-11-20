//! 검색 목록 행과 비활성 항목을 표시하고 선택과 커서 이탈만 전달한다.
use super::theme;
use crate::omni::MenuRequest;
use exile_core::search_strings::SearchStrings;
use gpui::{Context, EventEmitter, Window, div, prelude::*};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuRow {
    Header(String),
    GuideSelect,
    Calibrate,
    Item {
        list_id: String,
        entry_index: usize,
        name: String,
        enabled: bool,
    },
}
#[derive(Clone)]
pub enum SearchMenuEvent {
    Pick { list_id: String, entry_index: usize },
    Leave,
    GuideSelect,
    Calibrate,
}
#[derive(Default)]
pub struct SearchMenu {
    pub rows: Vec<MenuRow>,
    entered: bool,
}
impl EventEmitter<SearchMenuEvent> for SearchMenu {}
impl SearchMenu {
    pub fn set_rows(&mut self, rows: Vec<MenuRow>, cx: &mut Context<Self>) {
        self.rows = rows;
        self.entered = false;
        cx.notify();
    }
}
pub fn rows_for(request: &MenuRequest, search: &SearchStrings) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    for list in &search.lists {
        if match request {
            MenuRequest::Universal => list.id != exile_core::search_strings::UNIVERSAL_ID,
            MenuRequest::Detected(id) => list.id != *id,
            MenuRequest::All => false,
        } {
            continue;
        }
        if *request == MenuRequest::All {
            rows.push(MenuRow::Header(list.name.clone()));
        }
        rows.extend(
            list.entries
                .iter()
                .enumerate()
                .map(|(entry_index, entry)| MenuRow::Item {
                    list_id: list.id.clone(),
                    entry_index,
                    name: entry.name.clone(),
                    enabled: entry.enabled(),
                }),
        );
    }
    if *request == MenuRequest::All {
        rows.push(MenuRow::GuideSelect);
        rows.push(MenuRow::Calibrate);
    }
    rows
}
impl Render for SearchMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        theme::panel(cx.global::<theme::Theme>(), scale)
            .size_full()
            .id("search-menu")
            .on_hover(cx.listener(|view, hovered, _, cx| {
                if *hovered {
                    view.entered = true;
                } else if view.entered {
                    view.entered = false;
                    cx.emit(SearchMenuEvent::Leave);
                }
            }))
            .child(
                div()
                    .id("search-menu-rows")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(self.rows.iter().enumerate().map(|(index, row)| {
                        let base = div()
                            .id(("search-row", index))
                            .flex_shrink_0()
                            .py(theme::px(theme::GAP, scale));
                        match row {
                            MenuRow::Header(name) => {
                                base.text_color(theme::ACCENT).child(name.clone())
                            }
                            MenuRow::GuideSelect => base.child("가이드 선택").on_click(
                                cx.listener(|_, _, _, cx| cx.emit(SearchMenuEvent::GuideSelect)),
                            ),
                            MenuRow::Calibrate => {
                                base.text_color(theme::ACCENT).child("화면 보정").on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(SearchMenuEvent::Calibrate)),
                                )
                            }
                            MenuRow::Item {
                                list_id,
                                entry_index,
                                name,
                                enabled,
                            } => {
                                let base = base
                                    .text_color(if *enabled {
                                        theme::TEXT
                                    } else {
                                        theme::MUTED_TEXT
                                    })
                                    .child(name.clone());
                                if *enabled {
                                    let event = SearchMenuEvent::Pick {
                                        list_id: list_id.clone(),
                                        entry_index: *entry_index,
                                    };
                                    base.on_click(
                                        cx.listener(move |_, _, _, cx| cx.emit(event.clone())),
                                    )
                                } else {
                                    base
                                }
                            }
                        }
                    })),
            )
    }
}
