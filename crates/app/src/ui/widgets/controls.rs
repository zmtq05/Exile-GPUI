use gpui::{Div, FontWeight, Rgba, SharedString, div, prelude::*};

use super::super::theme::*;

pub(crate) fn symbol(mark: &'static str) -> Div {
    div().flex_shrink_0().font_family(SYMBOL_FONT).child(mark)
}

// 탭(창 안에서 보기 전환): 밑줄 — `ledger_tab`.
// 칩(여럿 고르기): 떨어진 면 — `filter_chip`. 묶음(하나 고르기): 붙은 면 — `joined_group`.
// 목록 항목(세로 목록에서 지금 고른 줄): 왼쪽 막대와 옅은 바탕 — `rail_row`, `settings_choice`.
// 탭과 목록의 고른 글자는 `selected_label`이다. 고른 칩, 묶음 칸, 켜진 `ButtonKind::On`은 옅은
// 초록 바탕에 밝은 초록 글자를 굵게 쓴다. 바탕 없이 초록 글자만으로 선택을 나타내지 않는다.

pub(crate) fn selected_label(el: Div, theme: &Theme) -> Div {
    el.text_color(theme.colors.bone)
        .font_weight(FontWeight::SEMIBOLD)
}

/// 부품이 놓인 바탕. 설정 창은 불투명하고, 오버레이의 면은 오버레이 불투명도를 따른다(R2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Surface {
    Settings,
    Overlay,
}

/// 누르는 것의 면. 테두리 대신 면으로 누를 수 있음을 보인다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fills<'a> {
    colors: &'a Palette,
    pub(crate) rest: Rgba,
    pub(crate) hover: Rgba,
    pub(crate) selected: Rgba,
    pub(crate) selected_hover: Rgba,
    pub(crate) danger: Rgba,
    pub(crate) danger_hover: Rgba,
}

impl Surface {
    pub(crate) fn fills(self, theme: &Theme) -> Fills<'_> {
        match self {
            Self::Settings => Fills {
                colors: &theme.colors,
                rest: theme.colors.settings_control,
                hover: theme.colors.settings_control_hover,
                selected: theme.colors.settings_selected,
                selected_hover: Rgba {
                    a: 0.26,
                    ..theme.colors.accent
                },
                danger: Rgba {
                    a: 0.22,
                    ..theme.colors.danger
                },
                danger_hover: Rgba {
                    a: 0.32,
                    ..theme.colors.danger
                },
            },
            Self::Overlay => Fills {
                colors: &theme.colors,
                rest: theme.tint(theme.colors.bone, 0.13),
                hover: theme.tint(theme.colors.bone, 0.2),
                selected: theme.tint(theme.colors.accent, 0.24),
                selected_hover: theme.tint(theme.colors.accent, 0.32),
                danger: theme.tint(theme.colors.danger, 0.24),
                danger_hover: theme.tint(theme.colors.danger, 0.34),
            },
        }
    }

    fn chip_height(self) -> f32 {
        match self {
            Self::Settings => SETTINGS_CONTROL_HEIGHT,
            Self::Overlay => CHIP_HEIGHT,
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
        ..colors.bone
    }
}

pub(crate) fn selection_rail(theme: &Theme, scale: f32) -> Div {
    div()
        .absolute()
        .left_0()
        .top(gpui::relative(0.2))
        .bottom(gpui::relative(0.2))
        .w(px(2., scale))
        .bg(theme.colors.accent)
}

