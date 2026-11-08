//! 크기는 물리 픽셀이다. 렌더링 직전에 `px`로 논리 픽셀로 바꾼다.
use gpui::Rgba;

pub const BACKGROUND: Rgba = Rgba {
    r: 22.0 / 255.0,
    g: 22.0 / 255.0,
    b: 22.0 / 255.0,
    a: 0.92,
};
pub const BORDER: Rgba = Rgba {
    r: 90.0 / 255.0,
    g: 90.0 / 255.0,
    b: 90.0 / 255.0,
    a: 1.0,
};
pub const TEXT: Rgba = Rgba {
    r: 240.0 / 255.0,
    g: 240.0 / 255.0,
    b: 240.0 / 255.0,
    a: 1.0,
};
pub const MUTED_TEXT: Rgba = Rgba {
    r: 160.0 / 255.0,
    g: 160.0 / 255.0,
    b: 160.0 / 255.0,
    a: 1.0,
};
pub const ACCENT: Rgba = Rgba {
    r: 1.0,
    g: 204.0 / 255.0,
    b: 102.0 / 255.0,
    a: 1.0,
};
pub const FONT_FAMILY: &str = "Malgun Gothic";
pub const FONT_SIZE: f32 = 14.0;
pub const BUTTON_HEIGHT: f32 = 28.0;
pub const PADDING: f32 = 12.0;
pub const GAP: f32 = 8.0;
pub const BORDER_WIDTH: f32 = 1.0;

pub fn px(physical: f32, scale: f32) -> gpui::Pixels {
    // geometry::to_logical과 같은 물리 좌표 / DPI 배율 변환이다.
    gpui::px(physical / scale)
}
