use gpui::{Div, FontWeight, Rgba, SharedString, div, prelude::*};

use super::super::theme::*;

use super::icons::{Icon, icon};

// 탭은 밑줄로, 필터 칩은 테두리와 옅은 면으로 선택을 표시한다.
// 설정에서 하나만 고르는 묶음은 한 테두리 안에서 선택한 칸의 글자와 면을 반전한다.

pub(crate) fn selected_label(el: Div, theme: &Theme) -> Div {
    el.text_color(theme.colors.text)
        .font_weight(FontWeight::SEMIBOLD)
}

// 같은 격자 칸에서 숨은 문구도 너비와 높이 계산에 참여한다.
fn label_stack() -> Div {
    div()
        .grid()
        .grid_cols_max_content(1)
        .grid_rows_max_content(1)
        .flex_shrink_0()
        .whitespace_nowrap()
}

fn label_layer(visible: bool, content: impl IntoElement) -> Div {
    div()
        .row_start(1)
        .col_start(1)
        .flex()
        .items_center()
        .justify_center()
        .when(!visible, |el| el.invisible())
        .child(content)
}

pub(crate) fn stable_label(
    show_first: bool,
    first: impl IntoElement,
    second: impl IntoElement,
) -> Div {
    label_stack()
        .child(label_layer(show_first, first))
        .child(label_layer(!show_first, second))
}

fn count_columns(
    value: usize,
    limit: usize,
    align_left: bool,
) -> impl Iterator<Item = [(&'static str, bool); 10]> {
    let width = limit.to_string().len();
    let digits = if align_left {
        format!("{value:<width$}")
    } else {
        format!("{value:width$}")
    };
    digits.into_bytes().into_iter().map(|active| {
        ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]
            .map(|digit| (digit, digit.as_bytes()[0] == active))
    })
}

/// 비례폭 글꼴과 숫자 조합에 관계없이 각 자리에 가장 넓은 숫자만큼 확보한다.
pub(crate) fn stable_count(value: usize, limit: usize) -> Div {
    count_field(value, limit, false)
}

/// 정수부와 소수 한 자리가 들어갈 폭을 잡는다. 숫자는 고정할 문구 쪽으로 정렬한다.
pub(crate) fn decimal_slot(whole_digits: usize, content: Div) -> Div {
    label_stack()
        .children(('0'..='9').map(|digit| {
            let whole = digit.to_string().repeat(whole_digits);
            label_layer(false, format!("{whole}.{digit}"))
        }))
        .child(content.row_start(1).col_start(1).flex().items_center())
}

/// 분자와 분모를 빗금에 붙이고, 빈 자리는 양쪽 끝에 둔다.
pub(crate) fn stable_fraction(value: usize, total: usize, limit: usize) -> Div {
    stable_count(value, limit)
        .child("/")
        .child(count_field(total, limit, true))
}

fn count_field(value: usize, limit: usize, align_left: bool) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .children(count_columns(value, limit, align_left).map(|choices| {
            label_stack().children(choices.map(|(digit, visible)| label_layer(visible, digit)))
        }))
}

/// 부품이 놓인 바탕. 설정 창은 불투명하고, 오버레이의 면은 오버레이 불투명도를 따른다(R2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Surface {
    Settings,
    Overlay,
}

/// 눌러서 조작하는 부품의 면.
#[derive(Clone, Copy)]
pub(crate) struct Fills<'a> {
    theme: &'a Theme,
    /// 흰 게임 화면까지 합성한 부모 면. 설정 창은 불투명하므로 보정하지 않는다.
    parent: Option<Rgba>,
    pub(crate) rest: Rgba,
    button: Rgba,
    pub(crate) hover: Rgba,
    pub(crate) selected: Rgba,
    pub(crate) selected_hover: Rgba,
    pub(crate) danger: Rgba,
    pub(crate) danger_hover: Rgba,
}

impl Surface {
    pub(crate) fn fills(self, theme: &Theme) -> Fills<'_> {
        let colors = &theme.colors;
        let selected = colors.settings_selected.a;
        match self {
            Self::Settings => Fills {
                theme,
                parent: None,
                rest: colors.settings_inset,
                button: colors.settings_box,
                hover: colors.settings_control,
                selected: colors.settings_selected,
                selected_hover: colors.settings_selected_hover,
                danger: colors.danger.alpha(0.14),
                danger_hover: colors.danger.alpha(0.20),
            },
            Self::Overlay => Fills {
                theme,
                parent: Some(theme.over_white()),
                rest: theme.tint(colors.text, 0.09),
                button: clear(colors),
                hover: theme.tint(colors.accent, 0.08),
                selected: theme.tint(colors.accent, selected),
                selected_hover: theme.tint(colors.accent, selected + 0.06),
                danger: theme.tint(colors.danger, 0.18),
                danger_hover: theme.tint(colors.danger, 0.26),
            },
        }
    }

    fn selected_border(self, theme: &Theme) -> Rgba {
        match self {
            Self::Settings => theme.colors.focus_border,
            Self::Overlay => theme.colors.accent,
        }
    }
}

/// The colors a control shows in one state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Paint {
    pub(crate) bg: Rgba,
    pub(crate) text: Rgba,
}

/// A control's colors at rest and under the pointer. Without `hover` the
/// colors stay and the cursor stays an arrow under the pointer. `Look` only
/// paints; whether clicks and right clicks do anything is up to the caller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub(crate) rest: Paint,
    pub(crate) hover: Option<Paint>,
}

impl Look {
    fn new(bg: Rgba, text: Rgba, hover_bg: Rgba, hover_text: Rgba) -> Self {
        Self {
            rest: Paint { bg, text },
            hover: Some(Paint {
                bg: hover_bg,
                text: hover_text,
            }),
        }
    }

    fn over(mut self, fills: Fills<'_>) -> Self {
        if let Some(parent) = fills.parent {
            for paint in std::iter::once(&mut self.rest).chain(&mut self.hover) {
                paint.text = fills.theme.fg_on(parent.blend(paint.bg), paint.text);
            }
        }
        self
    }

