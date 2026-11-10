use exile_core::detect::{CaptureMethod, Image};
use windows::Win32::Foundation::{HMODULE, POINT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{
    Common::*, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    DXGI_OUTPUT_DESC, IDXGIAdapter, IDXGIDevice, IDXGIOutput1, IDXGIOutput5,
    IDXGIOutputDuplication,
};
use windows::Win32::Graphics::Gdi::{ClientToScreen, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::core::Interface;

use super::{CaptureError, api_error, client_size, empty_image, hdr::output_for_window, native};
use crate::{Hwnd, PhysicalRect};

/// 첫 캡처에서 출력에 연결하고, 갱신이 없으면 소유한 직전 프레임을 사용한다.
/// 영역이 여러 출력에 걸치는 경우는 지원하지 않는다.
/// 생성자는 장치만 만들며 첫 캡처에서 모니터 출력에 연결한다.
/// 새 프레임 대기는 100ms이며 첫 대기 만료는 `CaptureError::Timeout`이다.
/// 출력 접근 상실 시 한 번 다시 연결한다. BGRA8 이외의 출력은 거부한다.
/// BGRA8 협상에는 DuplicateOutput1을 쓰고 미지원 인터페이스만 DuplicateOutput으로 대체한다.
pub struct DxgiDupCapturer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    session: Option<Session>,
}

struct Session {
    duplication: IDXGIOutputDuplication,
    output: DXGI_OUTPUT_DESC,
    rotation: DXGI_MODE_ROTATION,
    previous: Option<ID3D11Texture2D>,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
}

enum CacheUpdate<T> {
    Frame(T),
    WaitTimeout,
    Reconnect,
}

// GPU 텍스처와 CPU 시험 이미지에 같은 캐시 전이를 적용하며 복사하지 않는다.
fn update_cached_frame<T>(
    cached: &mut Option<T>,
    update: CacheUpdate<T>,
) -> Result<Option<&T>, CaptureError> {
    match update {
        CacheUpdate::Frame(frame) => *cached = Some(frame),
        CacheUpdate::WaitTimeout if cached.is_none() => return Err(CaptureError::Timeout),
        CacheUpdate::WaitTimeout => {}
        CacheUpdate::Reconnect => *cached = None,
    }
    Ok(cached.as_ref())
}

// 획득 뒤 변환이나 복사에 실패해도 프레임을 반드시 반환한다.
struct AcquiredFrame<'a>(&'a IDXGIOutputDuplication);
impl Drop for AcquiredFrame<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.ReleaseFrame();
        }
    }
}

fn device(
    adapter: Option<&IDXGIAdapter>,
) -> Result<(ID3D11Device, ID3D11DeviceContext), CaptureError> {
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            adapter,
            if adapter.is_some() {
                D3D_DRIVER_TYPE_UNKNOWN
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            },
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .map_err(api_error)?;
    Ok((device.unwrap(), context.unwrap()))
}

impl DxgiDupCapturer {
    pub fn new() -> Result<Self, CaptureError> {
        let (device, context) = device(None)?;
        Ok(Self {
            device,
            context,
            session: None,
        })
    }

    pub fn method(&self) -> CaptureMethod {
        CaptureMethod::DxgiDuplication
    }

    fn bind(&mut self, hwnd: Hwnd) -> Result<(), CaptureError> {
        update_cached_frame(&mut self.session, CacheUpdate::Reconnect)?;
        let (adapter, output) = output_for_window(hwnd)?;
        let current: IDXGIDevice = self.device.cast().map_err(api_error)?;
        let current = unsafe { current.GetAdapter() }.map_err(api_error)?;
        let current = unsafe { current.GetDesc() }.map_err(api_error)?.AdapterLuid;
        let target = unsafe { adapter.GetDesc1() }
            .map_err(api_error)?
            .AdapterLuid;
        if current.LowPart != target.LowPart || current.HighPart != target.HighPart {
            let adapter: IDXGIAdapter = adapter.cast().map_err(api_error)?;
            (self.device, self.context) = device(Some(&adapter))?;
        }
        let desc = unsafe { output.GetDesc() }.map_err(api_error)?;
        // 고급 색 출력에서도 시스템에 BGRA8 프레임을 요청한다.
        let duplication = if let Ok(output5) = output.cast::<IDXGIOutput5>() {
            unsafe { output5.DuplicateOutput1(&self.device, 0, &[DXGI_FORMAT_B8G8R8A8_UNORM]) }
        } else {
            let output: IDXGIOutput1 = output.cast().map_err(api_error)?;
            unsafe { output.DuplicateOutput(&self.device) }
        }
        .map_err(api_error)?;
        let duplication_desc = unsafe { duplication.GetDesc() };
        // 출력 모드와 협상된 프레임 형식은 다를 수 있어 실제 텍스처에서 검사한다.
        self.session = Some(Session {
            duplication,
            output: desc,
            rotation: duplication_desc.Rotation,
            previous: None,
            staging: None,
        });
        Ok(())
    }

