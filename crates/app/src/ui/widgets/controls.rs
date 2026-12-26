use gpui::{Div, FontWeight, Rgba, SharedString, div, prelude::*};

use super::super::theme::*;

use super::icons::{Icon, icon};

// 탭(창 안에서 보기 전환): 밑줄 — `ledger_tab`.
// 칩(여럿 고르기): 떨어진 면 — `filter_chip`. 묶음(하나 고르기): 붙은 면 — `joined_group`.
// 목록에서 고른 줄은 면과 글자 굵기로 구분한다.
// 탭과 목록의 고른 글자는 `selected_label`이다. 고른 칩, 묶음 칸, 켜진 `ButtonKind::On`은 옅은
// 강조 면에 강조 글자를 굵게 쓴다. 바탕 없이 강조 글자만으로 선택을 나타내지 않는다.

pub(crate) fn selected_label(el: Div, theme: &Theme) -> Div {
    el.text_color(theme.colors.text)
        .font_weight(FontWeight::SEMIBOLD)
}

/// 부품이 놓인 바탕. 설정 창은 불투명하고, 오버레이의 면은 오버레이 불투명도를 따른다(R2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Surface {
    Settings,
    Overlay,
}

/// 누르는 것의 면. 테두리 대신 면으로 누를 수 있음을 보인다.
#[derive(Clone, Copy)]
pub(crate) struct Fills<'a> {
    theme: &'a Theme,
    /// 흰 게임 화면까지 합성한 부모 면. 설정 창은 불투명하므로 보정하지 않는다.
    parent: Option<Rgba>,
    pub(crate) rest: Rgba,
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
                rest: colors.settings_control,
                hover: colors.settings_control_hover,
                selected: colors.settings_selected,
                selected_hover: colors.settings_selected_hover,
                danger: colors.danger.alpha(0.14),
                danger_hover: colors.danger.alpha(0.20),
            },
            Self::Overlay => Fills {
                theme,
                parent: Some(theme.over_white()),
                rest: theme.tint(colors.text, 0.09),
                hover: theme.tint(colors.text, 0.13),
                selected: theme.tint(colors.accent, selected),
                selected_hover: theme.tint(colors.accent, selected + 0.06),
                danger: theme.tint(colors.danger, 0.18),
                danger_hover: theme.tint(colors.danger, 0.26),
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
            .text_size(theme.px(TEXT_SUB, scale))
            .text_color(theme.colors.muted_text)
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

pub(crate) fn diamond(active: bool, theme: &Theme, scale: f32) -> Div {
    let icon = icon(
        if active { Icon::Mark } else { Icon::MarkOff },
        theme.px(10., scale),
    );
    if active {
        icon.text_color(theme.colors.accent)
    } else {
        icon.text_color(theme.colors.muted_text)
    }
}

/// A tab that is not `enabled` keeps its colors and shows no hover.
pub(crate) fn tab_look(active: bool, enabled: bool, theme: &Theme) -> Look {
    if active {
        Look::new(
            theme.colors.fill_strong,
            theme.colors.text,
            theme.colors.fill_strong,
            theme.colors.text,
        )
    } else {
        Look::new(
            clear(&theme.colors),
            theme.colors.muted_text,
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
    ledger_tab_content(
        div().min_w_0().truncate().child(label.into()),
        active,
        enabled,
        theme,
        scale,
    )
}

pub(crate) fn ledger_tab_content(
    content: impl IntoElement,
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
        .text_size(theme.px(TEXT_SUB, scale))
        // 이름을 자르는 칸이 줄 높이까지만 그리므로, 더 낮으면 `g`의 꼬리가 잘린다.
        .line_height(theme.px(18., scale))
        .child(content);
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
    ledger_tab_content(
        icon(Icon::Plus, theme.px(14., scale)),
        false,
        enabled,
        theme,
        scale,
    )
    .when(!enabled, |tab| tab.text_color(theme.colors.line_strong))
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

/// A chip that is not `enabled` keeps its colors and shows no hover.
pub(crate) fn chip_look(state: ChipState, enabled: bool, fills: Fills<'_>) -> Look {
    let colors = &fills.theme.colors;
    match state {
        ChipState::On => Look::new(
            fills.selected,
            colors.accent_text,
            fills.selected_hover,
            colors.accent_text,
        ),
        ChipState::Off => Look::new(fills.rest, colors.muted_text, fills.hover, colors.text),
        ChipState::Excluded => Look::new(
            fills.danger,
            colors.danger_text,
            fills.danger_hover,
            colors.danger_text,
        ),
    }
    .enabled(enabled)
    .over(fills)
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
            chip.text_size(theme.px(TEXT_SUB, scale))
                .line_height(theme.px(14., scale))
        })
        .whitespace_nowrap()
        .when(state == ChipState::On, |chip| {
            chip.font_weight(FontWeight::SEMIBOLD)
        })
        .when(state == ChipState::Excluded, |chip| {
            chip.gap(theme.px(3., scale))
                .child(icon(Icon::Minus, theme.px(12., scale)))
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

/// 하나만 고르는 묶음의 면(R4).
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
    let look = joined_look(selected, enabled, surface.fills(theme));
    chip_box(
        label.into(),
        ChipState::on(selected),
        look,
        surface,
        theme,
        scale,
    )
    .rounded(theme.radius(Radius::Control, scale))
}

pub(crate) fn preset_cell(label: &'static str, selected: bool, theme: &Theme, scale: f32) -> Div {
    let colors = &theme.colors;
    let look = if selected {
        Look::new(
            colors.accent,
            colors.on_accent,
            colors.accent,
            colors.on_accent,
        )
    } else {
        Look::new(clear(colors), colors.muted_text, clear(colors), colors.text)
    };
    chip_box(
        label.into(),
        ChipState::on(selected),
        look,
        Surface::Settings,
        theme,
        scale,
    )
    .h(theme.px(24., scale))
    .px(theme.px(10., scale))
    .rounded(theme.radius(Radius::Key, scale))
}

fn joined_look(selected: bool, enabled: bool, mut fills: Fills<'_>) -> Look {
    fills.parent = fills.parent.map(|parent| parent.blend(fills.rest));
    fills.rest = clear(&fills.theme.colors);
    chip_look(ChipState::on(selected), enabled, fills)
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
    /// The one confirming action of a window: accent fill.
    Primary,
    /// A toggle that is on right now: tinted fill, bold accent text.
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
        let colors = &fills.theme.colors;
        match self {
            Self::Normal => Look::new(fills.rest, colors.text, fills.hover, colors.text),
            // 밝은 면 위의 반전 글자에는 어두운 면용 보정을 적용하지 않는다.
            Self::Primary => {
                return Look::new(
                    colors.accent,
                    colors.on_accent,
                    colors.accent.blend(color(0xFFFFFF).alpha(0.12)),
                    colors.on_accent,
                );
            }
            Self::On => Look::new(
                fills.selected,
                colors.accent_text,
                fills.selected_hover,
                colors.accent_text,
            ),
            Self::Quiet => Look::new(clear(colors), colors.text, fills.hover, colors.text),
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
                Look::new(bg, colors.muted_text, bg, colors.muted_text)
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
    fills.rest = theme.background();
    fills.hover.a = alpha;
    fills.selected.a = alpha;
    fills.selected_hover.a = alpha;
    let mut look = kind.look(fills);
    if kind == ButtonKind::On
        && let Some(hover) = &mut look.hover
    {
        hover.text = theme.fg_on(hover.bg, theme.colors.text);
    }
    look
}

/// 패널 없이 게임 화면 위에 바로 서는 버튼. 그래서 이것만 테두리를 남긴다(R2).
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
        .text_size(theme.px(TEXT_SUB, scale))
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
        .text_size(theme.px(TEXT_SUB, scale))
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
                    .text_size(theme.px(TEXT_SUB, scale))
                    .text_color(theme.colors.muted_text)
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
        for selected in [false, true] {
            check_look(joined_look(selected, true, fills), over(fills.rest, parent));
            check_look(tab_look(selected, true, theme), parent);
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
    fn quiet_and_inert_are_distinct_before_hover() {
        use exile_core::settings::{DisplaySettings, OverlayKind, ThemePreset};

        let check = |surface: Surface, theme: &Theme| {
            let fills = surface.fills(theme);
            let appearance = |kind: ButtonKind| {
                let paint = kind.look(fills).rest;
                let base = fills.parent.unwrap_or(theme.colors.settings_box);
                let bg = paint_8bit(paint.bg, base);
                (bg, paint_8bit(paint.text, bg), kind.bold())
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
    fn joined_cells_follow_the_group_corners() {
        let theme = theme(100);
        for surface in [Surface::Settings, Surface::Overlay] {
            let mut group = joined_group(surface, &theme, 1.);
            for selected in [false, true] {
                let mut cell = joined_cell("A", selected, true, surface, &theme, 1.);
                assert_eq!(cell.style().corner_radii, group.style().corner_radii);
            }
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