    /// Writes the text of a control with `hover` in `tone`, such as a warning
    /// or error color, at rest and under the pointer. A control without
    /// `hover` keeps its disabled text.
    pub(crate) fn toned(self, tone: Rgba) -> Look {
        match self.hover {
            Some(hover) => Look::new(self.rest.bg, tone, hover.bg, tone),
            None => self,
        }
    }

    /// The same colors, without `hover` when not `enabled`.
    fn enabled(self, enabled: bool) -> Look {
        Look {
            rest: self.rest,
            hover: self.hover.filter(|_| enabled),
        }
    }

    /// Sets the rest colors and, with `hover`, the hand cursor and hover colors.
    /// The caller must not set its own `hover`.
    pub(crate) fn apply(self, el: Div) -> Div {
        let Paint { bg, text } = self.rest;
        el.bg(bg)
            .text_color(text)
            .when_some(self.hover, |el, hover| {
                el.cursor_pointer()
                    .hover(move |style| style.bg(hover.bg).text_color(hover.text))
            })
    }
}

fn clear(colors: &Palette) -> Rgba {
    Rgba {
        a: 0.,
        ..colors.text
    }
}

/// 누르면 고르는 곳이 열리는 칸. 목록을 띄우는 칸만 `open`으로 화살표를 그리고, 창을 여는 칸은
/// `None`이다.
pub(crate) fn select_box(
    label: impl Into<SharedString>,
    open: Option<bool>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let colors = &theme.colors;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.px(8., scale))
        .w(theme.px(SETTINGS_SELECT_WIDTH, scale))
        .max_w_full()
        .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
        .pl(theme.px(10., scale))
        .pr(theme.px(8., scale))
        .rounded(theme.radius(Radius::Control, scale))
        .bg(colors.settings_inset)
        .text_color(colors.text)
        .border(border_width(scale))
        .border_color(if open == Some(true) {
            colors.focus_border
        } else {
            colors.line_strong
        })
        .cursor_pointer()
        .hover(|field| field.border_color(colors.focus_border))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .children(open.map(|open| {
            div()
                .flex_shrink_0()
                .text_size(theme.px(TEXT_SUB, scale))
                .text_color(colors.muted_text)
                .child(icon(
                    if open { Icon::Collapse } else { Icon::Expand },
                    theme.px(14., scale),
                ))
        }))
}

/// 입력칸 오른쪽 끝에서 고를 이름의 목록을 여는 화살표.
pub(crate) fn list_arrow(enabled: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(theme.px(26., scale))
        .text_size(theme.px(TEXT_SUB, scale))
        .text_color(theme.colors.muted_text)
        .when(enabled, |arrow| {
            arrow.hover(|arrow| arrow.bg(theme.colors.fill_strong))
        })
        .child(icon(Icon::Expand, theme.px(14., scale)))
}

/// The arrow above or below a value that a click moves one step. It never scrolls a list.
pub(crate) fn step_arrow(up: bool, enabled: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .w_full()
        .h(theme.px(18., scale))
        .flex()
        .items_center()
        .justify_center()
        .text_size(theme.px(TEXT_SUB, scale))
        .text_color(if enabled {
            theme.colors.muted_text
        } else {
            theme.colors.line_strong
        })
        .when(enabled, |arrow| {
            arrow
                .cursor_pointer()
                .hover(|arrow| arrow.bg(theme.colors.fill_strong))
        })
        .child(icon(
            if up { Icon::Collapse } else { Icon::Expand },
            theme.px(14., scale),
        ))
}

pub(crate) fn ledger_tab(
    label: impl Into<SharedString>,
    active: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    ledger_tab_content(
        div().min_w_0().truncate().child(label.into()),
        active,
        enabled,
        Surface::Overlay,
        theme,
        scale,
    )
}

pub(crate) fn settings_tab(
    label: impl Into<SharedString>,
    active: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    ledger_tab_content(
        div().min_w_0().truncate().child(label.into()),
        active,
        enabled,
        Surface::Settings,
        theme,
        scale,
    )
}

pub(crate) fn ledger_tab_content(
    content: impl IntoElement,
    active: bool,
    enabled: bool,
    surface: Surface,
    theme: &Theme,
    scale: f32,
) -> Div {
    let colors = &theme.colors;
    let fills = surface.fills(theme);
    let transparent = clear(colors);
    let ink = if active {
        colors.accent
    } else {
        colors.muted_text
    };
    let tab = tab_frame(theme, scale)
        .border_color(if active { colors.accent } else { transparent })
        .when(active, |tab| tab.font_weight(FontWeight::BOLD))
        .child(content);
    Look::new(transparent, ink, fills.hover, colors.text)
        .enabled(enabled && !active)
        .over(fills)
        .apply(tab)
}

fn tab_frame(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(CHIP_HEIGHT, scale))
        .px(theme.px(10., scale))
        .gap(theme.px(5., scale))
        .text_size(theme.px(TEXT_SUB, scale))
        .line_height(theme.px(18., scale))
        .whitespace_nowrap()
        .border_b(px(2., scale))
}

/// 늘릴 수 있는 탭 목록의 끝에 놓는 `+`(R4).
pub(crate) fn add_tab(enabled: bool, theme: &Theme, scale: f32) -> Div {
    let colors = &theme.colors;
    tab_frame(theme, scale)
        .border_color(clear(colors))
        .text_color(if enabled {
            colors.muted_text
        } else {
            colors.line_strong
        })
        .when(enabled, |tab| {
            tab.cursor_pointer().hover(|style| {
                style
                    .text_color(colors.accent_text)
                    .border_color(colors.accent)
            })
        })
        .child(icon(Icon::Plus, theme.px(14., scale)))
}

fn list_row_look(active: bool, fills: Fills<'_>) -> Look {
    let colors = &fills.theme.colors;
    if active {
        Look {
            rest: Paint {
                bg: fills.selected,
                text: colors.text,
            },
            hover: None,
        }
    } else {
        Look::new(clear(colors), colors.muted_text, fills.hover, colors.text)
    }
    .over(fills)
}

