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
    /// 반투명 게임 패널에 그리는 글자의 최소 휘도. 불투명한 설정 창은 원색을 쓴다.
    overlay_minimum: Option<f32>,
    /// 게임 위에서 합성하기 전의 바탕. 설정 창은 불투명한 settings_chrome을 쓴다.
    pub background: Rgba,
    pub text: Rgba,
    pub muted_text: Rgba,
    pub line: Rgba,
    pub line_strong: Rgba,
    pub fill_strong: Rgba,
    /// 선택, 현재 위치, 켜진 토글과 주 동작에 쓰는 프리셋 강조색.
    pub accent: Rgba,
    /// 밝은 강조 면 위의 어두운 글자. 오버레이 전경 보정에서 제외한다.
    pub on_accent: Rgba,
    pub accent_text: Rgba,
    pub accent_bg: Rgba,
    pub accent_border: Rgba,
    pub settings_selected: Rgba,
    /// 진행·성공·맵 기준 달성은 파랑, 주의·기준 미달은 황색으로 유지한다.
    pub positive: Rgba,
    pub positive_text: Rgba,
    /// 이번 세션 평균보다 빠른 맵 기록은 초록, 느린 기록은 황색으로 구분한다.
    pub faster_text: Rgba,
    pub slower_text: Rgba,
    pub warning: Rgba,
    pub warning_text: Rgba,
    pub warning_bg: Rgba,
    pub warning_border: Rgba,
    /// 다음 목표 지역이 더 높은 저레벨 경험치 경고.
    pub xp_next_higher_text: Rgba,
    /// 오류·치명·삭제 표시. 선택 상태와 구별한다.
    pub danger: Rgba,
    pub danger_text: Rgba,
    pub danger_bg: Rgba,
    pub danger_border: Rgba,
    /// 별도 조치가 필요 없는 안내와 알림.
    pub info: Rgba,
    pub info_text: Rgba,
    pub scroll_track: Rgba,
    pub scroll_thumb: Rgba,
    pub settings_chrome: Rgba,
    pub settings_inset: Rgba,
    pub settings_warning: Rgba,
    pub focus_border: Rgba,
    pub settings_focus: Rgba,
    pub settings_refused: Rgba,
    pub settings_key_background: Rgba,
    pub settings_key_border: Rgba,
    pub settings_popup: Rgba,
    pub settings_box: Rgba,
    pub settings_control: Rgba,
    pub settings_control_hover: Rgba,
    pub settings_selected_hover: Rgba,
}

fn opacity(rgb: Rgba, a: f32) -> Rgba {
    Rgba { a, ..rgb }
}

