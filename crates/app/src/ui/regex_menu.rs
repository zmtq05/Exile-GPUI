//! The generated vendor search is an ephemeral menu, not a user search list.

use exile_core::{
    acquire::BuildPlan,
    datapack::DataPack,
    ids::GemId,
    regex::{RegexError, vendor_regex},
};
use gpui::{Context, EventEmitter, SharedString, Window, div, prelude::*};

use super::theme;

pub struct RegexMenuState {
    pub act: u8,
    pub gems: Vec<GemId>,
    pub patterns: Vec<String>,
    pub generation: u64,
}

impl RegexMenuState {
    pub fn for_plan(
        act: u8,
        build: &BuildPlan,
        pack: &DataPack,
        generation: u64,
    ) -> Result<Self, RegexError> {
        let gems = build.vendor_targets(act);
        let patterns = vendor_regex(&gems, pack)?;
        Ok(Self {
            act,
            gems,
            patterns,
            generation,
        })
    }

    pub fn paste_event(&self) -> Option<RegexMenuEvent> {
        (!self.patterns.is_empty()).then_some(RegexMenuEvent::Paste {
            generation: self.generation,
        })
    }
}

#[derive(Clone, Copy)]
pub enum RegexMenuEvent {
    Paste { generation: u64 },
    Close,
}

struct Content {
    heading: SharedString,
    counts: SharedString,
    gems: Vec<SharedString>,
    paste: Option<RegexMenuEvent>,
    source: SharedString,
}

#[derive(Default)]
pub(crate) struct RegexMenu(Option<Content>);

impl EventEmitter<RegexMenuEvent> for RegexMenu {}

impl RegexMenu {
    pub(crate) fn set_menu(
        &mut self,
        menu: &RegexMenuState,
        pack: &DataPack,
        cx: &mut Context<Self>,
    ) {
        self.0 = Some(Content {
            heading: format!("{}막 상인 정규식", menu.act).into(),
            counts: format!(
                "젬 {}개 · 검색 문자열 {}개",
                menu.gems.len(),
                menu.patterns.len()
            )
            .into(),
            gems: menu
                .gems
                .iter()
                .map(|id| {
                    SharedString::new(
                        pack.names
                            .gems
                            .get(id)
                            .map_or(id.as_str(), |name| name.ko.as_str()),
                    )
                })
                .collect(),
            paste: menu.paste_event(),
            source: pack.vendor.as_ref().map_or_else(
                || "출처: Path of Exile Wiki (판매 데이터 없음)".into(),
                |vendor| {
                    format!("출처: Path of Exile Wiki · {} · {}", vendor.source, vendor.license)
                        .into()
                },
            ),
        });
        cx.notify();
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        if self.0.take().is_some() {
            cx.notify();
        }
    }
}

impl Render for RegexMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let root = super::panel(scale);
        let Some(content) = &self.0 else {
            return root;
        };
        let button = |id: &'static str, text: &'static str, enabled| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h(theme::px(theme::BUTTON_HEIGHT, scale))
                .px(theme::px(theme::GAP, scale))
                .border(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::BORDER)
                .text_color(if enabled {
                    theme::TEXT
                } else {
                    theme::MUTED_TEXT
                })
                .child(text)
        };
        let mut paste = button("regex-paste", "붙여넣기", content.paste.is_some());
        if let Some(event) = content.paste {
            paste = paste.on_click(cx.listener(move |_, _, _, cx| cx.emit(event)));
        }
        root
            .child(
                div()
                    .text_color(theme::ACCENT)
                    .child(content.heading.clone()),
            )
            .child(content.counts.clone())
            .child(
                div()
                    .id("regex-gems")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(
                        content
                            .gems
                            .iter()
                            .cloned()
                            .map(|name| div().flex_shrink_0().child(name)),
                    )
                    .when(content.paste.is_none(), |list| {
                        list.child("이 막에서 구매할 젬이 없습니다. PoB와 스킬 세트 선택을 확인하세요.")
                    }),
            )
            .child(
                div()
                    .text_color(theme::MUTED_TEXT)
                    .child(content.source.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap(theme::px(theme::GAP, scale))
                    .child(paste)
                    .child(
                        button("regex-close", "닫기", true)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(RegexMenuEvent::Close))),
                    ),
            )
    }
}