pub(crate) fn list_row(active: bool, theme: &Theme, scale: f32) -> Div {
    let row = div()
        .flex()
        .items_center()
        .rounded(theme.radius(Radius::Control, scale))
        .when(active, |row| selected_label(row.cursor_pointer(), theme));
    list_row_look(active, Surface::Overlay.fills(theme)).apply(row)
}

pub(crate) fn ledger_tag(
    label: impl Into<SharedString>,
    text_color: Rgba,
    theme: &Theme,
    scale: f32,
) -> Div {
    let label = label.into();
    div()
        .debug_selector({
            let label = label.clone();
            move || label.to_string()
        })
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(20., scale))
        .text_size(theme.px(TEXT_SUB, scale))
        .line_height(theme.px(14., scale))
        .font_weight(FontWeight::BOLD)
        .text_color(text_color)
        .child(label)
}

/// What a filter chip says about its item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChipState {
    /// Not filtering by this item.
    Off,
    /// Keeping only matches of this item.
    On,
    /// Dropping matches of this item.
    Excluded,
}

impl ChipState {
    /// `On` when `active`, otherwise `Off`.
    pub(crate) fn on(active: bool) -> Self {
        if active { Self::On } else { Self::Off }
    }
}

/// 비활성 필터도 현재 상태는 유지한다.
fn chip_look(state: ChipState, enabled: bool, fills: Fills<'_>) -> Look {
    let colors = &fills.theme.colors;
    match state {
        ChipState::On => ButtonKind::On.look(fills),
        ChipState::Off => {
            Look::new(clear(colors), colors.muted_text, fills.hover, colors.text).over(fills)
        }
        ChipState::Excluded => Look::new(
            fills.danger,
            colors.danger_text,
            fills.danger_hover,
            colors.danger_text,
        )
        .over(fills),
    }
    .enabled(enabled)
}

pub(crate) fn filter_chip(
    label: impl Into<SharedString>,
    state: ChipState,
    enabled: bool,
    surface: Surface,
    theme: &Theme,
    scale: f32,
) -> Div {
    filter_chip_content(label.into(), state, enabled, surface, theme, scale)
}

/// 제외할 수 있는 필터만 세 상태에서 빼기 기호의 자리를 비워 둔다.
pub(crate) fn exclusion_chip(
    label: impl Into<SharedString>,
    state: ChipState,
    theme: &Theme,
    scale: f32,
) -> Div {
    let minus = icon(Icon::Minus, theme.px(12., scale))
        .when(state != ChipState::Excluded, |minus| minus.invisible());
    filter_chip_content(minus, state, true, Surface::Overlay, theme, scale)
        .pl(theme.px(2., scale))
        .pr(theme.px(7., scale))
        .gap(theme.px(2., scale))
        .child(label.into())
}

pub(crate) fn filter_chip_content(
    content: impl IntoElement,
    state: ChipState,
    enabled: bool,
    surface: Surface,
    theme: &Theme,
    scale: f32,
) -> Div {
    let chip = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(CHIP_HEIGHT, scale))
        .px(theme.px(BUTTON_PADDING_X, scale))
        .gap(theme.px(5., scale))
        .rounded(theme.radius(Radius::Control, scale))
        .border(border_width(scale))
        .border_color(match state {
            ChipState::Off => theme.colors.line_strong,
            ChipState::On => surface.selected_border(theme),
            ChipState::Excluded => theme.colors.danger_border,
        })
        .text_size(theme.px(TEXT_SUB, scale))
        // 이름을 자르는 칸은 줄 높이까지만 그리므로 더 낮으면 g의 꼬리가 잘린다.
        .line_height(theme.px(18., scale))
        .when(surface == Surface::Overlay, |chip| {
            chip.font_weight(FontWeight::MEDIUM)
        })
        .whitespace_nowrap()
        .child(content);
    chip_look(state, enabled, surface.fills(theme)).apply(chip)
}

pub(crate) fn joined_group(surface: Surface, theme: &Theme, scale: f32) -> Div {
    let group = div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .max_w_full();
    match surface {
        Surface::Settings => group
            .p(theme.px(2., scale))
            .rounded(theme.radius(Radius::Control, scale))
            .border(border_width(scale))
            .border_color(theme.colors.line_strong)
            .bg(theme.colors.settings_inset)
            .overflow_hidden(),
        Surface::Overlay => group.gap(theme.px(5., scale)),
    }
}

pub(crate) fn joined_cell(
    label: impl Into<SharedString>,
    selected: bool,
    enabled: bool,
    surface: Surface,
    theme: &Theme,
    scale: f32,
) -> Div {
    if surface == Surface::Overlay {
        return filter_chip(
            label,
            ChipState::on(selected),
            enabled,
            surface,
            theme,
            scale,
        );
    }
    let focus_ring = border_width(scale);
    let cell = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(24., scale))
        .border(focus_ring)
        .px(theme.px(10., scale) - focus_ring)
        .rounded(theme.radius(Radius::Key, scale))
        .whitespace_nowrap()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into());
    joined_look(selected, enabled, surface.fills(theme)).apply(cell)
}

fn joined_look(selected: bool, enabled: bool, fills: Fills<'_>) -> Look {
    let colors = &fills.theme.colors;
    if selected {
        ButtonKind::Primary.look(fills)
    } else {
        Look::new(clear(colors), colors.muted_text, clear(colors), colors.text)
    }
    .enabled(enabled)
}

