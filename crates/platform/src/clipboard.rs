// Copyright (c) 2026 mttzzz
// SPDX-License-Identifier: MIT OR Apache-2.0
// poe2-oracle 25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4의 개인정보 판정과 메모리 전달 순서를 바탕으로 한다.
// MIT License
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

//! 텍스트와 DIBV5만 저장하고, 확인한 쓰기가 여전히 남아 있을 때만 복원한다.
//!
//! 저장 전 개인정보 표시를 먼저 확인하며 표시가 있으면 원문을 읽지 않는다.
//! 개인정보 Saved의 조건부 복원은 비우기만 한다. 파일 목록과 HTML 등은 보존하지 않는다.
//! 외부 개인정보는 읽기와 복원 비교에서도 읽지 않는다. 닫기 후 번호와 쓰기 표시가 모두 같아야 예외다.
//! 우리 텍스트를 쓰다가 비운 뒤 실패하면 같은 열기 구간에서 저장 내용을 다시 게시한 뒤 닫는다.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowThreadProcessId, HWND_MESSAGE, WINDOW_EX_STYLE,
    WINDOW_STYLE,
};
use windows::core::{Owned, w};

#[derive(Debug, thiserror::Error)]
pub enum ClipboardError {
    #[error("클립보드를 열 수 없습니다")]
    Open,
    /// 클립보드에 쓰지 못했다. 우리 텍스트 쓰기에서는 비우기 전에 실패했다는 뜻이며 클립보드는 그대로다.
    #[error("클립보드에 쓸 수 없습니다")]
    Write,
    /// 비운 뒤 게시에 실패해 같은 열기 구간에서 저장 내용을 다시 게시했다.
    #[error("클립보드에 쓰지 못해 원래 내용을 되돌렸습니다")]
    RolledBack,
    /// 비운 뒤 게시와 되돌리기가 모두 실패했다. 원래 내용이 사라졌을 수 있다.
    #[error("클립보드에 쓰지 못했고 원래 내용도 되돌리지 못했습니다")]
    MutatedNotRestored,
    #[error("텍스트 게시 후 클립보드 쓰기를 마칠 수 없습니다")]
    PublishedWrite,
    #[error("클립보드를 읽을 수 없습니다")]
    Read,
}

impl ClipboardError {
    /// 텍스트가 게시되었으면 송신하지 않아도 대기와 조건부 복원을 수행해야 한다.
    pub fn text_was_published(&self) -> bool {
        matches!(self, Self::PublishedWrite)
    }
}

static FORMATS: LazyLock<[u32; 4]> = LazyLock::new(|| {
    // SAFETY: 이름은 수명이 정적인 NUL 종료 문자열이다.
    unsafe {
        [
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
            RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")),
            RegisterClipboardFormatW(w!("ExileGpuiClipboardWriteIdentity")),
        ]
    }
});

// 원문이 아닌 프로세스별 난수 쿠키와 쓰기 번호만 식별 표시에 담는다.
static PROCESS_COOKIE: LazyLock<u64> =
    LazyLock::new(|| RandomState::new().hash_one(std::process::id()));
static NEXT_WRITE: AtomicU64 = AtomicU64::new(1);
static OUR_WRITE: AtomicU64 = AtomicU64::new(0);
static OUR_SEQUENCE: AtomicU32 = AtomicU32::new(0);

fn holds_private_content() -> Result<bool, ClipboardError> {
    if FORMATS.contains(&0) {
        return Err(ClipboardError::Read);
    }
    Ok(present(FORMATS[0])
        || FORMATS[1..3]
            .iter()
            .any(|&format| present(format) && read_dword(format).is_none_or(|value| value == 0)))
}

fn may_read_current() -> Result<bool, ClipboardError> {
    if !holds_private_content()? {
        return Ok(true);
    }
    if present(FORMATS[0]) {
        return Ok(false);
    }
    is_our_current_write()
}

fn matches_write_sequence(current: u32, ours: u32) -> bool {
    ours != 0 && current == ours
}

