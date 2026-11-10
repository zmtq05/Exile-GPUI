use exile_core::detect::{CaptureMethod, Image};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{BitBlt, ClientToScreen, SRCCOPY};

use super::{CaptureError, Dib, ScreenDc, api_error, client_size, empty_image, native};
use crate::{Hwnd, PhysicalRect};

/// 화면 DC를 읽으므로 대상 위에 겹친 오버레이도 결과에 포함된다.
pub struct BitBltCapturer {
    dib: Option<Dib>,
}

impl BitBltCapturer {
    pub fn new() -> Result<Self, CaptureError> {
        Ok(Self { dib: None })
    }

    pub fn method(&self) -> CaptureMethod {
        CaptureMethod::BitBlt
    }

    pub fn capture(&mut self, hwnd: Hwnd, region: PhysicalRect) -> Result<Image, CaptureError> {
        client_size(hwnd, region)?;
        if let Some(image) = empty_image(region) {
            return Ok(image);
        }
        let mut origin = POINT {
            x: region.x,
            y: region.y,
        };
        unsafe { ClientToScreen(native(hwnd), &mut origin) }
            .ok()
            .map_err(api_error)?;
        let screen = ScreenDc::new()?;
        let dib = Dib::ensure(&mut self.dib, region.width, region.height)?;
        unsafe {
            BitBlt(
                dib.dc,
                0,
                0,
                region.width as i32,
                region.height as i32,
                Some(screen.0),
                origin.x,
                origin.y,
                SRCCOPY,
            )
        }
        .map_err(api_error)?;
        dib.image(PhysicalRect {
            x: 0,
            y: 0,
            ..region
        })
    }
}
