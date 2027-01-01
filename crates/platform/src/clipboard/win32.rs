use std::mem::MaybeUninit;
use std::sync::atomic::Ordering;
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, HANDLE, HGLOBAL, HWND, SetLastError,
};
use windows::Win32::Graphics::Gdi::{GetEnhMetaFileBits, HENHMETAFILE};
use windows::Win32::Media::{TIMERR_NOERROR, timeBeginPeriod, timeEndPeriod};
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
        // SAFETY: 성공한 요청만 같은 주기로 해제한다.
        Self::after_begin(unsafe { timeBeginPeriod(1) }, || {
            // SAFETY: 이 정리 함수는 성공한 1ms 요청마다 한 번만 실행된다.
            unsafe { timeEndPeriod(1) };
        })
    }

    fn after_begin(status: u32, end: fn()) -> Self {
        Self((status == TIMERR_NOERROR).then_some(end))
    }
}

impl Drop for FineTimer {
    fn drop(&mut self) {
        if let Some(end) = self.0.take() {
            end();
        }
    }
}

pub(super) struct Clipboard {
    hwnd: HWND,
    opened: bool,
}
impl Clipboard {
    pub(super) fn open() -> Result<Self, ClipboardError> {
        Self::open_with(Self::lock)
    }

    fn open_with(
        lock: impl FnOnce(HWND) -> Result<(), ClipboardError>,
    ) -> Result<Self, ClipboardError> {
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
        let mut clipboard = Self {
            hwnd,
            opened: false,
        };
        lock(hwnd)?;
        clipboard.opened = true;
        Ok(clipboard)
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

    fn recover_lock(hwnd: HWND) -> Result<(), ClipboardError> {
        let mut locked = Self::lock(hwnd);
        for delay in RECOVERY_DELAYS_MS {
            if locked.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(u64::from(delay)));
            locked = Self::lock(hwnd);
        }
        locked
    }

    fn reopen_with(
        &mut self,
        relock: impl FnOnce(HWND) -> Result<(), ClipboardError>,
    ) -> Result<(), ClipboardError> {
        // SAFETY: 이 스레드에서 연 클립보드다. 창을 유지한 채 잠금만 놓는다.
        unsafe { CloseClipboard() }.map_err(|_| ClipboardError::PublishedWrite)?;
        self.opened = false;
        relock(self.hwnd).map_err(|_| ClipboardError::PublishedWrite)?;
        self.opened = true;
        Ok(())
    }

    pub(super) fn published_sequence(&self) -> Result<u32, ClipboardError> {
        let seq = sequence();
        (seq != 0)
            .then_some(seq)
            .ok_or(ClipboardError::PublishedWrite)
    }

    fn confirm_publication(&mut self, text: Option<HANDLE>) -> Result<u32, ClipboardError> {
        self.reopen_with(Self::recover_lock)?;
        // SAFETY: 클립보드를 다시 연 상태에서 소유 창을 확인하고, 쓰기 직후에는 텍스트 핸들도 비교한다.
        let unchanged = unsafe {
            GetClipboardOwner().ok() == Some(self.hwnd)
                && text.is_none_or(|expected| {
                    GetClipboardData(CF_UNICODETEXT.0.into()).ok() == Some(expected)
                })
        };
        if !unchanged {
            return Err(ClipboardError::PublishedWrite);
        }
        self.published_sequence()
    }

    pub(super) fn finish_write(mut self, expected: HANDLE) -> Result<u32, ClipboardError> {
        let seq = self.confirm_publication(Some(expected))?;
        OUR_SEQUENCE.store(seq, Ordering::Release);
        Ok(seq)
    }

