use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use exile_core::detect::Image;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat};
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{E_POINTER, ERROR_RETRY, HMODULE, POINT, RECT, RO_E_CLOSED};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::{Common::*, IDXGIDevice};
use windows::Win32::Graphics::Gdi::ClientToScreen;

use windows::Win32::System::WinRT::{
    Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
    Graphics::Capture::IGraphicsCaptureItemInterop,
};
use windows::core::{HRESULT, IInspectable, Interface};

use super::{CaptureError, api_error, client_size, empty_image};
use crate::{Hwnd, PhysicalRect, WgcTiming, to_hwnd};

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

fn crop_origin(
    mut frame_bounds: impl FnMut() -> Result<RECT, CaptureError>,
    mut client_to_screen: impl FnMut() -> Result<POINT, CaptureError>,
) -> Result<(i64, i64), CaptureError> {
    for _ in 0..3 {
        let before = frame_bounds()?;
        let origin = client_to_screen()?;
        if frame_bounds()? == before {
            return Ok((
                i64::from(origin.x) - i64::from(before.left),
                i64::from(origin.y) - i64::from(before.top),
            ));
        }
    }
    Err(api_error(windows::core::Error::new(
        HRESULT::from_win32(ERROR_RETRY.0),
        "캡처 좌표를 읽는 동안 게임 창이 계속 이동했습니다",
    )))
}

fn optional_frame<T>(result: windows::core::Result<T>) -> Result<Option<T>, CaptureError> {
    match result {
        Ok(frame) => Ok(Some(frame)),
        // windows-core 0.62는 성공한 null 인터페이스를 Error::empty로 투영한다.
        Err(error) if error.code().is_ok() => Ok(None),
        Err(error) => Err(api_error(error)),
    }
}

fn select_capture_frame<T>(
    frames: impl IntoIterator<Item = Result<T, CaptureError>>,
    after_drain: impl FnOnce() -> Result<Option<T>, CaptureError>,
) -> Result<Option<T>, CaptureError> {
    let mut fallback = None;
    for frame in frames {
        fallback = Some(frame?);
    }
    Ok(after_drain()?.or(fallback))
}

fn poll_for_frame<T>(
    before_deadline: impl Fn() -> bool,
    try_next_frame: impl Fn() -> Result<Option<T>, CaptureError>,
    wait: impl Fn(),
) -> Result<Option<T>, CaptureError> {
    while before_deadline() {
        if let Some(frame) = try_next_frame()? {
            return Ok(Some(frame));
        }
        wait();
    }
    // 프레임이 기한 전에 도착해도 작업 스레드는 기한 뒤에 깨어날 수 있다.
    try_next_frame()
}

fn discard_resized_frame<F, C>(
    frame: &mut Option<F>,
    cached: &mut Option<C>,
    pool_size: SizeInt32,
    live_size: SizeInt32,
    content_size: impl FnOnce(&F) -> Result<SizeInt32, CaptureError>,
) -> Result<bool, CaptureError> {
    if pool_size == live_size
        && frame
            .as_ref()
            .map(content_size)
            .transpose()?
            .is_none_or(|size| size == live_size)
    {
        return Ok(false);
    }
    *frame = None;
    *cached = None;
    Ok(true)
}

struct CachedFrame {
    texture: ID3D11Texture2D,
    client_size: (u32, u32),
}

fn validate_cached_client_size(
    cached: Option<(u32, u32)>,
    current: impl FnOnce() -> Result<(u32, u32), CaptureError>,
) -> Result<(), CaptureError> {
    let cached = cached.ok_or(CaptureError::Timeout)?;
    if cached != current()? {
        return Err(CaptureError::OutOfClient);
    }
    Ok(())
}

struct Frame(Direct3D11CaptureFrame);
impl Drop for Frame {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

struct MappedTexture<'a> {
    context: &'a ID3D11DeviceContext,
    texture: &'a ID3D11Texture2D,
}

impl Drop for MappedTexture<'_> {
    fn drop(&mut self) {
        // SAFETY: 이 값은 `Map`이 성공한 뒤에만 만들어지며, 같은 텍스처를 여기서 한 번만 푼다.
        unsafe { self.context.Unmap(self.texture, 0) };
    }
}

