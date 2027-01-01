use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput,
    IDXGIOutput6,
};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::core::Interface;

use super::{CaptureError, api_error};
use crate::{Hwnd, to_hwnd};

/// 창과 같은 모니터의 현재 DXGI 출력 색 공간으로 HDR 활성 여부를 판정한다.
pub fn hdr_active(hwnd: Hwnd) -> Result<bool, CaptureError> {
    let (_, output) = output_for_window(hwnd)?;
    let output: IDXGIOutput6 = output.cast().map_err(api_error)?;
    // SAFETY: `output`은 살아 있는 DXGI 출력이고 결과는 값으로 받는다.
    let desc = unsafe { output.GetDesc1() }.map_err(api_error)?;
    Ok(desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020)
}

pub(super) fn output_for_window(hwnd: Hwnd) -> Result<(IDXGIAdapter1, IDXGIOutput), CaptureError> {
    super::client_rect(hwnd)?;
    // SAFETY: 창 핸들은 값으로만 넘긴다. 화면 밖에 있는 창은 가까운 모니터로 판정한다.
    let monitor = unsafe { MonitorFromWindow(to_hwnd(hwnd), MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return Err(CaptureError::Unsupported("창에 대응하는 모니터가 없습니다"));
    }
    // SAFETY: 인자 없이 새 팩터리를 만들고 반환된 참조를 소유한다.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.map_err(api_error)?;
    let mut adapter_index = 0;
    loop {
        // SAFETY: `factory`가 살아 있고 범위 밖 번호는 오류로 돌아온다.
        let adapter = match unsafe { factory.EnumAdapters1(adapter_index) } {
            Ok(adapter) => adapter,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(api_error(error)),
        };
        let mut output_index = 0;
        loop {
            // SAFETY: `adapter`가 살아 있고 범위 밖 번호는 오류로 돌아온다.
            let output = match unsafe { adapter.EnumOutputs(output_index) } {
                Ok(output) => output,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => return Err(api_error(error)),
            };
            // SAFETY: `output`은 방금 열거한 살아 있는 출력이다.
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
