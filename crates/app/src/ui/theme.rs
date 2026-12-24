use exile_core::{
    datapack::GemColor,
    guide::SpanKind,
    settings::{OverlayFontSizes, OverlayKind, OverlayOpacities},
};
use gpui::{Global, Pixels, Rgba, SharedString};

pub(super) const fn color(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.,
        g: ((hex >> 8) & 0xff) as f32 / 255.,
        b: (hex & 0xff) as f32 / 255.,
        a: 1.,
    }
}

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
pub const FILL_STRONG: Rgba = Rgba { a: 0.10, ..BONE };
pub const BORDER: Rgba = LINE_STRONG;

// 색만 보고 뜻을 알 수 있게, 아래 역할 밖에서는 해당 색을 쓰지 않는다.
// 기록·비교 수치(최고 기록, 목표 대비 등)는 색 없이 밝기(BONE/TEXT/MUTED/DIM)로만 구분한다.

/// 선택(라임): 고른 탭·행·칩, 현재 위치, 켜진 토글. 이 밖에는 쓰지 않는다.
pub const ACCENT: Rgba = color(0x4CD44C);
pub const ACCENT_TEXT: Rgba = color(0x74E074);
pub const ACCENT_BG: Rgba = Rgba { a: 0.12, ..ACCENT };
pub const ACCENT_BORDER: Rgba = Rgba { a: 0.55, ..ACCENT };
/// 설정 창에서 고른 칩과 묶음 칸의 면.
pub const SETTINGS_SELECTED: Rgba = Rgba { a: 0.18, ..ACCENT };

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

pub const SCROLL_TRACK: Rgba = Rgba {
    a: 0x48 as f32 / 255.,
    ..INK
};
pub const SCROLL_THUMB: Rgba = Rgba {
    a: 0xbb as f32 / 255.,
    ..color(0x6E7580)
};