fn luminance(c: Rgba) -> f32 {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

/// 밝은 글자는 게임 화면이 흰색일 때 가장 읽기 어렵다.
fn min_luminance(bg: Rgba) -> f32 {
    // 투명 창에서 알파와 알파를 곱한 RGB를 각각 8비트로 반올림한다.
    // 흰 배경 위에서는 두 오차가 같은 방향으로 더해져 한 단계 밝아질 수 있다.
    let over_white = |v: f32| (v * bg.a + (1. - bg.a) + 1. / 255.).min(1.);
    let backing = Rgba {
        r: over_white(bg.r),
        g: over_white(bg.g),
        b: over_white(bg.b),
        a: 1.,
    };
    4.5 * (luminance(backing) + 0.05) - 0.05
}

fn brighten(fg: Rgba, minimum: f32) -> Rgba {
    // 전경은 8비트로 내림해도 읽을 수 있는 밝기까지만 보정한다.
    let ink = |c: Rgba| {
        let lower = |v: f32| (v * 255.).floor() / 255.;
        luminance(Rgba {
            r: lower(c.r),
            g: lower(c.g),
            b: lower(c.b),
            ..c
        })
    };
    if ink(fg) >= minimum {
        return fg;
    }
    let mix = |a: f32| Rgba {
        r: fg.r + (1. - fg.r) * a,
        g: fg.g + (1. - fg.g) * a,
        b: fg.b + (1. - fg.b) * a,
        ..fg
    };
    let (mut low, mut high) = (0., 1.);
    for _ in 0..10 {
        let mid = (low + high) * 0.5;
        if ink(mix(mid)) < minimum {
            low = mid;
        } else {
            high = mid;
        }
    }
    mix(high)
}

const GOLD: u32 = 0xD6AE5A;
const ON_GOLD: u32 = 0x171107;

impl Palette {
    pub fn of(preset: ThemePreset) -> Self {
        let pick = |carbon, obsidian| {
            color(match preset {
                ThemePreset::Carbon => carbon,
                ThemePreset::Obsidian => obsidian,
            })
        };
        let accent = pick(0xF4F4F5, GOLD);
        // 흰 게임 화면 위 88%에서도 힘 젬 원색의 대비를 지킨다.
        let background = pick(0x08090B, 0x090807);
        let ink = pick(0xF4F4F5, 0xF5EEE1);
        let dim = pick(0xA6A9B0, 0xB5A994);
        let card = pick(0x16171A, 0x171513);
        let raised = pick(0x222429, 0x25211C);
        let hover = pick(0x2E3036, 0x332D25);
        let tint = pick(0xFFFFFF, GOLD);
        let (line, focus, selected) = match preset {
            ThemePreset::Carbon => (0.16, 0.4, 0.12),
            ThemePreset::Obsidian => (0.30, 0.65, 0.16),
        };
        // 게임 정보의 의미색은 프리셋 전환과 무관하다.
        let warning = color(0xC4A870);
        let danger = color(0xCC6666);
        Self {
            overlay_minimum: None,
            background,
            text: ink,
            muted_text: dim,
            line: opacity(tint, 0.10),
            line_strong: opacity(tint, line),
            fill_strong: opacity(tint, 0.10),
            accent,
            on_accent: pick(0x0E0F11, ON_GOLD),
            accent_text: accent,
            accent_bg: opacity(tint, selected),
            accent_border: opacity(tint, 0.55),
            settings_selected: opacity(tint, selected),
            positive: color(0x5AA8F0),
            positive_text: color(0x86BEF4),
            faster_text: pick(0x5FD39A, 0x83C98F),
            slower_text: pick(0xF2B84B, 0xF0B552),
            warning,
            warning_text: color(0xD6BC88),
            warning_bg: opacity(warning, 0.11),
            warning_border: opacity(warning, 0.30),
            xp_next_higher_text: color(0xE47AE4),
            danger,
            danger_text: color(0xE29494),
            danger_bg: opacity(danger, 0.12),
            danger_border: opacity(danger, 0.34),
            info: color(0x7FAAB5),
            info_text: color(0x9CC0C9),
            scroll_track: raised,
            scroll_thumb: dim,
            settings_chrome: pick(0x0E0F11, 0x0D0C0B),
            settings_inset: pick(0x0A0B0C, 0x090807),
            settings_warning: pick(0xF2B84B, 0xF0B552),
            focus_border: opacity(tint, focus),
            settings_focus: raised,
            settings_refused: pick(0x261618, 0x261712),
            settings_key_background: raised,
            settings_key_border: opacity(tint, line),
            settings_popup: card,
            settings_box: card,
            settings_control: raised,
            settings_control_hover: hover,
            settings_selected_hover: opacity(tint, selected + 0.04),
        }
    }

    pub(super) fn overlay_foreground(&self, fg: Rgba) -> Rgba {
        self.overlay_minimum
            .map_or(fg, |minimum| brighten(fg, minimum))
    }

    fn over_game(mut self, percent: u8) -> Self {
        if (60..88).contains(&percent) {
            let alpha = f32::from(percent) / 100.;
            let minimum = min_luminance(opacity(self.background, alpha));
            self.overlay_minimum = Some(minimum);
            for fill in [&mut self.fill_strong, &mut self.warning_bg] {
                *fill = opacity(self.background.blend(*fill), alpha);
            }
            for fg in [
                &mut self.text,
                &mut self.muted_text,
                &mut self.accent_text,
                &mut self.positive_text,
                &mut self.faster_text,
                &mut self.slower_text,
                &mut self.warning_text,
                &mut self.xp_next_higher_text,
                &mut self.danger_text,
                &mut self.info_text,
            ] {
                *fg = brighten(*fg, minimum);
            }
        }
        self
    }
}

pub(super) const SETTINGS_GAP: f32 = 6.;
pub(super) const SETTINGS_GROUP_GAP: f32 = 14.;
pub(crate) const SETTINGS_SELECT_WIDTH: f32 = 250.;
pub(crate) const BUTTON_PADDING_X: f32 = 9.;
pub(super) const SETTINGS_CONTROL_HEIGHT: f32 = 28.;
pub(super) const SETTINGS_FIELD_PADDING: f32 = 8.;
pub(super) const MENU_WIDTH: f32 = 248.;
/// 설정 줄의 이름 입력칸과 거기서 뜨는 목록.
pub(crate) const SETTINGS_FIELD_WIDTH: f32 = 220.;
pub(super) const MENU_EDGE_MARGIN: f32 = 8.;
/// 불투명도 미리보기에서 게임의 어두운 장면과 밝은 장면을 나타낸다.
pub(super) const PREVIEW_DARK: Rgba = color(0x3A3D43);
pub(super) const PREVIEW_LIGHT: Rgba = color(0xF2F2F2);

/// 메모에서 바로 고르는 글자색. 검은 바탕에서 읽히는 밝기로 골랐다.
pub const NOTE_TEXT_COLORS: [u32; 8] = [
    0xFF5555, 0xFF9933, 0xFFE04D, 0x55DD55, 0x55CCFF, 0x7799FF, 0xCC77FF, 0xAAAAAA,
];
/// 메모에서 바로 고르는 배경색. 밝은 글자가 읽히게 어둡다.
pub const NOTE_BACKGROUNDS: [u32; 8] = [
    0x4A1515, 0x4A3010, 0x45400F, 0x143D1C, 0x103A45, 0x14264D, 0x35184D, 0x333333,
];
/// 원본 Exile-UI의 퀵메모처럼 흰 바탕에 빨간 글자.
pub const QUICK_NOTE_TEXT: Rgba = color(0xD00000);
pub const QUICK_NOTE_BACKGROUND: Rgba = color(0xFFFFFF);
/// 흰 바탕의 퀵메모 입력칸에 쓰는 안내 글자.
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

/// 문장 안에서 쓰는 부호와 키 이름. 버튼 그림은 widgets::Icon을 쓴다.
pub mod glyph {
    pub const ARROW: &str = "→";
    pub const ARROW_KEYS: &str = "↑↓←→";
    pub const SHIFT_ARROW_KEYS: &str = "Shift+↑↓←→";
    pub const MINUS: &str = "−";
    pub const PLUS: &str = "+";
}
/// 짧은 설명, 배지와 키캡.
pub const TEXT_SUB: f32 = 12.;
/// 본문 글자 크기와 창 배율의 기준.
pub const FONT_SIZE: f32 = 14.;
/// 제목과 주요 통계값.
pub const TEXT_HEAD: f32 = 16.;
pub(super) const TIMER_TEXT_SIZE: f32 = 36.;
pub(crate) const LINE_HEIGHT: f32 = FONT_SIZE * 1.35;
pub const BUTTON_HEIGHT: f32 = 26.;
/// 필터 칩의 높이. 칩과 한 줄에 서는 단추도 이 높이를 쓴다.
pub const CHIP_HEIGHT: f32 = 26.;
pub(super) const OVERLAY_HEADER_HEIGHT: f32 = 32.;
pub(super) const TITLE_INSET: f32 = 14.;
pub const PADDING: f32 = 7.;
pub(super) const PANEL_PADDING_Y: f32 = 7.;
pub const GAP: f32 = 8.;
pub const BORDER_WIDTH: f32 = 1.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Radius {
    Window,
    Card,
    Control,
    Key,
    /// 실제 높이를 받아 반경을 정하는 토글과 슬라이더 손잡이.
    Pill(Pixels),
    Knob(Pixels),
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

    pub(crate) fn for_game(&self, overlay_opacity: u8) -> Theme {
        Self {
            colors: Palette::of(self.preset).over_game(overlay_opacity),
            overlay_opacity,
            ..self.clone()
        }
    }

    pub fn for_overlay(&self, kind: OverlayKind) -> Theme {
        let overlay_opacity = self
            .overlay_opacities
            .get(kind)
            .unwrap_or(self.overlay_opacity);
        Self {
            font_size: self.font_sizes().of(kind),
            ..self.for_game(overlay_opacity)
        }
    }

    pub(crate) fn opaque(self) -> Theme {
        Self {
            overlay_opacity: 100,
            ..self
        }
    }

    pub(crate) fn font(&self) -> gpui::Font {
        static TABULAR_DIGITS: std::sync::LazyLock<gpui::FontFeatures> =
            std::sync::LazyLock::new(|| {
                const TNUM: gpui::FontFeatureTag = gpui::FontFeatureTag::expect_valid(*b"tnum");
                gpui::FontFeatures::new([(TNUM, 1)])
            });
        let mut font = gpui::font(self.font_family.clone());
        font.features = TABULAR_DIGITS.clone();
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
    pub(super) fn stash_badge(&self, text: Option<u32>, fill: Option<u32>) -> (Rgba, Rgba) {
        self.badge_pair(text, fill, self.colors.text, self.colors.settings_control)
    }

    pub(super) fn stash_bookmark(&self, text: Option<u32>, fill: Option<u32>) -> (Rgba, Rgba) {
        self.badge_pair(text, fill, color(ON_GOLD), color(GOLD))
    }

    fn badge_pair(
        &self,
        text: Option<u32>,
        fill: Option<u32>,
        ink: Rgba,
        surface: Rgba,
    ) -> (Rgba, Rgba) {
        let mut alpha = self.background().a;
        // 테마 배지는 검은 화면의 금색과 흰 화면의 어두운 바탕 모두 글자 대비를 지킨다.
        if text.is_none() && fill.is_none() && alpha >= 0.6 {
            alpha = alpha.max(0.72);
        }
        (
            text.map_or(ink, color),
            opacity(fill.map_or(surface, color), alpha),
        )
    }

    pub fn background(&self) -> Rgba {
        // 흰 게임 화면에서 설정 창과 같은 바탕으로 힘 젬 원색의 4.5:1을 지키는 하한은 90%다.
        let surface = if self.overlay_opacity >= 90 {
            self.colors.settings_chrome
        } else {
            self.colors.background
        };
        opacity(
            surface,
            f32::from(self.overlay_opacity.clamp(20, 100)) / 100.,
        )
    }

    /// 흰 바탕이 60%보다 투명할 때 글자 아래만 보강한다.
    pub(super) fn quick_note_backing(&self) -> Rgba {
        let alpha = self.background().a;
        if alpha >= 0.6 {
            return gpui::transparent_black().into();
        }
        opacity(QUICK_NOTE_BACKGROUND, (0.6 - alpha) / (1. - alpha))
    }

    /// 흰 메모 바탕에 검은 게임 화면이 비칠수록 글자도 어둡게 한다. 불투명도 60%에서 원색 밝기의 절반이다.
    pub(super) fn quick_note_ink(&self, ink: Rgba) -> Rgba {
        let amount = ((1. - self.background().a) * 1.25).min(0.5);
        ink.blend(opacity(color(0), amount))
    }

    /// 맵 기록과 보관함 상세에서 뒤쪽의 숫자와 글자가 섞이지 않도록 불투명도를 확보한다.
    pub(super) fn history_surface(&self) -> (Self, Rgba) {
        let base = self.background();
        if base.a >= 0.88 {
            return (self.clone(), gpui::transparent_black().into());
        }
        // 두 면을 합성한 뒤 게임 화면이 12%만 비치도록 한다.
        let layer = Rgba {
            a: 1. - 0.12 / (1. - base.a),
            ..base
        };
        (self.for_game(88), layer)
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

    pub fn radius(&self, step: Radius, scale: f32) -> Pixels {
        let (carbon, obsidian) = match step {
            Radius::Window => (16., 6.),
            Radius::Card => (12., 5.),
            Radius::Control => (8., 4.),
            Radius::Key => (6., 3.),
            Radius::Knob(height) => {
                return match self.preset {
                    ThemePreset::Carbon => height * 0.5,
                    ThemePreset::Obsidian => self.px(2., scale),
                };
            }
            Radius::Pill(height) => {
                return match self.preset {
                    ThemePreset::Carbon => height * 0.5,
                    ThemePreset::Obsidian => self.px(4., scale),
                };
            }
        };
        self.px(
            match self.preset {
                ThemePreset::Carbon => carbon,
                ThemePreset::Obsidian => obsidian,
            },
            scale,
        )
    }

    pub(super) fn over_white(&self) -> Rgba {
        color(0xFFFFFF).blend(self.background())
    }

    pub(crate) fn fg_on(&self, bg: Rgba, fg: Rgba) -> Rgba {
        if (60..88).contains(&self.overlay_opacity) {
            brighten(fg, min_luminance(bg))
        } else {
            fg
        }
    }

    pub fn px(&self, base: f32, scale: f32) -> Pixels {
        px(base * f32::from(self.font_size) / FONT_SIZE, scale)
    }
}

pub fn px(physical: f32, scale: f32) -> gpui::Pixels {
    gpui::px(exile_core::geometry::physical_to_logical(physical, scale))
}

pub(crate) fn ceil_px(base: u32, font_size: u8) -> u32 {
    (base * u32::from(font_size)).div_ceil(FONT_SIZE as u32)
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
        let fg = match kind {
            SpanKind::Plain
            | SpanKind::Key
            | SpanKind::HoldKey(_)
            | SpanKind::Icon(_)
            | SpanKind::Gem(GemColor::White) => self.colors.text,
            SpanKind::Muted => self.colors.muted_text,
            SpanKind::Area => color(0xDFBC8A),
            SpanKind::Quest => color(0xDFC978),
            SpanKind::QuestItem => color(0x7EB589),
            SpanKind::Hint => color(0x7FAAB5),
            SpanKind::Npc => color(0xE2E4E7),
            SpanKind::Monster => color(0xDE9664),
            SpanKind::Buy => color(0xC28FE0),
            SpanKind::Direction(_) => color(0xDFBC8A),
            SpanKind::Gem(GemColor::Str) => color(0xD96D66),
            SpanKind::Gem(GemColor::Dex) => color(0x74C482),
            SpanKind::Gem(GemColor::Int) => color(0x7DA8E8),
        };
        self.colors.overlay_foreground(fg)
    }
}

#[cfg(test)]
mod tests {
    use super::{DisplaySettings, OverlayKind, Theme};

    #[test]
    fn window_dimensions_round_up_while_layout_lengths_snap_to_pixels() {
        assert_eq!(super::ceil_px(360, 14), 360);
        assert_eq!(super::ceil_px(360, 16), 412);
        assert_eq!(super::whole_px(360., 16), 411);
        assert_eq!(super::ceil_px(7, 15), 8);
        assert_eq!(super::whole_px(7., 15), 7);
    }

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
                for tint in [theme.colors.accent, theme.colors.text] {
                    let fill = theme.tint(tint, amount);
                    assert_eq!(fill.a, theme.background().a, "{overlay_opacity} {amount}");
                    assert!(fill.g > theme.background().g);
                }
            }
        }
    }

    #[test]
    fn tabular_digits_apply_to_all_font_families() {
        for name in [
            "Pretendard",
            "Georgia",
            "Microsoft Sans Serif",
            "Sans-Serif",
        ] {
            let font = Theme::new(name.into(), &Default::default()).font();
            assert!(
                font.features
                    .tag_value_list()
                    .iter()
                    .any(|(tag, value)| tag.as_ref() == "tnum" && *value == 1),
                "{name}"
            );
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

#[cfg(test)]
mod contrast_tests {
    use super::*;

    #[test]
    fn opaque_settings_keep_the_gem_colors_when_the_game_overlay_fades() {
        for theme_preset in ThemePreset::ALL {
            let settings = Theme::new(
                FONT_FAMILY.into(),
                &DisplaySettings {
                    theme_preset,
                    overlay_opacity: 60,
                    ..Default::default()
                },
            );
            let overlay = settings.for_overlay(OverlayKind::Guide);
            for (gem, rgb) in [
                (GemColor::Str, 0xD96D66),
                (GemColor::Dex, 0x74C482),
                (GemColor::Int, 0x7DA8E8),
            ] {
                assert_eq!(settings.span_color(SpanKind::Gem(gem)), color(rgb));
                assert_ne!(overlay.span_color(SpanKind::Gem(gem)), color(rgb));
            }
        }
    }

    fn overlay_foregrounds(theme: &Theme) -> [Rgba; 20] {
        let colors = theme.colors;
        [
            colors.text,
            colors.muted_text,
            colors.accent_text,
            colors.positive_text,
            colors.faster_text,
            colors.slower_text,
            colors.warning_text,
            colors.danger_text,
            colors.info_text,
            colors.xp_next_higher_text,
            theme.span_color(SpanKind::Gem(GemColor::Str)),
            theme.span_color(SpanKind::Gem(GemColor::Dex)),
            theme.span_color(SpanKind::Gem(GemColor::Int)),
            theme.span_color(SpanKind::Area),
            theme.span_color(SpanKind::Npc),
            theme.span_color(SpanKind::Quest),
            theme.span_color(SpanKind::QuestItem),
            theme.span_color(SpanKind::Monster),
            theme.span_color(SpanKind::Hint),
            theme.span_color(SpanKind::Buy),
        ]
    }

    #[test]
    fn align_opaque_overlay_and_preview_use_the_window_surface() {
        for preset in ThemePreset::ALL {
            let theme = Theme::new(
                FONT_FAMILY.into(),
                &DisplaySettings {
                    theme_preset: preset,
                    ..Default::default()
                },
            );
            for opacity in 90..=100 {
                let game = theme.for_game(opacity);
                assert_eq!(
                    game.background(),
                    super::opacity(theme.colors.settings_chrome, f32::from(opacity) / 100.)
                );
            }
        }
    }

    #[test]
    fn quick_note_red_text_meets_normal_text_contrast() {
        let theme = Theme::new(FONT_FAMILY.into(), &DisplaySettings::default());
        for percent in 20..=100 {
            let game = theme.for_game(percent);
            let paper = opacity(QUICK_NOTE_BACKGROUND, game.background().a);
            let backing = game.quick_note_backing();
            for color in [QUICK_NOTE_TEXT, QUICK_NOTE_HINT] {
                let ink = game.quick_note_ink(color);
                let background = super::color(0).blend(paper).blend(backing);
                let contrast = (luminance(background) + 0.05) / (luminance(ink) + 0.05);
                assert!(
                    contrast >= 4.5,
                    "불투명도 {percent}%, {ink:?} 대비 {contrast}"
                );
            }
        }
    }

    #[test]
    fn stash_theme_badges_keep_price_and_bookmark_contrast() {
        for preset in ThemePreset::ALL {
            let theme = Theme::new(
                FONT_FAMILY.into(),
                &DisplaySettings {
                    theme_preset: preset,
                    ..Default::default()
                },
            );
            assert_eq!(
                theme.stash_badge(None, None),
                (theme.colors.text, theme.colors.settings_control)
            );
            assert_eq!(
                theme.stash_bookmark(None, None),
                (color(ON_GOLD), color(GOLD))
            );
            for opacity in 60..=100 {
                let game = theme.for_game(opacity);
                for (ink, fill) in [
                    game.stash_badge(None, None),
                    game.stash_bookmark(None, None),
                ] {
                    for bg in [color(0), color(0xFFFFFF)] {
                        let a = luminance(ink);
                        let b = luminance(bg.blend(fill));
                        assert!(
                            (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                            "{preset:?} {opacity}% {ink:?} on {fill:?}"
                        );
                    }
                }
                let (ink, fill) = game.stash_badge(Some(0), Some(0x112233));
                assert_eq!(
                    (ink, fill),
                    (
                        color(0),
                        super::opacity(color(0x112233), game.background().a)
                    )
                );
            }
        }
    }

    #[test]
    fn overlay_text_reads_after_eight_bit_compositing() {
        for theme_preset in ThemePreset::ALL {
            for overlay_opacity in 60..=100 {
                let theme = Theme::new(
                    FONT_FAMILY.into(),
                    &DisplaySettings {
                        theme_preset,
                        overlay_opacity,
                        ..Default::default()
                    },
                )
                .for_overlay(OverlayKind::Guide);
                // 투명 창의 RGB와 알파는 따로 반올림된 뒤 게임 화면과 합성된다.
                let byte = |v: f32| (v * 255.).round() / 255.;
                let bg = theme.background();
                let channel = |v: f32| byte(v * bg.a) + (1. - byte(bg.a));
                let paper = Rgba {
                    r: channel(bg.r),
                    g: channel(bg.g),
                    b: channel(bg.b),
                    a: 1.,
                };
                for fg in overlay_foregrounds(&theme) {
                    let ink = Rgba {
                        r: byte(fg.r),
                        g: byte(fg.g),
                        b: byte(fg.b),
                        a: 1.,
                    };
                    let ratio = (luminance(ink) + 0.05) / (luminance(paper) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "{theme_preset:?} {overlay_opacity}% {ink:?} on {paper:?} {ratio}"
                    );
                }
            }
        }
    }

    #[test]
    fn notice_icons_stay_distinct_on_bright_games() {
        use crate::{session::NoticeLevel, ui::widgets::notice_look};
        for theme_preset in ThemePreset::ALL {
            for overlay_opacity in 60..=100 {
                let theme = Theme::new(
                    FONT_FAMILY.into(),
                    &DisplaySettings {
                        theme_preset,
                        overlay_opacity,
                        ..Default::default()
                    },
                )
                .for_overlay(OverlayKind::Notices);
                for level in [
                    NoticeLevel::Error,
                    NoticeLevel::Warning,
                    NoticeLevel::Info,
                    NoticeLevel::Success,
                ] {
                    let icon = notice_look(level, &theme).icon;
                    let ratio = (luminance(icon) + 0.05) / (luminance(theme.over_white()) + 0.05);
                    assert!(
                        ratio >= 3.,
                        "{theme_preset:?} {overlay_opacity}% {level:?}: {ratio}"
                    );
                }
            }
        }
    }

    #[test]
    fn guide_and_warning_colors_survive_a_preset_change() {
        use exile_core::guide::placeholder::Direction;

        for preset in ThemePreset::ALL {
            for opacity in [20, 55, 88, 100] {
                let theme = Theme::new(
                    FONT_FAMILY.into(),
                    &DisplaySettings {
                        theme_preset: preset,
                        overlay_opacity: opacity,
                        ..Default::default()
                    },
                )
                .for_overlay(OverlayKind::Guide);
                for (kind, rgb) in [
                    (SpanKind::Npc, 0xE2E4E7),
                    (SpanKind::Area, 0xDFBC8A),
                    (SpanKind::Direction(Direction::Up), 0xDFBC8A),
                    (SpanKind::Quest, 0xDFC978),
                    (SpanKind::QuestItem, 0x7EB589),
                    (SpanKind::Hint, 0x7FAAB5),
                    (SpanKind::Monster, 0xDE9664),
                    (SpanKind::Buy, 0xC28FE0),
                    (SpanKind::Gem(GemColor::Str), 0xD96D66),
                    (SpanKind::Gem(GemColor::Dex), 0x74C482),
                    (SpanKind::Gem(GemColor::Int), 0x7DA8E8),
                ] {
                    assert_eq!(theme.span_color(kind), color(rgb), "{preset:?} {opacity}%");
                }
                assert_eq!(theme.colors.xp_next_higher_text, color(0xE47AE4));
            }
        }
    }

    #[test]
    fn preset_foregrounds_read_over_bright_games_without_recoloring_badges() {
        for (preset, accent) in [
            (ThemePreset::Carbon, 0xF4F4F5),
            (ThemePreset::Obsidian, 0xD6AE5A),
        ] {
            let original = Palette::of(preset);
            assert_eq!(original.accent, color(accent));
            for opacity in (60..=100).chain([20, 55]) {
                let theme = Theme::new(
                    FONT_FAMILY.into(),
                    &DisplaySettings {
                        theme_preset: preset,
                        overlay_opacity: opacity,
                        ..Default::default()
                    },
                )
                .for_overlay(OverlayKind::Guide);
                let c = theme.colors;
                if !(60..88).contains(&opacity) {
                    assert_eq!(c, original);
                }
                assert_eq!(c.accent, original.accent);
                assert_eq!(c.on_accent, original.on_accent);
                if opacity < 60 {
                    continue;
                }
                for fg in overlay_foregrounds(&theme) {
                    let bg = theme.background();
                    let channel = |v: f32| v * bg.a + 1. - bg.a;
                    let lin = |v: f32| ((v + 0.055) / 1.055).powf(2.4);
                    let light = |r, g, b| 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
                    let ratio = (light(fg.r, fg.g, fg.b) + 0.05)
                        / (light(channel(bg.r), channel(bg.g), channel(bg.b)) + 0.05);
                    assert!(ratio >= 4.5, "{preset:?} {opacity} {fg:?} {ratio}");
                }
            }
        }
    }
}