fn is_our_current_write() -> Result<bool, ClipboardError> {
    // 식별 표시는 재게시될 수 있으므로 번호가 달라지면 원문이나 식별 표시를 읽지 않는다.
    let current = sequence();
    if !matches_write_sequence(current, OUR_SEQUENCE.load(Ordering::Relaxed)) {
        return Ok(false);
    }
    let ours = OUR_WRITE.load(Ordering::Relaxed);
    if ours == 0 || !present(FORMATS[3]) {
        return Ok(false);
    }
    let Ok(block) = Block::read(FORMATS[3]) else {
        return Ok(false);
    };
    if block.size < size_of::<[u64; 2]>() {
        return Ok(false);
    }
    // SAFETY: 원문을 읽기 전에 별도 식별 표시의 크기를 확인하고 잠근 메모리만 읽는다.
    let identity = unsafe { block.pointer.cast::<[u64; 2]>().read_unaligned() };
    Ok(identity == [*PROCESS_COOKIE, ours])
}

/// 저장 가능한 두 형식만 보관한다. 개인정보의 원문은 보관하지 않는다.
pub struct Saved {
    text: Option<Vec<u16>>,
    dib: Option<Vec<u8>>,
    private: bool,
}

impl Saved {
    pub fn private() -> Self {
        Self {
            text: None,
            dib: None,
            private: true,
        }
    }

    pub fn is_private(&self) -> bool {
        self.private
    }

    pub fn capture() -> Result<Self, ClipboardError> {
        let open = Clipboard::open()?;
        Self::capture_open(&open)
    }

    /// 저장 내용과 번호를 같은 클립보드 열기 구간에서 얻는다.
    pub fn capture_with_sequence() -> Result<(Self, u32), ClipboardError> {
        let open = Clipboard::open()?;
        let saved = Self::capture_open(&open)?;
        Ok((saved, sequence()))
    }