pub(super) const SETTINGS_BACKGROUND: Rgba = SLAB;
pub(super) const SETTINGS_CHROME: Rgba = color(0x0A0A0A);
pub(super) const SETTINGS_CARD: Rgba = SLAB;
pub(super) const SETTINGS_CARD_BORDER: Rgba = LINE;
pub(super) const SETTINGS_DIVIDER: Rgba = LINE;
/// 글자를 치는 칸. 누르는 것은 면으로, 치는 것은 가는 테두리로 구분한다(R2).
pub(super) const SETTINGS_INSET: Rgba = color(0x0B0C0D);
pub(super) const SETTINGS_INSET_BORDER: Rgba = LINE;
/// 포커스는 초록이 아니라 밝은 회색이다(R5).
pub const FOCUS_BORDER: Rgba = color(0xA9ACB1);
pub(super) const SETTINGS_FOCUS: Rgba = color(0x17191C);
/// 받지 않은 키를 보이는 단축키 칸.
pub(super) const SETTINGS_REFUSED: Rgba = color(0x1D1212);
pub(super) const SETTINGS_TITLE: Rgba = BONE;
pub(super) const SETTINGS_BODY_TEXT: Rgba = TEXT;
pub(super) const SETTINGS_LABEL: Rgba = MUTED_TEXT;
pub(super) const SETTINGS_PLACEHOLDER: Rgba = DIM_TEXT;
pub(super) const SETTINGS_ACCENT: Rgba = ACCENT;
pub(super) const SETTINGS_ACCENT_TEXT: Rgba = ACCENT_TEXT;
pub(super) const SETTINGS_GOLD_RULE: Rgba = LINE;
pub(super) const SETTINGS_EMBER: Rgba = color(0x9E4A4A);
pub(super) const SETTINGS_CHOICE: Rgba = color(0x1C1C1C);
pub(super) const SETTINGS_KEY_BACKGROUND: Rgba = color(0x1A1A1A);
pub(super) const SETTINGS_KEY_BORDER: Rgba = color(0x3A3A3A);
pub(super) const SETTINGS_DISABLED_TEXT: Rgba = DIM_TEXT;
pub(super) const SETTINGS_CONTROL_BORDER: Rgba = LINE_STRONG;
pub(super) const SETTINGS_ERROR: Rgba = DANGER_TEXT;
pub(super) const SETTINGS_CRITICAL: Rgba = DANGER;
pub(super) const SETTINGS_CAUTION: Rgba = WARNING;
pub(super) const SETTINGS_INFO: Rgba = INFO;
pub(super) const SETTINGS_SAFE: Rgba = DIM_TEXT;
/// 떠 있는 목록의 바탕.
pub(super) const SETTINGS_POPUP: Rgba = color(0x1A1D20);
/// 부품을 담는 상자. 누르는 것보다 어둡다.
pub(super) const SETTINGS_BOX: Rgba = color(0x0E0F11);
/// 누르는 것의 면: 평소와 포인터 아래(R2).
pub const SETTINGS_CONTROL: Rgba = color(0x212428);
pub(super) const SETTINGS_CONTROL_HOVER: Rgba = color(0x2C3035);
pub(super) const SETTINGS_SELECTED_HOVER: Rgba = color(0x2A2A2A);
pub(super) const SETTINGS_GAP: f32 = 6.;
pub(super) const SETTINGS_GROUP_GAP: f32 = 16.;
pub(super) const SETTINGS_CONTROL_HEIGHT: f32 = 28.;
pub(super) const SETTINGS_FIELD_PADDING: f32 = 8.;
pub(super) const MENU_WIDTH: f32 = 248.;
/// 설정 줄의 이름 입력칸과 거기서 뜨는 목록.
pub(crate) const SETTINGS_FIELD_WIDTH: f32 = 220.;
pub(super) const MENU_EDGE_MARGIN: f32 = 8.;
/// 상류 시세 흐름 막대: 마지막 날, 오름, 내림.
pub const STASH_TREND_LAST: Rgba = color(0xB266FF);
pub const STASH_TREND_UP: Rgba = color(0x00FF00);
pub const STASH_TREND_DOWN: Rgba = color(0xFF0000);
pub const STASH_WHITE: Rgba = color(0xFFFFFF);
/// 시세 없는 칸의 흐린 회색 배지: 바탕과 글자.
pub const STASH_NO_PRICE_FILL: Rgba = color(0x5A5A5A);
pub const STASH_NO_PRICE_TEXT: Rgba = color(0xD0D0D0);
/// 원본 Exile-UI의 빠른 메모처럼 흰 바탕에 빨간 글자.
/// 메모에서 바로 고르는 글자색. 검은 바탕에서 읽히는 밝기로 골랐다.
pub const NOTE_TEXT_COLORS: [u32; 8] = [
    0xFF5555, 0xFF9933, 0xFFE04D, 0x55DD55, 0x55CCFF, 0x7799FF, 0xCC77FF, 0xAAAAAA,
];
/// 메모에서 바로 고르는 배경색. 밝은 글자가 읽히게 어둡다.
pub const NOTE_BACKGROUNDS: [u32; 8] = [
    0x4A1515, 0x4A3010, 0x45400F, 0x143D1C, 0x103A45, 0x14264D, 0x35184D, 0x333333,
];
pub const QUICK_NOTE_TEXT: Rgba = color(0xFF0000);
pub const QUICK_NOTE_BACKGROUND: Rgba = color(0xFFFFFF);
/// 흰 바탕의 빠른 메모 입력칸에 쓰는 안내 글자.
pub const QUICK_NOTE_HINT: Rgba = color(0x606060);
pub const TREE_KEEP: Rgba = BONE;
pub const TREE_ADD: Rgba = color(0x7EB589);
pub const TREE_REMOVE: Rgba = DANGER;
/// 미궁 나침반 단추의 바탕: 그림 없음, 그림만 있음, 위치를 따라감.
pub const LAB_MISSING: Rgba = color(0xB73737);
pub const LAB_IMAGE_ONLY: Rgba = color(0xB88716);
pub const LAB_TRACKING: Rgba = color(0x287B40);
/// 미궁 지도에서 지금 있는 방과 지나온 방.
pub const LAB_CURRENT: Rgba = Rgba {
    a: 0xB8 as f32 / 255.,
    ..color(0x8F45EE)
};
pub const LAB_VISITED: Rgba = Rgba {
    a: 0xA8 as f32 / 255.,
    ..color(0x33BD64)
};
pub const FONT_FAMILY: &str = "Malgun Gothic";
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
    pub const PINNED: &str = "◆";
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
pub(super) const STAT_VALUE_SIZE: f32 = 24.;
pub(crate) const LINE_HEIGHT: f32 = FONT_SIZE * 1.35;
pub const BUTTON_HEIGHT: f32 = 26.;
/// 필터 칩의 높이. 칩과 한 줄에 서는 단추도 이 높이를 쓴다.
pub const CHIP_HEIGHT: f32 = 22.;
pub(super) const OVERLAY_HEADER_HEIGHT: f32 = 30.;
pub const PADDING: f32 = 7.;
pub(super) const PANEL_PADDING_Y: f32 = 7.;
pub const GAP: f32 = 8.;
pub const BORDER_WIDTH: f32 = 1.;
/// 크기를 직접 읽지 않는다. [`radius`]를 쓴다.
const RADIUS: f32 = 2.;
pub(super) const TOAST_BAR_W: f32 = 4.;
pub(super) const TOAST_ICON: f32 = 32.;
pub(super) const LIFE_BAR_H: f32 = 2.;

#[derive(Clone)]
pub struct Theme {
    pub font_family: SharedString,
    pub font_size: u8,
    pub overlay_opacity: u8,
    pub overlay_opacities: OverlayOpacities,
    pub overlay_font_sizes: OverlayFontSizes,
}

/// 전체 글자 크기와 오버레이별 글자 크기. 창 크기는 창이 그리는 글자 크기로 정해야 한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontSizes {
    pub global: u8,
    pub overlays: OverlayFontSizes,
}

impl FontSizes {
    pub fn of(&self, kind: OverlayKind) -> u8 {
        self.overlays.get(kind).unwrap_or(self.global)
    }
}

impl Global for Theme {}

