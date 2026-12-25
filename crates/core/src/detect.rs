//! 탐색 결과와 자르기 영역은 이미지 기준 물리 픽셀 좌표다.

use serde::{Deserialize, Serialize};

use crate::geometry::{PhysicalPoint, PhysicalRect, pillarbox_offset};
use crate::search_strings::{PASSIVE_TREE_ID, RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID};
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
    pub fn new(width: u32, height: u32, bgra: Vec<u8>) -> Result<Image, DetectError> {
        let length = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or(DetectError::Size)?;
        if bgra.len() != length {
            return Err(DetectError::Size);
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

/// 보정 화면을 열 때 미리 고를 영역. 위치를 아는 내장 화면에만 있다.
///
/// 비율은 상류 `modules/screen-checks.ahk`의 `vars.imagesearch.checks`에서 가져왔다.
pub fn suggested_region(id: &str, (width, height): (u32, u32)) -> Option<PhysicalRect> {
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
                pillarbox_offset(width, height) as u32 + scaled(3. / 16.),
                scaled(y),
                scaled(13. / 80.),
                scaled(1. / 48.),
            )
        }
        _ => return None,
    };
    (x + w <= width && y + h <= height).then_some(PhysicalRect {
        x: x as i32,
        y: y as i32,
        width: w,
        height: h,
    })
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
/// 알파는 무시하고, 첫 픽셀 불일치에서 해당 후보를 버린다.
pub fn find(template: &Image, haystack: &Image, tolerance: u8) -> Option<PhysicalPoint> {
    find_view(
        template,
        ImageView {
            width: haystack.width,
            height: haystack.height,
            stride_pixels: haystack.width,
            bgra: &haystack.bgra,
        },
        tolerance,
    )
}

/// 영역만 복사 없이 행 우선으로 탐색한다. 결과 좌표는 영역 기준이다.
pub fn find_in(
    template: &Image,
    haystack: &Image,
    region: PhysicalRect,
    tolerance: u8,
) -> Result<Option<PhysicalPoint>, DetectError> {
    Ok(find_view(template, haystack.view(region)?, tolerance))
}

fn find_view(template: &Image, haystack: ImageView<'_>, tolerance: u8) -> Option<PhysicalPoint> {
    if template.width > haystack.width || template.height > haystack.height {
        return None;
    }
    if template.width == 0 || template.height == 0 {
        return Some(PhysicalPoint { x: 0, y: 0 });
    }
    let template_stride = template.width as usize * 4;
    let haystack_stride = haystack.stride_pixels as usize * 4;
    for y in 0..=haystack.height - template.height {
        'candidate: for x in 0..=haystack.width - template.width {
            let first = y as usize * haystack_stride + x as usize * 4;
            for row in 0..template.height as usize {
                let template_row = &template.bgra[row * template_stride..][..template_stride];
                let haystack_row =
                    &haystack.bgra[first + row * haystack_stride..][..template_stride];
                let same = template_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(haystack_row.as_chunks::<4>().0)
                    .all(|([tb, tg, tr, _], [hb, hg, hr, _])| {
                        tb.abs_diff(*hb) <= tolerance
                            && tg.abs_diff(*hg) <= tolerance
                            && tr.abs_diff(*hr) <= tolerance
                    });
                if !same {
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
}

#[derive(Debug, thiserror::Error)]
pub enum DetectError {
    #[error("이미지 크기와 픽셀 수가 다릅니다")]
    Size,
    #[error("자를 영역이 이미지 밖입니다")]
    OutOfBounds,
}