    fn capture_open(_open: &Clipboard) -> Result<Self, ClipboardError> {
        // 같은 열기 구간 안에서 표시를 먼저 확인한다. 판정과 읽기 사이에 다른 쓰기가 없다.
        if holds_private_content()? {
            return Ok(Self::private());
        }
        Ok(Self {
            text: read_utf16()?.map(|text| text.units().to_vec()),
            dib: read_block(CF_DIBV5.0.into())?,
            private: false,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restore {
    Restored,
    Skipped,
}

/// 텍스트보다 개인정보 표시를 먼저 게시한다. 표시 실패는 쓰기 실패다.
/// 비우기 전 실패는 `Write`이며 클립보드는 그대로다. 비운 뒤 게시가 실패하면 같은 열기 구간에서
/// `saved`를 다시 게시해 `RolledBack`을, 되돌리기도 실패하면 `MutatedNotRestored`를 돌려준다.
/// 오류의 `text_was_published`가 참이면 호출자는 대기 후 조건부 복원을 시도해야 한다.
pub fn set_private_text(saved: &Saved, text: &str) -> Result<(), ClipboardError> {
    let text = unicode_text(text)?;
    if FORMATS.contains(&0) {
        return Err(ClipboardError::Write);
    }
    let text = allocate(&text)?;
    let history = allocate(&[0u32])?;
    let cloud = allocate(&[0u32])?;
    let write = NEXT_WRITE.fetch_add(1, Ordering::Relaxed);
    let identity = allocate(&[*PROCESS_COOKIE, write])?;
    let mut open = Clipboard::open()?;
    OUR_WRITE.store(0, Ordering::Relaxed);
    OUR_SEQUENCE.store(0, Ordering::Relaxed);
    replace(
        &mut open,
        saved,
        [
            (FORMATS[1], history),
            (FORMATS[2], cloud),
            (FORMATS[3], identity),
            (CF_UNICODETEXT.0.into(), text),
        ],
    )?;
    OUR_WRITE.store(write, Ordering::Relaxed);
    // SAFETY: 쓰기부터 계속 열어 둔 클립보드에서 방금 게시한 메모리 핸들만 조회한다.
    let expected = unsafe { GetClipboardData(CF_UNICODETEXT.0.into()) }
        .map_err(|_| ClipboardError::PublishedWrite)?;
    open.finish_write(expected)
        .map_err(|_| ClipboardError::PublishedWrite)?;
    Ok(())
}

/// 열린 클립보드 한 구간에서 하는 쓰기. 실패를 넣는 시험은 가짜를 쓴다.
trait Board {
    type Memory;
    fn empty(&mut self) -> bool;
    fn publish(&mut self, format: u32, memory: Self::Memory) -> bool;
    /// 저장한 원문을 새 메모리에 복사해 게시한다.
    fn republish_text(&mut self, text: &[u16]) -> bool;
    fn republish_dib(&mut self, dib: &[u8]) -> bool;
}

/// 비운 뒤 우리 형식을 차례로 게시한다. 비우기 전 실패는 그대로 둔 것이다.
/// 비운 뒤 실패하면 닫기 전에 같은 구간에서 `saved`를 되돌린다.
fn replace<B: Board>(
    board: &mut B,
    saved: &Saved,
    ours: [(u32, B::Memory); 4],
) -> Result<(), ClipboardError> {
    if !board.empty() {
        return Err(ClipboardError::Write);
    }
    for (format, memory) in ours {
        if !board.publish(format, memory) {
            return Err(roll_back(board, saved));
        }
    }
    Ok(())
}

/// 다시 비우고 저장한 형식을 게시한다. 개인정보 Saved는 원문이 없으므로 조건부 복원처럼 비우기만 한다.
/// 다시 비우지 못하면 남은 우리 표시와 섞지 않도록 게시하지 않는다. 한 형식이 실패해도 다른 형식은 게시한다.
/// 되돌릴 메모리는 이 드문 경로에서만 준비하며 그 실패도 되돌리기 실패다.
fn roll_back(board: &mut impl Board, saved: &Saved) -> ClipboardError {
    if !board.empty() {
        return ClipboardError::MutatedNotRestored;
    }
    let text = saved
        .text
        .as_deref()
        .is_none_or(|text| board.republish_text(text));
    let dib = saved
        .dib
        .as_deref()
        .is_none_or(|dib| board.republish_dib(dib));
    if text && dib {
        ClipboardError::RolledBack
    } else {
        ClipboardError::MutatedNotRestored
    }
}

/// CF_UNICODETEXT는 첫 NUL에서 끝난다. NUL이 든 텍스트는 잘린 채 붙고 복원 비교도 어긋나므로
/// 클립보드를 열기 전에 거부한다.
fn unicode_text(text: &str) -> Result<Vec<u16>, ClipboardError> {
    if text.contains('\0') {
        return Err(ClipboardError::Write);
    }
    Ok(text.encode_utf16().chain([0]).collect())
}

pub fn sequence() -> u32 {
    // SAFETY: 클립보드를 열지 않아도 되는 조회다.
    unsafe { GetClipboardSequenceNumber() }
}

/// 외부 개인정보는 읽지 않는다. 이전 내용 보존에는 `Saved::capture`를 쓴다.
pub fn read_text() -> Option<String> {
    let _open = Clipboard::open().ok()?;
    read_open_text()
}

/// 읽기와 같은 열기 구간에서 읽은 (또는 개인정보로 건너뛴) 내용의 번호를 기록한다.
pub fn read_text_with_sequence(
    accept: impl FnOnce(Option<u32>) -> bool,
) -> Option<(u32, Option<String>)> {
    let _open = Clipboard::open().ok()?;
    // SAFETY: 클립보드를 연 동안 소유 창을 조회한다. 창은 있지만 PID 조회 실패면
    // 0을 넘겨 소유 창 자체가 없는 경우와 구분한다.
    let owner = unsafe { GetClipboardOwner() }.ok().map(|hwnd| {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid
    });
    if !accept(owner) {
        return None;
    }
    let text = read_open_text();
    // 지연 게시 형식은 내용을 가져올 때 번호가 바뀔 수 있다.
    Some((sequence(), text))
}

fn read_open_text() -> Option<String> {
    if !may_read_current().ok()? {
        return None;
    }
    let text = read_utf16().ok()??;
    let units = text.units();
    String::from_utf16(&units[..units.len() - 1]).ok()
}

/// 원문이 같아도 쓰기 번호와 식별 표시가 우리 것이 아니면 읽거나 복원하지 않는다.
/// 게시 마무리 실패로 쓰기 번호를 모르면 개인정보 제외 표시를 유지한 채 복원을 건너뛴다.
pub fn restore_if_unchanged(saved: &Saved, ours: &str) -> Result<Restore, ClipboardError> {
    let open = Clipboard::open()?;
    if !is_our_current_write()? || !may_read_current()? {
        return Ok(Restore::Skipped);
    }
    let Some(current) = read_utf16()? else {
        return Ok(Restore::Skipped);
    };
    let units = current.units();
    if !units[..units.len() - 1]
        .iter()
        .copied()
        .eq(ours.encode_utf16())
    {
        return Ok(Restore::Skipped);
    }
    drop(current);
    restore_saved(&open, saved)
}

/// 클립보드를 열고 번호를 비교한 뒤, 같은 열기 구간에서 지원하는 저장 내용을 복원한다.
/// 호출자가 본 내용이 바뀌었거나 번호가 없으면 현재 내용은 건드리지 않는다.
pub fn restore_if_sequence(saved: &Saved, seq: u32) -> Result<Restore, ClipboardError> {
    let open = Clipboard::open()?;
    restore_when_current(sequence(), seq, || restore_saved(&open, saved))
}

fn restore_when_current(
    current: u32,
    expected: u32,
    restore: impl FnOnce() -> Result<Restore, ClipboardError>,
) -> Result<Restore, ClipboardError> {
    if matches_write_sequence(current, expected) {
        restore()
    } else {
        Ok(Restore::Skipped)
    }
}

fn restore_saved(_open: &Clipboard, saved: &Saved) -> Result<Restore, ClipboardError> {
    // 비우기 전에 메모리를 준비하여 할당 실패로 현재 내용이 사라지지 않게 한다.
    let text = saved.text.as_deref().map(allocate).transpose()?;
    let dib = saved.dib.as_deref().map(allocate).transpose()?;
    // SAFETY: 비교부터 복원까지 클립보드를 계속 열어 다른 프로세스의 쓰기를 막는다.
    unsafe { EmptyClipboard() }.map_err(|_| ClipboardError::Write)?;
    if let Some(text) = text {
        publish(CF_UNICODETEXT.0.into(), text)?;
    }
    if let Some(dib) = dib {
        publish(CF_DIBV5.0.into(), dib)?;
    }
    Ok(Restore::Restored)
}

/// 대기 구간에 한해 1ms 타이머 해상도를 요청한다.
pub struct FineTimer;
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

struct Clipboard {
    hwnd: HWND,
    opened: bool,
}
impl Clipboard {
    fn open() -> Result<Self, ClipboardError> {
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

    fn finish_write(mut self, expected: HANDLE) -> Result<(), ClipboardError> {
        // SAFETY: 이 스레드가 연 클립보드다. 닫을 때 합성 형식의 번호 변경이 완료된다.
        unsafe { CloseClipboard() }.map_err(|_| ClipboardError::Write)?;
        self.opened = false;
        // 닫기와 번호 조회 사이에 외부 쓰기가 끼어들었는지도 원문 없이 확인한다.
        Self::lock(self.hwnd)?;
        self.opened = true;
        // SAFETY: 다시 열린 구간에서 창 소유자와 메모리 핸들만 비교한다.
        let unchanged = unsafe {
            GetClipboardOwner().ok() == Some(self.hwnd)
                && GetClipboardData(CF_UNICODETEXT.0.into()).ok() == Some(expected)
        };
        if unchanged {
            OUR_SEQUENCE.store(sequence(), Ordering::Relaxed);
        }
        Ok(())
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
impl Board for Clipboard {
    type Memory = Owned<HGLOBAL>;

    fn empty(&mut self) -> bool {
        // SAFETY: 이 스레드가 유효한 소유 창으로 연 클립보드다.
        unsafe { EmptyClipboard() }.is_ok()
    }

    fn publish(&mut self, format: u32, memory: Owned<HGLOBAL>) -> bool {
        publish(format, memory).is_ok()
    }

    fn republish_text(&mut self, text: &[u16]) -> bool {
        allocate(text)
            .and_then(|memory| publish(CF_UNICODETEXT.0.into(), memory))
            .is_ok()
    }

    fn republish_dib(&mut self, dib: &[u8]) -> bool {
        allocate(dib)
            .and_then(|memory| publish(CF_DIBV5.0.into(), memory))
            .is_ok()
    }
}

fn present(format: u32) -> bool {
    // SAFETY: 등록된 형식이나 표준 형식의 존재 여부만 조회한다.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// 열린 클립보드에서 잠근 전역 메모리를 수명이 끝나면 해제한다.
struct Block {
    handle: HGLOBAL,
    pointer: *const u8,
    size: usize,
}
impl Block {
    fn read(format: u32) -> Result<Self, ClipboardError> {
        // SAFETY: 호출자는 클립보드를 열고 있으며 핸들은 Windows 소유다.
        unsafe {
            let handle = HGLOBAL(
                GetClipboardData(format)
                    .map_err(|_| ClipboardError::Read)?
                    .0,
            );
            let size = GlobalSize(handle);
            if size == 0 || size > isize::MAX as usize {
                return Err(ClipboardError::Read);
            }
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
}
impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: Block::read가 성공적으로 잠갔으며 클립보드는 아직 열려 있다.
        let _ = unsafe { GlobalUnlock(self.handle) };
    }
}
fn read_dword(format: u32) -> Option<u32> {
    let block = Block::read(format).ok()?;
    if block.size < size_of::<u32>() {
        return None;
    }
    // SAFETY: 최소 DWORD 크기를 확인했고 잠금이 유지된다.
    Some(unsafe { block.pointer.cast::<u32>().read_unaligned() })
}
struct Text {
    block: Block,
    end: usize,
}
impl Text {
    fn units(&self) -> &[u16] {
        // SAFETY: read_utf16에서 NUL 위치와 메모리 크기를 확인했고 잠금이 유지된다.
        unsafe { std::slice::from_raw_parts(self.block.pointer.cast::<u16>(), self.end + 1) }
    }
}
fn read_utf16() -> Result<Option<Text>, ClipboardError> {
    let format = CF_UNICODETEXT.0.into();
    if !present(format) {
        return Ok(None);
    }
    let block = Block::read(format)?;
    // SAFETY: GlobalLock은 정렬된 메모리를 제공한다. 전체 UTF-16 단위까지만 읽는다.
    let units = unsafe { std::slice::from_raw_parts(block.pointer.cast::<u16>(), block.size / 2) };
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .ok_or(ClipboardError::Read)?;
    Ok(Some(Text { block, end }))
}
fn read_block(format: u32) -> Result<Option<Vec<u8>>, ClipboardError> {
    if !present(format) {
        return Ok(None);
    }
    let block = Block::read(format)?;
    // SAFETY: 전역 메모리의 크기 안에서 잠금이 유지되는 동안 복사한다.
    Ok(Some(
        unsafe { std::slice::from_raw_parts(block.pointer, block.size) }.to_vec(),
    ))
}
fn allocate<T: Copy>(data: &[T]) -> Result<Owned<HGLOBAL>, ClipboardError> {
    // SAFETY: 정확한 크기를 할당하고 잠근 구간 안에서만 복사한다. 실패 시 Owned가 해제한다.
    unsafe {
        let memory = Owned::new(
            GlobalAlloc(GMEM_MOVEABLE, size_of_val(data)).map_err(|_| ClipboardError::Write)?,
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
fn publish(format: u32, memory: Owned<HGLOBAL>) -> Result<(), ClipboardError> {
    // SAFETY: 성공 시 소유권은 Windows로 넘어가고 실패 시 Owned가 메모리를 해제한다.
    unsafe { SetClipboardData(format, Some(HANDLE(memory.0))) }
        .map_err(|_| ClipboardError::Write)?;
    std::mem::forget(memory);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // 게시 마무리 실패로 번호가 0이면 같은 텍스트라도 복원 권한이 없다.
    #[test]
    fn unknown_or_changed_write_sequence_never_authorizes_restore() {
        assert!(!matches_write_sequence(43, 0));
        assert!(!matches_write_sequence(43, 42));
        assert!(!matches_write_sequence(0, 0));
        assert!(matches_write_sequence(42, 42));
    }

    #[test]
    fn copy_restore_only_runs_for_the_observed_sequence() {
        for (current, expected, result) in [
            (6, 6, Restore::Restored),
            (7, 6, Restore::Skipped),
            (0, 0, Restore::Skipped),
        ] {
            let mut restored = false;
            assert_eq!(
                restore_when_current(current, expected, || {
                    restored = true;
                    Ok(Restore::Restored)
                })
                .unwrap(),
                result
            );
            assert_eq!(restored, result == Restore::Restored);
        }
    }

    // 실제 클립보드를 열지 않고 쓰기 전 검사만 확인한다. NUL에서 끝나는 텍스트는 잘린 채 붙는다.
    #[test]
    fn text_with_nul_is_rejected_before_writing() {
        for text in ["a\0b", "\0", "끝\0"] {
            assert!(matches!(unicode_text(text), Err(ClipboardError::Write)));
        }
        assert_eq!(unicode_text("가a").unwrap(), [0xAC00, 0x61, 0]);
    }

    #[derive(Debug, PartialEq)]
    enum Op {
        Empty,
        Publish(u32),
        Text(Vec<u16>),
        Dib(Vec<u8>),
    }

    /// 지정한 순번의 연산을 실패시키며 연산을 기록하는 열린 클립보드.
    struct FakeBoard {
        ops: Vec<Op>,
        fail: Vec<usize>,
    }

    impl FakeBoard {
        fn failing(fail: &[usize]) -> Self {
            Self {
                ops: Vec::new(),
                fail: fail.to_vec(),
            }
        }

        fn step(&mut self, op: Op) -> bool {
            let ok = !self.fail.contains(&self.ops.len());
            self.ops.push(op);
            ok
        }
    }

    impl Board for FakeBoard {
        type Memory = ();

        fn empty(&mut self) -> bool {
            self.step(Op::Empty)
        }

        fn publish(&mut self, format: u32, _: ()) -> bool {
            self.step(Op::Publish(format))
        }

        fn republish_text(&mut self, text: &[u16]) -> bool {
            self.step(Op::Text(text.to_vec()))
        }

        fn republish_dib(&mut self, dib: &[u8]) -> bool {
            self.step(Op::Dib(dib.to_vec()))
        }
    }

    // 기록, 클라우드, 식별 표시 형식 번호는 실행마다 등록되므로 시험용 번호를 쓴다.
    const OURS: [(u32, ()); 4] = [(101, ()), (102, ()), (103, ()), (13, ())];

    fn public() -> Saved {
        Saved {
            text: Some(vec![0x41, 0xAC00, 0]),
            dib: Some(vec![124, 0, 0, 0, 7]),
            private: false,
        }
    }

    #[test]
    fn write_publishes_marks_before_text() {
        let mut board = FakeBoard::failing(&[]);
        assert!(replace(&mut board, &public(), OURS).is_ok());
        assert_eq!(
            board.ops,
            [
                Op::Empty,
                Op::Publish(101),
                Op::Publish(102),
                Op::Publish(103),
                Op::Publish(13)
            ]
        );
    }

    #[test]
    fn failed_empty_leaves_clipboard_untouched() {
        let mut board = FakeBoard::failing(&[0]);
        assert!(matches!(
            replace(&mut board, &public(), OURS),
            Err(ClipboardError::Write)
        ));
        assert_eq!(board.ops, [Op::Empty]);
    }

    // 비운 뒤 어느 게시가 실패해도 같은 열기 구간에서 다시 비우고 저장 내용을 게시한다.
    #[test]
    fn failure_after_empty_republishes_saved_formats() {
        for (fail, attempted) in [
            (1, &[101][..]),
            (2, &[101, 102][..]),
            (3, &[101, 102, 103][..]),
            (4, &[101, 102, 103, 13][..]),
        ] {
            let mut board = FakeBoard::failing(&[fail]);
            assert!(
                matches!(
                    replace(&mut board, &public(), OURS),
                    Err(ClipboardError::RolledBack)
                ),
                "{fail}"
            );
            let mut expected = vec![Op::Empty];
            expected.extend(attempted.iter().map(|&format| Op::Publish(format)));
            expected.extend([
                Op::Empty,
                Op::Text(vec![0x41, 0xAC00, 0]),
                Op::Dib(vec![124, 0, 0, 0, 7]),
            ]);
            assert_eq!(board.ops, expected, "{fail}");
        }
    }

    #[test]
    fn failed_rollback_reports_mutated_clipboard() {
        // 다시 비우지 못하면 우리 표시 위에 저장 내용을 섞어 게시하지 않는다.
        let mut board = FakeBoard::failing(&[2, 3]);
        assert!(matches!(
            replace(&mut board, &public(), OURS),
            Err(ClipboardError::MutatedNotRestored)
        ));
        assert_eq!(
            board.ops,
            [Op::Empty, Op::Publish(101), Op::Publish(102), Op::Empty]
        );
        // 텍스트를 되돌리지 못해도 이미지는 되돌린다.
        let mut board = FakeBoard::failing(&[1, 3]);
        assert!(matches!(
            replace(&mut board, &public(), OURS),
            Err(ClipboardError::MutatedNotRestored)
        ));
        assert_eq!(
            board.ops,
            [
                Op::Empty,
                Op::Publish(101),
                Op::Empty,
                Op::Text(vec![0x41, 0xAC00, 0]),
                Op::Dib(vec![124, 0, 0, 0, 7])
            ]
        );
    }

    // 개인정보 원문은 저장하지 않았으므로 조건부 복원처럼 비우기만 한다.
    #[test]
    fn private_rollback_only_empties() {
        let mut board = FakeBoard::failing(&[4]);
        assert!(matches!(
            replace(&mut board, &Saved::private(), OURS),
            Err(ClipboardError::RolledBack)
        ));
        assert_eq!(
            board.ops,
            [
                Op::Empty,
                Op::Publish(101),
                Op::Publish(102),
                Op::Publish(103),
                Op::Publish(13),
                Op::Empty
            ]
        );
    }
}