/// 성유·감정 등급 색. 상류 `anoints.ahk`의 `RGBs`와 같다.
pub(crate) fn oil_colors(game: exile_core::game::Game) -> &'static [u32] {
    use exile_core::game::Game;
    match game {
        Game::Poe1 => &[
            0xffffff, 0x663300, 0xff8000, 0x00ff00, 0x00ffff, 0x0000ff, 0x800080, 0xff00ff,
            0xff0000, 0x000000, 0x579dc0, 0x808080, 0xffd700, 0xffc0cb,
        ],
        Game::Poe2 => &[
            0x800000, 0x990099, 0xcc6600, 0x999900, 0x008000, 0x344a00, 0x20367c, 0x4c0099,
            0x505050, 0xc0c0c0, 0xc0c0c0, 0xc0c0c0, 0xc0c0c0,
        ],
    }
}

#[cfg(test)]
pub(crate) fn install_test_theme(app: &gpui::TestAppContext, family: &'static str, size: u8) {
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: family.into(),
            font_size: size,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        });
    });
}

impl Theme {
    pub fn font_sizes(&self) -> FontSizes {
        FontSizes {
            global: self.font_size,
            overlays: self.overlay_font_sizes,
        }
    }

    pub fn for_overlay(&self, kind: OverlayKind) -> Theme {
        Theme {
            font_family: self.font_family.clone(),
            font_size: self.font_sizes().of(kind),
            overlay_opacity: self
                .overlay_opacities
                .get(kind)
                .unwrap_or(self.overlay_opacity),
            overlay_opacities: self.overlay_opacities,
            overlay_font_sizes: self.overlay_font_sizes,
        }
    }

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

    /// The overlay background with `amount` of `tint` mixed in, keeping the
    /// configured overlay opacity.
    pub fn tint(&self, tint: Rgba, amount: f32) -> Rgba {
        let background = self.background();
        Rgba {
            r: background.r + (tint.r - background.r) * amount,
            g: background.g + (tint.g - background.g) * amount,
            b: background.b + (tint.b - background.b) * amount,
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

/// 글자 크기를 따르는 길이 하나가 화면에서 차지하는 물리 px. GPUI는 길이마다 정수 px로 맞춘 뒤
/// (.5는 내림) 쌓으므로, 창 크기는 합을 올리지 말고 이 값을 더해 구한다.
pub(super) fn whole_px(base: f32, font_size: u8) -> u32 {
    (base * f32::from(font_size) / FONT_SIZE - 0.5).ceil() as u32
}

/// 물리 픽셀 1개(`BORDER_WIDTH`)에 해당하는 논리 선 굵기.
pub fn border_width(scale: f32) -> gpui::Pixels {
    px(BORDER_WIDTH, scale)
}

/// 모서리 반지름(R3). 글자 크기를 따르지 않는 물리 2px.
pub fn radius(scale: f32) -> gpui::Pixels {
    px(RADIUS, scale)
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

#[cfg(test)]
mod tests {
    use super::{OverlayKind, Theme};

    #[test]
    fn overlay_background_uses_its_override_or_global_opacity() {
        let mut theme = Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 75,
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        };
        assert_eq!(theme.for_overlay(OverlayKind::Guide).background().a, 0.75);
        theme.overlay_opacities.set(OverlayKind::Guide, Some(40));
        assert_eq!(theme.for_overlay(OverlayKind::Guide).background().a, 0.4);
        assert_eq!(theme.for_overlay(OverlayKind::Lab).background().a, 0.75);
    }

    #[test]
    fn overlay_text_uses_its_override_or_global_size() {
        let mut theme = Theme {
            font_family: super::FONT_FAMILY.into(),
            font_size: 14,
            overlay_opacity: 100,
            overlay_opacities: Default::default(),
            overlay_font_sizes: Default::default(),
        };
        theme.overlay_font_sizes.set(OverlayKind::Guide, Some(28));
        let guide = theme.for_overlay(OverlayKind::Guide);
        assert_eq!(guide.px(10., 1.), gpui::px(20.));
        assert_eq!(guide.font_size, theme.font_sizes().of(OverlayKind::Guide));
        assert_eq!(theme.for_overlay(OverlayKind::Lab).font_size, 14);
        theme.font_size = 20;
        assert_eq!(theme.for_overlay(OverlayKind::Lab).font_size, 20);
        assert_eq!(theme.for_overlay(OverlayKind::Guide).font_size, 28);
    }

    #[test]
    fn tint_keeps_overlay_opacity() {
        for overlay_opacity in [20, 65, 100] {
            let theme = Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity,
                overlay_opacities: Default::default(),
                overlay_font_sizes: Default::default(),
            };
            for amount in [0.12, 0.22] {
                for tint in [super::ACCENT, super::BONE] {
                    let fill = theme.tint(tint, amount);
                    assert_eq!(fill.a, theme.background().a, "{overlay_opacity} {amount}");
                    assert!(fill.g > theme.background().g);
                }
            }
        }
    }

    #[test]
    fn serif_fallbacks_follow_selected_family() {
        let make = |name: &str| {
            Theme {
                font_family: name.to_owned().into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
                overlay_font_sizes: Default::default(),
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