    pub fn capture(&mut self, hwnd: Hwnd, region: PhysicalRect) -> Result<Image, CaptureError> {
        client_size(hwnd, region)?;
        if let Some(image) = empty_image(region) {
            return Ok(image);
        }
        let monitor = unsafe { MonitorFromWindow(native(hwnd), MONITOR_DEFAULTTONEAREST) };
        if self
            .session
            .as_ref()
            .is_none_or(|s| s.output.Monitor != monitor)
        {
            self.bind(hwnd)?;
        }
        for attempt in 0..2 {
            let session = self.session.as_mut().unwrap();
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource = None;
            match unsafe {
                session
                    .duplication
                    .AcquireNextFrame(100, &mut info, &mut resource)
            } {
                Ok(()) => {
                    let _frame = AcquiredFrame(&session.duplication);
                    let texture: ID3D11Texture2D = resource.unwrap().cast().map_err(api_error)?;
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    unsafe {
                        texture.GetDesc(&mut desc);
                    }
                    if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                        return Err(CaptureError::Unsupported("hdr output format"));
                    }
                    if session.previous.is_none() {
                        desc.Usage = D3D11_USAGE_DEFAULT;
                        desc.BindFlags = 0;
                        desc.CPUAccessFlags = 0;
                        desc.MiscFlags = 0;
                        let mut previous = None;
                        unsafe {
                            self.device
                                .CreateTexture2D(&desc, None, Some(&mut previous))
                        }
                        .map_err(api_error)?;
                        update_cached_frame(
                            &mut session.previous,
                            CacheUpdate::Frame(previous.unwrap()),
                        )?;
                    }
                    unsafe {
                        self.context
                            .CopyResource(session.previous.as_ref().unwrap(), &texture);
                    }
                }
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    update_cached_frame(&mut session.previous, CacheUpdate::WaitTimeout)?;
                }
                Err(error) if error.code() == DXGI_ERROR_ACCESS_LOST && attempt == 0 => {
                    self.bind(hwnd)?;
                    continue;
                }
                Err(error) => return Err(api_error(error)),
            }
            return self.read_region(hwnd, region);
        }
        unreachable!()
    }

    fn read_region(&mut self, hwnd: Hwnd, region: PhysicalRect) -> Result<Image, CaptureError> {
        let session = self.session.as_mut().unwrap();
        let mut origin = POINT {
            x: region.x,
            y: region.y,
        };
        unsafe { ClientToScreen(native(hwnd), &mut origin) }
            .ok()
            .map_err(api_error)?;
        let desktop = session.output.DesktopCoordinates;
        let x = origin.x as i64 - desktop.left as i64;
        let y = origin.y as i64 - desktop.top as i64;
        if x < 0
            || y < 0
            || x + region.width as i64 > (desktop.right as i64 - desktop.left as i64)
            || y + region.height as i64 > (desktop.bottom as i64 - desktop.top as i64)
        {
            return Err(CaptureError::Unsupported("capture region spans outputs"));
        }
        let source = session.previous.as_ref().unwrap();
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            source.GetDesc(&mut desc);
        }
        // 회전 출력의 데스크톱 좌표를 획득 텍스처 좌표로 되돌린다.
        let position = |x: u32, y: u32| match session.rotation {
            DXGI_MODE_ROTATION_ROTATE90 => (y, desc.Height - 1 - x),
            DXGI_MODE_ROTATION_ROTATE180 => (desc.Width - 1 - x, desc.Height - 1 - y),
            DXGI_MODE_ROTATION_ROTATE270 => (desc.Width - 1 - y, x),
            _ => (x, y),
        };
        let (x, y) = (x as u32, y as u32);
        let a = position(x, y);
        let b = position(x + region.width - 1, y + region.height - 1);
        let (left, top) = (a.0.min(b.0), a.1.min(b.1));
        let (width, height) = (a.0.abs_diff(b.0) + 1, a.1.abs_diff(b.1) + 1);
        if session
            .staging
            .as_ref()
            .is_none_or(|(_, w, h)| *w != width || *h != height)
        {
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut texture = None;
            unsafe {
                self.device
                    .CreateTexture2D(&staging_desc, None, Some(&mut texture))
            }
            .map_err(api_error)?;
            session.staging = Some((texture.unwrap(), width, height));
        }
        let staging = &session.staging.as_ref().unwrap().0;
        let area = D3D11_BOX {
            left,
            top,
            front: 0,
            right: left + width,
            bottom: top + height,
            back: 1,
        };
        unsafe {
            self.context
                .CopySubresourceRegion(staging, 0, 0, 0, 0, source, 0, Some(&area));
        }
        let row_bytes = region.width as usize * 4;
        let mut bgra = Vec::with_capacity(row_bytes * region.height as usize);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(api_error)?;
        for row in 0..region.height {
            if session.rotation == DXGI_MODE_ROTATION_IDENTITY
                || session.rotation == DXGI_MODE_ROTATION_UNSPECIFIED
            {
                let offset = row as usize * mapped.RowPitch as usize;
                let pixels = unsafe {
                    std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(offset), row_bytes)
                };
                bgra.extend_from_slice(pixels);
            } else {
                for col in 0..region.width {
                    let (sx, sy) = position(x + col, y + row);
                    let offset =
                        (sy - top) as usize * mapped.RowPitch as usize + (sx - left) as usize * 4;
                    let pixel = unsafe {
                        std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(offset), 4)
                    };
                    bgra.extend_from_slice(pixel);
                }
            }
        }
        unsafe {
            self.context.Unmap(staging, 0);
        }
        Ok(Image {
            width: region.width,
            height: region.height,
            bgra,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{CacheUpdate, CaptureError, Image, update_cached_frame};

    #[test]
    fn first_wait_timeout_has_no_frame() {
        let mut cached: Option<Image> = None;
        assert!(matches!(
            update_cached_frame(&mut cached, CacheUpdate::WaitTimeout),
            Err(CaptureError::Timeout)
        ));
    }

    #[test]
    fn wait_timeout_returns_previous_pixels() {
        let mut cached = None;
        let image = Image {
            width: 2,
            height: 1,
            bgra: vec![30, 200, 10, 255, 4, 5, 6, 255],
        };
        update_cached_frame(&mut cached, CacheUpdate::Frame(image)).unwrap();
        let previous = update_cached_frame(&mut cached, CacheUpdate::WaitTimeout)
            .unwrap()
            .unwrap();
        assert_eq!((previous.width, previous.height), (2, 1));
        assert_eq!(previous.bgra, [30, 200, 10, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn reconnect_clears_previous_frame() {
        let mut cached = None;
        let image = Image {
            width: 1,
            height: 1,
            bgra: vec![30, 200, 10, 255],
        };
        update_cached_frame(&mut cached, CacheUpdate::Frame(image)).unwrap();
        assert!(
            update_cached_frame(&mut cached, CacheUpdate::Reconnect)
                .unwrap()
                .is_none()
        );
        assert!(cached.is_none());
        assert!(matches!(
            update_cached_frame(&mut cached, CacheUpdate::WaitTimeout),
            Err(CaptureError::Timeout)
        ));
        let image = Image {
            width: 1,
            height: 1,
            bgra: vec![1, 2, 3, 255],
        };
        update_cached_frame(&mut cached, CacheUpdate::Frame(image)).unwrap();
        let previous = update_cached_frame(&mut cached, CacheUpdate::WaitTimeout)
            .unwrap()
            .unwrap();
        assert_eq!(previous.bgra, [1, 2, 3, 255]);
    }
}