fn mapped_row_bytes(
    mapped: &D3D11_MAPPED_SUBRESOURCE,
    width: u32,
    height: u32,
) -> Result<usize, CaptureError> {
    if mapped.pData.is_null() {
        return Err(CaptureError::Unsupported("null mapped BGRA data"));
    }
    let row_bytes = (width as usize)
        .checked_mul(4)
        .ok_or(CaptureError::Unsupported("mapped BGRA row size"))?;
    let row_pitch = mapped.RowPitch as usize;
    if row_pitch < row_bytes {
        return Err(CaptureError::Unsupported("short mapped BGRA row pitch"));
    }
    let mapped_len = (height as usize)
        .saturating_sub(1)
        .checked_mul(row_pitch)
        .and_then(|offset| offset.checked_add(row_bytes));
    if mapped_len.is_none_or(|len| {
        len > isize::MAX as usize || mapped.pData.addr().checked_add(len).is_none()
    }) {
        return Err(CaptureError::Unsupported("mapped BGRA image size"));
    }
    Ok(row_bytes)
}

#[derive(Default)]
struct FrameSignal {
    ready: Mutex<bool>,
    changed: Condvar,
}

impl FrameSignal {
    fn notify(&self) {
        *self.ready.lock().unwrap_or_else(|err| err.into_inner()) = true;
        self.changed.notify_one();
    }

    fn wait(&self, deadline: Instant) -> bool {
        let ready = self.ready.lock().unwrap_or_else(|err| err.into_inner());
        let (mut ready, _) = self
            .changed
            .wait_timeout_while(
                ready,
                deadline.saturating_duration_since(Instant::now()),
                |ready| !*ready,
            )
            .unwrap_or_else(|err| err.into_inner());
        std::mem::take(&mut *ready)
    }
}

struct EventSubscription<T> {
    source: T,
    token: i64,
    remove: fn(&T, i64) -> windows::core::Result<()>,
}

impl<T> Drop for EventSubscription<T> {
    fn drop(&mut self) {
        let _ = (self.remove)(&self.source, self.token);
    }
}

struct Session {
    hwnd: Hwnd,
    item: EventSubscription<GraphicsCaptureItem>,
    closed: Arc<AtomicBool>,
    pool: Direct3D11CaptureFramePool,
    frame_token: Option<i64>,
    frame_signal: Arc<FrameSignal>,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    previous: Option<CachedFrame>,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
}