/// 버튼 종류. 같은 뜻의 버튼은 어느 창에서나 같은 종류를 쓴다.
///
/// - 주 동작(`Primary`): 창이 하던 일을 끝내는 확정 한 가지(저장, 완료 확인).
///   창마다 많아야 하나이고, 정보만 보여 주는 창에는 두지 않는다.
/// - 보조(`Normal`): 그 밖의 평범한 동작(복사, 반영, 필터 해제, 링크 열기).
/// - 조용한 보조(`Quiet`): 아무것도 지우지 않는 취소·닫기·옮기기와 가끔 쓰는 복사.
/// - 위험(`Danger`): 한꺼번에 많이 사라지거나 되살릴 수 없는 삭제·초기화·복원. 빨간 글자이고
///   [`HoldConfirm`](super::HoldConfirm)으로 0.5초 길게 눌러 실행한다. 한 줄 삭제는 휴지통으로 바로
///   지우고 그 자리에서 되돌린다. 기록을 지우지 않는 되돌리기에는 "초기화"라는 이름을 쓰지 않는다.
///   경고에 답하는 단추("변경 버리고 닫기")는 경고가 이미 물었으므로 한 번에 실행한다.
/// - 오버레이 닫기: `overlay_panel`의 `OverlayTitleBar`가 머리줄 오른쪽 끝에 둔다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// 기본 동작. 설정에서는 카드색, 오버레이에서는 투명한 바탕이다.
    Normal,
    /// The one confirming action of a window: accent fill.
    Primary,
    /// 켜진 토글. 강조 테두리와 옅은 강조 면을 쓴다.
    On,
    /// Cancel, close or move, nothing erased: text only.
    Quiet,
    /// Deleting, erasing or restoring: red text on the plain fill.
    Danger,
    /// A disabled boxed button.
    Disabled,
    /// A disabled `Quiet` button.
    Inert,
}

impl ButtonKind {
    /// The disabled look that matches this kind when `enabled` is false.
    pub fn enabled(self, enabled: bool) -> Self {
        match (enabled, self) {
            (true, kind) => kind,
            (false, Self::Quiet | Self::Inert) => Self::Inert,
            (false, _) => Self::Disabled,
        }
    }

    pub fn interactive(self) -> bool {
        !matches!(self, Self::Disabled | Self::Inert)
    }

