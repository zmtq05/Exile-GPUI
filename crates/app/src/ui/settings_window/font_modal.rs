use gpui::{Context, Div, Focusable as _, ScrollStrategy, SharedString, Window, div, prelude::*};

use super::{SettingsWindow, layers::Layer};
use crate::session::NoticeLevel;
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, Pressable as _},
};

const SAMPLE: &str = "가나다 Abc";

fn font_family_installed(name: &str) -> bool {
    exile_platform::fonts::family_installed(name)
}

impl SettingsWindow {
    pub(super) fn open_font_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.font_modal = true;
        self.font_error = false;
        let input = self.input.clone();
        if !input.read(cx).text().is_empty() {
            input.update(cx, |input, cx| input.set_text("", cx));
        }
        self.update_font_filter("");
        self.read_current_font_names(cx);
        self.scroll_to_current_font();
        window.focus(&input.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    /// 글꼴 목록을 거른다. 찾는 글이 그대로면 `false`.
    pub(super) fn update_font_filter(&mut self, text: &str) -> bool {
        if text == self.font_query {
            return false;
        }
        self.font_error = false;
        text.clone_into(&mut self.font_query);
        let query = self.font_query.to_lowercase();
        self.filtered_fonts.clear();
        self.filtered_fonts
            .extend(
                self.font_search_keys
                    .iter()
                    .enumerate()
                    .filter_map(|(index, name)| {
                        exile_core::typed_text::contains_composed(name, &query).then_some(index)
                    }),
            );
        if !self.filtered_fonts.is_empty() {
            self.font_list.scroll_to_item(0, ScrollStrategy::Top);
        }
        true
    }

    fn read_current_font_names(&mut self, cx: &Context<Self>) {
        let family = self.live(cx).ui.font_family.clone();
        self.current_font_names = exile_platform::fonts::family_names(&family);
        self.current_font_names.push(family);
    }

    fn is_current_font(&self, name: &str) -> bool {
        self.current_font_names
            .iter()
            .any(|current| current.eq_ignore_ascii_case(name))
    }

    fn scroll_to_current_font(&mut self) {
        if let Some(index) = self
            .filtered_fonts
            .iter()
            .position(|&index| self.is_current_font(&self.fonts[index]))
        {
            self.font_list
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn apply_typed(&mut self, cx: &mut Context<Self>) {
        let name = self.input.read(cx).text().trim().to_owned();
        if !name.is_empty() {
            self.apply_font(&name, cx);
        }
    }

    fn apply_font(&mut self, name: &str, cx: &mut Context<Self>) {
        let family = match self
            .fonts
            .iter()
            .find(|font| font.eq_ignore_ascii_case(name))
        {
            Some(listed) => listed.to_string(),
            None if font_family_installed(name) => name.to_owned(),
            None => {
                self.font_error = true;
                cx.notify();
                return;
            }
        };
        self.font_error = false;
        self.update_live(cx, |live| live.ui.font_family = family);
        self.read_current_font_names(cx);
        cx.notify();
    }

    pub(super) fn font_modal(
        &self,
        window: &Window,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if !self.font_modal {
            return None;
        }
        let theme = cx.global::<Theme>();
        let viewport = window.viewport_size();
        let row_height = theme.px(34., scale);
        let list = if self.filtered_fonts.is_empty() {
            widgets::empty_state("일치 없음", theme, scale)
                .debug_selector(|| "settings-font-empty".into())
                .into_any_element()
        } else {
            widgets::uniform_scroll_area(
                "settings-fonts",
                self.filtered_fonts.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    let scale = window.scale_factor();
                    let theme = cx.global::<Theme>();
                    this.filtered_fonts[range]
                        .iter()
                        .map(|&index| {
                            this.font_row(&this.fonts[index], row_height, theme, scale, cx)
                        })
                        .collect()
                }),
                &self.font_list,
                scale,
            )
            .debug_selector(|| "settings-font-list".into())
            .flex_1()
            .into_any_element()
        };
        let empty = self.input.read(cx).text().is_empty();
        let search = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .child(
                widgets::invalid_frame(
                    widgets::input_with_placeholder(
                        self.input.clone(),
                        empty.then_some("글꼴 검색"),
                        theme,
                        scale,
                    ),
                    self.font_error,
                    theme,
                    scale,
                )
                .debug_selector(|| "settings-font-input".into()),
            )
            .when(self.font_error, |row| {
                row.child(
                    widgets::settings_field_message(
                        "settings-font-error",
                        NoticeLevel::Error,
                        "미설치 글꼴",
                        theme,
                        scale,
                    )
                    .flex_initial()
                    .max_w(theme.px(120., scale))
                    .debug_selector(|| "settings-font-error".into()),
                )
            });
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(theme.px(theme::TEXT_HEAD, scale))
                    .line_height(theme.px(26., scale))
                    .text_color(theme.colors.text)
                    .child("글꼴"),
            )
            .child(widgets::close_button(
                widgets::CloseAction::new(
                    "settings-font-close",
                    Self::dismiss_layer(Layer::FontModal, cx),
                ),
                theme,
                scale,
            ));
        let card = widgets::modal_card(theme, scale)
            .debug_selector(|| "settings-font-modal".into())
            .w(theme
                .px(400., scale)
                .min(viewport.width - theme.px(32., scale)))
            .h(theme
                .px(440., scale)
                .min(viewport.height - theme.px(48., scale)))
            .p(theme.px(16., scale))
            .gap(theme.px(8., scale))
            .child(header)
            .child(search)
            .child(div().flex().flex_col().flex_1().min_h_0().child(list));
        Some(widgets::modal_frame(
            card,
            "settings-font-backdrop",
            theme,
            scale,
            Self::dismiss_layer(Layer::FontModal, cx),
        ))
    }

    /// 이름은 앱 글꼴로, 견본은 그 줄의 글꼴로 쓴다. Symbol 같은 글꼴은 제 이름을 못 그린다.
    fn font_row(
        &self,
        name: &SharedString,
        height: gpui::Pixels,
        theme: &Theme,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let selected = self.is_current_font(name);
        let picked = name.clone();
        let selector = format!("settings-font-row:{name}");
        widgets::settings_control_hover(
            widgets::settings_choice(selected, theme, scale),
            selected,
            theme,
        )
        .w_full()
        .h(height)
        .gap(theme.px(10., scale))
        .debug_selector(move || selector)
        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
        .child(
            div()
                .flex_shrink_0()
                .font_family(name.clone())
                .text_color(theme.colors.muted_text)
                .child(SAMPLE),
        )
        .pressable(
            name.clone(),
            true,
            cx.listener(move |this, _, _, cx| this.apply_font(&picked, cx)),
        )
    }
}
