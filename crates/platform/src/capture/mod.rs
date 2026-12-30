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
use windows::Win32::Foundation::{E_HANDLE, ERROR_INVALID_WINDOW_HANDLE, HWND, RECT, RO_E_CLOSED};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
    DXGI_ERROR_DRIVER_INTERNAL_ERROR,
};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::HRESULT;

use crate::{Hwnd, PhysicalRect};

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("캡처 API 오류: {0}")]
    Api(#[source] windows::core::Error),
    #[error("지원하지 않는 캡처 기능: {0}")]
    Unsupported(&'static str),
    #[error("캡처 시간이 초과되었습니다")]
    Timeout,
    #[error("캡처 영역이 클라이언트 밖입니다")]
    OutOfClient,
}

impl CaptureError {
    pub fn is_device_lost(&self) -> bool {
        matches!(self, Self::Api(error) if matches!(error.code(),
            DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET | DXGI_ERROR_DEVICE_HUNG | DXGI_ERROR_DRIVER_INTERNAL_ERROR))
    }

    fn is_session_invalid(&self) -> bool {
        const INVALID_WINDOW: HRESULT = HRESULT::from_win32(ERROR_INVALID_WINDOW_HANDLE.0);
        matches!(self, Self::Api(error) if matches!(error.code(), RO_E_CLOSED | E_HANDLE | INVALID_WINDOW))
    }
}

fn api_error(error: windows::core::Error) -> CaptureError {
    CaptureError::Api(error)
}

fn native(hwnd: Hwnd) -> HWND {
    HWND(hwnd.0 as *mut _)
}

fn client_rect(hwnd: Hwnd) -> Result<RECT, CaptureError> {
    if native(hwnd).is_invalid() {
        return Err(api_error(windows::core::Error::from_hresult(E_HANDLE)));
    }
    let mut rect = RECT::default();
    // SAFETY: `rect`는 호출 동안 쓸 수 있고, 잘못된 창이면 오류를 돌려준다.
    unsafe { GetClientRect(native(hwnd), &mut rect) }.map_err(api_error)?;
    Ok(rect)
}

fn client_size(hwnd: Hwnd, region: PhysicalRect) -> Result<(u32, u32), CaptureError> {
    checked_region(client_rect(hwnd)?, region)
}

fn checked_region(rect: RECT, region: PhysicalRect) -> Result<(u32, u32), CaptureError> {
    let extent = |end, start| {
        u32::try_from(i64::from(end) - i64::from(start)).map_err(|_| CaptureError::OutOfClient)
    };
    let width = extent(rect.right, rect.left)?;
    let height = extent(rect.bottom, rect.top)?;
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

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_reversed_client_rect_and_widens_before_subtraction() {
        let region = crate::PhysicalRect {
            x: 0,
            y: 0,
            width: u32::MAX,
            height: 1,
        };
        let mut rect = super::RECT {
            left: i32::MIN,
            top: 0,
            right: i32::MAX,
            bottom: 1,
        };
        assert_eq!(super::checked_region(rect, region).unwrap(), (u32::MAX, 1));
        assert!(super::checked_region(rect, crate::PhysicalRect { x: 1, ..region }).is_err());
        rect.bottom = -1;
        assert!(super::checked_region(rect, region).is_err());
    }

    #[test]
    fn a_null_window_cannot_select_a_monitor_or_a_client_area() {
        let hwnd = crate::Hwnd(0);
        assert!(
            super::client_size(
                hwnd,
                crate::PhysicalRect {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0
                }
            )
            .is_err()
        );
        assert!(super::hdr_active(hwnd).is_err());
    }

    use super::*;
    use windows::Win32::Foundation::E_ACCESSDENIED;

    #[test]
    fn api_errors_preserve_hresult_and_select_recovery() {
        for (code, device_lost, session_invalid) in [
            (DXGI_ERROR_DEVICE_REMOVED, true, false),
            (DXGI_ERROR_DEVICE_RESET, true, false),
            (DXGI_ERROR_DEVICE_HUNG, true, false),
            (DXGI_ERROR_DRIVER_INTERNAL_ERROR, true, false),
            (RO_E_CLOSED, false, true),
            (E_HANDLE, false, true),
            (
                HRESULT::from_win32(ERROR_INVALID_WINDOW_HANDLE.0),
                false,
                true,
            ),
            (E_ACCESSDENIED, false, false),
        ] {
            let error = api_error(windows::core::Error::from_hresult(code));
            assert!(matches!(&error, CaptureError::Api(source) if source.code() == code));
            assert_eq!(error.is_device_lost(), device_lost);
            assert_eq!(error.is_session_invalid(), session_invalid);
        }
    }

    #[test]
    fn timeout_keeps_device_and_session() {
        assert!(!CaptureError::Timeout.is_device_lost());
        assert!(!CaptureError::Timeout.is_session_invalid());
    }
}
