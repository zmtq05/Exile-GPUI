//! 클라이언트 기준 물리 픽셀 영역을 위에서 아래 순서의 BGRA8로 캡처한다.
//! WGC는 첫 호출에서 창 세션을 시작하며 갱신이 없으면 직전 프레임을 재사용한다.
//! 호출 프로세스는 창 생성 전에 `crate::dpi::enable_per_monitor_v2`를 적용해야 한다.
//! 클라이언트 밖의 영역은 거부하며 폭이나 높이가 0인 내부 영역은 빈 이미지로 돌려준다.

mod hdr;
mod wgc;

pub use hdr::hdr_active;
pub use wgc::WgcCapturer as Capturer;

/// 화면 전체가 아닌 대상 창만 캡처하므로 오버레이를 캡처에서 제외하지 않는다.
pub const SCREEN_LEVEL: bool = false;

use exile_core::detect::Image;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

use crate::{Hwnd, PhysicalRect};

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("캡처 API 오류: {0}")]
    Api(String),
    #[error("지원하지 않는 캡처 기능: {0}")]
    Unsupported(&'static str),
    #[error("캡처 시간이 초과되었습니다")]
    Timeout,
    #[error("캡처 영역이 클라이언트 밖입니다")]
    OutOfClient,
}

fn api_error(error: windows::core::Error) -> CaptureError {
    CaptureError::Api(error.to_string())
}

fn native(hwnd: Hwnd) -> HWND {
    HWND(hwnd.0 as *mut _)
}

fn client_size(hwnd: Hwnd, region: PhysicalRect) -> Result<(u32, u32), CaptureError> {
    let mut rect = RECT::default();
    unsafe { GetClientRect(native(hwnd), &mut rect) }.map_err(api_error)?;
    let width = (rect.right - rect.left) as u32;
    let height = (rect.bottom - rect.top) as u32;
    if region.x < 0
        || region.y < 0
        || region.x as u64 + region.width as u64 > width as u64
        || region.y as u64 + region.height as u64 > height as u64
    {
        return Err(CaptureError::OutOfClient);
    }
    Ok((width, height))
}

fn empty_image(region: PhysicalRect) -> Option<Image> {
    (region.width == 0 || region.height == 0).then(|| Image {
        width: region.width,
        height: region.height,
        bgra: Vec::new(),
    })
}
