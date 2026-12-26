use exile_core::{
    datapack::GemColor,
    guide::SpanKind,
    settings::{DisplaySettings, OverlayFontSizes, OverlayKind, OverlayOpacities, ThemePreset},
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub background: Rgba,
    pub bone: Rgba,
    pub text: Rgba,
    pub body_text: Rgba,
    pub muted_text: Rgba,
    pub dim_text: Rgba,
    pub line: Rgba,
    pub line_strong: Rgba,
    pub fill_strong: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    pub accent_bg: Rgba,
    pub accent_border: Rgba,
    pub settings_selected: Rgba,
    pub positive: Rgba,
    pub positive_text: Rgba,
    pub warning: Rgba,
    pub warning_text: Rgba,
    pub warning_bg: Rgba,
    pub warning_border: Rgba,
    pub xp_next_higher_text: Rgba,
    pub danger: Rgba,
    pub danger_text: Rgba,
    pub danger_bg: Rgba,
    pub danger_border: Rgba,
    pub info: Rgba,
    pub info_text: Rgba,
    pub scroll_track: Rgba,
    pub scroll_thumb: Rgba,
    pub settings_chrome: Rgba,
    pub settings_inset: Rgba,
    pub focus_border: Rgba,
    pub settings_focus: Rgba,
    pub settings_refused: Rgba,
    pub settings_choice: Rgba,
    pub settings_key_background: Rgba,
    pub settings_key_border: Rgba,
    pub settings_popup: Rgba,
    pub settings_box: Rgba,
    pub settings_control: Rgba,
    pub settings_control_hover: Rgba,
    pub settings_selected_hover: Rgba,
}

impl Palette {
    pub fn of(_preset: ThemePreset) -> Self {
        let background = color(0x000000);
        let bone = color(0xE2E4E7);
        let text = Rgba { a: 0.92, ..bone };
        let body_text = Rgba { a: 0.72, ..bone };
        let muted_text = Rgba { a: 0.62, ..bone };
        let dim_text = Rgba { a: 0.52, ..bone };
        let line = Rgba { a: 0.20, ..bone };
        let line_strong = Rgba { a: 0.36, ..bone };
        let fill_strong = Rgba { a: 0.10, ..bone };
        let accent = color(0x4CD44C);
        let accent_text = color(0x74E074);
        let accent_bg = Rgba { a: 0.12, ..accent };
        let accent_border = Rgba { a: 0.55, ..accent };
        let settings_selected = Rgba { a: 0.18, ..accent };
        let positive = color(0x5AA8F0);
        let positive_text = color(0x86BEF4);
        let warning = color(0xC4A870);
        let warning_text = color(0xD6BC88);
        let warning_bg = Rgba { a: 0.11, ..warning };
        let warning_border = Rgba { a: 0.30, ..warning };
        let xp_next_higher_text = color(0xE47AE4);
        let danger = color(0xCC6666);
        let danger_text = color(0xE29494);
        let danger_bg = Rgba { a: 0.12, ..danger };
        let danger_border = Rgba { a: 0.34, ..danger };
        let info = color(0x7FAAB5);
        let info_text = color(0x9CC0C9);
        let scroll_track = Rgba {
            a: 0x48 as f32 / 255.,
            ..background
        };
        let scroll_thumb = Rgba {
            a: 0xbb as f32 / 255.,
            ..color(0x6E7580)
        };
        let settings_chrome = color(0x0A0A0A);
        let settings_inset = color(0x0B0C0D);
        let focus_border = color(0xA9ACB1);
        let settings_focus = color(0x17191C);
        let settings_refused = color(0x1D1212);
        let settings_choice = color(0x1C1C1C);
        let settings_key_background = color(0x1A1A1A);
        let settings_key_border = color(0x3A3A3A);
        let settings_popup = color(0x1A1D20);
        let settings_box = color(0x0E0F11);
        let settings_control = color(0x212428);
        let settings_control_hover = color(0x2C3035);
        let settings_selected_hover = color(0x2A2A2A);
        Self {
            background,
            bone,
            text,
            body_text,
            muted_text,
            dim_text,
            line,
            line_strong,
            fill_strong,
            accent,
            accent_text,
            accent_bg,
            accent_border,
            settings_selected,
            positive,
            positive_text,
            warning,
            warning_text,
            warning_bg,
            warning_border,
            xp_next_higher_text,
            danger,
            danger_text,
            danger_bg,
            danger_border,
            info,
            info_text,
            scroll_track,
            scroll_thumb,
            settings_chrome,
            settings_inset,
            focus_border,
            settings_focus,
            settings_refused,
            settings_choice,
            settings_key_background,
            settings_key_border,
            settings_popup,
            settings_box,
            settings_control,
            settings_control_hover,
            settings_selected_hover,
        }
    }
}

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
pub const TREE_ADD: Rgba = color(0x7EB589);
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
    /// 앞의 것에서 뒤의 것으로.
    pub const ARROW: &str = "→";
    /// 방향키 네 개를 한 키캡에 적을 때.
    pub const ARROW_KEYS: &str = "↑↓←→";
    pub const SHIFT_ARROW_KEYS: &str = "Shift+↑↓←→";
    pub const ENTER: &str = "↵";
    /// 죽은 횟수.
    pub const DEATHS: &str = "†";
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
    /// 순서 바꾸기 손잡이.
    pub const GRIP: &str = "⋮⋮";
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
pub(super) const TOAST_BAR_W: f32 = 4.;
pub(super) const TOAST_ICON: f32 = 32.;
pub(super) const LIFE_BAR_H: f32 = 2.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Radius {
    Window,
    Card,
    Control,
    Key,
    /// 실제 높이를 받아 반경을 정하는 토글과 슬라이더 손잡이.
    Pill(Pixels),
}

