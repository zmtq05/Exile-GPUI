use std::mem::MaybeUninit;
use std::sync::atomic::Ordering;
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, HANDLE, HGLOBAL, HWND, SetLastError,
};
use windows::Win32::Graphics::Gdi::{GetEnhMetaFileBits, HENHMETAFILE};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner,
    IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_ENHMETAFILE, CF_UNICODETEXT};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{Owned, w};

use super::{
    ClipboardError, FineTimer, MAX_PUBLIC_BYTES, OUR_SEQUENCE, RECOVERY_DELAYS_MS, sequence,
};

impl FineTimer {
    pub fn begin() -> Self {
        // SAFETY: Drop에서 같은 주기로 해제한다.
        unsafe { timeBeginPeriod(1) };
        Self
    }
}
impl Drop for FineTimer {
    fn drop(&mut self) {
        // SAFETY: begin의 요청과 짝을 이룬다.
        unsafe { timeEndPeriod(1) };
    }
}

pub(super) struct Clipboard {
    hwnd: HWND,
    opened: bool,
}
impl Clipboard {
    pub(super) fn open() -> Result<Self, ClipboardError> {
        // SAFETY: STATIC은 시스템 클래스다. 표시하지 않는 메시지 전용 창으로,
        // 활성화 없이 EmptyClipboard/SetClipboardData의 유효한 소유자를 제공한다.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map_err(|_| ClipboardError::Open)?;
        if let Err(error) = Self::lock(hwnd) {
            // SAFETY: 열기에 성공하지 않은 이 스레드의 창이다.
            let _ = unsafe { DestroyWindow(hwnd) };
            return Err(error);
        }
        Ok(Self { hwnd, opened: true })
    }

    fn lock(hwnd: HWND) -> Result<(), ClipboardError> {
        for attempt in 0..20 {
            // SAFETY: 호출자가 소유한 메시지 전용 창은 아직 유효하다.
            if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
                return Ok(());
            }
            if attempt < 19 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Err(ClipboardError::Open)
    }