impl Session {
    fn wait_for_frame_until(&self, deadline: Instant) -> Result<Option<Frame>, CaptureError> {
        if self.item.source.Size().map_err(api_error)? != self.size {
            return Ok(None);
        }
        poll_for_frame(
            || Instant::now() < deadline,
            || self.try_next_frame(),
            || {
                self.frame_signal.wait(deadline);
            },
        )
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn check_open(&self) -> Result<(), CaptureError> {
        if self.is_closed() {
            return Err(api_error(windows::core::Error::from_hresult(RO_E_CLOSED)));
        }
        Ok(())
    }

    fn try_next_frame(&self) -> Result<Option<Frame>, CaptureError> {
        self.check_open()?;
        optional_frame(self.pool.TryGetNextFrame()).map(|frame| frame.map(Frame))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(token) = self.frame_token {
            let _ = self.pool.RemoveFrameArrived(token);
        }
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// 첫 캡처에서 창 세션을 시작한다. 창 전경이나 포커스는 변경하지 않는다.
/// BGRA8을 요청하며 변환되지 않은 HDR 텍스처는 거부한다.
/// 풀을 비워 버퍼를 돌려준 뒤 프레임 도착 알림을 최대 100ms 동안 기다린다.
/// 새 프레임이 없으면 비울 때 보관한 마지막 프레임을 쓰고, 그것도 없으면 직전 캐시를 쓴다.
/// 캡처 항목의 현재 크기와 풀 또는 프레임의 크기가 다르면 캐시를 비우고 풀을 다시 만든다.
/// 첫 대기 만료는 `CaptureError::Timeout`이며 클라이언트 크기가 다르면 캐시를 재사용하지 않는다.
pub struct WgcCapturer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt_device: IDirect3DDevice,
    session: Option<Session>,
}

impl Drop for WgcCapturer {
    fn drop(&mut self) {
        self.session = None;
        let _ = self.winrt_device.Close();
    }
}

fn created<T>(object: Option<T>) -> Result<T, CaptureError> {
    object.ok_or_else(|| api_error(windows::core::Error::from_hresult(E_POINTER)))
}

fn check_frame_texture(desc: &D3D11_TEXTURE2D_DESC, size: SizeInt32) -> Result<(), CaptureError> {
    if size.Width <= 0
        || size.Height <= 0
        || desc.Width != size.Width as u32
        || desc.Height != size.Height as u32
        || desc.ArraySize != 1
        || desc.MipLevels != 1
        || desc.SampleDesc.Count != 1
        || desc.SampleDesc.Quality != 0
    {
        return Err(CaptureError::Unsupported("WGC frame texture layout"));
    }
    Ok(())
}

impl WgcCapturer {
    pub fn new() -> Result<Self, CaptureError> {
        crate::winrt::initialize().map_err(api_error)?;
        let mut device = None;
        let mut context = None;
        // SAFETY: 출력 포인터가 가리키는 지역 변수가 호출 동안 살아 있다.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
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
        let device = created(device)?;
        let context = created(context)?;
        let dxgi: IDXGIDevice = device.cast().map_err(api_error)?;
        // SAFETY: `dxgi`는 방금 얻은 살아 있는 장치다.
        let winrt_device = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .map_err(api_error)?
            .cast()
            .map_err(api_error)?;
        Ok(Self {
            device,
            context,
            winrt_device,
            session: None,
        })
    }

    fn bind(&mut self, hwnd: Hwnd) -> Result<(), CaptureError> {
        self.session = None;
        let interop: IGraphicsCaptureItemInterop =
            windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                .map_err(api_error)?;
        let item: GraphicsCaptureItem =
            // SAFETY: 잘못된 창 핸들이면 오류를 돌려준다.
            unsafe { interop.CreateForWindow(to_hwnd(hwnd)) }.map_err(api_error)?;
        let closed = Arc::new(AtomicBool::new(false));
        let closed_flag = Arc::clone(&closed);
        let frame_signal = Arc::new(FrameSignal::default());
        let close_signal = Arc::clone(&frame_signal);
        let on_closed = TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
            crate::ffi_callback(|| {
                closed_flag.store(true, Ordering::Release);
                close_signal.notify();
            });
            Ok(())
        });
        let item = EventSubscription {
            token: item.Closed(&on_closed).map_err(api_error)?,
            source: item,
            remove: GraphicsCaptureItem::RemoveClosed,
        };
        let size = item.source.Size().map_err(api_error)?;
        let pool =
            Direct3D11CaptureFramePool::CreateFreeThreaded(&self.winrt_device, FORMAT, 2, size)
                .map_err(api_error)?;
        let session = match pool.CreateCaptureSession(&item.source) {
            Ok(session) => session,
            Err(error) => {
                let _ = pool.Close();
                return Err(api_error(error));
            }
        };
        let mut session = Session {
            hwnd,
            item,
            closed,
            pool,
            frame_token: None,
            frame_signal: Arc::clone(&frame_signal),
            session,
            size,
            previous: None,
            staging: None,
        };
        let on_frame =
            TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |_, _| {
                crate::ffi_callback(|| frame_signal.notify());
                Ok(())
            });
        session.frame_token = Some(session.pool.FrameArrived(&on_frame).map_err(api_error)?);
        if let Err(error) = session.session.SetIsCursorCaptureEnabled(false) {
            log::debug!("WGC 커서 제외 설정 실패: {error}");
        }
        if let Err(error) = session.session.SetIsBorderRequired(false) {
            log::debug!("WGC 테두리 제외 설정 실패: {error}");
        }
        session.session.StartCapture().map_err(api_error)?;
        self.session = Some(session);
        Ok(())
    }

    pub fn capture(&mut self, hwnd: Hwnd, region: PhysicalRect) -> Result<Image, CaptureError> {
        self.capture_with_timing(hwnd, region, None)
    }

    pub fn capture_with_timing(
        &mut self,
        hwnd: Hwnd,
        region: PhysicalRect,
        mut timing: Option<&mut WgcTiming>,
    ) -> Result<Image, CaptureError> {
        if let Some(timing) = timing.as_deref_mut() {
            *timing = WgcTiming::default();
        }
        if self.session.as_ref().is_some_and(Session::is_closed) {
            self.session = None;
        }
        let result = self.capture_region(hwnd, region, timing);
        if result
            .as_ref()
            .is_err_and(|error| error.is_session_invalid())
        {
            self.session = None;
        }
        result
    }

    fn capture_region(
        &mut self,
        hwnd: Hwnd,
        region: PhysicalRect,
        timing: Option<&mut WgcTiming>,
    ) -> Result<Image, CaptureError> {
        crate::winrt::initialize().map_err(api_error)?;
        let initial_client_size = client_size(hwnd, region)?;
        if let Some(image) = empty_image(region) {
            return Ok(image);
        }
        if self
            .session
            .as_ref()
            .is_none_or(|session| session.hwnd != hwnd)
        {
            self.bind(hwnd)?;
        }
        let Some(mut session) = self.session.take() else {
            return Err(CaptureError::Timeout);
        };
        let result =
            self.capture_with_session(&mut session, hwnd, region, initial_client_size, timing);
        self.session = Some(session);
        result
    }

    fn capture_with_session(
        &self,
        session: &mut Session,
        hwnd: Hwnd,
        region: PhysicalRect,
        initial_client_size: (u32, u32),
        timing: Option<&mut WgcTiming>,
    ) -> Result<Image, CaptureError> {
        let selecting = Instant::now();
        let deadline = selecting + Duration::from_millis(100);
        loop {
            let frames = std::iter::from_fn(|| session.try_next_frame().transpose());
            let mut frame =
                select_capture_frame(frames, || session.wait_for_frame_until(deadline))?;
            session.check_open()?;
            let live_size = session.item.source.Size().map_err(api_error)?;
            if discard_resized_frame(
                &mut frame,
                &mut session.previous,
                session.size,
                live_size,
                |frame| frame.0.ContentSize().map_err(api_error),
            )? {
                session
                    .pool
                    .Recreate(&self.winrt_device, FORMAT, 2, live_size)
                    .map_err(api_error)?;
                session.size = live_size;
            }
            if let Some(frame) = frame {
                let captured_client_size = client_size(hwnd, region)?;
                if captured_client_size != initial_client_size {
                    return Err(CaptureError::OutOfClient);
                }
                let surface = frame.0.Surface().map_err(api_error)?;
                let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(api_error)?;
                let texture: ID3D11Texture2D =
                    // SAFETY: `access`는 살아 있는 프레임 표면이고, 요청한 인터페이스 형식은 반환 타입이 정한다.
                    unsafe { access.GetInterface() }.map_err(api_error)?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                // SAFETY: `desc`는 호출 동안 쓸 수 있다.
                unsafe {
                    texture.GetDesc(&mut desc);
                }
                if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                    // BGRA8을 요청해도 HDR 출력에서는 다른 형식이 올 수 있다(Microsoft Screen capture 문서).
                    log::warn!(
                        "WGC 프레임 형식이 BGRA8이 아닙니다: DXGI_FORMAT {}",
                        desc.Format.0
                    );
                    return Err(CaptureError::Unsupported(
                        "HDR 출력 형식이라 화면을 읽을 수 없습니다. Windows HDR을 끄고 다시 보정하세요",
                    ));
                }
                check_frame_texture(&desc, session.size)?;
                let previous = match session.previous.as_mut() {
                    Some(previous) => previous,
                    None => {
                        desc.Usage = D3D11_USAGE_DEFAULT;
                        desc.BindFlags = 0;
                        desc.CPUAccessFlags = 0;
                        desc.MiscFlags = 0;
                        let mut previous = None;
                        // SAFETY: `desc`와 `previous`가 호출 동안 살아 있고 초기 데이터는 넘기지 않는다.
                        unsafe {
                            self.device
                                .CreateTexture2D(&desc, None, Some(&mut previous))
                        }
                        .map_err(api_error)?;
                        session.previous.insert(CachedFrame {
                            texture: created(previous)?,
                            client_size: captured_client_size,
                        })
                    }
                };
                // SAFETY: 두 텍스처는 같은 장치의 것이다. 창 크기가 바뀌면 `previous`를 버리므로 크기와 형식도 같다.
                unsafe {
                    self.context.CopyResource(&previous.texture, &texture);
                }
                previous.client_size = captured_client_size;
                break;
            }
            if Instant::now() >= deadline {
                validate_cached_client_size(
                    session.previous.as_ref().map(|frame| frame.client_size),
                    || client_size(hwnd, region),
                )?;
                break;
            }
        }
        let reading = timing.as_ref().map(|_| Instant::now());
        let result = self.read_region(session, hwnd, region);
        if let Some((timing, reading)) = timing.zip(reading) {
            timing.read_region = Some(reading.elapsed());
            timing.frame_select = Some(reading.duration_since(selecting));
        }
        result
    }

    fn read_region(
        &self,
        session: &mut Session,
        hwnd: Hwnd,
        region: PhysicalRect,
    ) -> Result<Image, CaptureError> {
        let Session {
            previous, staging, ..
        } = session;
        let (x, y) = crop_origin(
            || {
                let mut bounds = RECT::default();
                // SAFETY: `bounds`는 호출 동안 쓸 수 있고 넘긴 크기가 그 크기와 같다.
                unsafe {
                    DwmGetWindowAttribute(
                        to_hwnd(hwnd),
                        DWMWA_EXTENDED_FRAME_BOUNDS,
                        (&mut bounds as *mut RECT).cast(),
                        size_of::<RECT>() as u32,
                    )
                }
                .map_err(api_error)?;
                Ok(bounds)
            },
            || {
                let mut origin = POINT {
                    x: region.x,
                    y: region.y,
                };
                // SAFETY: `origin`은 호출 동안 쓸 수 있고, 잘못된 창이면 실패를 돌려준다.
                unsafe { ClientToScreen(to_hwnd(hwnd), &mut origin) }
                    .ok()
                    .map_err(api_error)?;
                Ok(origin)
            },
        )?;
        let Some(previous) = previous.as_ref() else {
            return Err(CaptureError::Timeout);
        };
        let source = &previous.texture;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `desc`는 호출 동안 쓸 수 있다.
        unsafe {
            source.GetDesc(&mut desc);
        }
        if x < 0
            || y < 0
            || x + region.width as i64 > desc.Width as i64
            || y + region.height as i64 > desc.Height as i64
        {
            return Err(CaptureError::OutOfClient);
        }
        let (width, height) = (region.width, region.height);
        let staging = match staging.as_ref() {
            Some((tex, w, h)) if *w == width && *h == height => tex,
            _ => {
                let desc = D3D11_TEXTURE2D_DESC {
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
                let mut created_staging = None;
                // SAFETY: `desc`와 `created_staging`이 호출 동안 살아 있고 초기 데이터는 넘기지 않는다.
                unsafe {
                    self.device
                        .CreateTexture2D(&desc, None, Some(&mut created_staging))
                }
                .map_err(api_error)?;
                &staging.insert((created(created_staging)?, width, height)).0
            }
        };
        let area = D3D11_BOX {
            left: x as u32,
            top: y as u32,
            front: 0,
            right: x as u32 + width,
            bottom: y as u32 + height,
            back: 1,
        };
        // SAFETY: 두 텍스처는 같은 장치의 것이고, `area`는 위에서 원본 범위 안임을 확인했다.
        unsafe {
            self.context
                .CopySubresourceRegion(staging, 0, 0, 0, 0, source, 0, Some(&area));
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `staging`은 CPU 읽기용으로 만들었고 `mapped`는 호출 동안 쓸 수 있다.
        unsafe {
            self.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(api_error)?;
        let _mapping = MappedTexture {
            context: &self.context,
            texture: staging,
        };
        let row_bytes = mapped_row_bytes(&mapped, width, height)?;
        let len = row_bytes * height as usize;
        let mut bgra = Vec::new();
        bgra.try_reserve_exact(len)
            .map_err(|_| CaptureError::Unsupported("mapped BGRA allocation"))?;
        let row_pitch = mapped.RowPitch as usize;
        if row_pitch == row_bytes {
            // SAFETY: `mapped_row_bytes`가 null·행 간격·전체 길이를 확인했고, `_mapping`이 매핑을 유지한다.
            let pixels = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), len) };
            bgra.extend_from_slice(pixels);
        } else {
            for row in 0..height as usize {
                let offset = row * row_pitch;
                // SAFETY: `mapped_row_bytes`가 마지막 행까지의 범위를 확인했고, `_mapping`이 매핑을 유지한다.
                let pixels = unsafe {
                    std::slice::from_raw_parts(mapped.pData.cast::<u8>().add(offset), row_bytes)
                };
                bgra.extend_from_slice(pixels);
            }
        }
        Ok(Image {
            width,
            height,
            bgra,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CaptureError, D3D11_MAPPED_SUBRESOURCE, ERROR_RETRY, FrameSignal, HRESULT, POINT, RECT,
        SizeInt32, crop_origin, discard_resized_frame, mapped_row_bytes, optional_frame,
        select_capture_frame, validate_cached_client_size,
    };
    use std::cell::{Cell, RefCell};

    #[test]
    fn failure_before_session_creation_revokes_even_a_zero_token_once() {
        let removed = Cell::new(0);
        let prepare = || -> Result<(), CaptureError> {
            let _registration = super::EventSubscription {
                source: &removed,
                token: 0,
                remove: |count, token| {
                    assert_eq!(token, 0);
                    count.set(count.get() + 1);
                    Err(windows::core::Error::from_hresult(super::RO_E_CLOSED))
                },
            };
            super::created::<()>(None)?;
            Ok(())
        };
        assert!(
            matches!(prepare(), Err(CaptureError::Api(error)) if error.code() == super::E_POINTER)
        );
        assert_eq!(removed.get(), 1);
        assert_eq!(super::created(Some(7)).unwrap(), 7);
    }

    #[test]
    fn texture_copies_require_the_pool_shape_and_one_sample() {
        let size = SizeInt32 {
            Width: 3,
            Height: 5,
        };
        let mut desc = super::D3D11_TEXTURE2D_DESC {
            Width: 3,
            Height: 5,
            ArraySize: 1,
            MipLevels: 1,
            SampleDesc: super::DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        };
        assert!(super::check_frame_texture(&desc, size).is_ok());
        assert!(super::check_frame_texture(&desc, SizeInt32 { Width: 4, ..size }).is_err());
        desc.SampleDesc.Count = 2;
        assert!(super::check_frame_texture(&desc, size).is_err());
        desc.SampleDesc.Count = 1;
        desc.ArraySize = 2;
        assert!(super::check_frame_texture(&desc, size).is_err());
    }

    #[test]
    fn frame_callback_can_signal_after_a_waiter_panics() {
        let signal = FrameSignal::default();
        let _ = std::panic::catch_unwind(|| {
            let _locked = signal.ready.lock().unwrap();
            panic!("waiter failed");
        });
        signal.notify();
        assert!(signal.wait(std::time::Instant::now()));
    }

    #[test]
    fn expired_wait_consumes_a_prior_notification_once() {
        let signal = FrameSignal::default();
        let deadline = std::time::Instant::now();
        signal.notify();
        assert!(signal.wait(deadline));
        assert!(!signal.wait(deadline));
    }

    #[test]
    fn crop_origin_retries_when_the_window_moves_during_coordinate_conversion() {
        for keeps_moving in [false, true] {
            let offset = Cell::new(0);
            let conversions = Cell::new(0);
            let result = crop_origin(
                || {
                    let offset = offset.get();
                    Ok(RECT {
                        left: 100 + offset,
                        top: 200 - offset,
                        right: 900 + offset,
                        bottom: 800 - offset,
                    })
                },
                || {
                    if conversions.get() == 0 || keeps_moving {
                        offset.set(offset.get() + 30);
                    }
                    conversions.set(conversions.get() + 1);
                    Ok(POINT {
                        x: 112 + offset.get(),
                        y: 218 - offset.get(),
                    })
                },
            );
            if keeps_moving {
                assert!(matches!(result, Err(CaptureError::Api(error))
                    if error.code() == HRESULT::from_win32(ERROR_RETRY.0)));
                assert_eq!(conversions.get(), 3);
            } else {
                assert_eq!(result.unwrap(), (12, 18));
                assert_eq!(conversions.get(), 2);
            }
        }
    }

    #[test]
    fn mapped_rows_require_data_and_enough_pitch() {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE {
            RowPitch: 8,
            ..Default::default()
        };
        assert!(mapped_row_bytes(&mapped, 2, 2).is_err());

        mapped.pData = std::ptr::NonNull::dangling().as_ptr();
        assert!(mapped_row_bytes(&mapped, 3, 2).is_err());
        assert_eq!(mapped_row_bytes(&mapped, 2, 2).unwrap(), 8);
        assert_eq!(mapped_row_bytes(&mapped, 1, 2).unwrap(), 4);
    }

    #[test]
    fn mapped_rows_reject_an_unaddressable_image() {
        let mapped = D3D11_MAPPED_SUBRESOURCE {
            pData: std::ptr::NonNull::dangling().as_ptr(),
            RowPitch: u32::MAX,
            ..Default::default()
        };
        assert!(mapped_row_bytes(&mapped, 1, u32::MAX).is_err());
        let wrapped = D3D11_MAPPED_SUBRESOURCE {
            pData: std::ptr::without_provenance_mut(usize::MAX - 3),
            RowPitch: 4,
            ..Default::default()
        };
        assert!(mapped_row_bytes(&wrapped, 1, 2).is_err());
    }

    #[test]
    fn selection_releases_older_frames_before_waiting_and_fallback_after_selection() {
        struct TrackedFrame<'a> {
            name: &'static str,
            released: &'a RefCell<Vec<&'static str>>,
        }
        impl Drop for TrackedFrame<'_> {
            fn drop(&mut self) {
                self.released.borrow_mut().push(self.name);
            }
        }

        let released = RefCell::new(Vec::new());
        let frames = ["old", "newer", "newest"].into_iter().map(|name| {
            if name == "newest" {
                assert_eq!(*released.borrow(), ["old"]);
            }
            Ok(TrackedFrame {
                name,
                released: &released,
            })
        });
        let newest = select_capture_frame(frames, || {
            assert_eq!(*released.borrow(), ["old", "newer"]);
            Ok(Some(TrackedFrame {
                name: "after drain",
                released: &released,
            }))
        })
        .unwrap()
        .unwrap();
        assert_eq!(newest.name, "after drain");
        assert_eq!(*released.borrow(), ["old", "newer", "newest"]);
        drop(newest);
        assert_eq!(
            *released.borrow(),
            ["old", "newer", "newest", "after drain"]
        );
    }

    #[test]
    fn after_drain_frame_takes_priority_over_buffered_frames() {
        assert_eq!(
            select_capture_frame([Ok(1), Ok(2)], || Ok(Some(3))).unwrap(),
            Some(3)
        );
    }

    #[test]
    fn frame_arriving_before_deadline_wins_after_late_wakeup() {
        for buffered in [Some("창고 열림"), None] {
            let pending = Cell::new(None);
            let expired = Cell::new(false);
            let frame = select_capture_frame(buffered.map(Ok), || {
                super::poll_for_frame(
                    || !expired.get(),
                    || Ok(pending.take()),
                    || {
                        pending.set(Some("창고 닫힘"));
                        expired.set(true);
                    },
                )
            })
            .unwrap();
            assert_eq!(frame, Some("창고 닫힘"));
        }
    }

    #[test]
    fn no_after_drain_frame_uses_newest_buffered_frame() {
        assert_eq!(
            select_capture_frame([Ok(1), Ok(2)], || Ok(None)).unwrap(),
            Some(2)
        );
    }

    #[test]
    fn resize_with_only_a_buffered_old_frame_times_out_without_caching_it() {
        let old = SizeInt32 {
            Width: 1920,
            Height: 1080,
        };
        let live = SizeInt32 {
            Width: 1280,
            Height: 720,
        };
        for pool_size in [old, live] {
            let mut frame =
                select_capture_frame([Ok((old, [1_u8, 2, 3, 255]))], || Ok(None)).unwrap();
            let mut cached = Some(((1920, 1080), [4_u8, 5, 6, 255]));

            assert!(
                discard_resized_frame(&mut frame, &mut cached, pool_size, live, |frame| {
                    Ok(frame.0)
                })
                .unwrap()
            );
            assert!(frame.is_none());
            assert!(cached.is_none());

            let mut fresh =
                select_capture_frame::<(SizeInt32, [u8; 4])>(std::iter::empty(), || Ok(None))
                    .unwrap();
            assert!(
                !discard_resized_frame(&mut fresh, &mut cached, live, live, |frame: &(_, _)| {
                    Ok(frame.0)
                })
                .unwrap()
            );
            assert!(fresh.is_none());
            assert!(matches!(
                validate_cached_client_size(cached.map(|(size, _)| size), || Ok((1280, 720))),
                Err(CaptureError::Timeout)
            ));
        }
    }

    #[test]
    fn initially_empty_pool_uses_frame_that_arrives_after_drain() {
        assert_eq!(
            select_capture_frame(std::iter::empty(), || Ok(Some(7))).unwrap(),
            Some(7)
        );
    }

    #[test]
    fn empty_pool_without_new_frame_returns_none() {
        let frame = select_capture_frame::<u8>(std::iter::empty(), || Ok(None)).unwrap();
        assert!(frame.is_none());
    }

    #[test]
    fn frame_selection_propagates_pool_errors() {
        assert!(matches!(
            select_capture_frame([Ok(1), Err(CaptureError::OutOfClient)], || {
                panic!("풀 오류 뒤에는 새 프레임을 기다리지 않는다")
            }),
            Err(CaptureError::OutOfClient)
        ));
    }

    #[test]
    fn after_drain_errors_do_not_return_stale_fallback() {
        assert!(matches!(
            select_capture_frame([Ok(1)], || Err(CaptureError::OutOfClient)),
            Err(CaptureError::OutOfClient)
        ));
    }

    #[test]
    fn first_timeout_has_no_frame() {
        assert!(matches!(
            validate_cached_client_size(None, || panic!("캐시가 없으면 창 크기가 필요 없다")),
            Err(CaptureError::Timeout)
        ));
    }

    #[test]
    fn timeout_reuses_cache_only_at_the_original_client_size() {
        let cached_size = Some((64, 64));
        assert!(validate_cached_client_size(cached_size, || Ok((64, 64))).is_ok());
        for current in [(63, 64), (64, 63), (65, 64), (64, 65)] {
            assert!(matches!(
                validate_cached_client_size(cached_size, || Ok(current)),
                Err(CaptureError::OutOfClient)
            ));
        }
        assert!(matches!(
            validate_cached_client_size(cached_size, || Err(CaptureError::OutOfClient)),
            Err(CaptureError::OutOfClient)
        ));
    }

    #[test]
    fn successful_null_frame_means_no_update() {
        let result = optional_frame::<u8>(Err(windows::core::Error::empty()));
        assert_eq!(result.unwrap(), None);
    }

    #[test]
    fn frame_api_failure_is_not_timeout() {
        let result = optional_frame::<u8>(Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_ACCESSDENIED,
        )));
        assert!(matches!(result, Err(CaptureError::Api(_))));
    }
}
