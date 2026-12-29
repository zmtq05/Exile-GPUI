//! 탐색 결과와 자르기 영역은 이미지 기준 물리 픽셀 좌표다.

use serde::{Deserialize, Serialize};

use crate::geometry::{PhysicalPoint, PhysicalRect, pillarbox_offset};
use crate::search_strings::{
    BETRAYAL_ID, PASSIVE_TREE_ID, RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID,
};
use crate::stash_ninja::panel_width;
use crate::state::app_state::RectJson;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

struct ImageView<'a> {
    width: u32,
    height: u32,
    stride_pixels: u32,
    bgra: &'a [u8],
}

impl Image {
    fn byte_len(width: u32, height: u32) -> Result<usize, DetectError> {
        (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or(DetectError::Size)
    }

    pub fn new(width: u32, height: u32, bgra: Vec<u8>) -> Result<Image, DetectError> {
        let image = Self {
            width,
            height,
            bgra,
        };
        image.check_size()?;
        Ok(image)
    }

    pub(crate) fn check_size(&self) -> Result<(), DetectError> {
        if self.bgra.len() != Self::byte_len(self.width, self.height)? {
            return Err(DetectError::Size);
        }
        Ok(())
    }

    pub fn resize_nearest(&self, width: u32, height: u32) -> Result<Image, DetectError> {
        self.check_size()?;
        let length = Self::byte_len(width, height)?;
        if length == 0 {
            return Self::new(width, height, Vec::new());
        }
        if self.bgra.is_empty() {
            return Err(DetectError::Size);
        }
        let mut bgra = Vec::new();
        bgra.try_reserve_exact(length)
            .map_err(|_| DetectError::Size)?;
        let pixels = self.bgra.as_chunks::<4>().0;
        for y in 0..height {
            let sy = u64::from(y) * u64::from(self.height) / u64::from(height);
            let row = sy as usize * self.width as usize;
            for x in 0..width {
                let sx = u64::from(x) * u64::from(self.width) / u64::from(width);
                bgra.extend_from_slice(&pixels[row + sx as usize]);
            }
        }
        Ok(Self {
            width,
            height,
            bgra,
        })
    }

    pub fn crop(&self, rect: PhysicalRect) -> Result<Image, DetectError> {
        let view = self.view(rect)?;
        let bgra = if view.width == 0 || view.height == 0 {
            Vec::new()
        } else {
            let row_bytes = view.width as usize * 4;
            let stride = view.stride_pixels as usize * 4;
            let mut bgra = Vec::with_capacity(row_bytes * view.height as usize);
            for row in 0..view.height as usize {
                let start = row * stride;
                bgra.extend_from_slice(&view.bgra[start..start + row_bytes]);
            }
            bgra
        };
        Ok(Self {
            width: view.width,
            height: view.height,
            bgra,
        })
    }

    fn view(&self, rect: PhysicalRect) -> Result<ImageView<'_>, DetectError> {
        self.check_size()?;
        if rect.x < 0
            || rect.y < 0
            || rect.x as u64 + rect.width as u64 > self.width as u64
            || rect.y as u64 + rect.height as u64 > self.height as u64
        {
            return Err(DetectError::OutOfBounds);
        }
        let bgra = if rect.width == 0 || rect.height == 0 {
            &[]
        } else {
            let first = (rect.y as usize * self.width as usize + rect.x as usize) * 4;
            &self.bgra[first..]
        };
        Ok(ImageView {
            width: rect.width,
            height: rect.height,
            stride_pixels: self.width,
            bgra,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionOrigin {
    BuiltinAuto,
    ProjectedFromCalibration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoRegion {
    pub rect: PhysicalRect,
    pub origin: RegionOrigin,
}

pub fn game_viewport((width, height): (u32, u32)) -> Option<PhysicalRect> {
    if width == 0 || height == 0 {
        return None;
    }
    let x = pillarbox_offset(width, height);
    Some(PhysicalRect {
        x,
        y: 0,
        width: width - 2 * x as u32,
        height,
    })
}

fn in_client(rect: PhysicalRect, (width, height): (u32, u32)) -> bool {
    rect.width > 0
        && rect.height > 0
        && rect.x >= 0
        && rect.y >= 0
        && i64::from(rect.x) + i64::from(rect.width) <= i64::from(width)
        && i64::from(rect.y) + i64::from(rect.height) <= i64::from(height)
}

pub fn project_rect(
    rect: PhysicalRect,
    from_size: (u32, u32),
    to_size: (u32, u32),
) -> Option<PhysicalRect> {
    project_anchored(rect, from_size, to_size, HorizontalAnchor::Proportional)
}

enum HorizontalAnchor {
    Proportional,
    Left,
    Center,
}

fn project_anchored(
    rect: PhysicalRect,
    from_size: (u32, u32),
    to_size: (u32, u32),
    anchor: HorizontalAnchor,
) -> Option<PhysicalRect> {
    let from = game_viewport(from_size)?;
    let to = game_viewport(to_size)?;
    let aspect_ratio = (f64::from(from.width) * f64::from(to.height))
        / (f64::from(to.width) * f64::from(from.height));
    if !in_client(rect, from_size) || !(0.85..=1.18).contains(&aspect_ratio) {
        return None;
    }
    let sy = f64::from(to.height) / f64::from(from.height);
    let (origin, target, sx) = match anchor {
        HorizontalAnchor::Proportional => {
            (from.x, to.x, f64::from(to.width) / f64::from(from.width))
        }
        HorizontalAnchor::Left => (from.x, to.x, sy),
        HorizontalAnchor::Center => (from.center().x, to.center().x, sy),
    };
    // 인접 영역이 같은 경계를 공유하도록 양 끝을 투영한 뒤 길이를 구한다.
    let map_x = |x: f64| ((x - f64::from(origin)) * sx + f64::from(target)).round() as i64;
    let map_y = |y: f64| (y * sy).round() as i64;
    let x = map_x(f64::from(rect.x));
    let y = map_y(f64::from(rect.y));
    let right = map_x(f64::from(rect.x) + f64::from(rect.width));
    let bottom = map_y(f64::from(rect.y) + f64::from(rect.height));
    let projected = PhysicalRect {
        x: x.try_into().ok()?,
        y: y.try_into().ok()?,
        width: (right - x).try_into().ok()?,
        height: (bottom - y).try_into().ok()?,
    };
    in_client(projected, to_size).then_some(projected)
}

/// 보정 화면에서는 참조 그림이 있는 화면만 미리 선택한다.
pub fn suggested_region(id: &str, client_size: (u32, u32)) -> Option<PhysicalRect> {
    match id {
        PASSIVE_TREE_ID | RUNESHAPING_ID | RUNESHAPING_CONTROLLER_ID => {
            builtin_region(id, client_size)
        }
        _ => None,
    }
}

/// 패시브 트리와 룬 각인의 비율은 상류 `modules/screen-checks.ahk`에서 가져왔다.
pub fn builtin_region(id: &str, (width, height): (u32, u32)) -> Option<PhysicalRect> {
    let viewport = game_viewport((width, height))?;
    let scaled = |ratio: f64| (f64::from(height) * ratio).round() as u32;
    let (x, y, w, h) = match id {
        PASSIVE_TREE_ID => {
            let w = scaled(1. / 16.);
            (
                (width / 2).checked_sub(w / 2)?,
                scaled(0.054),
                w,
                scaled(0.02),
            )
        }
        RUNESHAPING_ID | RUNESHAPING_CONTROLLER_ID => {
            let y = if id == RUNESHAPING_ID {
                1. / 9.
            } else {
                17. / 80.
            };
            (
                viewport.x as u32 + scaled(3. / 16.),
                scaled(y),
                scaled(13. / 80.),
                scaled(1. / 48.),
            )
        }
        "stash" | "vendor" => {
            if height > (i32::MAX / 37) as u32 {
                return None;
            }
            (
                viewport.x as u32,
                scaled(0.04),
                panel_width(height as i32) as u32,
                scaled(0.07),
            )
        }
        BETRAYAL_ID => {
            let w = scaled(0.30);
            (
                (width / 2).checked_sub(w / 2)?,
                scaled(0.04),
                w,
                scaled(0.07),
            )
        }
        _ => return None,
    };
    let rect = PhysicalRect {
        x: x.try_into().ok()?,
        y: y.try_into().ok()?,
        width: w,
        height: h,
    };
    in_client(rect, (width, height)).then_some(rect)
}

/// 사방 8픽셀을 더한 영역과 클라이언트 영역의 교집합을 돌려준다.
pub fn search_region(rect: PhysicalRect, client_size: (u32, u32)) -> PhysicalRect {
    let left = (rect.x as i64 - 8).clamp(0, client_size.0 as i64);
    let top = (rect.y as i64 - 8).clamp(0, client_size.1 as i64);
    let right = (rect.x as i64 + rect.width as i64 + 8).clamp(0, client_size.0 as i64);
    let bottom = (rect.y as i64 + rect.height as i64 + 8).clamp(0, client_size.1 as i64);
    PhysicalRect {
        x: left as i32,
        y: top as i32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    }
}

/// B, G, R 차이가 모두 허용치 이하인 첫 위치를 행 우선으로 찾는다.
/// 알파는 무시하고, 허용치를 넘는 픽셀이 하나라도 있으면 후보를 버린다.
pub fn find(template: &Image, haystack: &Image, tolerance: u8) -> Option<PhysicalPoint> {
    find_in(
        template,
        haystack,
        PhysicalRect {
            x: 0,
            y: 0,
            width: haystack.width,
            height: haystack.height,
        },
        tolerance,
    )
    .ok()
    .flatten()
}

/// 영역만 복사 없이 행 우선으로 탐색한다. 결과 좌표는 영역 기준이다.
pub fn find_in(
    template: &Image,
    haystack: &Image,
    region: PhysicalRect,
    tolerance: u8,
) -> Result<Option<PhysicalPoint>, DetectError> {
    template.check_size()?;
    Ok(find_view(template, haystack.view(region)?, tolerance))
}

type Pixel = [u8; 4];

fn differs([tb, tg, tr, _]: Pixel, [hb, hg, hr, _]: Pixel, tolerance: u8) -> bool {
    tb.abs_diff(hb) > tolerance || tg.abs_diff(hg) > tolerance || tr.abs_diff(hr) > tolerance
}

// 네 픽셀씩 묶어 자리마다 가장 큰 차이를 구하고 알파를 빼고 비교한다.
// 두 방향의 포화 뺄셈 중 큰 값이 절댓값 차이여서 16바이트를 한 번에 계산할 수 있다.
fn row_matches(template: &[Pixel], frame: &[Pixel], tolerance: u8) -> bool {
    let (a, tail_a) = template.as_chunks::<4>();
    let (b, tail_b) = frame.as_chunks::<4>();
    let mut largest = [0u8; 16];
    for (left, right) in a.iter().zip(b) {
        let left = left.as_flattened();
        let right = right.as_flattened();
        for i in 0..16 {
            let (x, y) = (left[i], right[i]);
            largest[i] = largest[i].max(x.saturating_sub(y)).max(y.saturating_sub(x));
        }
    }
    let (deltas, _) = largest.as_chunks::<4>();
    deltas.iter().all(|&d| !differs(d, [0; 4], tolerance))
        && tail_a
            .iter()
            .zip(tail_b)
            .all(|(&a, &b)| !differs(a, b, tolerance))
}

fn find_view(template: &Image, haystack: ImageView<'_>, tolerance: u8) -> Option<PhysicalPoint> {
    if template.width > haystack.width || template.height > haystack.height {
        return None;
    }
    if template.width == 0 || template.height == 0 {
        return Some(PhysicalPoint { x: 0, y: 0 });
    }
    let width = template.width as usize;
    let height = template.height as usize;
    let stride = haystack.stride_pixels as usize;
    let needle = template.bgra.as_chunks::<4>().0;
    let pixels = haystack.bgra.as_chunks::<4>().0;
    let mut probe = needle[0];
    let mut offset = 0;
    let mut screen = None;
    for y in 0..=haystack.height as usize - height {
        'candidate: for x in 0..=haystack.width as usize - width {
            let first = y * stride + x;
            // 직전 후보에서 달랐던 보정 그림의 픽셀과 화면의 픽셀을 먼저 확인한다.
            if differs(probe, pixels[first + offset], tolerance) {
                continue;
            }
            if let Some((px, py, color)) = screen
                && (x..x + width).contains(&px)
                && (y..y + height).contains(&py)
                && differs(needle[(py - y) * width + (px - x)], color, tolerance)
            {
                continue;
            }
            for row in 0..height {
                let a = &needle[row * width..][..width];
                let b = &pixels[first + row * stride..][..width];
                // 첫 줄은 처음 몇 픽셀에서 자주 탈락한다. 그 뒤로는 다른 줄에서만 위치를 찾는다.
                if row > 0 && row_matches(a, b, tolerance) {
                    continue;
                }
                if let Some(column) = a
                    .iter()
                    .zip(b)
                    .position(|(&a, &b)| differs(a, b, tolerance))
                {
                    probe = a[column];
                    offset = row * stride + column;
                    screen = Some((x + column, y + row, b[column]));
                    continue 'candidate;
                }
            }
            return Some(PhysicalPoint {
                x: x as i32,
                y: y as i32,
            });
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMethod {
    PrintWindow,
    BitBlt,
    DxgiDuplication,
    GraphicsCapture,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureContext {
    pub method: CaptureMethod,
    pub hdr: bool,
    pub client_size: (u32, u32),
    pub scale: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationEntry {
    pub id: String,
    pub rect: RectJson,
    pub context: CaptureContext,
    pub saved_at: String,
}

impl CalibrationEntry {
    /// 방식, HDR, 크기, 배율이 모두 같아야 유효하다. 배율은 정확히 비교한다.
    pub fn is_valid(&self, current: &CaptureContext) -> bool {
        self.context == *current
    }

    pub fn project_for(&self, current: &CaptureContext) -> Option<PhysicalRect> {
        if self.context.method != current.method
            || self.context.hdr != current.hdr
            || self.context.client_size == current.client_size
        {
            return None;
        }
        let anchor = match self.id.as_str() {
            PASSIVE_TREE_ID | BETRAYAL_ID => HorizontalAnchor::Center,
            RUNESHAPING_ID | RUNESHAPING_CONTROLLER_ID | "stash" | "vendor" => {
                HorizontalAnchor::Left
            }
            _ => HorizontalAnchor::Proportional,
        };
        project_anchored(
            self.rect.clone().into(),
            self.context.client_size,
            current.client_size,
            anchor,
        )
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DetectError {
    #[error("이미지 크기와 픽셀 수가 다릅니다")]
    Size,
    #[error("자를 영역이 이미지 밖입니다")]
    OutOfBounds,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PhysicalRect {
        PhysicalRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn panel_headers_follow_the_game_area() {
        for size @ (width, height) in [
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (3440, 1440),
            (5120, 1440),
        ] {
            let left = if width == 5120 { 832 } else { 0 };
            for id in ["stash", "vendor", BETRAYAL_ID] {
                assert_eq!(suggested_region(id, size), None);
                let r = builtin_region(id, size).unwrap();
                assert!(r.width > 0 && r.height > 0);
                assert!(r.x >= left && r.x as u32 + r.width <= width - left as u32);
                assert!(r.y > 0 && r.y as u32 + r.height < height);
                if id == BETRAYAL_ID {
                    assert_eq!(r.center().x, (width / 2) as i32);
                } else {
                    assert_eq!(r.x, left);
                    assert_eq!(r.width, height * 37 / 60);
                }
            }
        }
        assert_eq!(builtin_region("stash", (300, 1080)), None);
    }

    #[test]
    fn projection_scales_and_translates_between_compatible_viewports() {
        let hd = (1920, 1080);
        let wide = (5120, 1440);
        let active = (3456, 1440);
        let r = rect(30, 60, 120, 45);
        assert_eq!(
            project_rect(r, hd, (2560, 1440)),
            Some(rect(40, 80, 160, 60))
        );
        assert_eq!(game_viewport(wide), Some(rect(832, 0, 3456, 1440)));
        let shifted = rect(862, 60, 120, 45);
        assert_eq!(project_rect(r, active, wide), Some(shifted));
        assert_eq!(project_rect(shifted, wide, active), Some(r));
        assert_eq!(project_rect(r, wide, active), None);
        for (width, accepted) in [(849, false), (850, true), (1180, true), (1181, false)] {
            assert_eq!(
                project_rect(r, (width, 1000), (1000, 1000)).is_some(),
                accepted
            );
        }
        for size in [(0, 1080), (1920, 0), (800, 1000), wide] {
            assert_eq!(project_rect(r, hd, size), None);
            assert_eq!(project_rect(r, size, hd), None);
        }
        for invalid in [
            rect(0, 0, 0, 1),
            rect(0, 0, 1, 0),
            rect(0, 0, 1, 1),
            rect(1910, 0, 30, 30),
        ] {
            assert_eq!(project_rect(invalid, hd, (640, 360)), None);
        }
    }

    #[test]
    fn projection_rounds_shared_edges_once() {
        let from = (1280, 720);
        let to = (1920, 1080);
        assert_eq!(
            project_rect(rect(1001, 501, 279, 219), from, to),
            Some(rect(1502, 752, 418, 328))
        );
        assert_eq!(
            project_rect(rect(0, 0, 1001, 501), from, to),
            Some(rect(0, 0, 1502, 752))
        );
    }

    #[test]
    fn width_changes_preserve_hud_anchors_and_custom_regions_scale_proportionally() {
        let mut entry = CalibrationEntry {
            id: String::new(),
            rect: rect(203, 120, 176, 23).into(),
            context: CaptureContext {
                method: CaptureMethod::GraphicsCapture,
                hdr: false,
                client_size: (1920, 1080),
                scale: 1.0,
            },
            saved_at: String::new(),
        };
        let current = CaptureContext {
            client_size: (2160, 1080),
            ..entry.context.clone()
        };
        for id in [RUNESHAPING_ID, RUNESHAPING_CONTROLLER_ID, "stash", "vendor"] {
            entry.id = id.into();
            assert_eq!(entry.project_for(&current), Some(rect(203, 120, 176, 23)));
        }
        entry.id = "custom".into();
        assert_eq!(entry.project_for(&current), Some(rect(228, 120, 198, 23)));
        entry.rect = rect(926, 58, 68, 22).into();
        for id in [PASSIVE_TREE_ID, BETRAYAL_ID] {
            entry.id = id.into();
            assert_eq!(entry.project_for(&current), Some(rect(1046, 58, 68, 22)));
        }
    }

    #[test]
    fn calibration_projection_requires_new_size_and_same_capture_mode() {
        let entry = CalibrationEntry {
            id: "stash".into(),
            rect: rect(3, 6, 9, 12).into(),
            context: CaptureContext {
                method: CaptureMethod::GraphicsCapture,
                hdr: false,
                client_size: (1920, 1080),
                scale: 1.0,
            },
            saved_at: String::new(),
        };
        let mut current = entry.context.clone();
        assert!(entry.is_valid(&current));
        assert_eq!(entry.project_for(&current), None);
        current.client_size = (2560, 1440);
        current.scale = 1.25;
        assert_eq!(entry.project_for(&current), Some(rect(4, 8, 12, 16)));
        current.hdr = true;
        assert_eq!(entry.project_for(&current), None);
        current.hdr = false;
        current.method = CaptureMethod::PrintWindow;
        assert_eq!(entry.project_for(&current), None);
    }

    #[test]
    fn nearest_preserves_all_four_channels() {
        let [a, b, c, d] = [
            [1, 2, 3, 4],
            [5, 6, 7, 8],
            [9, 10, 11, 12],
            [13, 14, 15, 16],
        ];
        let source = Image::new(2, 2, [a, b, c, d].concat()).unwrap();
        let large = source.resize_nearest(4, 4).unwrap();
        assert_eq!(
            large.bgra,
            [a, a, b, b, a, a, b, b, c, c, d, d, c, c, d, d].concat()
        );
        assert_eq!(large.resize_nearest(2, 2).unwrap(), source);
        let empty = source.resize_nearest(0, 1).unwrap();
        assert!(matches!(empty.resize_nearest(1, 1), Err(DetectError::Size)));
        assert!(matches!(
            source.resize_nearest(u32::MAX, u32::MAX),
            Err(DetectError::Size)
        ));
    }
}
