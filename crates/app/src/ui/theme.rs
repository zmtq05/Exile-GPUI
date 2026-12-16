use exile_core::{
    datapack::GemColor,
    guide::{Span, SpanKind},
};
use gpui::{
    Div, FontWeight, Global, HighlightStyle, Pixels, Rgba, SharedString, StyledText, div,
    prelude::*,
};

use super::{icon_set::IconSet, keep_all::push_keep_all};

mod settings_widgets;

pub use settings_widgets::settings_button;
pub(super) use settings_widgets::*;

const fn color(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.,
        g: ((hex >> 8) & 0xff) as f32 / 255.,
        b: (hex & 0xff) as f32 / 255.,
        a: 1.,
    }
}

// ── Palette: black slab, hairline rules, Exile-UI lime (toned down) for state only ──
pub const INK: Rgba = color(0x000000);
pub const SLAB: Rgba = color(0x000000);
pub const BACKGROUND: Rgba = SLAB;
pub const BONE: Rgba = color(0xE2E4E7);
pub const TEXT: Rgba = Rgba { a: 0.92, ..BONE };
pub const BODY_TEXT: Rgba = Rgba { a: 0.72, ..BONE };
pub const MUTED_TEXT: Rgba = Rgba { a: 0.62, ..BONE };
/// Hints and placeholders: the faintest text that still reads (about 4.6:1 on black).
pub const DIM_TEXT: Rgba = Rgba { a: 0.52, ..BONE };

pub const LINE: Rgba = Rgba { a: 0.20, ..BONE };
pub const LINE_STRONG: Rgba = Rgba { a: 0.36, ..BONE };
pub const FILL: Rgba = Rgba { a: 0., ..BONE };
pub const FILL_STRONG: Rgba = Rgba { a: 0.10, ..BONE };
pub const BORDER: Rgba = LINE_STRONG;
pub const BUTTON_BORDER: Rgba = LINE_STRONG;

// ── 색 역할: 색 하나에 뜻 하나 ──
// 색만 보고 뜻을 알 수 있게, 아래 역할 밖에서는 해당 색을 쓰지 않는다.
// 기록·비교 수치(최고 기록, 목표 대비 등)는 색 없이 밝기(BONE/TEXT/MUTED/DIM)로만 구분한다.

/// 선택(라임): 고른 탭·행·칩, 현재 위치, 포커스, 켜진 토글. 이 밖에는 쓰지 않는다.
pub const ACCENT: Rgba = color(0x4CD44C);
pub const ACCENT_TEXT: Rgba = color(0x74E074);
pub const ACCENT_BG: Rgba = Rgba { a: 0.12, ..ACCENT };
pub const ACCENT_BORDER: Rgba = Rgba { a: 0.55, ..ACCENT };

/// 진행·성공(파랑): 진행 중 표시, 진행 막대, 달성·완료·복사됨.
pub const POSITIVE: Rgba = color(0x5AA8F0);
pub const POSITIVE_TEXT: Rgba = color(0x86BEF4);

/// 경고(황토): 사용자가 손봐야 하는 주의. 단축키 없음, 위험도 주의, 기준 미달.
pub const WARNING: Rgba = color(0xC4A870);
pub const WARNING_TEXT: Rgba = color(0xD6BC88);
pub const WARNING_BG: Rgba = Rgba { a: 0.11, ..WARNING };
pub const WARNING_BORDER: Rgba = Rgba { a: 0.30, ..WARNING };
/// 다음 목표 지역이 더 높은 저레벨 경험치 경고(Exile-UI Fuchsia).
pub const XP_NEXT_HIGHER_TEXT: Rgba = color(0xE47AE4);

/// 위험(빨강): 오류, 치명, 삭제.
pub const DANGER: Rgba = color(0xCC6666);
pub const DANGER_TEXT: Rgba = color(0xE29494);
pub const DANGER_BG: Rgba = Rgba { a: 0.12, ..DANGER };
pub const DANGER_BORDER: Rgba = Rgba { a: 0.34, ..DANGER };

/// 안내(청회색): 참고 문장, 알림. 행동을 요구하지 않는다.
pub const INFO: Rgba = color(0x7FAAB5);
pub const INFO_TEXT: Rgba = color(0x9CC0C9);
pub const INFO_BG: Rgba = Rgba { a: 0.10, ..INFO };
pub const INFO_BORDER: Rgba = Rgba { a: 0.28, ..INFO };

