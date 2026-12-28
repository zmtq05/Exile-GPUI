use exile_core::input::Mode;
use gpui::{App, ClickEvent, Div, Window, div, prelude::*};

use super::{
    super::theme::{self, Theme},
    ChipState, HintInput, Surface, filter_chip,
    icons::{Icon, icon},
    input_hint,
    interaction::Pressable,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchInput {
    Unavailable,
    Ready,
    Typing(u64),
}

impl SearchInput {
    pub fn id(self) -> Option<u64> {
        match self {
            Self::Typing(id) => Some(id),
            Self::Unavailable | Self::Ready => None,
        }
    }

    pub fn sync(&mut self, mode: Option<Mode>, quick_note: bool) -> bool {
        let enabled = mode == Some(Mode::Default) && !quick_note;
        *self = match (*self, enabled) {
            (Self::Unavailable, true) => Self::Ready,
            (Self::Ready | Self::Typing(_), false) => Self::Unavailable,
            (Self::Unavailable, false) | (Self::Ready | Self::Typing(_), true) => return false,
        };
        true
    }
}

/// 훅이 받은 글쇠로 채우는 검색칸. 오버레이는 포커스를 받지 않아 `TextInput`을 쓸 수 없다.
/// `text`는 친 글이 없으면 `None`이다.
pub(crate) fn typed_search(
    id: &'static str,
    text: Option<String>,
    input: SearchInput,
    on_start: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    theme: &Theme,
    scale: f32,
) -> Div {
    let typing = input.id().is_some();
    let caret = || {
        div()
            .flex_shrink_0()
            .w(theme::px(1., scale))
            .h(theme.px(14., scale))
            .bg(theme.colors.text)
            .debug_selector(move || format!("{id}-caret"))
    };
    let has_text = text.is_some();
    let field = div()
        .flex()
        .items_center()
        .w(theme.px(220., scale))
        .h(theme.px(22., scale))
        .px(theme.px(7., scale))
        .gap(theme.px(4., scale))
        .rounded(theme.radius(theme::Radius::Control, scale))
        .border(theme::border_width(scale))
        .border_color(if typing {
            theme.colors.focus_border
        } else {
            theme.colors.line
        })
        .text_size(theme.px(theme::TEXT_SUB, scale))
        .line_height(theme.px(14., scale))
        .child(icon(Icon::Search, theme.px(14., scale)).text_color(theme.colors.muted_text))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .items_center()
                .map(|field| match text {
                    None => field.when(typing, |field| field.child(caret())).child(
                        div()
                            .truncate()
                            .text_color(theme.colors.muted_text)
                            .child("검색어 또는 초성 입력"),
                    ),
                    Some(text) => field
                        .child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .text_color(theme.colors.text)
                                .debug_selector({
                                    let text = text.clone();
                                    move || format!("{id}-text:{text}")
                                })
                                .child(text),
                        )
                        .when(typing, |field| {
                            // 짧은 글은 왼쪽에 두고, 넘칠 때만 입력 끝을 따라간다.
                            field.justify_end().child(caret()).child(div().flex_1())
                        }),
                }),
        )
        .debug_selector(move || id.into())
        .pressable_fill(id, input != SearchInput::Unavailable, theme, on_start);
    div()
        .flex()
        .items_center()
        .gap(theme.px(5., scale))
        .child(field)
        .when(input == SearchInput::Unavailable, |search| {
            search.child(
                div()
                    .text_color(theme.colors.muted_text)
                    .debug_selector(move || format!("{id}-unavailable"))
                    .child(crate::copy::status::SEARCH_UNAVAILABLE),
            )
        })
        .when(has_text, |search| {
            search.child(
                filter_chip(
                    crate::copy::action::CLEAR,
                    ChipState::on(false),
                    true,
                    Surface::Overlay,
                    theme,
                    scale,
                )
                .debug_selector(move || format!("{id}-clear"))
                .pressable((id, 0usize), true, on_clear),
            )
        })
        .when(typing, |search| {
            search.child(
                input_hint(
                    None,
                    &[(
                        &[HintInput::Key("Enter"), HintInput::Key("ESC")],
                        "입력 끝내기",
                    )],
                    theme,
                    scale,
                )
                .flex_shrink_0()
                .debug_selector(move || format!("{id}-hint")),
            )
        })
}

#[test]
fn typed_search_keeps_the_caret_visible_for_short_and_long_queries() {
    use gpui::{Context, TestAppContext, px};

    struct Search(usize);
    impl Render for Search {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            typed_search(
                "search",
                Some("ㄱ".repeat(self.0)),
                SearchInput::Typing(1),
                |_, _, _| {},
                |_, _, _| {},
                cx.global::<Theme>(),
                1.,
            )
        }
    }

    let mut app = TestAppContext::single();
    theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
    let (view, ref mut cx) = app.add_window_view(|_, _| Search(1));
    cx.run_until_parked_with_frame();
    let field = cx.debug_bounds("search").unwrap();
    let caret = cx.debug_bounds("search-caret").unwrap();
    assert!(caret.left() > field.left() && caret.right() < field.center().x);

    // 테스트 글꼴은 한글도 0.6em이라 실제 한글 24자 폭을 40자로 재현한다.
    view.update(cx, |view, cx| {
        view.0 = 40;
        cx.notify();
    });
    cx.run_until_parked_with_frame();
    let caret = cx.debug_bounds("search-caret").unwrap();
    assert_eq!(cx.debug_bounds("search").unwrap(), field);
    assert!(caret.left() > field.center().x && caret.right() <= field.right() - px(7.));
}
