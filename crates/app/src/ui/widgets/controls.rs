use gpui::{Div, FontWeight, Rgba, SharedString, div, prelude::*};

use super::super::theme::*;

pub(crate) fn symbol(mark: &'static str) -> Div {
    div().flex_shrink_0().font_family(SYMBOL_FONT).child(mark)
}

// 탭(창 안에서 보기 전환): 밑줄 — `ledger_tab`.
// 칩(목록을 거르는 필터, 값 고르기): 초록 테두리와 옅은 초록 바탕 — `filter_chip`, `segmented`.
// 목록 항목(세로 목록에서 지금 고른 줄): 왼쪽 막대와 옅은 바탕 — `rail_row`, `settings_choice`.
// 고른 글자는 셋 다 `selected_label`로 같게 쓴다. 켜진 `ButtonKind::On`은 옅은 초록 바탕에 밝은
// 초록 글자를 굵게 쓴다. 바탕 없이 초록 글자만으로 선택을 나타내지 않는다.

pub(crate) fn selected_label(el: Div) -> Div {
    el.text_color(BONE).font_weight(FontWeight::SEMIBOLD)
}

/// The colors a control shows in one state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Paint {
    pub(crate) bg: Rgba,
    pub(crate) border: Rgba,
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
    /// Writes the text of a control with `hover` in `tone`, such as a warning
    /// or error color, at rest and under the pointer. A control without
    /// `hover` keeps its disabled text.
    pub(crate) fn toned(self, tone: Rgba) -> Look {
        match self.hover {
            Some(hover) => Look {
                rest: Paint {
                    text: tone,
                    ..self.rest
                },
                hover: Some(Paint {
                    text: tone,
                    ..hover
                }),
            },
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
        let Paint { bg, border, text } = self.rest;
        el.bg(bg)
            .border_color(border)
            .text_color(text)
            .when_some(self.hover, |el, hover| {
                el.cursor_pointer().hover(move |style| {
                    style
                        .bg(hover.bg)
                        .border_color(hover.border)
                        .text_color(hover.text)
                })
            })
    }
}

const CLEAR: Rgba = Rgba { a: 0., ..BONE };

pub(crate) fn selection_rail(scale: f32) -> Div {
    div()
        .absolute()
        .left_0()
        .top(gpui::relative(0.2))
        .bottom(gpui::relative(0.2))
        .w(px(2., scale))
        .bg(ACCENT)
}

pub(crate) fn select_box(
    label: impl Into<SharedString>,
    open: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.px(8., scale))
        .w(theme.px(210., scale))
        .h(theme.px(30., scale))
        .px(theme.px(10., scale))
        .rounded(radius(scale))
        .border(border_width(scale))
        .border_color(if open { ACCENT_BORDER } else { LINE_STRONG })
        .bg(INK)
        .cursor_pointer()
        .hover(|style| style.bg(FILL_STRONG))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(theme.px(TEXT_MD, scale))
                .text_color(TEXT)
                .child(label.into()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.px(TEXT_XS, scale))
                .text_color(DIM_TEXT)
                .child(if open { glyph::DROPUP } else { glyph::DROPDOWN }),
        )
}

/// 입력칸 오른쪽 끝에서 고를 이름의 목록을 여는 화살표.
pub(crate) fn list_arrow(enabled: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(theme.px(26., scale))
        .text_size(theme.px(TEXT_XS, scale))
        .text_color(MUTED_TEXT)
        .when(enabled, |arrow| arrow.hover(|arrow| arrow.bg(FILL_STRONG)))
        .child(glyph::DROPDOWN)
}

/// The arrow above or below a value that a click moves one step. It never scrolls a list.
pub(crate) fn step_arrow(up: bool, enabled: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .w_full()
        .h(theme.px(18., scale))
        .flex()
        .items_center()
        .justify_center()
        .text_size(theme.px(TEXT_XS, scale))
        .text_color(if enabled { BODY_TEXT } else { LINE_STRONG })
        .when(enabled, |arrow| {
            arrow.cursor_pointer().hover(|arrow| arrow.bg(FILL_STRONG))
        })
        .child(if up { glyph::DROPUP } else { glyph::DROPDOWN })
}

pub(crate) fn diamond(active: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(theme.px(12., scale))
        .font_family(SYMBOL_FONT)
        .text_size(theme.px(TEXT_XS, scale))
        .line_height(theme.px(10., scale))
        .text_color(if active { ACCENT } else { DIM_TEXT })
        .child(if active { glyph::MARK } else { glyph::MARK_OFF })
}

