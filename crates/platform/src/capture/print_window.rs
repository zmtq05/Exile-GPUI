use exile_core::detect::{CaptureMethod, Image};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PW_CLIENTONLY, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::PW_RENDERFULLCONTENT;

use super::{CaptureError, Dib, api_error, client_size, empty_image, native};
use crate::{Hwnd, PhysicalRect};

/// 전체 클라이언트를 DIB에 그린 뒤 요청 영역만 복사한다.
pub struct PrintWindowCapturer {
    dib: Option<Dib>,
}

impl PrintWindowCapturer {
    pub fn new() -> Result<Self, CaptureError> {
        Ok(Self { dib: None })
    }

    pub fn method(&self) -> CaptureMethod {
        CaptureMethod::PrintWindow
    }

    pub fn capture(&mut self, hwnd: Hwnd, region: PhysicalRect) -> Result<Image, CaptureError> {
        let (width, height) = client_size(hwnd, region)?;
        if let Some(image) = empty_image(region) {
            return Ok(image);
        }
        let dib = Dib::ensure(&mut self.dib, width, height)?;
        unsafe {
            PrintWindow(
                native(hwnd),
                dib.dc,
                PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT),
            )
        }
        .ok()
        .map_err(api_error)?;
        dib.image(region)
    }
}