    pub(super) fn finish_write(mut self, expected: HANDLE) -> Result<u32, ClipboardError> {
        // SAFETY: 이 스레드가 연 클립보드다. 닫을 때 합성 형식의 번호 변경이 완료된다.
        unsafe { CloseClipboard() }.map_err(|_| ClipboardError::PublishedWrite)?;
        self.opened = false;
        let mut locked = Self::lock(self.hwnd);
        for delay in RECOVERY_DELAYS_MS {
            if locked.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(u64::from(delay)));
            locked = Self::lock(self.hwnd);
        }
        locked.map_err(|_| ClipboardError::PublishedWrite)?;
        self.opened = true;
        // SAFETY: 다시 열린 구간에서 창 소유자와 메모리 핸들만 비교한다.
        let unchanged = unsafe {
            GetClipboardOwner().ok() == Some(self.hwnd)
                && GetClipboardData(CF_UNICODETEXT.0.into()).ok() == Some(expected)
        };
        if !unchanged {
            return Err(ClipboardError::PublishedWrite);
        }
        let seq = sequence();
        if seq == 0 {
            return Err(ClipboardError::PublishedWrite);
        }
        OUR_SEQUENCE.store(seq, Ordering::Release);
        Ok(seq)
    }

    pub(super) fn finish_restore(mut self) -> Option<u32> {
        // SAFETY: 이 스레드가 연 클립보드다. 닫을 때 합성 형식의 번호 변경이 완료된다.
        if unsafe { CloseClipboard() }.is_err() {
            return None;
        }
        self.opened = false;
        let mut locked = Self::lock(self.hwnd);
        for delay in RECOVERY_DELAYS_MS {
            if locked.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(u64::from(delay)));
            locked = Self::lock(self.hwnd);
        }
        if locked.is_err() {
            return None;
        }
        self.opened = true;
        // SAFETY: 다시 열린 구간에서 창 소유자가 여전히 우리 창인지 확인한 뒤 번호를 읽는다.
        if unsafe { GetClipboardOwner().ok() } != Some(self.hwnd) {
            return None;
        }
        let seq = sequence();
        (seq != 0).then_some(seq)
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: 이 스레드가 연 클립보드를 닫은 뒤 소유 창을 파괴한다.
        unsafe {
            if self.opened {
                let _ = CloseClipboard();
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub(super) fn present(format: u32) -> bool {
    // SAFETY: 등록된 형식이나 표준 형식의 존재 여부만 조회한다.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

pub(super) fn next_format(previous: u32) -> Result<u32, ClipboardError> {
    // SAFETY: 열린 클립보드에서 직전 형식 다음을 조회한다. 0은 열거 완료 또는 오류다.
    unsafe {
        SetLastError(ERROR_SUCCESS);
        let format = EnumClipboardFormats(previous);
        if format == 0 && GetLastError() != ERROR_SUCCESS {
            return Err(ClipboardError::Read);
        }
        Ok(format)
    }
}

pub(super) fn read_emf(remaining: usize) -> Result<Vec<u8>, ClipboardError> {
    // SAFETY: 호출자는 클립보드를 열고 있으며 핸들은 Windows 소유다.
    let handle =
        unsafe { GetClipboardData(CF_ENHMETAFILE.0.into()) }.map_err(|_| ClipboardError::Read)?;
    let handle = HENHMETAFILE(handle.0);
    // SAFETY: 클립보드를 열어 둔 동안 핸들이 유효하다. 먼저 필요한 크기를 얻는다.
    let size = unsafe { GetEnhMetaFileBits(handle, None) };
    check_read_size(size as usize, remaining)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size as usize)
        .map_err(|_| ClipboardError::Read)?;
    bytes.resize(size as usize, 0);
    // SAFETY: 조회한 크기만큼 쓰기 가능한 버퍼를 전달한다.
    if unsafe { GetEnhMetaFileBits(handle, Some(&mut bytes)) } != size {
        return Err(ClipboardError::Read);
    }
    Ok(bytes)
}

fn check_read_size(size: usize, remaining: usize) -> Result<(), ClipboardError> {
    if size == 0 {
        Err(ClipboardError::Read)
    } else if size > remaining.min(isize::MAX as usize) {
        Err(ClipboardError::TooLarge)
    } else {
        Ok(())
    }
}

pub(super) struct Block {
    handle: HGLOBAL,
    pub(super) pointer: *const u8,
    pub(super) size: usize,
}
impl Block {
    pub(super) fn read_present(
        format: u32,
        remaining: usize,
    ) -> Result<Option<Self>, ClipboardError> {
        if !present(format) {
            return Ok(None);
        }
        Self::read(format, remaining).map(Some)
    }

    pub(super) fn read(format: u32, remaining: usize) -> Result<Self, ClipboardError> {
        // SAFETY: 호출자는 클립보드를 열고 있으며 핸들은 Windows 소유다.
        let handle = unsafe {
            HGLOBAL(
                GetClipboardData(format)
                    .map_err(|_| ClipboardError::Read)?
                    .0,
            )
        };
        // SAFETY: 열린 클립보드가 메모리의 수명을 보장한다.
        unsafe { Self::lock(handle, remaining) }
    }

    /// 호출자는 반환된 Block이 해제될 때까지 전역 메모리를 유지해야 한다.
    pub(super) unsafe fn lock(handle: HGLOBAL, remaining: usize) -> Result<Self, ClipboardError> {
        // SAFETY: 호출자가 수명을 보장하는 전역 메모리를 잠그고 Drop에서 잠금을 해제한다.
        unsafe {
            let size = GlobalSize(handle);
            check_read_size(size, remaining)?;
            let pointer = GlobalLock(handle).cast::<u8>();
            if pointer.is_null() {
                return Err(ClipboardError::Read);
            }
            Ok(Self {
                handle,
                pointer,
                size,
            })
        }
    }

    pub(super) fn copy_opaque(&self) -> Result<Vec<MaybeUninit<u8>>, ClipboardError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(self.size)
            .map_err(|_| ClipboardError::Read)?;
        // SAFETY: 잠근 GlobalSize 범위를 복사하되, 원본 블록의 초기화 여부를 알 수 없는 끝부분도 MaybeUninit으로 그대로 보존한다.
        unsafe {
            std::ptr::copy_nonoverlapping(self.pointer.cast(), bytes.as_mut_ptr(), self.size);
            bytes.set_len(self.size);
        }
        Ok(bytes)
    }

    /// 원본이 채우지 않은 바이트가 있어도 초기화된 값으로 해석할 수 있게 OS가 버퍼를 채운다.
    pub(super) fn copy_initialized(&self) -> Result<Vec<u8>, ClipboardError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(self.size)
            .map_err(|_| ClipboardError::Read)?;
        bytes.resize(self.size, 0);
        // SAFETY: 잠근 GlobalSize 범위를 같은 크기의 초기화된 버퍼로 복사한다.
        unsafe {
            ReadProcessMemory(
                GetCurrentProcess(),
                self.pointer.cast(),
                bytes.as_mut_ptr().cast(),
                self.size,
                None,
            )
        }
        .map_err(|_| ClipboardError::Read)?;
        Ok(bytes)
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: Block::read가 성공적으로 잠갔으며 클립보드는 아직 열려 있다.
        let _ = unsafe { GlobalUnlock(self.handle) };
    }
}
pub(super) fn read_dword(format: u32) -> Option<u32> {
    let block = Block::read(format, isize::MAX as usize).ok()?;
    if block.size < size_of::<u32>() {
        return None;
    }
    // SAFETY: 최소 DWORD 크기를 확인했고 잠금이 유지된다.
    Some(unsafe { block.pointer.cast::<u32>().read_unaligned() })
}
pub(super) struct Text {
    block: Block,
    end: usize,
}
impl Text {
    pub(super) fn units(&self) -> &[u16] {
        // SAFETY: read_utf16에서 NUL 위치와 메모리 크기를 확인했고 잠금이 유지된다.
        unsafe { std::slice::from_raw_parts(self.block.pointer.cast::<u16>(), self.end + 1) }
    }
}
pub(super) fn read_current_utf16() -> Result<Option<Text>, ClipboardError> {
    Block::read_present(CF_UNICODETEXT.0.into(), MAX_PUBLIC_BYTES)?
        .map(read_utf16)
        .transpose()
}