/// 스크롤바 홈과 손잡이.
pub const SCROLL_TRACK: Rgba = Rgba {
    a: 0x48 as f32 / 255.,
    ..INK
};
pub const SCROLL_THUMB: Rgba = Rgba {
    a: 0xbb as f32 / 255.,
    ..color(0x6E7580)
};

// ── Settings Window Tokens (Opus Ledger Slab) ──
pub(super) const SETTINGS_BACKGROUND: Rgba = SLAB;
pub(super) const SETTINGS_CHROME: Rgba = color(0x0A0A0A);
pub(super) const SETTINGS_CARD: Rgba = SLAB;
pub(super) const SETTINGS_CARD_BORDER: Rgba = LINE;
pub(super) const SETTINGS_DIVIDER: Rgba = LINE;
pub(super) const SETTINGS_INSET: Rgba = INK;
pub(super) const SETTINGS_INSET_BORDER: Rgba = LINE_STRONG;
pub(super) const SETTINGS_INK_EDGE: Rgba = INK;
pub(super) const SETTINGS_TITLE: Rgba = BONE;
pub(super) const SETTINGS_BODY_TEXT: Rgba = TEXT;
pub(super) const SETTINGS_LABEL: Rgba = MUTED_TEXT;
pub(super) const SETTINGS_PLACEHOLDER: Rgba = DIM_TEXT;
pub(super) const SETTINGS_ACCENT: Rgba = ACCENT;
pub(super) const SETTINGS_ACCENT_TEXT: Rgba = ACCENT_TEXT;
pub(super) const SETTINGS_GOLD_RULE: Rgba = LINE;
pub(super) const SETTINGS_EMBER: Rgba = color(0x9E4A4A);
pub(super) const SETTINGS_CHOICE: Rgba = color(0x1C1C1C);
const SETTINGS_TOGGLE_OFF: Rgba = color(0x1C1C1C);
const SETTINGS_KEY_BACKGROUND: Rgba = color(0x1A1A1A);
const SETTINGS_KEY_BORDER: Rgba = color(0x3A3A3A);
const SETTINGS_DISABLED: Rgba = color(0x0A0A0A);
pub(super) const SETTINGS_DISABLED_TEXT: Rgba = DIM_TEXT;
pub(super) const SETTINGS_CONTROL_BORDER: Rgba = LINE_STRONG;
pub(super) const SETTINGS_ERROR: Rgba = DANGER_TEXT;
pub(super) const SETTINGS_CRITICAL: Rgba = DANGER;
pub(super) const SETTINGS_CAUTION: Rgba = WARNING;
pub(super) const SETTINGS_INFO: Rgba = INFO;
pub(super) const SETTINGS_SAFE: Rgba = DIM_TEXT;
pub(super) const SETTINGS_CONTROL: Rgba = color(0x141414);
const SETTINGS_BUTTON: Rgba = color(0x1C1C1C);
pub(super) const SETTINGS_CONTROL_HOVER: Rgba = color(0x222222);
const SETTINGS_SELECTED_HOVER: Rgba = color(0x2A2A2A);
const SETTINGS_ERROR_BACKGROUND: Rgba = color(0x281617);
pub(super) const SETTINGS_GAP: f32 = 6.;
pub(super) const SETTINGS_GROUP_GAP: f32 = 16.;
pub(super) const SETTINGS_RADIUS: f32 = RADIUS;
pub(super) const SETTINGS_CONTROL_HEIGHT: f32 = 28.;
const SETTINGS_FIELD_PADDING: f32 = 8.;
pub const TREE_KEEP: Rgba = BONE;
pub const TREE_ADD: Rgba = color(0x7EB589);
pub const TREE_REMOVE: Rgba = DANGER;
pub const FONT_FAMILY: &str = "Malgun Gothic";
/// Face for the shared glyphs below, so a mark looks the same in every window.
pub const SYMBOL_FONT: &str = "Segoe UI Symbol";