/// A tab that is not `enabled` keeps its colors and shows no hover.
pub(crate) fn tab_look(active: bool, enabled: bool) -> Look {
    let look = if active {
        let rest = Paint {
            bg: FILL_STRONG,
            border: ACCENT,
            text: BONE,
        };
        Look {
            rest,
            hover: Some(rest),
        }
    } else {
        Look {
            rest: Paint {
                bg: CLEAR,
                border: CLEAR,
                text: DIM_TEXT,
            },
            hover: Some(Paint {
                bg: FILL_STRONG,
                border: CLEAR,
                text: TEXT,
            }),
        }
    };
    look.enabled(enabled)
}

pub(crate) fn ledger_tab(
    label: impl Into<SharedString>,
    active: bool,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let tab = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(24., scale))
        .px(theme.px(10., scale))
        .rounded(radius(scale))
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(14., scale))
        .child(div().min_w_0().truncate().child(label.into()));
    tab_look(active, enabled)
        .apply(tab)
        .when(active, |tab| selected_label(tab).border_b(px(2., scale)))
}

pub(crate) fn rail_row(active: bool, group_name: Option<SharedString>, scale: f32) -> Div {
    let rail = selection_rail(scale);
    let rail = if active {
        rail
    } else if let Some(ref g) = group_name {
        rail.bg(gpui::transparent_black())
            .group_hover(g.clone(), |style| style.bg(ACCENT))
    } else {
        rail.bg(gpui::transparent_black())
    };
    let row = div()
        .relative()
        .flex()
        .items_center()
        .rounded(radius(scale))
        .cursor_pointer()
        .child(rail);
    let row = if let Some(g) = group_name {
        row.group(g)
    } else {
        row
    };
    if active {
        selected_label(row.bg(FILL_STRONG))
    } else {
        row.text_color(BODY_TEXT)
            .hover(|style| style.bg(FILL_STRONG).text_color(BONE))
    }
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
        .text_size(theme.px(TEXT_SM, scale))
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

/// A chip that is not `enabled` keeps its colors and shows no hover.
pub(crate) fn chip_look(state: ChipState, enabled: bool) -> Look {
    let look = match state {
        ChipState::On => Look {
            rest: Paint {
                bg: ACCENT_BG,
                border: ACCENT_BORDER,
                text: BONE,
            },
            hover: Some(Paint {
                bg: ACCENT_BG,
                border: ACCENT,
                text: BONE,
            }),
        },
        ChipState::Off => Look {
            rest: Paint {
                bg: CLEAR,
                border: LINE,
                text: MUTED_TEXT,
            },
            hover: Some(Paint {
                bg: FILL_STRONG,
                border: LINE_STRONG,
                text: BONE,
            }),
        },
        ChipState::Excluded => Look {
            rest: Paint {
                bg: DANGER_BG,
                border: DANGER_BORDER,
                text: DANGER_TEXT,
            },
            hover: Some(Paint {
                bg: DANGER_BG,
                border: DANGER,
                text: DANGER_TEXT,
            }),
        },
    };
    look.enabled(enabled)
}

pub(crate) fn filter_chip(
    label: impl Into<SharedString>,
    state: ChipState,
    enabled: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let chip = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(CHIP_HEIGHT, scale))
        .px(theme.px(9., scale))
        .rounded(radius(scale))
        .border(border_width(scale))
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(14., scale))
        .whitespace_nowrap()
        .child(label.into());
    chip_look(state, enabled)
        .apply(chip)
        .when(state == ChipState::On, selected_label)
}

/// 하나만 고르는 묶음 필터 껍데기(규칙 R3·R4). 안쪽 칸은 둥글기 없이 테두리에 붙는다.
pub(crate) fn joined_group(scale: f32) -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .max_w_full()
        .rounded(radius(scale))
        .border(border_width(scale))
        .border_color(LINE)
        .overflow_hidden()
}

pub(crate) fn joined_cell(
    label: impl Into<SharedString>,
    selected: bool,
    first: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    let cell = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(22., scale))
        .px(theme.px(9., scale))
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(14., scale))
        .whitespace_nowrap()
        .when(!first, |cell| {
            cell.border_l(border_width(scale)).border_color(LINE)
        })
        .child(label.into());
    if selected {
        cell.bg(ACCENT_BG)
            .text_color(ACCENT_TEXT)
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
    } else {
        cell.text_color(MUTED_TEXT)
            .cursor_pointer()
            .hover(|style| style.bg(FILL_STRONG).text_color(BONE))
    }
}