#[derive(Clone)]
pub struct Theme {
    pub preset: ThemePreset,
    pub colors: Palette,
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
        cx.set_global(Theme::new(
            family.into(),
            &DisplaySettings {
                font_size: size,
                ..Default::default()
            },
        ));
    });
}

impl Theme {
    pub fn new(family: SharedString, ui: &DisplaySettings) -> Self {
        Self {
            preset: ui.theme_preset,
            colors: Palette::of(ui.theme_preset),
            font_family: family,
            font_size: ui.font_size,
            overlay_opacity: ui.overlay_opacity,
            overlay_opacities: ui.overlay_opacities,
            overlay_font_sizes: ui.overlay_font_sizes,
        }
    }

    pub fn font_sizes(&self) -> FontSizes {
        FontSizes {
            global: self.font_size,
            overlays: self.overlay_font_sizes,
        }
    }

    pub fn for_overlay(&self, kind: OverlayKind) -> Theme {
        Self {
            font_size: self.font_sizes().of(kind),
            overlay_opacity: self
                .overlay_opacities
                .get(kind)
                .unwrap_or(self.overlay_opacity),
            ..self.clone()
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
            ..self.colors.background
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

    pub fn radius(&self, _step: Radius, scale: f32) -> Pixels {
        px(2., scale)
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

impl Theme {
    pub fn span_color(&self, kind: SpanKind) -> Rgba {
        match kind {
            SpanKind::Plain
            | SpanKind::Key
            | SpanKind::Icon(_)
            | SpanKind::Gem(GemColor::White) => self.colors.text,
            SpanKind::Muted => self.colors.muted_text,
            SpanKind::Area => color(0xDFBC8A),
            SpanKind::Quest => color(0xDFC978),
            SpanKind::QuestItem => color(0x7EB589),
            SpanKind::Hint => color(0x7FAAB5),
            SpanKind::Npc => self.colors.bone,
            SpanKind::Monster => color(0xDE9664),
            SpanKind::Buy => color(0xC28FE0),
            SpanKind::Direction => color(0xDFBC8A),
            SpanKind::Gem(GemColor::Str) => color(0xD96D66),
            SpanKind::Gem(GemColor::Dex) => color(0x74C482),
            SpanKind::Gem(GemColor::Int) => color(0x7DA8E8),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DisplaySettings, OverlayKind, Theme};

    #[test]
    fn overlay_background_uses_its_override_or_global_opacity() {
        let mut theme = Theme::new(
            "Malgun Gothic".into(),
            &DisplaySettings {
                overlay_opacity: 75,
                ..Default::default()
            },
        );
        assert_eq!(theme.for_overlay(OverlayKind::Guide).background().a, 0.75);
        theme.overlay_opacities.set(OverlayKind::Guide, Some(40));
        assert_eq!(theme.for_overlay(OverlayKind::Guide).background().a, 0.4);
        assert_eq!(theme.for_overlay(OverlayKind::Lab).background().a, 0.75);
    }

    #[test]
    fn overlay_text_uses_its_override_or_global_size() {
        let mut theme = Theme::new(super::FONT_FAMILY.into(), &Default::default());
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
            let theme = Theme::new(
                "Malgun Gothic".into(),
                &DisplaySettings {
                    overlay_opacity,
                    ..Default::default()
                },
            );
            for amount in [0.12, 0.22] {
                for tint in [theme.colors.accent, theme.colors.bone] {
                    let fill = theme.tint(tint, amount);
                    assert_eq!(fill.a, theme.background().a, "{overlay_opacity} {amount}");
                    assert!(fill.g > theme.background().g);
                }
            }
        }
    }

    #[test]
    fn serif_fallbacks_follow_selected_family() {
        let make = |name: &str| Theme::new(name.to_owned().into(), &Default::default()).font();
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