    pub(super) fn finish_restore(mut self) -> Option<u32> {
        self.confirm_publication(None).ok()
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

fn read_emf(remaining: usize) -> Result<Vec<u8>, ClipboardError> {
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

impl Clipboard {
    pub(super) fn read(&self, format: u32, remaining: usize) -> Result<Vec<u8>, ClipboardError> {
        if format == u32::from(CF_ENHMETAFILE.0) {
            return read_emf(remaining);
        }
        Block::read(self, format, remaining)?.copy_initialized()
    }

    pub(super) fn read_prefix<const N: usize>(&self, format: u32) -> Option<[u8; N]> {
        let block = Block::read(self, format, isize::MAX as usize).ok()?;
        let mut bytes = [0; N];
        block.copy_into(&mut bytes).ok()?;
        Some(bytes)
    }

    pub(super) fn read_current_utf16(&self) -> Result<Option<Text>, ClipboardError> {
        let format = CF_UNICODETEXT.0.into();
        if !present(format) {
            return Ok(None);
        }
        read_utf16(self.read(format, MAX_PUBLIC_BYTES)?).map(Some)
    }
}

struct Block<'a> {
    handle: HGLOBAL,
    pointer: *const u8,
    size: usize,
    owner: std::marker::PhantomData<&'a ()>,
}

impl<'a> Block<'a> {
    fn read(_open: &'a Clipboard, format: u32, remaining: usize) -> Result<Self, ClipboardError> {
        // SAFETY: 이 구간에는 클립보드가 열려 있고 HGLOBAL 형식만 조회한다.
        let handle = unsafe { GetClipboardData(format) }.map_err(|_| ClipboardError::Read)?;
        // SAFETY: 반환값의 수명이 열려 있는 클립보드를 빌린 기간으로 제한된다.
        unsafe { Self::lock(HGLOBAL(handle.0), remaining) }
    }

    /// 호출자는 'a 동안 전역 메모리를 유지해야 한다.
    unsafe fn lock(handle: HGLOBAL, remaining: usize) -> Result<Self, ClipboardError> {
        if handle.is_invalid() {
            return Err(ClipboardError::Read);
        }
        // SAFETY: 호출자가 보유한 메모리의 크기를 확인한 후 잠근다. 잠금은 Drop에서 푼다.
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
                owner: std::marker::PhantomData,
            })
        }
    }

    fn copy_initialized(&self) -> Result<Vec<u8>, ClipboardError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(self.size)
            .map_err(|_| ClipboardError::Read)?;
        bytes.resize(self.size, 0);
        self.copy_into(&mut bytes)?;
        Ok(bytes)
    }

    fn copy_into(&self, bytes: &mut [u8]) -> Result<(), ClipboardError> {
        if bytes.len() > self.size {
            return Err(ClipboardError::Read);
        }
        let mut copied = 0;
        // SAFETY: 잠근 할당 안에서만 읽고, 게시자가 초기화하지 않은 패딩은 Rust 값으로 읽지 않는다.
        unsafe {
            ReadProcessMemory(
                GetCurrentProcess(),
                self.pointer.cast(),
                bytes.as_mut_ptr().cast(),
                bytes.len(),
                Some(&mut copied),
            )
        }
        .map_err(|_| ClipboardError::Read)?;
        if copied != bytes.len() {
            return Err(ClipboardError::Read);
        }
        Ok(())
    }
}

impl Drop for Block<'_> {
    fn drop(&mut self) {
        // SAFETY: 이 객체가 얻은 잠금을 한 번 푼다. 마지막 잠금을 풀어도 반환값이 0이다.
        let _ = unsafe { GlobalUnlock(self.handle) };
    }
}

#[cfg(test)]
pub(super) fn read_owned(
    memory: &Owned<HGLOBAL>,
    remaining: usize,
) -> Result<Vec<u8>, ClipboardError> {
    // SAFETY: 복사와 잠금 해제가 모두 끝날 때까지 할당을 빌린다.
    unsafe { Block::lock(**memory, remaining) }?.copy_initialized()
}

pub(super) struct Text(Vec<u8>);

impl Text {
    pub(super) fn units(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        self.0
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
    }
}

fn read_utf16(mut bytes: Vec<u8>) -> Result<Text, ClipboardError> {
    let end = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .position(|pair| *pair == [0, 0])
        .ok_or(ClipboardError::Read)?;
    bytes.truncate(end * 2);
    Ok(Text(bytes))
}