/// 버튼 종류. 같은 뜻의 버튼은 어느 창에서나 같은 종류를 쓴다.
///
/// - 주 동작(`Primary`): 창이 하던 일을 끝내는 확정 한 가지(저장, 완료 확인).
///   창마다 많아야 하나이고, 정보만 보여 주는 창에는 두지 않는다.
/// - 보조(`Normal`): 그 밖의 평범한 동작(복사, 반영, 필터 해제, 링크 열기).
/// - 조용한 보조(`Quiet`): 아무것도 지우지 않는 취소·닫기·옮기기와 가끔 쓰는 복사.
/// - 위험(`Danger` → `DangerConfirm`): 기록을 지우는 "초기화"는 빨간 글자로 두고, 한 번 더
///   눌러 확정하는 단계에서 빨간 테두리로 바꾼다. 기록을 지우지 않는 되돌리기에는 "초기화"라는
///   이름을 쓰지 않는다.
/// - 설정 우클릭 메뉴에서 되돌릴 수 없는 초기화·삭제는 0.5초 길게 눌러 확정한다.
///   적용 전 편집 목록의 행 삭제는 한 번 눌러 실행한다.
/// - 오버레이 닫기: `overlay_panel`의 `OverlayTitleBar`가 머리줄 오른쪽 끝에 둔다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// Everyday action: gray outline.
    Normal,
    /// The one confirming action of a window: white fill.
    Primary,
    /// A toggle that is on right now: green border and tint, bold light green text.
    On,
    /// Cancel, close or move, nothing erased: text only.
    Quiet,
    /// Erasing records ("초기화"): red text only.
    Danger,
    /// Final confirmation of an irreversible action: red border and tint.
    DangerConfirm,
    /// A disabled boxed button.
    Disabled,
    /// A disabled `Quiet` or `Danger` button.
    Inert,
}

impl ButtonKind {
    /// The disabled look that matches this kind when `enabled` is false.
    pub fn enabled(self, enabled: bool) -> Self {
        match (enabled, self) {
            (true, kind) => kind,
            (false, Self::Quiet | Self::Danger | Self::Inert) => Self::Inert,
            (false, _) => Self::Disabled,
        }
    }

    pub fn interactive(self) -> bool {
        !matches!(self, Self::Disabled | Self::Inert)
    }

    pub(super) fn bold(self) -> bool {
        matches!(self, Self::Primary | Self::On | Self::DangerConfirm)
    }

    /// The colors of this kind on a surface whose plain buttons fill with
    /// `normal_bg` and disabled boxed buttons with `disabled_bg`.
    pub(crate) fn look(self, normal_bg: Rgba, disabled_bg: Rgba) -> Look {
        let (bg, border, text, hover_bg, hover_text) = match self {
            Self::Normal => (normal_bg, LINE_STRONG, TEXT, FILL_STRONG, BONE),
            Self::Primary => (BONE, BONE, INK, color(0xFFFFFF), INK),
            Self::On => (
                ACCENT_BG,
                ACCENT_BORDER,
                ACCENT_TEXT,
                ACCENT_BG,
                ACCENT_TEXT,
            ),
            Self::Quiet => (CLEAR, CLEAR, MUTED_TEXT, FILL_STRONG, BONE),
            Self::Danger => (CLEAR, CLEAR, DANGER_TEXT, DANGER_BG, BONE),
            Self::DangerConfirm => (
                DANGER_BG,
                DANGER_BORDER,
                DANGER_TEXT,
                Rgba { a: 0.22, ..DANGER },
                BONE,
            ),
            Self::Disabled => (disabled_bg, LINE, DIM_TEXT, disabled_bg, BONE),
            Self::Inert => (CLEAR, CLEAR, DIM_TEXT, CLEAR, BONE),
        };
        Look {
            rest: Paint { bg, border, text },
            hover: self.interactive().then_some(Paint {
                bg: hover_bg,
                border,
                text: hover_text,
            }),
        }
    }
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind, theme: &Theme, scale: f32) -> Div {
    let look = kind.look(CLEAR, SETTINGS_DISABLED);
    let look = match kind {
        ButtonKind::On => Look {
            rest: Paint {
                bg: theme.tint(ACCENT, 0.12),
                ..look.rest
            },
            hover: look.hover.map(|hover| Paint {
                bg: theme.tint(ACCENT, 0.22),
                ..hover
            }),
        },
        ButtonKind::Normal
        | ButtonKind::Primary
        | ButtonKind::Quiet
        | ButtonKind::Danger
        | ButtonKind::DangerConfirm
        | ButtonKind::Disabled
        | ButtonKind::Inert => look,
    };
    styled_button(label, kind, look, theme, scale)
}

/// A normal button standing alone over the game rather than on a panel, so its
/// fill and hover keep the overlay opacity.
pub fn tile_button(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    let kind = ButtonKind::Normal;
    let look = kind.look(theme.background(), SETTINGS_DISABLED);
    let look = Look {
        hover: look.hover.map(|hover| Paint {
            bg: theme.tint(BONE, FILL_STRONG.a),
            ..hover
        }),
        ..look
    };
    styled_button(label, kind, look, theme, scale)
}