/// 누르면 고르는 곳이 열리는 칸. 목록을 띄우는 칸만 `open`으로 화살표를 그리고, 창을 여는 칸은
/// `None`이다.
pub(crate) fn select_box(
    label: impl Into<SharedString>,
    open: Option<bool>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let look = ButtonKind::Normal.look(Surface::Settings.fills(theme));
    look.apply(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme.px(8., scale))
            .w(theme.px(200., scale))
            .h(theme.px(SETTINGS_CONTROL_HEIGHT, scale))
            .px(theme.px(10., scale))
            .rounded(theme.radius(Radius::Control, scale)),
    )
    .child(div().flex_1().min_w_0().truncate().child(label.into()))
    .children(open.map(|open| {
        div()
            .flex_shrink_0()
            .text_size(theme.px(TEXT_XS, scale))
            .text_color(theme.colors.muted_text)
            .child(symbol(if open { glyph::DROPUP } else { glyph::DROPDOWN }))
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
        .text_size(theme.px(TEXT_XS, scale))
        .text_color(theme.colors.muted_text)
        .when(enabled, |arrow| {
            arrow.hover(|arrow| arrow.bg(theme.colors.fill_strong))
        })
        .child(symbol(glyph::DROPDOWN))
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
        .text_color(if enabled {
            theme.colors.body_text
        } else {
            theme.colors.line_strong
        })
        .when(enabled, |arrow| {
            arrow
                .cursor_pointer()
                .hover(|arrow| arrow.bg(theme.colors.fill_strong))
        })
        .child(symbol(if up { glyph::DROPUP } else { glyph::DROPDOWN }))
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
        .text_color(if active {
            theme.colors.accent
        } else {
            theme.colors.dim_text
        })
        .child(if active { glyph::MARK } else { glyph::MARK_OFF })
}

/// A tab that is not `enabled` keeps its colors and shows no hover.
pub(crate) fn tab_look(active: bool, enabled: bool, theme: &Theme) -> Look {
    if active {
        Look::new(
            theme.colors.fill_strong,
            theme.colors.bone,
            theme.colors.fill_strong,
            theme.colors.bone,
        )
    } else {
        Look::new(
            clear(&theme.colors),
            theme.colors.dim_text,
            theme.colors.fill_strong,
            theme.colors.text,
        )
    }
    .enabled(enabled)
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
        .rounded(theme.radius(Radius::Control, scale))
        .text_size(theme.px(TEXT_MD, scale))
        // 이름을 자르는 칸이 줄 높이까지만 그리므로, 더 낮으면 `g`의 꼬리가 잘린다.
        .line_height(theme.px(18., scale))
        .child(div().min_w_0().truncate().child(label.into()));
    tab_look(active, enabled, theme)
        .apply(tab)
        .when(active, |tab| {
            selected_label(tab, theme)
                .border_b(px(2., scale))
                .border_color(theme.colors.accent)
        })
}

/// 늘릴 수 있는 탭 목록의 끝에 놓는 `+`(R4).
pub(crate) fn add_tab(enabled: bool, theme: &Theme, scale: f32) -> Div {
    ledger_tab(glyph::PLUS, false, enabled, theme, scale)
        .when(!enabled, |tab| tab.text_color(theme.colors.line_strong))
}

pub(crate) fn rail_row(
    active: bool,
    group_name: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let rail = selection_rail(theme, scale);
    let rail = if active {
        rail
    } else if let Some(ref g) = group_name {
        rail.bg(gpui::transparent_black())
            .group_hover(g.clone(), |style| style.bg(theme.colors.accent))
    } else {
        rail.bg(gpui::transparent_black())
    };
    let row = div()
        .relative()
        .flex()
        .items_center()
        .rounded(theme.radius(Radius::Control, scale))
        .cursor_pointer()
        .child(rail);
    let row = if let Some(g) = group_name {
        row.group(g)
    } else {
        row
    };
    if active {
        selected_label(row.bg(theme.colors.fill_strong), theme)
    } else {
        row.text_color(theme.colors.body_text).hover(|style| {
            style
                .bg(theme.colors.fill_strong)
                .text_color(theme.colors.bone)
        })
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
pub(crate) fn chip_look(state: ChipState, enabled: bool, fills: Fills<'_>) -> Look {
    let colors = fills.colors;
    match state {
        ChipState::On => Look::new(
            fills.selected,
            colors.accent_text,
            fills.selected_hover,
            colors.accent_text,
        ),
        ChipState::Off => Look::new(fills.rest, colors.muted_text, fills.hover, colors.bone),
        ChipState::Excluded => Look::new(
            fills.danger,
            colors.danger_text,
            fills.danger_hover,
            colors.danger_text,
        ),
    }
    .enabled(enabled)
}

fn chip_box(
    label: SharedString,
    state: ChipState,
    look: Look,
    surface: Surface,
    theme: &Theme,
    scale: f32,
) -> Div {
    let chip = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(surface.chip_height(), scale))
        .px(theme.px(9., scale))
        .when(surface == Surface::Overlay, |chip| {
            chip.text_size(theme.px(TEXT_MD, scale))
                .line_height(theme.px(14., scale))
        })
        .whitespace_nowrap()
        .when(state == ChipState::On, |chip| {
            chip.font_weight(FontWeight::SEMIBOLD)
        })
        .child(label);
    look.apply(chip)
}

/// 여럿을 고르는 떨어진 칩.
pub(crate) fn filter_chip(
    label: impl Into<SharedString>,
    state: ChipState,
    enabled: bool,
    surface: Surface,
    theme: &Theme,
    scale: f32,
) -> Div {
    let look = chip_look(state, enabled, surface.fills(theme));
    chip_box(label.into(), state, look, surface, theme, scale)
        .rounded(theme.radius(Radius::Control, scale))
}

/// 하나만 고르는 묶음의 면(R4). 안쪽 [`joined_cell`]은 둥글기 없이 붙는다.
pub(crate) fn joined_group(surface: Surface, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .max_w_full()
        .rounded(theme.radius(Radius::Control, scale))
        .bg(surface.fills(theme).rest)
        .overflow_hidden()
}

pub(crate) fn joined_cell(
    label: impl Into<SharedString>,
    selected: bool,
    enabled: bool,
    surface: Surface,
    theme: &Theme,
    scale: f32,
) -> Div {
    let state = ChipState::on(selected);
    let mut look = chip_look(state, enabled, surface.fills(theme));
    if !selected {
        look.rest.bg = clear(&theme.colors);
    }
    chip_box(label.into(), state, look, surface, theme, scale)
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
    /// Everyday action: gray fill.
    Normal,
    /// The one confirming action of a window: white fill.
    Primary,
    /// A toggle that is on right now: green tint, bold light green text.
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

    pub(super) fn bold(self) -> bool {
        matches!(self, Self::Primary | Self::On)
    }

    pub(crate) fn look(self, fills: Fills<'_>) -> Look {
        let colors = fills.colors;
        match self {
            Self::Normal => Look::new(fills.rest, colors.text, fills.hover, colors.bone),
            Self::Primary => Look::new(
                colors.bone,
                colors.background,
                color(0xFFFFFF),
                colors.background,
            ),
            Self::On => Look::new(
                fills.selected,
                colors.accent_text,
                fills.selected_hover,
                colors.accent_text,
            ),
            Self::Quiet => Look::new(clear(colors), colors.muted_text, fills.hover, colors.bone),
            Self::Danger => Look::new(
                fills.rest,
                colors.danger_text,
                fills.hover,
                colors.danger_text,
            ),
            Self::Disabled => {
                let bg = Rgba {
                    a: fills.rest.a * 0.55,
                    ..fills.rest
                };
                Look::new(bg, colors.dim_text, bg, colors.dim_text)
            }
            Self::Inert => Look::new(
                clear(colors),
                colors.dim_text,
                clear(colors),
                colors.dim_text,
            ),
        }
        .enabled(self.interactive())
    }
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind, theme: &Theme, scale: f32) -> Div {
    let look = kind.look(Surface::Overlay.fills(theme));
    styled_button(label, kind, look, theme, scale)
}

/// 패널 없이 게임 화면 위에 바로 서는 버튼. 그래서 이것만 테두리를 남긴다(R2).
pub fn tile_button(
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: &Theme,
    scale: f32,
) -> Div {
    let mut look = kind.look(Surface::Overlay.fills(theme));
    if kind == ButtonKind::Normal {
        look.rest.bg = theme.background();
    }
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
    let el = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(BUTTON_HEIGHT, scale))
        .px(theme.px(12., scale))
        .rounded(theme.radius(Radius::Control, scale))
        .when(kind.bold(), |b| b.font_weight(FontWeight::BOLD))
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
        .h(theme.px(22., scale))
        .min_w(theme.px(24., scale))
        .px(theme.px(6., scale))
        .rounded(theme.radius(Radius::Key, scale))
        .bg(theme.colors.settings_key_background)
        .border(border_width(scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(theme.colors.settings_key_border)
        .text_size(theme.px(TEXT_SM, scale))
        .line_height(theme.px(14., scale))
        .text_color(theme.colors.text)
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
        .rounded(theme.radius(Radius::Key, scale))
        .bg(theme.colors.settings_key_background)
        .border(border_width(scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(theme.colors.settings_key_border)
        .text_size(theme.px(TEXT_XS, scale))
        .line_height(theme.px(12., scale))
        .text_color(theme.colors.text)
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
                    .text_color(theme.colors.dim_text)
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

    #[test]
    fn text_reads_on_every_fill() {
        let theme = theme(100);
        for surface in [Surface::Settings, Surface::Overlay] {
            let fills = surface.fills(&theme);
            let looks = [
                ButtonKind::Normal,
                ButtonKind::Primary,
                ButtonKind::On,
                ButtonKind::Quiet,
                ButtonKind::Danger,
            ]
            .map(|kind| kind.look(fills))
            .into_iter()
            .chain(
                [ChipState::Off, ChipState::On, ChipState::Excluded]
                    .map(|state| chip_look(state, true, fills)),
            );
            for look in looks {
                for paint in std::iter::once(look.rest).chain(look.hover) {
                    let ratio = contrast(paint.text, over(paint.bg, theme.colors.background));
                    assert!(ratio >= 4.5, "{surface:?} {paint:?}: {ratio}");
                }
            }
            // 고른 묶음 칸은 묶음의 면 위에 겹친다.
            let cell = over(
                fills.selected_hover,
                over(fills.rest, theme.colors.background),
            );
            assert!(
                contrast(theme.colors.accent_text, cell) >= 4.5,
                "{surface:?}"
            );
        }
        for bg in [theme.colors.settings_inset, theme.colors.settings_focus] {
            assert!(contrast(theme.colors.text, bg) >= 4.5);
        }
    }

    #[test]
    fn a_control_is_filled_and_gets_lighter_under_the_pointer() {
        let theme = theme(60);
        for surface in [Surface::Settings, Surface::Overlay] {
            let fills = surface.fills(&theme);
            for look in [
                ButtonKind::Normal.look(fills),
                chip_look(ChipState::Off, true, fills),
                chip_look(ChipState::On, true, fills),
            ] {
                let hover = look.hover.expect("an enabled control responds");
                assert!(look.rest.bg.a > 0., "{surface:?}");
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
            let disabled = tab_look(active, false, &theme);
            assert_eq!(
                disabled.rest,
                tab_look(active, true, &theme).rest,
                "{active}"
            );
            assert_eq!(disabled.hover, None, "{active}");
        }
    }

    #[test]
    fn tab_look_hover_background_is_visible() {
        let theme = theme(100);
        for active in [false, true] {
            let hover = tab_look(active, true, &theme)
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
        let theme = theme(100);
        let mut on = button("켜짐", ButtonKind::On, &theme, 1.);
        assert_eq!(on.style().text.font_weight, Some(FontWeight::BOLD));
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
