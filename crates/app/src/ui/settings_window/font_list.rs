use gpui::{Context, Div, Focusable as _, ScrollStrategy, SharedString, Window, div, prelude::*};

use super::{SettingsWindow, layers::Layer};
use crate::copy::status;
use crate::session::NoticeLevel;
use crate::ui::{
    theme::{self, Theme},
    widgets::{self, Pressable as _},
};

const SAMPLE: &str = "가 Aa";

impl SettingsWindow {
    fn open_font_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.font_list_open = true;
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
        self.filtered_fonts.clear();
        if text.is_empty() {
            self.filtered_fonts.extend(0..self.fonts.len());
        } else {
            let query = text.to_lowercase();
            let keys = self
                .font_search_keys
                .get_or_insert_with(|| self.fonts.iter().map(|font| font.to_lowercase()).collect());
            self.filtered_fonts
                .extend(keys.iter().enumerate().filter_map(|(index, name)| {
                    exile_core::typed_text::contains_composed(name, &query).then_some(index)
                }));
        }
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

    pub(super) fn apply_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.input.read(cx).text().trim().to_owned();
        if !name.is_empty() {
            self.apply_font(&name, window, cx);
        }
    }

    fn apply_font(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let family = match self
            .fonts
            .iter()
            .find(|font| font.eq_ignore_ascii_case(name))
        {
            Some(listed) => listed.to_string(),
            None if exile_platform::fonts::family_installed(name) => name.to_owned(),
            None => {
                self.font_error = true;
                cx.notify();
                return;
            }
        };
        self.font_error = false;
        self.update_live(cx, |live| live.ui.font_family = family);
        self.close_layer(Layer::FontList, window, cx);
    }

    pub(super) fn font_dropdown(&self, window: &Window, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let button = widgets::tab_stop(
            widgets::select_box(
                self.live(cx).ui.font_family.clone(),
                Some(self.font_list_open),
                theme,
                scale,
            )
            .debug_selector(|| "settings-font-select".into())
            .pressable(
                "settings-font-select",
                true,
                cx.listener(|this, _, window, cx| this.open_font_list(window, cx)),
            ),
            true,
            cx,
        );
        let panel = self
            .font_list_open
            .then(|| self.font_panel(window, scale, cx));
        widgets::select_dropdown(button, panel, theme, scale)
    }

    fn font_panel(&self, window: &Window, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let row_height = theme.px(30., scale);
        let list = if self.filtered_fonts.is_empty() {
            widgets::empty_state(widgets::empty_label!(status::NO_RESULTS), theme, scale)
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
        let input = self.input.read(cx);
        let search = widgets::settings_field(theme, scale)
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .h(row_height)
            .pl(theme.px(10., scale))
            .pr(theme.px(6., scale))
            .border_color(theme.colors.line_strong)
            .when(input.focus_handle(cx).is_focused(window), |field| {
                field.border_color(theme.colors.focus_border)
            })
            .child(
                widgets::icon(widgets::Icon::Search, theme.px(16., scale))
                    .text_color(theme.colors.muted_text)
                    .pressable(
                        "font-search",
                        true,
                        cx.listener(|this, _, window, cx| {
                            window.focus(&this.input.read(cx).focus_handle(cx), cx);
                        }),
                    ),
            )
            .child(
                widgets::input_with_placeholder(
                    self.input.clone(),
                    input.text().is_empty().then_some("글꼴 검색"),
                    theme,
                    scale,
                )
                .debug_selector(|| "settings-font-editor".into()),
            );
        let search = widgets::invalid_frame(search, self.font_error, theme, scale)
            .debug_selector(|| "settings-font-input".into());
        let error = self.font_error.then(|| {
            widgets::settings_field_message(
                "settings-font-error",
                NoticeLevel::Error,
                "미설치 글꼴",
                theme,
                scale,
            )
            .justify_start()
            .debug_selector(|| "settings-font-error".into())
        });
        widgets::select_panel(window, theme, scale)
            .debug_selector(|| "settings-font-popup".into())
            .h(theme.px(254., scale))
            .gap(theme.px(4., scale))
            .child(search)
            .child(div().flex().flex_col().flex_1().min_h_0().child(list))
            .when_some(error, |panel, error| {
                panel.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .h(theme.px(16., scale))
                        .child(error),
                )
            })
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
        let sample = name.clone();
        let highlight = theme.colors.settings_control_hover;
        widgets::settings_choice(false, theme, scale)
            .w_full()
            .h(height)
            .rounded(theme.radius(theme::Radius::Key, scale))
            .cursor_pointer()
            .when(selected, |row| row.bg(highlight))
            .hover(move |row| row.bg(highlight))
            .gap(theme.px(8., scale))
            .debug_selector(move || selector)
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(name.clone())
                    .debug_selector(move || format!("settings-font-sample:{sample}"))
                    .text_color(theme.colors.muted_text)
                    .child(SAMPLE),
            )
            .child(
                widgets::icon(widgets::Icon::Check, theme.px(16., scale))
                    .text_color(theme.colors.muted_text)
                    .when(!selected, |check| check.invisible()),
            )
            .pressable(
                name.clone(),
                true,
                cx.listener(move |this, _, window, cx| this.apply_font(&picked, window, cx)),
            )
    }
}