/// 앱 전체가 함께 쓰는 기호. 창마다 문자를 따로 적지 말고 여기 이름을 쓴다.
/// 새 뜻이 필요하면 기호를 하나 늘리기 전에 여기 있는 것으로 되는지 먼저 본다.
pub mod glyph {
    /// 지금 자리·우선 항목 같은 눈에 띄게 할 표시. 빈 자리는 `MARK_OFF`.
    pub const MARK: &str = "◆";
    pub const MARK_OFF: &str = "◇";
    /// 피할 항목.
    pub const AVOID: &str = "■";
    /// 끝남·성공·켜짐.
    pub const DONE: &str = "✓";
    /// 오류·주의.
    pub const ALERT: &str = "!";
    /// 상태 점(연결됨, 지금 탭, 문제 줄).
    pub const DOT: &str = "●";
    /// 브라우저 같은 앱 밖으로 열림.
    pub const EXTERNAL: &str = "↗";
    /// 검색 칸.
    pub const SEARCH: &str = "⌕";
    /// 닫기·지우기.
    pub const CLOSE: &str = "✕";
    pub const MINUS: &str = "−";
    pub const PLUS: &str = "+";
    /// 펼침 목록이 닫힘·열림.
    pub const DROPDOWN: &str = "▼";
    pub const DROPUP: &str = "▲";
    /// 접힌·펼친 트리 줄.
    pub const COLLAPSED: &str = "▸";
    pub const EXPANDED: &str = "▾";
}
// ── Type scale: sizes at the default font size, scaled by `Theme::px` ──
/// Captions, badges and narrow column labels.
pub const TEXT_XS: f32 = 10.;
/// Secondary lines: sub-headers, meta and hints.
pub const TEXT_SM: f32 = 11.;
/// Controls and compact content: buttons, chips, section labels.
pub const TEXT_MD: f32 = 12.;
/// Body text and panel headers.
pub const FONT_SIZE: f32 = 14.;
/// Window and page titles, headline numbers.
pub const TEXT_LG: f32 = 18.;
/// Big stat figures (`stat_value`).
const STAT_VALUE_SIZE: f32 = 24.;
const LINE_HEIGHT: f32 = FONT_SIZE * 1.35;
pub const BUTTON_HEIGHT: f32 = 26.;
pub(super) const OVERLAY_HEADER_HEIGHT: f32 = 30.;
pub const PADDING: f32 = 7.;
pub const GAP: f32 = 8.;
pub const BORDER_WIDTH: f32 = 1.;
pub const RADIUS: f32 = 2.;
pub const PANEL_RADIUS: f32 = RADIUS;
pub const CONTROL_RADIUS: f32 = RADIUS;
pub(super) const TOAST_BAR_W: f32 = 4.;
pub(super) const TOAST_ICON: f32 = 32.;
pub(super) const LIFE_BAR_H: f32 = 2.;

pub struct Theme {
    pub font_family: SharedString,
    pub font_size: u8,
    pub overlay_opacity: u8,
}

impl Global for Theme {}

impl Theme {
    pub(crate) fn font(&self) -> gpui::Font {
        let mut font = gpui::font(self.font_family.clone());
        let name = self.font_family.to_ascii_lowercase();
        if name.contains("sans serif") || name.contains("sans-serif") {
            return font;
        }
        if name.split_whitespace().any(|part| part == "serif")
            || name.contains("명조")
            || name.contains("바탕")
            || matches!(
                name.as_str(),
                "batang"
                    | "batangche"
                    | "gungsuh"
                    | "gungsuhche"
                    | "궁서"
                    | "궁서체"
                    | "georgia"
                    | "times new roman"
                    | "cambria"
                    | "garamond"
                    | "nanummyeongjo"
                    | "palatino linotype"
            )
        {
            font.fallbacks = Some(gpui::FontFallbacks::from_fonts(
                [
                    "Noto Serif KR",
                    "Batang",
                    "바탕",
                    "Gungsuh",
                    "궁서",
                    "Georgia",
                    "Times New Roman",
                ]
                .into_iter()
                .filter(|family| !family.eq_ignore_ascii_case(&name))
                .map(String::from)
                .collect(),
            ));
        }
        font
    }
    pub fn background(&self) -> Rgba {
        Rgba {
            a: f32::from(self.overlay_opacity.clamp(20, 100)) / 100.,
            ..BACKGROUND
        }
    }

    /// The overlay background with `amount` of [`ACCENT`] mixed in, keeping the
    /// overlay opacity so a tinted control never shows the game through it.
    pub fn accent_fill(&self, amount: f32) -> Rgba {
        let background = self.background();
        Rgba {
            r: background.r + (ACCENT.r - background.r) * amount,
            g: background.g + (ACCENT.g - background.g) * amount,
            b: background.b + (ACCENT.b - background.b) * amount,
            a: background.a,
        }
    }

    pub fn px(&self, base: f32, scale: f32) -> Pixels {
        px(base * f32::from(self.font_size) / FONT_SIZE, scale)
    }
}

pub fn px(physical: f32, scale: f32) -> gpui::Pixels {
    gpui::px(exile_core::geometry::physical_to_logical(physical, scale))
}

