//! 클라이언트 기준 물리 픽셀 영역을 위에서 아래 순서의 BGRA8로 캡처한다.
//! PrintWindow는 창에 그리기를 요청하고 BitBlt와 DXGI는 겹친 창을 포함한 화면을 읽는다.
//! WGC는 첫 호출에서 창 세션을 시작하며 갱신이 없으면 직전 프레임을 재사용한다.
//! 호출 프로세스는 창 생성 전에 `crate::dpi::enable_per_monitor_v2`를 적용해야 한다.
//! 클라이언트 밖의 영역은 거부하며 폭이나 높이가 0인 내부 영역은 빈 이미지로 돌려준다.

mod bitblt;
mod dxgi_dup;
mod hdr;
mod print_window;
mod wgc;

pub use bitblt::BitBltCapturer;
pub use dxgi_dup::DxgiDupCapturer;
pub use hdr::hdr_active;
pub use print_window::PrintWindowCapturer;
pub use wgc::WgcCapturer;

use exile_core::detect::Image;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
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

struct ScreenDc(HDC);

impl ScreenDc {
    fn new() -> Result<Self, CaptureError> {
        let dc = unsafe { GetDC(None) };
        if dc.is_invalid() {
            return Err(api_error(windows::core::Error::from_thread()));
        }
        Ok(Self(dc))
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe {
            ReleaseDC(None, self.0);
        }
    }
}

/// DIB와 메모리 DC를 함께 소유하고 같은 크기의 다음 캡처에 재사용한다.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: u32,
    height: u32,
}

impl Dib {
    fn ensure(slot: &mut Option<Self>, width: u32, height: u32) -> Result<&Self, CaptureError> {
        if slot
            .as_ref()
            .is_none_or(|dib| dib.width != width || dib.height != height)
        {
            *slot = Some(Self::new(width, height)?);
        }
        Ok(slot.as_ref().unwrap())
    }

    fn new(width: u32, height: u32) -> Result<Self, CaptureError> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return Err(api_error(windows::core::Error::from_thread()));
        }
        let mut bits = std::ptr::null_mut();
        let bitmap = match unsafe {
            CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        } {
            Ok(bitmap) => bitmap,
            Err(error) => {
                unsafe {
                    let _ = DeleteDC(dc);
                }
                return Err(api_error(error));
            }
        };
        let previous = unsafe { SelectObject(dc, bitmap.into()) };
        if previous.is_invalid() || previous.0 as isize == -1 {
            let error = api_error(windows::core::Error::from_thread());
            unsafe {
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
            }
            return Err(error);
        }
        Ok(Self {
            dc,
            bitmap,
            previous,
            bits: bits.cast(),
            width,
            height,
        })
    }

    fn image(&self, region: PhysicalRect) -> Result<Image, CaptureError> {
        // GDI 명령이 끝난 뒤에만 DIB 메모리를 CPU에서 읽는다.
        unsafe { GdiFlush() }.ok().map_err(api_error)?;
        let row_bytes = region.width as usize * 4;
        let mut bgra = Vec::with_capacity(row_bytes * region.height as usize);
        let stride = self.width as usize * 4;
        for row in 0..region.height as usize {
            let offset = (region.y as usize + row) * stride + region.x as usize * 4;
            // 호출자는 클라이언트 경계와 DIB 크기를 검사했다.
            let pixels = unsafe { std::slice::from_raw_parts(self.bits.add(offset), row_bytes) };
            bgra.extend_from_slice(pixels);
        }
        Ok(Image {
            width: region.width,
            height: region.height,
            bgra,
        })
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