fn styled_button(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    look: Look,
    theme: &Theme,
    scale: f32,
) -> Div {
    let el = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(BUTTON_HEIGHT, scale))
        .px(theme.px(12., scale))
        .rounded(radius(scale))
        .border(border_width(scale))
        .when(kind.bold(), |b| b.font_weight(FontWeight::BOLD))
        .child(label.into());
    look.apply(el)
}

pub fn checkbox(checked: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(15., scale))
        .flex_shrink_0()
        .rounded(radius(scale))
        .border(border_width(scale))
        .p(theme.px(2., scale))
        .bg(INK)
        .border_color(LINE_STRONG)
        .when(checked, |square| {
            square
                .border_color(ACCENT)
                .bg(ACCENT_BG)
                .child(div().size_full().rounded(radius(scale)).bg(ACCENT))
        })
}

pub fn keycap(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(22., scale))
        .min_w(theme.px(24., scale))
        .px(theme.px(6., scale))
        .rounded(radius(scale))
        .bg(SETTINGS_KEY_BACKGROUND)
        .border(border_width(scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(SETTINGS_KEY_BORDER)
        .text_size(theme.px(TEXT_SM, scale))
        .line_height(theme.px(14., scale))
        .text_color(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(crate) fn keycap_sm(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(18., scale))
        .min_w(theme.px(20., scale))
        .px(theme.px(5., scale))
        .rounded(radius(scale))
        .bg(SETTINGS_KEY_BACKGROUND)
        .border(border_width(scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(SETTINGS_KEY_BORDER)
        .text_size(theme.px(TEXT_XS, scale))
        .line_height(theme.px(12., scale))
        .text_color(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(crate) fn key_combo(label: &str, small: bool, theme: &Theme, scale: f32) -> Div {
    let mut row = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(theme.px(4., scale));
    let parts: Vec<&str> = if label.trim() == "+" {
        vec!["+"]
    } else {
        label
            .split('+')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect()
    };
    if parts.is_empty() {
        return row;
    }
    for (index, part) in parts.into_iter().enumerate() {
        if index > 0 {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_size(theme.px(if small { TEXT_XS } else { TEXT_SM }, scale))
                    .text_color(DIM_TEXT)
                    .child("+"),
            );
        }
        let cap = if small {
            keycap_sm(part.to_string(), theme, scale)
        } else {
            keycap(part.to_string(), theme, scale)
        };
        row = row.child(cap);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excluded_chip_stays_red_under_the_pointer() {
        let look = chip_look(ChipState::Excluded, true);
        let hover = look.hover.expect("an enabled chip responds to the pointer");
        assert_eq!(hover.text, DANGER_TEXT);
        assert_ne!(look.hover, chip_look(ChipState::Off, true).hover);
    }

    #[test]
    fn disabled_chips_and_tabs_keep_their_state_and_ignore_the_pointer() {
        for state in [ChipState::Off, ChipState::On, ChipState::Excluded] {
            let disabled = chip_look(state, false);
            assert_eq!(disabled.rest, chip_look(state, true).rest, "{state:?}");
            assert_eq!(disabled.hover, None, "{state:?}");
        }
        for active in [false, true] {
            let disabled = tab_look(active, false);
            assert_eq!(disabled.rest, tab_look(active, true).rest, "{active}");
            assert_eq!(disabled.hover, None, "{active}");
        }
    }

    #[test]
    fn tab_look_hover_background_is_visible() {
        for active in [false, true] {
            let hover = tab_look(active, true)
                .hover
                .expect("enabled tab must have hover paint");
            assert!(
                hover.bg.a > 0.,
                "tab_look(active={active}) hover bg alpha must be > 0, got {}",
                hover.bg.a
            );
        }
    }

    #[test]
    fn a_button_that_is_on_reads_as_strongly_as_a_selected_row() {
        let theme = Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        };
        let mut on = button("켜짐", ButtonKind::On, &theme, 1.);
        assert_eq!(on.style().text.font_weight, Some(FontWeight::BOLD));
    }

    #[test]
    fn toned_button_keeps_its_tone_until_disabled() {
        for tone in [WARNING, DANGER_TEXT] {
            let look = ButtonKind::Quiet.look(CLEAR, SETTINGS_DISABLED).toned(tone);
            assert_eq!(look.rest.text, tone);
            assert_eq!(look.hover.map(|hover| hover.text), Some(tone));

            let inert = ButtonKind::Quiet.enabled(false);
            let look = inert.look(CLEAR, SETTINGS_DISABLED).toned(tone);
            assert_eq!(look, inert.look(CLEAR, SETTINGS_DISABLED));
        }
    }
}