pub fn span_color(kind: SpanKind) -> Rgba {
    match kind {
        SpanKind::Plain | SpanKind::Key | SpanKind::Icon(_) | SpanKind::Gem(GemColor::White) => {
            TEXT
        }
        SpanKind::Muted => MUTED_TEXT,
        SpanKind::Area => color(0xDFBC8A),
        SpanKind::Quest => color(0xDFC978),
        SpanKind::QuestItem => color(0x7EB589),
        SpanKind::Hint => color(0x7FAAB5),
        SpanKind::Npc => BONE,
        SpanKind::Monster => color(0xDE9664),
        SpanKind::Buy => color(0xC28FE0),
        SpanKind::Direction => color(0xDFBC8A),
        SpanKind::Gem(GemColor::Str) => color(0xD96D66),
        SpanKind::Gem(GemColor::Dex) => color(0x74C482),
        SpanKind::Gem(GemColor::Int) => color(0x7DA8E8),
    }
}

pub fn panel(theme: &Theme, scale: f32) -> Div {
    padded(panel_frame(theme, scale), theme, scale)
}

pub(super) const PANEL_PADDING_Y: f32 = 7.;

pub(super) fn padded(content: Div, theme: &Theme, scale: f32) -> Div {
    content
        .px(theme.px(PADDING, scale))
        .py(theme.px(PANEL_PADDING_Y, scale))
}

pub(super) fn panel_frame(theme: &Theme, scale: f32) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .gap(theme.px(6., scale))
        .bg(theme.background())
        .rounded(px(PANEL_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(LINE_STRONG)
        .font(theme.font())
        .text_size(theme.px(FONT_SIZE, scale))
        .line_height(theme.px(LINE_HEIGHT, scale))
        .text_color(TEXT)
}

/// Panel header bar (`Title  [sub]  ...  ✕`) separated by a 1px hairline rule.
pub(super) fn ledger_header_sub(
    title: impl Into<SharedString>,
    sub: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    header_bar(title.into(), BONE, sub, theme, scale)
}

fn header_bar(
    title: SharedString,
    title_color: Rgba,
    sub: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(theme.px(10., scale))
        .h(theme.px(38., scale))
        .pl(theme.px(14., scale))
        .pr(theme.px(10., scale))
        .border_b(px(BORDER_WIDTH, scale))
        .border_color(LINE)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(theme.px(FONT_SIZE, scale))
                .text_color(title_color)
                .child(title),
        )
        .when_some(sub, |header, subtitle| {
            header.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.px(TEXT_SM, scale))
                    .text_color(DIM_TEXT)
                    .child(subtitle),
            )
        })
}

pub(super) fn overlay_header(
    title: impl Into<SharedString>,
    sub: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
    ledger_header_sub(title, sub, theme, scale).h(theme.px(OVERLAY_HEADER_HEIGHT, scale))
}

/// `overlay_header` whose title keeps its own color, e.g. a gem name in its attribute color.
pub(super) fn overlay_header_tinted(
    title: impl Into<SharedString>,
    title_color: Rgba,
    theme: &Theme,
    scale: f32,
) -> Div {
    header_bar(title.into(), title_color, None, theme, scale)
        .h(theme.px(OVERLAY_HEADER_HEIGHT, scale))
}

pub(super) fn empty_state(text: &'static str, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .py(theme.px(16., scale))
        .text_center()
        .text_color(MUTED_TEXT)
        .debug_selector(move || text.into())
        .child(text)
}

/// Empty state with a second line that tells the user how to fill it.
pub(super) fn empty_state_with_hint(
    text: &'static str,
    hint: &'static str,
    theme: &Theme,
    scale: f32,
) -> Div {
    empty_state(text, theme, scale)
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .pt(theme.px(4., scale))
                .text_size(theme.px(TEXT_SM, scale))
                .text_color(DIM_TEXT)
                .debug_selector(move || hint.into())
                .child(hint),
        )
}

pub(super) fn mono_numeric(el: Div) -> Div {
    el
}