    pub(super) fn button_base(self, theme: &Theme, scale: f32) -> Div {
        div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .rounded(theme.radius(Radius::Control, scale))
            .font_weight(if self == Self::Primary {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .whitespace_nowrap()
    }

    pub(super) fn border(self, surface: Surface, theme: &Theme) -> Option<Rgba> {
        match self {
            Self::Normal | Self::Danger => Some(theme.colors.line_strong),
            Self::Disabled => Some(match surface {
                Surface::Settings => theme.colors.line,
                // 밝은 게임 위에서는 대비 보정으로 글자색이 비슷해져도 테두리로 구분한다.
                // 투명한 선을 남겨 활성 상태와 같은 공간을 차지한다.
                Surface::Overlay => clear(&theme.colors),
            }),
            Self::Primary => Some(theme.colors.accent),
            Self::On => Some(surface.selected_border(theme)),
            Self::Quiet | Self::Inert => None,
        }
    }

    pub(crate) fn look(self, fills: Fills<'_>) -> Look {
        let colors = &fills.theme.colors;
        match self {
            Self::Normal => Look::new(fills.button, colors.muted_text, fills.hover, colors.text),
            // 밝은 면 위의 반전 글자에는 어두운 면용 보정을 적용하지 않는다.
            Self::Primary => {
                return Look::new(
                    colors.accent,
                    colors.on_accent,
                    colors.accent,
                    colors.on_accent,
                );
            }
            Self::On => Look::new(
                fills.selected,
                colors.text,
                fills.selected_hover,
                colors.text,
            ),
            Self::Quiet => Look::new(clear(colors), colors.text, fills.hover, colors.text),
            Self::Danger => Look::new(
                fills.button,
                colors.danger_text,
                // 오버레이의 초기화 단추는 길게 누르는 동안만 진행 면을 그린다.
                if fills.parent.is_some() {
                    fills.button
                } else {
                    fills.hover
                },
                colors.danger_text,
            ),
            Self::Disabled => {
                let bg = Rgba {
                    a: fills.button.a * 0.55,
                    ..fills.button
                };
                // 글자를 불투명하게 유지해야 아래의 대비 보정이 흰 게임 화면에서도 유효하다.
                let text = colors.muted_text.blend(colors.background.alpha(0.14));
                Look::new(bg, text, bg, text)
            }
            Self::Inert => Look::new(
                clear(colors),
                colors.muted_text,
                clear(colors),
                colors.muted_text,
            ),
        }
        .enabled(self.interactive())
        .over(fills)
    }
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind, theme: &Theme, scale: f32) -> Div {
    let look = kind.look(Surface::Overlay.fills(theme));
    styled_button(label, kind, look, theme, scale)
        .when_some(kind.border(Surface::Overlay, theme), |button, color| {
            button.border(border_width(scale)).border_color(color)
        })
}

const EXTERNAL_LINK_GAP: f32 = 5.;
const EXTERNAL_LINK_ICON: f32 = 14.;
pub(crate) const EXTERNAL_LINK_WIDTH: f32 = EXTERNAL_LINK_GAP + EXTERNAL_LINK_ICON;

pub(crate) fn external_link(button: Div, theme: &Theme, scale: f32) -> Div {
    button.gap(theme.px(EXTERNAL_LINK_GAP, scale)).child(
        icon(Icon::Browser, theme.px(EXTERNAL_LINK_ICON, scale))
            .debug_selector(|| "external-link-icon".into()),
    )
}

fn tile_look(kind: ButtonKind, theme: &Theme) -> Look {
    let mut fills = Surface::Overlay.fills(theme);
    fills.parent = Some(color(0xFFFFFF));
    // 패널이 없는 칸에서는 선택과 호버 면 아래로 게임 화면이 그대로 비친다.
    let alpha = if (60..70).contains(&theme.overlay_opacity) {
        0.70
    } else {
        fills.rest.a
    };
    fills.button = theme.background();
    fills.hover.a = alpha;
    fills.selected.a = alpha;
    fills.selected_hover.a = alpha;
    kind.look(fills)
}

/// 패널 없이 게임 화면 위에 바로 서는 버튼.
pub fn tile_button(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let look = tile_look(kind, theme);
    styled_button(label, kind, look, theme, scale)
        .border(border_width(scale))
        .border_color(match kind {
            ButtonKind::On => theme.colors.accent_border,
            ButtonKind::Danger => theme.colors.danger_border,
            ButtonKind::Normal
            | ButtonKind::Primary
            | ButtonKind::Quiet
            | ButtonKind::Disabled
            | ButtonKind::Inert => theme.colors.line_strong,
        })
}

fn styled_button(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    look: Look,
    theme: &Theme,
    scale: f32,
) -> Div {
    let el = kind
        .button_base(theme, scale)
        .h(theme.px(BUTTON_HEIGHT, scale))
        .px(theme.px(BUTTON_PADDING_X, scale))
        .text_size(theme.px(TEXT_SUB, scale))
        .child(label.into());
    look.apply(el)
}

pub fn checkbox(checked: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(15., scale))
        .flex_shrink_0()
        .rounded(theme.radius(Radius::Key, scale))
        .border(border_width(scale))
        .p(theme.px(2., scale))
        .bg(theme.colors.background)
        .border_color(theme.colors.line_strong)
        .when(checked, |square| {
            square
                .border_color(theme.colors.accent)
                .bg(theme.colors.accent_bg)
                .child(
                    div()
                        .size_full()
                        .rounded(theme.radius(Radius::Key, scale))
                        .bg(theme.colors.accent),
                )
        })
}

pub fn keycap(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(20., scale))
        .min_w(theme.px(20., scale))
        .px(theme.px(6., scale))
        .rounded(theme.radius(Radius::Key, scale))
        .bg(theme.colors.settings_key_background)
        .border(border_width(scale))
        .border_color(theme.colors.settings_key_border)
        .text_size(theme.px(TEXT_SUB, scale))
        .line_height(theme.px(14., scale))
        .text_color(theme.colors.text)
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(crate) fn key_combo(label: &str, theme: &Theme, scale: f32) -> Div {
    let mut row = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(theme.px(4., scale));
    if label.trim() == "+" {
        return row.child(keycap("+", theme, scale));
    }
    for part in label.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let cap = keycap(part.to_string(), theme, scale);
        row = row.child(cap.debug_selector(|| format!("keycap:{label}:{part}")));
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_shift_count_reserves_every_digit_and_paints_only_the_value() {
        for (value, limit, align_left, expected) in [
            (0, 0, false, "0"),
            (9, 10, false, " 9"),
            (9, 10, true, "9 "),
            (10, 10, true, "10"),
            (19, 100, false, " 19"),
            (100, 100, false, "100"),
        ] {
            let mut visible = String::new();
            for column in count_columns(value, limit, align_left) {
                assert_eq!(column.map(|(digit, _)| digit).concat(), "0123456789");
                let shown = column
                    .into_iter()
                    .filter_map(|(digit, on)| on.then_some(digit))
                    .collect::<String>();
                assert!(shown.len() <= 1);
                visible.push_str(if shown.is_empty() { " " } else { &shown });
            }
            assert_eq!(visible, expected);
        }
    }

    #[test]
    fn layout_shift_label_fits_both_states_regardless_of_order() {
        use gpui::{Context, TestAppContext, Window, px};

        struct Labels;
        impl Render for Labels {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let short = || div().w(px(36.)).h(px(18.)).bg(gpui::red());
                let long = || div().w(px(88.)).h(px(24.)).bg(gpui::blue());
                let row = |label: Div, id: &'static str| {
                    div().flex().child(label).child(
                        div()
                            .w(px(10.))
                            .h(px(10.))
                            .debug_selector(move || id.into()),
                    )
                };
                div()
                    .flex()
                    .flex_col()
                    .child(row(stable_label(false, short(), long()), "after-long"))
                    .child(row(stable_label(true, short(), long()), "after-short"))
            }
        }
        let mut app = TestAppContext::single();
        let (_, mut cx) = app.add_window_view(|_, _| Labels);
        cx.run_until_parked_with_frame();
        let first = cx.debug_bounds("after-long").unwrap();
        let second = cx.debug_bounds("after-short").unwrap();
        assert_eq!(first.left(), px(88.));
        assert_eq!(second.left(), first.left());
        assert_eq!(second.top() - first.top(), px(24.));
        cx.update(|window, _| {
            let painted = window.painted_quads();
            for (color, x, y) in [(gpui::blue(), 0., 0.), (gpui::red(), 26., 27.)] {
                let positions: Vec<_> = painted
                    .iter()
                    .filter(|quad| quad.background == gpui::Background::from(color))
                    .map(|quad| (quad.bounds.origin.x.as_f32(), quad.bounds.origin.y.as_f32()))
                    .collect();
                let scale = window.scale_factor();
                assert_eq!(positions, [(x * scale, y * scale)]);
            }
        });
    }

    fn theme(overlay_opacity: u8) -> Theme {
        Theme::new(
            "Malgun Gothic".into(),
            &exile_core::settings::DisplaySettings {
                overlay_opacity,
                ..Default::default()
            },
        )
    }

    fn over(top: Rgba, bottom: Rgba) -> Rgba {
        let mix = |t: f32, b: f32| t * top.a + b * (1. - top.a);
        Rgba {
            r: mix(top.r, bottom.r),
            g: mix(top.g, bottom.g),
            b: mix(top.b, bottom.b),
            a: 1.,
        }
    }

    fn contrast(text: Rgba, bg: Rgba) -> f32 {
        let light = |c: Rgba| {
            let part = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
        };
        let (a, b) = (light(over(text, bg)), light(bg));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn check_controls(surface: Surface, theme: &Theme, game: Rgba) {
        for_each_control(surface, theme, game, over, |fg, bg| {
            let ratio = contrast(fg, bg);
            assert!(
                ratio >= 4.5,
                "{:?} {}% {surface:?} {fg:?} over {bg:?}: {ratio}",
                theme.preset,
                theme.overlay_opacity
            );
        });
    }

    fn for_each_control(
        surface: Surface,
        theme: &Theme,
        underlay: Rgba,
        over: fn(Rgba, Rgba) -> Rgba,
        check: impl Fn(Rgba, Rgba),
    ) {
        let parent = match surface {
            Surface::Settings => theme.colors.settings_box,
            Surface::Overlay => over(theme.background(), underlay),
        };
        let fills = surface.fills(theme);
        let check_look = |look: Look, base| {
            for paint in std::iter::once(look.rest).chain(look.hover) {
                check(paint.text, over(paint.bg, base));
            }
        };
        for kind in [
            ButtonKind::Normal,
            ButtonKind::On,
            ButtonKind::Quiet,
            ButtonKind::Danger,
            ButtonKind::Disabled,
            ButtonKind::Inert,
            ButtonKind::Primary,
        ] {
            check_look(kind.look(fills), parent);
        }
        for state in [ChipState::Off, ChipState::On, ChipState::Excluded] {
            check_look(chip_look(state, true, fills), parent);
        }
        // 탭과 오버레이 묶음은 위의 칩과 같은 색을 쓴다.
        if surface == Surface::Settings {
            for selected in [false, true] {
                check_look(joined_look(selected, true, fills), over(fills.rest, parent));
            }
        }
        if surface == Surface::Overlay {
            for active in [false, true] {
                check_look(list_row_look(active, fills), parent);
            }
            for kind in [ButtonKind::Normal, ButtonKind::On] {
                check_look(tile_look(kind, theme), underlay);
            }
        }
        for (enabled, filling) in [(false, false), (true, false), (true, true)] {
            let button = ButtonKind::Danger.enabled(enabled).look(fills);
            let hold = super::super::hold_confirm::hold_paint(theme, enabled, filling);
            for paint in std::iter::once(button.rest).chain(button.hover) {
                let base = over(paint.bg, parent);
                for text in [hold.label, hold.hint] {
                    check(text, base);
                    if filling {
                        check(text, over(hold.fill, base));
                    }
                }
            }
        }
    }

    // 투명 창에 면 하나를 그릴 때마다 알파를 곱한 RGB와 알파가 8비트로 저장된다.
    fn paint_8bit(top: Rgba, bottom: Rgba) -> Rgba {
        let mix = |t: f32, b: f32| ((t * top.a + b * (1. - top.a)) * 255.).round() / 255.;
        Rgba {
            r: mix(top.r, bottom.r),
            g: mix(top.g, bottom.g),
            b: mix(top.b, bottom.b),
            a: mix(1., bottom.a),
        }
    }

    #[test]
    fn text_reads_on_8bit_overlay_surfaces() {
        use exile_core::settings::{DisplaySettings, OverlayKind, ThemePreset};

        let clear = color(0x000000).alpha(0.);
        for preset in ThemePreset::ALL {
            for opacity in 60..=100 {
                let overlay = Theme::new(
                    FONT_FAMILY.into(),
                    &DisplaySettings {
                        theme_preset: preset,
                        overlay_opacity: opacity,
                        ..Default::default()
                    },
                )
                .for_overlay(OverlayKind::MapTracker);
                let check = |fg: Rgba, bg: Rgba| {
                    // 바탕과 글자가 그려진 창을 마지막에 게임 화면과 합성한다.
                    for game in [color(0x000000), color(0xFFFFFF)] {
                        let screen = |p: Rgba| Rgba {
                            r: p.r + game.r * (1. - p.a),
                            g: p.g + game.g * (1. - p.a),
                            b: p.b + game.b * (1. - p.a),
                            a: 1.,
                        };
                        let text = screen(paint_8bit(fg, bg));
                        let background = screen(bg);
                        let ratio = contrast(text, background);
                        assert!(
                            ratio >= 4.5,
                            "{preset:?} {opacity}% {game:?} {text:?} over {background:?}: {ratio}"
                        );
                    }
                };
                for_each_control(Surface::Overlay, &overlay, clear, paint_8bit, check);
                let (bg, text) = crate::ui::guide_hint::key_pill_colors(&overlay);
                check(text, paint_8bit(bg, clear));
            }
        }
    }

    #[test]
    fn align_danger_hover_raises_settings_buttons_and_keeps_overlay_holds_clear() {
        let theme = theme(100);
        let settings = ButtonKind::Danger.look(Surface::Settings.fills(&theme));
        let hover = settings.hover.unwrap();
        assert_eq!(hover.bg, theme.colors.settings_control);
        assert_ne!(hover.bg, settings.rest.bg);
        assert_eq!(hover.text, theme.colors.danger_text);
        let overlay = ButtonKind::Danger.look(Surface::Overlay.fills(&theme));
        assert_eq!(overlay.hover.unwrap().bg.a, 0.);
    }

    #[test]
    fn align_disabled_buttons_stay_readable_and_distinct_from_normal() {
        use exile_core::settings::{DisplaySettings, ThemePreset};

        let check = |surface: Surface, theme: &Theme| {
            let fills = surface.fills(theme);
            let parent = fills.parent.unwrap_or(theme.colors.settings_box);
            let normal = ButtonKind::Normal.look(fills).rest;
            let disabled = ButtonKind::Normal.enabled(false);
            let look = disabled.look(fills);
            assert!(look.hover.is_none());
            let ratio = |paint: Paint| contrast(paint.text, over(paint.bg, parent));
            let context = (surface, theme.preset, theme.overlay_opacity);
            assert!(ratio(look.rest) >= 4.5, "{context:?}: {look:?}");
            if surface == Surface::Settings || theme.overlay_opacity >= 88 {
                assert_eq!(normal.text, theme.colors.muted_text);
                assert!(
                    ratio(look.rest) < ratio(normal),
                    "{context:?}: {normal:?} vs {look:?}"
                );
            } else if ratio(look.rest) >= ratio(normal) {
                assert!(
                    disabled
                        .border(surface, theme)
                        .is_none_or(|color| color.a == 0.),
                    "{context:?}"
                );
            }
        };
        for preset in ThemePreset::ALL {
            let theme = Theme::new(
                FONT_FAMILY.into(),
                &DisplaySettings {
                    theme_preset: preset,
                    ..Default::default()
                },
            );
            check(Surface::Settings, &theme);
            for opacity in 60..=100 {
                check(Surface::Overlay, &theme.for_game(opacity));
            }
        }
    }

    #[test]
    fn quiet_and_inert_are_distinct_before_hover() {
        use exile_core::settings::{DisplaySettings, OverlayKind, ThemePreset};

        let check = |surface: Surface, theme: &Theme| {
            let fills = surface.fills(theme);
            let appearance = |kind: ButtonKind| {
                let paint = kind.look(fills).rest;
                let base = fills.parent.unwrap_or(theme.colors.settings_box);
                let bg = paint_8bit(paint.bg, base);
                (bg, paint_8bit(paint.text, bg))
            };
            assert_ne!(
                appearance(ButtonKind::Quiet),
                appearance(ButtonKind::Inert),
                "{:?} {}% {surface:?}",
                theme.preset,
                theme.overlay_opacity
            );
        };
        for preset in ThemePreset::ALL {
            let mut theme = Theme::new(
                FONT_FAMILY.into(),
                &DisplaySettings {
                    theme_preset: preset,
                    ..Default::default()
                },
            );
            check(Surface::Settings, &theme);
            for opacity in 60..=100 {
                theme.overlay_opacity = opacity;
                check(
                    Surface::Overlay,
                    &theme.for_overlay(OverlayKind::MapTracker),
                );
            }
        }
    }

    #[test]
    fn text_reads_on_every_fill() {
        use exile_core::settings::{DisplaySettings, OverlayKind, ThemePreset};

        for preset in ThemePreset::ALL {
            let mut settings = Theme::new(
                "Malgun Gothic".into(),
                &DisplaySettings {
                    theme_preset: preset,
                    ..Default::default()
                },
            );
            check_controls(Surface::Settings, &settings, settings.colors.background);
            for bg in [
                settings.colors.settings_inset,
                settings.colors.settings_focus,
            ] {
                assert!(contrast(settings.colors.text, bg) >= 4.5);
            }
            for opacity in (60..=100).chain([20, 55]) {
                settings.overlay_opacity = opacity;
                let overlay = settings.for_overlay(OverlayKind::MapTracker);
                let (badge_bg, badge_fg) = crate::ui::guide_hint::key_pill_colors(&overlay);
                assert_eq!(badge_fg, settings.colors.on_accent);
                if opacity >= 60 {
                    for game in [color(0x000000), color(0xFFFFFF)] {
                        let ratio = contrast(badge_fg, over(badge_bg, game));
                        assert!(
                            ratio >= 4.5,
                            "{preset:?} {opacity}% badge over {game:?}: {ratio}"
                        );
                    }
                }
                let primary = ButtonKind::Primary.look(Surface::Overlay.fills(&overlay));
                assert_eq!(primary.rest.text, settings.colors.on_accent);
                assert_eq!(primary.hover.unwrap().text, settings.colors.on_accent);
                check_controls(Surface::Overlay, &overlay, color(0x000000));
                if opacity >= 60 {
                    check_controls(Surface::Overlay, &overlay, color(0xFFFFFF));
                } else {
                    // 흰 화면에서 대비를 보장하지 않는 구간도 반전 글자는 유지한다.
                    assert_eq!(overlay.colors, settings.colors);
                    let base = over(overlay.background(), color(0xFFFFFF));
                    assert!(contrast(primary.rest.text, over(primary.rest.bg, base)) >= 4.5);
                }
            }
        }
    }

    #[test]
    fn align_select_box_keeps_its_size_and_marks_open_state() {
        let theme = theme(100);
        for open in [false, true] {
            let mut field = select_box("A", Some(open), &theme, 1.);
            let mut expected = div().w(theme.px(250., 1.)).h(theme.px(28., 1.));
            assert_eq!(field.style().size, expected.style().size);
            assert_eq!(
                field.style().background,
                Some(theme.colors.settings_inset.into())
            );
            let border = if open {
                theme.colors.focus_border
            } else {
                theme.colors.line_strong
            };
            assert_eq!(field.style().border_color, Some(border.into()));
        }
    }

    #[test]
    fn align_overlay_controls_and_filter_chips_have_one_physical_pixel_frames() {
        let theme = theme(100);
        for scale in [1., 1.5] {
            let mut expected = div().border(px(1., scale)).h(theme.px(26., scale));
            for mut control in [
                button("A", ButtonKind::Normal, &theme, scale),
                button("A", ButtonKind::Danger, &theme, scale),
                filter_chip("A", ChipState::Off, true, Surface::Overlay, &theme, scale),
                filter_chip("A", ChipState::On, true, Surface::Settings, &theme, scale),
            ] {
                assert_eq!(
                    control.style().border_widths,
                    expected.style().border_widths
                );
                assert_eq!(control.style().size.height, expected.style().size.height);
            }
        }
    }

    #[test]
    fn align_settings_segments_share_one_inset_and_invert_the_selected_label() {
        let theme = theme(100);
        let mut group = joined_group(Surface::Settings, &theme, 1.);
        let mut expected = div().p(theme.px(2., 1.)).border(px(1., 1.));
        assert_eq!(group.style().padding, expected.style().padding);
        assert_eq!(group.style().border_widths, expected.style().border_widths);
        assert_eq!(
            group.style().background,
            Some(theme.colors.settings_inset.into())
        );
        let selected = joined_look(true, true, Surface::Settings.fills(&theme));
        assert_eq!(selected.rest.bg, theme.colors.accent);
        assert_eq!(selected.rest.text, theme.colors.on_accent);
    }

    #[test]
    fn layout_shift_settings_segments_keep_their_font_metrics_when_selected() {
        // GPUI 테스트 글꼴은 굵기를 무시하지만 Pretendard의 영문 글자 폭은 굵기에 따라 달라진다.
        let theme = theme(100);
        for label in ["Carbon", "Obsidian"] {
            let mut off = joined_cell(label, false, true, Surface::Settings, &theme, 1.);
            let mut on = joined_cell(label, true, true, Surface::Settings, &theme, 1.);
            assert_eq!(off.style().text.font_weight, on.style().text.font_weight);
        }
    }

    #[test]
    fn joined_cells_fit_inside_the_settings_frame_and_stand_alone_on_overlays() {
        let theme = theme(100);
        for (surface, radius) in [
            (Surface::Settings, Radius::Key),
            (Surface::Overlay, Radius::Control),
        ] {
            let mut expected = div().rounded(theme.radius(radius, 1.));
            for selected in [false, true] {
                let mut cell = joined_cell("A", selected, true, surface, &theme, 1.);
                assert_eq!(cell.style().corner_radii, expected.style().corner_radii);
                assert_eq!(
                    cell.style().border_color.is_some(),
                    surface == Surface::Overlay
                );
            }
        }
    }

    #[test]
    fn normal_controls_and_chips_get_lighter_under_the_pointer() {
        let theme = theme(60);
        for surface in [Surface::Settings, Surface::Overlay] {
            let fills = surface.fills(&theme);
            let normal = ButtonKind::Normal.look(fills);
            let off = chip_look(ChipState::Off, true, fills);
            let on = chip_look(ChipState::On, true, fills);
            assert_eq!(normal.rest.bg.a > 0., surface == Surface::Settings);
            assert_eq!(off.rest.bg.a, 0.);
            assert!(on.rest.bg.a > 0.);
            for look in [normal, off, on] {
                let hover = look.hover.expect("an enabled control responds");
                assert!(hover.bg.a > 0., "{surface:?}");
                assert!(
                    over(hover.bg, theme.colors.background).g
                        > over(look.rest.bg, theme.colors.background).g,
                    "{surface:?}"
                );
            }
        }
        assert_eq!(Surface::Overlay.fills(&theme).rest.a, 0.6);
    }

    #[test]
    fn excluded_chip_stays_red_under_the_pointer() {
        let theme = theme(100);
        let fills = Surface::Settings.fills(&theme);
        let look = chip_look(ChipState::Excluded, true, fills);
        let hover = look.hover.expect("an enabled chip responds to the pointer");
        assert_eq!(hover.text, theme.colors.danger_text);
        assert_ne!(look.hover, chip_look(ChipState::Off, true, fills).hover);
    }

    #[test]
    fn disabled_chips_and_tabs_keep_their_state_and_ignore_the_pointer() {
        let theme = theme(100);
        let fills = Surface::Settings.fills(&theme);
        for state in [ChipState::Off, ChipState::On, ChipState::Excluded] {
            let disabled = chip_look(state, false, fills);
            assert_eq!(
                disabled.rest,
                chip_look(state, true, fills).rest,
                "{state:?}"
            );
            assert_eq!(disabled.hover, None, "{state:?}");
        }
        for active in [false, true] {
            let disabled = joined_look(active, false, fills);
            assert_eq!(
                disabled.rest,
                joined_look(active, true, fills).rest,
                "{active}"
            );
            assert_eq!(disabled.hover, None, "{active}");
        }
    }

    #[test]
    fn tabs_reserve_the_same_underline_in_both_states() {
        let theme = theme(100);
        for scale in [1., 1.5] {
            let mut expected = div().border_b(px(2., scale));
            for enabled in [true, false] {
                let mut add = add_tab(enabled, &theme, scale);
                assert_eq!(add.style().border_widths, expected.style().border_widths);
                assert_eq!(add.style().border_color, Some(clear(&theme.colors).into()));
            }
            for active in [true, false] {
                let color = if active {
                    theme.colors.accent
                } else {
                    clear(&theme.colors)
                };
                for mut tab in [
                    ledger_tab("A", active, true, &theme, scale),
                    settings_tab("A", active, true, &theme, scale),
                ] {
                    assert_eq!(tab.style().border_widths, expected.style().border_widths);
                    assert_eq!(tab.style().border_color, Some(color.into()));
                }
            }
        }
    }

    #[test]
    fn settings_icon_buttons_share_the_disabled_color() {
        use super::super::{copy_button, settings_stepper_button, trash_button};
        let theme = theme(100);
        for (enabled, color) in [
            (true, theme.colors.muted_text),
            (false, theme.colors.line_strong),
        ] {
            for mut control in [
                settings_stepper_button(true, enabled, &theme, 1.),
                trash_button(enabled, &theme, 1.),
                copy_button(false, enabled, &theme, 1.),
            ] {
                assert_eq!(control.style().text.color, Some(color.into()));
            }
        }
    }

    #[test]
    fn primary_buttons_alone_use_semibold_on_both_surfaces() {
        let theme = theme(100);
        for (kind, weight) in [
            (ButtonKind::Primary, FontWeight::SEMIBOLD),
            (ButtonKind::Normal, FontWeight::MEDIUM),
            (ButtonKind::On, FontWeight::MEDIUM),
            (ButtonKind::Disabled, FontWeight::MEDIUM),
        ] {
            for mut control in [
                button("A", kind, &theme, 1.),
                tile_button("A", kind, &theme, 1.),
                super::super::settings_control("A", kind, &theme, 1.),
            ] {
                assert_eq!(control.style().text.font_weight, Some(weight), "{kind:?}");
            }
        }
    }

    #[test]
    fn toggling_an_overlay_button_changes_the_frame_without_changing_weight() {
        let theme = theme(100);
        let mut on = button("켜짐", ButtonKind::On, &theme, 1.);
        let mut off = button("꺼짐", ButtonKind::Normal, &theme, 1.);
        assert_eq!(on.style().text.font_weight, Some(FontWeight::MEDIUM));
        assert_eq!(on.style().text.font_weight, off.style().text.font_weight);
        assert_ne!(on.style().border_color, off.style().border_color);
    }

    #[test]
    fn toned_button_keeps_its_tone_until_disabled() {
        let theme = theme(100);
        let fills = Surface::Settings.fills(&theme);
        for tone in [theme.colors.warning, theme.colors.danger_text] {
            let look = ButtonKind::Quiet.look(fills).toned(tone);
            assert_eq!(look.rest.text, tone);
            assert_eq!(look.hover.map(|hover| hover.text), Some(tone));

            let inert = ButtonKind::Quiet.enabled(false);
            let look = inert.look(fills).toned(tone);
            assert_eq!(look, inert.look(fills));
        }
    }
}
