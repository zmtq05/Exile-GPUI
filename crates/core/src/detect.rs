//! BGRA8 이미지에서 알파를 제외한 픽셀 비교와 보정 맥락 검사를 수행한다.
//! 탐색 결과와 자르기 영역은 이미지 기준 물리 픽셀 좌표다.

use serde::{Deserialize, Serialize};

use crate::geometry::{PhysicalPoint, PhysicalRect};
use crate::state::app_state::RectJson;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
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
        if rect.x < 0
            || rect.y < 0
            || rect.x as u64 + rect.width as u64 > self.width as u64
            || rect.y as u64 + rect.height as u64 > self.height as u64
        {
            return Err(DetectError::OutOfBounds);
        }
        let row_bytes = rect.width as usize * 4;
        let mut bgra = Vec::with_capacity(row_bytes * rect.height as usize);
        if row_bytes != 0 {
            let stride = self.width as usize * 4;
            let first = rect.y as usize * stride + rect.x as usize * 4;
            for row in 0..rect.height as usize {
                let start = first + row * stride;
                bgra.extend_from_slice(&self.bgra[start..start + row_bytes]);
            }
        }
        Ok(Self {
            width: rect.width,
            height: rect.height,
            bgra,
        })
    }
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
/// 알파는 무시하고, 첫 채널 불일치에서 해당 후보를 버린다.
pub fn find(template: &Image, haystack: &Image, tolerance: u8) -> Option<PhysicalPoint> {
    if template.width > haystack.width || template.height > haystack.height {
        return None;
    }
    if template.width == 0 || template.height == 0 {
        return Some(PhysicalPoint { x: 0, y: 0 });
    }
    let template_stride = template.width as usize * 4;
    let haystack_stride = haystack.width as usize * 4;
    for y in 0..=haystack.height - template.height {
        'candidate: for x in 0..=haystack.width - template.width {
            let first = y as usize * haystack_stride + x as usize * 4;
            for row in 0..template.height as usize {
                let template_row = row * template_stride;
                let haystack_row = first + row * haystack_stride;
                for pixel in (0..template_stride).step_by(4) {
                    for channel in 0..3 {
                        if template.bgra[template_row + pixel + channel]
                            .abs_diff(haystack.bgra[haystack_row + pixel + channel])
                            > tolerance
                        {
                            continue 'candidate;
                        }
                    }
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
