use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput,
    IDXGIOutput6,
};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::core::Interface;

use super::{CaptureError, api_error, native};
use crate::Hwnd;

/// 창과 같은 모니터의 현재 DXGI 출력 색 공간으로 HDR 활성 여부를 판정한다.
pub fn hdr_active(hwnd: Hwnd) -> Result<bool, CaptureError> {
    let (_, output) = output_for_window(hwnd)?;
    let output: IDXGIOutput6 = output.cast().map_err(api_error)?;
    let desc = unsafe { output.GetDesc1() }.map_err(api_error)?;
    Ok(desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020)
}

pub(super) fn output_for_window(hwnd: Hwnd) -> Result<(IDXGIAdapter1, IDXGIOutput), CaptureError> {
    let monitor = unsafe { MonitorFromWindow(native(hwnd), MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return Err(CaptureError::Unsupported("창에 대응하는 모니터가 없습니다"));
    }
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.map_err(api_error)?;
    let mut adapter_index = 0;
    loop {
        let adapter = match unsafe { factory.EnumAdapters1(adapter_index) } {
            Ok(adapter) => adapter,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(api_error(error)),
        };
        let mut output_index = 0;
        loop {
            let output = match unsafe { adapter.EnumOutputs(output_index) } {
                Ok(output) => output,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => return Err(api_error(error)),
            };
            if unsafe { output.GetDesc() }.map_err(api_error)?.Monitor == monitor {
                return Ok((adapter, output));
            }
            output_index += 1;
        }
        adapter_index += 1;
    }
    Err(CaptureError::Unsupported(
        "모니터에 대응하는 DXGI 출력이 없습니다",
    ))
}