/// 창 안의 작은 구역 제목("화면과 오버레이", "보유 재고", "최근 기록 2/2").
/// 모든 창이 이 모양 하나만 쓴다. 상태를 알릴 때만 글자색을 바꾼다.
pub(super) fn section_title(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex_shrink_0()
        .text_size(theme.px(TEXT_MD, scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(MUTED_TEXT)
        .child(label.into())
}

/// 위아래 여백을 둔 구역 제목 줄.
pub(super) fn section_rule(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .mt(theme.px(10., scale))
        .mb(theme.px(6., scale))
        .child(section_title(label, theme, scale))
        .child(div().flex_1())
}

/// 공용 기호(`glyph`) 하나를 기호 글꼴로 그린다. 크기·색은 부르는 쪽이 정한다.
pub(super) fn symbol(mark: &'static str) -> Div {
    div().flex_shrink_0().font_family(SYMBOL_FONT).child(mark)
}

// ── Selection: one look per kind of control ──
// 탭(창 안에서 보기 전환): 밑줄 — `ledger_tab`.
// 칩(목록을 거르는 필터, 값 고르기): 초록 테두리와 옅은 초록 바탕 — `filter_chip`, `segmented`.
// 목록 항목(세로 목록에서 지금 고른 줄): 왼쪽 막대와 옅은 바탕 — `rail_row`, `settings_choice`.
// 고른 글자는 셋 다 `selected_label`로 같게 쓰고, 초록 글자만으로 선택을 나타내지 않는다.

/// Label of the selected tab, chip or list row.
pub(super) fn selected_label(el: Div) -> Div {
    el.text_color(BONE).font_weight(FontWeight::SEMIBOLD)
}

/// Left accent rail of the selected list row; its parent must be `relative`.
/// It covers the middle 60% of the row, so short and tall rows show the same proportion.
pub(super) fn selection_rail(scale: f32) -> Div {
    div()
        .absolute()
        .left_0()
        .top(gpui::relative(0.2))
        .bottom(gpui::relative(0.2))
        .w(px(2., scale))
        .rounded_r(px(1., scale))
        .bg(ACCENT)
}

pub(super) fn select_box(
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
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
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

pub(super) fn diamond(active: bool, theme: &Theme, scale: f32) -> Div {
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

pub(super) enum StatTone {
    Normal,
    Highlight,
    Met,
    Below,
}

pub(super) fn stat_value(
    value: impl Into<SharedString>,
    unit: Option<&str>,
    tone: StatTone,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_start()
        .child(
            div()
                .text_size(theme.px(STAT_VALUE_SIZE, scale))
                .line_height(theme.px(26., scale))
                .font_weight(FontWeight::BOLD)
                .text_color(match tone {
                    StatTone::Normal => BODY_TEXT,
                    StatTone::Highlight => BONE,
                    StatTone::Met => POSITIVE_TEXT,
                    StatTone::Below => WARNING_TEXT,
                })
                .child(value.into()),
        )
        .when_some(unit, |row, u| {
            row.child(
                div()
                    .pt(theme.px(2., scale))
                    .ml(theme.px(1., scale))
                    .text_size(theme.px(TEXT_MD, scale))
                    .line_height(theme.px(14., scale))
                    .text_color(DIM_TEXT)
                    .child(SharedString::from(u.to_string())),
            )
        })
}

pub(super) fn ledger_tab(
    label: impl Into<SharedString>,
    active: bool,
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
        .rounded(theme.px(RADIUS, scale))
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(14., scale))
        .cursor_pointer()
        .child(label.into());
    if active {
        selected_label(tab.bg(FILL_STRONG))
            .border_b(px(2., scale))
            .border_color(ACCENT)
    } else {
        tab.text_color(DIM_TEXT)
            .hover(|style| style.bg(FILL).text_color(TEXT))
    }
}

pub(super) fn rail_row(
    active: bool,
    group_name: Option<SharedString>,
    theme: &Theme,
    scale: f32,
) -> Div {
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
        .rounded(theme.px(RADIUS, scale))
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

pub(super) fn ledger_tag(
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

/// Subtle filter chip (Opus Ledger: never blinding solid green; uses soft tint + bone text).
pub(super) fn filter_chip(
    label: impl Into<SharedString>,
    active: bool,
    theme: &Theme,
    scale: f32,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(22., scale))
        .px(theme.px(9., scale))
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(if active { ACCENT_BORDER } else { LINE })
        .bg(if active { ACCENT_BG } else { FILL })
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(14., scale))
        .text_color(MUTED_TEXT)
        .when(active, selected_label)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |style| {
            style
                .bg(if active { ACCENT_BG } else { FILL_STRONG })
                .border_color(if active { ACCENT } else { LINE_STRONG })
                .text_color(BONE)
        })
        .child(label.into())
}

pub(super) fn divider(scale: f32) -> Div {
    div()
        .w_full()
        .h(px(BORDER_WIDTH, scale))
        .flex_shrink_0()
        .bg(LINE)
}

/// 버튼 종류. 같은 뜻의 버튼은 어느 창에서나 같은 종류를 쓴다.
///
/// - 주 동작(`Primary`): 창이 하던 일을 끝내는 확정 한 가지(가져오기, 저장, 완료 확인).
///   창마다 많아야 하나이고, 정보만 보여 주는 창에는 두지 않는다.
/// - 보조(`Normal`): 그 밖의 평범한 동작(복사, 반영, 필터 해제, 링크 열기).
/// - 조용한 보조(`Quiet`): 아무것도 지우지 않는 취소·닫기·옮기기.
/// - 위험(`Danger` → `DangerConfirm`): 기록을 지우는 "초기화"는 빨간 글자로 두고, 한 번 더
///   눌러 확정하는 단계에서 빨간 테두리로 바꾼다. 기록을 지우지 않는 되돌리기에는 "초기화"라는
///   이름을 쓰지 않는다. 가이드 삭제와 진행 초기화는 두 번째 클릭 대신 0.5초 길게 눌러 확정한다.
/// - 오버레이 닫기: 머리줄 오른쪽 끝의 [`header_close`] 하나만 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// Everyday action: gray outline.
    Normal,
    /// The one confirming action of a window: white fill.
    Primary,
    /// A toggle that is on right now: green border and tint.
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

    fn bold(self) -> bool {
        matches!(self, Self::Primary | Self::DangerConfirm)
    }

    fn hover_text(self) -> Rgba {
        match self {
            Self::Primary => INK,
            Self::On => ACCENT_TEXT,
            Self::Normal
            | Self::Quiet
            | Self::Danger
            | Self::DangerConfirm
            | Self::Disabled
            | Self::Inert => BONE,
        }
    }

    /// Background, border, text and hover background.
    fn colors(self, normal_bg: Rgba, disabled_bg: Rgba) -> (Rgba, Rgba, Rgba, Rgba) {
        let clear = Rgba { a: 0., ..BONE };
        match self {
            Self::Normal => (normal_bg, LINE_STRONG, TEXT, FILL_STRONG),
            Self::Primary => (BONE, BONE, INK, color(0xFFFFFF)),
            Self::On => (ACCENT_BG, ACCENT_BORDER, ACCENT_TEXT, ACCENT_BG),
            Self::Quiet => (clear, clear, MUTED_TEXT, FILL_STRONG),
            Self::Danger => (clear, clear, DANGER_TEXT, DANGER_BG),
            Self::DangerConfirm => (
                DANGER_BG,
                DANGER_BORDER,
                DANGER_TEXT,
                Rgba { a: 0.22, ..DANGER },
            ),
            Self::Disabled => (disabled_bg, LINE, DIM_TEXT, disabled_bg),
            Self::Inert => (clear, clear, DIM_TEXT, clear),
        }
    }
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind, theme: &Theme, scale: f32) -> Div {
    let (bg, border, text, hover) = match kind {
        // 켜진 토글은 오버레이 위에 놓이므로 배경·호버 모두 설정한 불투명도를 따른다.
        ButtonKind::On => (
            theme.accent_fill(0.12),
            ACCENT_BORDER,
            ACCENT_TEXT,
            theme.accent_fill(0.22),
        ),
        ButtonKind::Normal
        | ButtonKind::Primary
        | ButtonKind::Quiet
        | ButtonKind::Danger
        | ButtonKind::DangerConfirm
        | ButtonKind::Disabled
        | ButtonKind::Inert => kind.colors(FILL, SETTINGS_DISABLED),
    };
    let el = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(BUTTON_HEIGHT, scale))
        .px(theme.px(12., scale))
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(border)
        .bg(bg)
        .text_color(text)
        .when(kind.bold(), |b| b.font_weight(FontWeight::BOLD))
        .child(label.into());
    el.when(kind.interactive(), |el| {
        el.cursor_pointer()
            .hover(move |style| style.bg(hover).text_color(kind.hover_text()))
    })
}