fn read_utf16(block: Block) -> Result<Text, ClipboardError> {
    let pointer = block.pointer.cast::<u16>();
    let end = (0..block.size / size_of::<u16>())
        // SAFETY: CF_UNICODETEXT는 NUL까지 초기화된 UTF-16을 제공한다. 잠근 범위 안에서
        // 한 단위씩 읽고 NUL 뒤의 할당 패딩에는 접근하지 않는다.
        .find(|&index| unsafe { pointer.add(index).read() == 0 })
        .ok_or(ClipboardError::Read)?;
    Ok(Text { block, end })
}
pub(super) fn allocate<T: Copy>(data: &[T]) -> Result<Owned<HGLOBAL>, ClipboardError> {
    // SAFETY: 정확한 크기를 할당하고 잠근 구간 안에서만 복사한다. 실패 시 Owned가 해제한다.
    unsafe {
        let memory = Owned::new(
            GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size_of_val(data))
                .map_err(|_| ClipboardError::Write)?,
        );
        let target = GlobalLock(*memory);
        if target.is_null() {
            return Err(ClipboardError::Write);
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), target.cast::<T>(), data.len());
        let _ = GlobalUnlock(*memory);
        Ok(memory)
    }
}
pub(super) enum ClipboardMemory {
    Global(Owned<HGLOBAL>),
    Emf(Owned<HENHMETAFILE>),
}

impl ClipboardMemory {
    pub(super) fn publish(self, format: u32) -> Result<(), ClipboardError> {
        let handle = match &self {
            Self::Global(memory) => HANDLE(memory.0),
            Self::Emf(memory) => HANDLE(memory.0),
        };
        // SAFETY: 성공 시 소유권은 Windows로 넘어가고 실패 시 Owned가 핸들을 해제한다.
        unsafe { SetClipboardData(format, Some(handle)) }.map_err(|_| ClipboardError::Write)?;
        std::mem::forget(self);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_exposes_only_the_units_through_the_first_nul() {
        let data = [
            MaybeUninit::new(u16::from(b'A')),
            MaybeUninit::new(0),
            MaybeUninit::uninit(),
        ];
        let memory = allocate(&data).unwrap();
        // SAFETY: 시험이 전역 메모리를 소유한다. 앞 두 단위만 초기화했다.
        let block = unsafe { Block::lock(*memory, MAX_PUBLIC_BYTES) }.unwrap();
        assert!(block.size >= size_of_val(&data));
        assert_eq!(read_utf16(block).unwrap().units(), [u16::from(b'A'), 0]);
    }

    #[test]
    fn utf16_rejects_missing_nul_and_an_incomplete_final_unit() {
        let data = [u16::from(b'A'), u16::from(b'B'), 0];
        let memory = allocate(&data).unwrap();
        for size in [1, 4, 5] {
            // SAFETY: 시험이 전역 메모리를 소유한다.
            let mut block = unsafe { Block::lock(*memory, MAX_PUBLIC_BYTES) }.unwrap();
            assert!(size <= block.size);
            block.size = size;
            assert!(matches!(read_utf16(block), Err(ClipboardError::Read)));
        }
    }
}
