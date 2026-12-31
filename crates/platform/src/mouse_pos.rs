//! Per-Monitor V2 프로세스의 물리 픽셀 커서 좌표 조회.

use exile_core::geometry::PhysicalPoint;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_LBUTTON, VK_RBUTTON},
    WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_SWAPBUTTON},
};

/// 좌표 조회 실패 시 None을 돌려준다. DPI 논리 좌표 변환은 하지 않는다.
pub fn cursor_physical() -> Option<PhysicalPoint> {
    cursor_with(|point| {
        // SAFETY: 쓰기 가능한 POINT가 호출 동안 유효하다.
        unsafe { GetCursorPos(point) }
    })
}

fn cursor_with(
    read: impl FnOnce(&mut POINT) -> windows::core::Result<()>,
) -> Option<PhysicalPoint> {
    let mut point = POINT::default();
    read(&mut point).ok()?;
    Some(PhysicalPoint {
        x: point.x,
        y: point.y,
    })
}

// 창 밖에서 버튼을 놓고 다음 커서 확인 전에 다시 눌러도 이전 드래그를 끝낸다.
static PRIMARY_RELEASES: AtomicU64 = AtomicU64::new(0);

pub fn primary_releases() -> u64 {
    PRIMARY_RELEASES.load(Ordering::Relaxed)
}

pub(crate) fn record_release(right: bool) {
    // SAFETY: 시스템의 좌우 버튼 교환 설정만 읽는다.
    if right == unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 } {
        PRIMARY_RELEASES.fetch_add(1, Ordering::Relaxed);
    }
}

/// GetAsyncKeyState reports physical buttons, even when their roles are swapped.
pub fn primary_button_down() -> bool {
    // SAFETY: 상수 번호를 값으로 넘겨 시스템 상태만 읽는다.
    unsafe {
        primary_down(GetSystemMetrics(SM_SWAPBUTTON) != 0, |button| {
            GetAsyncKeyState(i32::from(button.0))
        })
    }
}

fn primary_down(swapped: bool, state: impl FnOnce(VIRTUAL_KEY) -> i16) -> bool {
    state(if swapped { VK_RBUTTON } else { VK_LBUTTON }) < 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::E_ACCESSDENIED;

    #[test]
    fn failed_cursor_query_discards_even_a_partially_written_point() {
        assert_eq!(
            cursor_with(|point| {
                point.x = 123;
                Err(E_ACCESSDENIED.into())
            }),
            None
        );
        let point = cursor_with(|point| {
            point.x = i32::MIN;
            point.y = i32::MAX;
            Ok(())
        });
        assert_eq!(
            point,
            Some(PhysicalPoint {
                x: i32::MIN,
                y: i32::MAX
            })
        );
    }

    #[test]
    fn only_the_high_bit_of_the_primary_button_counts_as_held() {
        for (swapped, expected) in [(true, VK_RBUTTON), (false, VK_LBUTTON)] {
            for (value, held) in [(0, false), (1, false), (i16::MIN, true), (-1, true)] {
                let down = primary_down(swapped, |button| {
                    assert_eq!(button, expected);
                    value
                });
                assert_eq!(down, held);
            }
        }
    }
}