pub fn selectable(selected: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .px(theme.px(8., scale))
        .py(theme.px(3., scale))
        .rounded(theme.px(CONTROL_RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .when(selected, |row| {
            selected_label(row.bg(ACCENT_BG).border_color(ACCENT_BORDER))
        })
        .when(!selected, |row| {
            row.hover(|style| style.bg(FILL_STRONG).text_color(BONE))
        })
}

pub fn checkbox(checked: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(15., scale))
        .flex_shrink_0()
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .p(theme.px(2., scale))
        .bg(INK)
        .border_color(LINE_STRONG)
        .when(checked, |square| {
            square
                .border_color(ACCENT)
                .bg(ACCENT_BG)
                .child(div().size_full().rounded(theme.px(2., scale)).bg(ACCENT))
        })
}

/// 오버레이 헤더 우측에 공통으로 쓰는 무테 닫기 버튼 (Opus 원장 .x).
pub fn header_close(theme: &Theme, scale: f32) -> Div {
    div()
        .size(theme.px(22., scale))
        .pb(theme.px(1., scale))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(theme.px(RADIUS, scale))
        .border(px(BORDER_WIDTH, scale))
        .border_color(gpui::transparent_black())
        .text_size(theme.px(TEXT_MD, scale))
        .line_height(theme.px(12., scale))
        .text_color(DIM_TEXT)
        .cursor_pointer()
        .hover(|style| style.border_color(LINE_STRONG).bg(FILL).text_color(BONE))
        .child(glyph::CLOSE)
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
        .rounded(theme.px(RADIUS, scale))
        .bg(SETTINGS_KEY_BACKGROUND)
        .border(px(BORDER_WIDTH, scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(SETTINGS_KEY_BORDER)
        .text_size(theme.px(TEXT_SM, scale))
        .line_height(theme.px(14., scale))
        .text_color(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(in crate::ui) fn keycap_sm(label: impl Into<SharedString>, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(theme.px(18., scale))
        .min_w(theme.px(20., scale))
        .px(theme.px(5., scale))
        .rounded(theme.px(RADIUS, scale))
        .bg(SETTINGS_KEY_BACKGROUND)
        .border(px(BORDER_WIDTH, scale))
        .border_b(px(BORDER_WIDTH * 2., scale))
        .border_color(SETTINGS_KEY_BORDER)
        .text_size(theme.px(TEXT_XS, scale))
        .line_height(theme.px(12., scale))
        .text_color(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub(super) fn key_combo(label: &str, small: bool, theme: &Theme, scale: f32) -> Div {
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

fn span_highlight(kind: SpanKind, muted: bool) -> Option<HighlightStyle> {
    (kind != SpanKind::Plain && (!muted || kind == SpanKind::Hint)).then(|| HighlightStyle {
        color: Some(span_color(kind).into()),
        ..Default::default()
    })
}

fn styled_run(spans: impl Iterator<Item = Span>, muted: bool) -> StyledText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for span in spans {
        let start = text.len();
        push_keep_all(&mut text, &span.text);
        if let Some(style) = span_highlight(span.kind, muted) {
            highlights.push((start..text.len(), style));
        }
    }
    let text = StyledText::new(text);
    if highlights.is_empty() {
        text
    } else {
        text.with_highlights(highlights)
    }
}

fn direction_glyph(thin: &str) -> &'static str {
    match thin {
        "↑" => "⬆",
        "↗" => "⬈",
        "→" => "➡",
        "↘" => "⬊",
        "↓" => "⬇",
        "↙" => "⬋",
        "←" => "⬅",
        "↖" => "⬉",
        _ => unreachable!("unexpected direction span: {thin:?}"),
    }
}

fn icon_word_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    let (_, first) = chars.next()?;
    if first.is_whitespace() {
        return None;
    }
    for (preceding, (index, ch)) in (1..).zip(chars) {
        if ch.is_whitespace() {
            return Some(index);
        }
        if preceding == 8 {
            return Some(first.len_utf8());
        }
    }
    Some(text.len())
}

pub(super) fn rich_line(
    spans: Vec<Span>,
    muted: bool,
    sub: bool,
    icons: &IconSet,
    theme: &Theme,
    scale: f32,
) -> Div {
    let font_size = f32::from(theme.font_size) - if sub { 2. } else { 0. };
    let line_height = px(font_size * (LINE_HEIGHT / FONT_SIZE), scale);
    let row = div()
        .min_w_0()
        .when(muted, |row| row.opacity(0.55))
        .when(sub, |row| {
            row.text_size(px(font_size, scale)).line_height(line_height)
        })
        .text_color(if muted { MUTED_TEXT } else { TEXT });
    let is_inline = |span: &Span| {
        matches!(
            span.kind,
            SpanKind::Key | SpanKind::Direction | SpanKind::Icon(_)
        )
    };
    let Some(first_inline) = spans.iter().position(is_inline) else {
        return row.child(styled_run(spans.into_iter(), muted));
    };
    let keep_text_spacing = spans[first_inline..]
        .iter()
        .any(|span| matches!(span.kind, SpanKind::Direction | SpanKind::Icon(_)));
    let gap = if keep_text_spacing {
        Pixels::ZERO
    } else {
        theme.px(4., scale)
    };
    let mut row = row.flex().flex_wrap().items_center().gap_x(gap);
    let mut spans = spans.into_iter().peekable();
    while let Some(next) = spans.peek() {
        match next.kind {
            SpanKind::Key => {
                let key = keycap(spans.next().unwrap().text, theme, scale);
                row = row.child(if keep_text_spacing {
                    key.mx(theme.px(2., scale))
                } else {
                    key
                });
            }
            SpanKind::Direction => {
                let arrow = spans.next().unwrap();
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .font_family(SYMBOL_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_color(span_color(SpanKind::Direction))
                        .child(direction_glyph(&arrow.text)),
                );
            }
            SpanKind::Icon(icon) => {
                spans.next();
                let Some(image) = icons.inline(icon, line_height) else {
                    continue;
                };
                let image = image.mr(theme.px(2., scale));
                if let Some(span) = spans.peek_mut().filter(|span| !is_inline(span))
                    && let Some(end) = icon_word_end(&span.text)
                {
                    let mut word = StyledText::new(&span.text[..end]);
                    if let Some(style) = span_highlight(span.kind, muted) {
                        word = word.with_highlights([(0..end, style)]);
                    }
                    if end == span.text.len() {
                        spans.next();
                    } else {
                        span.text.replace_range(..end, "");
                    }
                    row = row.child(
                        div()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .max_w_full()
                            .child(image)
                            .child(div().min_w_0().child(word)),
                    );
                } else {
                    row = row.child(image);
                }
            }
            _ => {
                let run = std::iter::from_fn(|| spans.next_if(|span| !is_inline(span)));
                row = row.child(div().min_w_0().child(styled_run(run, muted)));
            }
        }
    }
    row
}

#[cfg(test)]
mod tests {
    use super::{Theme, direction_glyph, icon_word_end};

    #[test]
    fn accent_fill_keeps_overlay_opacity() {
        for overlay_opacity in [20, 65, 100] {
            let theme = Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity,
            };
            for amount in [0.12, 0.22] {
                let fill = theme.accent_fill(amount);
                assert_eq!(fill.a, theme.background().a, "{overlay_opacity} {amount}");
                assert!(fill.g > theme.background().g);
            }
        }
    }

    #[test]
    fn direction_glyph_preserves_all_eight_headings() {
        for (thin, bold) in [
            ("↑", "⬆"),
            ("↗", "⬈"),
            ("→", "➡"),
            ("↘", "⬊"),
            ("↓", "⬇"),
            ("↙", "⬋"),
            ("←", "⬅"),
            ("↖", "⬉"),
        ] {
            assert_eq!(direction_glyph(thin), bold);
        }
    }

    #[test]
    fn icon_word_ends_at_first_whitespace() {
        assert_eq!(icon_word_end("Go there"), Some(2));
        assert_eq!(icon_word_end("Go"), Some(2));
        assert_eq!(icon_word_end(" Go"), None);
        assert_eq!(icon_word_end(""), None);
    }

    #[test]
    fn long_icon_word_binds_only_its_first_character() {
        assert_eq!(icon_word_end("abcdefghijklmnop"), Some(1));
        assert_eq!(icon_word_end("abcdefghi next"), Some(1));
    }

    #[test]
    fn eight_character_icon_word_binds_in_full() {
        assert_eq!(icon_word_end("abcdefgh next"), Some(8));
        assert_eq!(icon_word_end("abcdefgh"), Some(8));
    }

    #[test]
    fn icon_word_counts_hangul_scalars_but_returns_byte_positions() {
        assert_eq!(icon_word_end("약품 상자"), Some("약품".len()));
        assert_eq!(
            icon_word_end("가나다라마바사아 다음"),
            Some("가나다라마바사아".len())
        );
        assert_eq!(icon_word_end("가나다라마바사아자"), Some("가".len()));
    }

    #[test]
    fn serif_fallbacks_follow_selected_family() {
        let make = |name: &str| {
            Theme {
                font_family: name.to_owned().into(),
                font_size: 14,
                overlay_opacity: 100,
            }
            .font()
        };
        for name in ["Georgia", "Batang", "Noto Serif KR"] {
            let selected = make(name);
            assert_eq!(selected.family.as_ref(), name);
            let fallbacks = selected.fallbacks.unwrap();
            assert!(fallbacks.fallback_list().iter().any(|f| f == "바탕"));
            assert!(!fallbacks.fallback_list().iter().any(|f| f == name));
        }
        for name in ["Malgun Gothic", "Microsoft Sans Serif", "Sans-Serif"] {
            assert!(make(name).fallbacks.is_none(), "{name}");
        }
    }
}