pub(super) fn allocate<T: Copy>(data: &[T]) -> Result<Owned<HGLOBAL>, ClipboardError> {
    let size = size_of_val(data);
    if size == 0 {
        return Err(ClipboardError::Write);
    }
    // SAFETY: 대상은 T의 정렬을 보장하지 않는다. 패딩을 포함해 할당한 바이트 수만 복사한다.
    unsafe {
        let memory = Owned::new(
            GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size).map_err(|_| ClipboardError::Write)?,
        );
        let target = GlobalLock(*memory);
        if target.is_null() {
            return Err(ClipboardError::Write);
        }
        std::ptr::copy_nonoverlapping(data.as_ptr().cast::<MaybeUninit<u8>>(), target.cast(), size);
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
    fn only_a_successful_timer_request_is_released() {
        use std::sync::atomic::AtomicUsize;

        static RELEASES: AtomicUsize = AtomicUsize::new(0);
        let end = || {
            RELEASES.fetch_add(1, Ordering::Relaxed);
        };
        drop(FineTimer::after_begin(1, end));
        assert_eq!(RELEASES.load(Ordering::Relaxed), 0);
        drop(FineTimer::after_begin(TIMERR_NOERROR, end));
        assert_eq!(RELEASES.load(Ordering::Relaxed), 1);
    }

    #[test]
    #[ignore = "실제 클립보드 잠금이 필요하다. 내용은 읽거나 바꾸지 않는다"]
    fn contention_does_not_close_the_other_threads_clipboard() {
        use windows::Win32::System::DataExchange::GetOpenClipboardWindow;

        let held = Clipboard::open().unwrap();
        let blocked = std::thread::spawn(|| matches!(Clipboard::open(), Err(ClipboardError::Open)));
        assert!(blocked.join().unwrap());
        // SAFETY: 클립보드를 연 창의 핸들 값만 조회한다.
        assert_eq!(unsafe { GetOpenClipboardWindow() }.unwrap(), held.hwnd);
        drop(held);
        std::thread::spawn(|| drop(Clipboard::open().unwrap()))
            .join()
            .unwrap();
    }

    #[test]
    #[ignore = "실제 클립보드 잠금이 필요하다. 내용은 읽거나 바꾸지 않는다"]
    fn reentrant_open_cannot_close_the_outer_clipboard() {
        use windows::Win32::System::DataExchange::GetOpenClipboardWindow;

        let outer = Clipboard::open().unwrap();
        let nested = Clipboard::open();
        assert!(matches!(nested, Err(ClipboardError::Open)));
        // SAFETY: 중첩 호출이 실패한 뒤 잠금 창의 핸들만 확인한다.
        assert_eq!(unsafe { GetOpenClipboardWindow() }.unwrap(), outer.hwnd);
        drop(outer);
        drop(Clipboard::open().unwrap());
    }

    #[test]
    #[ignore = "실제 클립보드 잠금이 필요하다. 내용은 읽거나 바꾸지 않는다"]
    fn failed_reopen_preserves_a_new_lock_on_the_same_thread() {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        use windows::Win32::System::DataExchange::GetOpenClipboardWindow;
        use windows::Win32::UI::WindowsAndMessaging::IsWindow;

        for unwind in [false, true] {
            let mut next = None;
            let mut retired = HWND::default();
            let result = catch_unwind(AssertUnwindSafe(|| {
                let mut first = Clipboard::open().unwrap();
                retired = first.hwnd;
                first.reopen_with(|_| {
                    next = Some(Clipboard::open().unwrap());
                    assert!(!unwind, "재잠금 도중 주입한 패닉");
                    Err(ClipboardError::Open)
                })
            }));
            if unwind {
                assert!(result.is_err());
            } else {
                assert!(matches!(result, Ok(Err(ClipboardError::PublishedWrite))));
            }
            let mut next = next.unwrap();
            // SAFETY: 첫 창이 파괴됐는지 핸들 값으로만 확인한다.
            assert!(!unsafe { IsWindow(Some(retired)) }.as_bool());
            // SAFETY: 첫 창이 사라져도 새로 잠근 창이 그대로인지 조회한다.
            assert_eq!(unsafe { GetOpenClipboardWindow() }.unwrap(), next.hwnd);
            next.reopen_with(Clipboard::recover_lock).unwrap();
            // SAFETY: 다시 연 클립보드의 핸들 값만 조회한다.
            assert_eq!(unsafe { GetOpenClipboardWindow() }.unwrap(), next.hwnd);
        }
    }

    #[test]
    fn failed_open_destroys_the_owner_window_even_on_unwind() {
        use windows::Win32::UI::WindowsAndMessaging::IsWindow;

        for unwind in [false, true] {
            let mut owner = HWND::default();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                Clipboard::open_with(|window| {
                    owner = window;
                    assert!(!unwind, "주입한 열기 실패");
                    Err(ClipboardError::Open)
                })
            }));
            assert_eq!(result.is_err(), unwind);
            assert!(!owner.is_invalid());
            // SAFETY: 파괴한 창의 핸들을 조회만 한다.
            assert!(!unsafe { IsWindow(Some(owner)) }.as_bool());
        }
    }

    #[test]
    fn failed_and_nested_reads_balance_global_locks() {
        use windows::Win32::System::Memory::GlobalFlags;

        assert!(matches!(allocate::<u8>(&[]), Err(ClipboardError::Write)));
        assert!(matches!(
            check_read_size(usize::MAX, usize::MAX),
            Err(ClipboardError::TooLarge)
        ));
        let memory = allocate(&[1u8; 16]).unwrap();
        // SAFETY: 이 시험이 이동식 메모리를 소유한다. 하위 바이트는 잠금 횟수다.
        let count = || unsafe { GlobalFlags(*memory) } & 0xff;
        assert_eq!(count(), 0);
        assert!(matches!(
            read_owned(&memory, 0),
            Err(ClipboardError::TooLarge)
        ));
        for _ in 0..2 {
            // SAFETY: 이 시험이 block보다 오랫동안 할당을 유지한다.
            let block = unsafe { Block::lock(*memory, MAX_PUBLIC_BYTES) }.unwrap();
            assert_eq!(count(), 1);
            let mut too_long = vec![0; block.size + 1];
            assert!(matches!(
                block.copy_into(&mut too_long),
                Err(ClipboardError::Read)
            ));
            assert!(
                read_owned(&memory, MAX_PUBLIC_BYTES)
                    .unwrap()
                    .starts_with(&[1; 16])
            );
            assert_eq!(count(), 1);
            drop(block);
            assert_eq!(count(), 0);
        }
    }

    #[test]
    fn empty_text_and_surrogate_pairs_stop_at_the_first_complete_nul() {
        assert_eq!(read_utf16(vec![0, 0, 42]).unwrap().units().len(), 0);
        let text = read_utf16(vec![0x3d, 0xd8, 0x00, 0xde, 0, 0, 0xff]).unwrap();
        assert!(text.units().eq([0xd83d, 0xde00]));
        assert!(matches!(read_utf16(vec![]), Err(ClipboardError::Read)));
    }

    #[test]
    fn utf16_exposes_only_the_units_before_the_first_nul() {
        let data = [
            MaybeUninit::new(u16::from(b'A')),
            MaybeUninit::new(0),
            MaybeUninit::uninit(),
        ];
        let memory = allocate(&data).unwrap();
        // SAFETY: 시험이 전역 메모리를 소유한다. 앞 두 단위만 초기화했다.
        let block = unsafe { Block::lock(*memory, MAX_PUBLIC_BYTES) }.unwrap();
        assert!(block.size >= size_of_val(&data));
        let text = read_utf16(block.copy_initialized().unwrap()).unwrap();
        assert!(text.units().eq([u16::from(b'A')]));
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
            assert!(matches!(
                read_utf16(block.copy_initialized().unwrap()),
                Err(ClipboardError::Read)
            ));
        }
    }
}
