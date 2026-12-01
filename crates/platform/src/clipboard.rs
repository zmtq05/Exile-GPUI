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
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowThreadProcessId, HWND_MESSAGE, WINDOW_EX_STYLE,
    WINDOW_STYLE,
};
use windows::core::{Owned, w};

const MAX_PUBLIC_BYTES: usize = 64 * 1024 * 1024;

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
    /// 텍스트가 게시되었으면 송신하지 않아도 대기한다. 번호를 확보하지 못했으므로 복원은 건너뛴다.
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
    if !matches_write_sequence(current, OUR_SEQUENCE.load(Ordering::Acquire)) {
        return Ok(false);
    }
    let ours = OUR_WRITE.load(Ordering::Acquire);
    if ours == 0 || !present(FORMATS[3]) {
        return Ok(false);
    }
    let Ok(block) = Block::read(FORMATS[3], isize::MAX as usize) else {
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
        Self::capture_public(MAX_PUBLIC_BYTES, Block::read_present)
    }

    fn capture_public(
        limit: usize,
        mut read: impl FnMut(u32, usize) -> Result<Option<Block>, ClipboardError>,
    ) -> Result<Self, ClipboardError> {
        let (text, remaining) = match read(CF_UNICODETEXT.0.into(), limit)? {
            Some(block) => {
                // Count the entire global block, including NUL and any padding.
                let remaining = limit - block.size;
                let text = read_utf16(block)?;
                (Some(copy_block(text.units())?), remaining)
            }
            None => (None, limit),
        };
        let dib = read(CF_DIBV5.0.into(), remaining)?
            .map(read_block)
            .transpose()?;
        Ok(Self {
            text,
            dib,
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
/// 성공하면 재잠금 안에서 확인한 요청별 게시 번호를 돌려준다.
pub fn set_private_text(saved: &Saved, text: &str) -> Result<u32, ClipboardError> {
    set_private_text_inner(saved, text, None)?.ok_or(ClipboardError::Write)
}

/// 저장 시점의 번호가 그대로일 때만 게시한다. 현재 번호가 바뀌었거나 확인할 수 없으면 `Ok(None)`.
pub fn set_private_text_if_sequence(
    saved: &Saved,
    text: &str,
    saved_seq: u32,
) -> Result<Option<u32>, ClipboardError> {
    set_private_text_inner(saved, text, Some(saved_seq))
}

fn set_private_text_inner(
    saved: &Saved,
    text: &str,
    saved_seq: Option<u32>,
) -> Result<Option<u32>, ClipboardError> {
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
    if !replace(
        &mut open,
        saved,
        [
            (FORMATS[1], history),
            (FORMATS[2], cloud),
            (FORMATS[3], identity),
            (CF_UNICODETEXT.0.into(), text),
        ],
        saved_seq.is_none_or(|seq| matches_write_sequence(sequence(), seq)),
    )? {
        return Ok(None);
    }
    OUR_SEQUENCE.store(0, Ordering::Release);
    OUR_WRITE.store(write, Ordering::Release);
    // SAFETY: 쓰기부터 계속 열어 둔 클립보드에서 방금 게시한 메모리 핸들만 조회한다.
    let expected = unsafe { GetClipboardData(CF_UNICODETEXT.0.into()) }
        .map_err(|_| ClipboardError::PublishedWrite)?;
    open.finish_write(expected).map(Some)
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
    can_replace: bool,
) -> Result<bool, ClipboardError> {
    if !can_replace {
        return Ok(false);
    }
    if !board.empty() {
        return Err(ClipboardError::Write);
    }
    for (format, memory) in ours {
        if !board.publish(format, memory) {
            return Err(roll_back(board, saved));
        }
    }
    Ok(true)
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
    if !may_read_current().ok()? {
        return None;
    }
    read_open_text().ok().flatten()
}

#[derive(Debug, PartialEq, Eq)]
pub struct ClipboardImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 외부 개인정보는 읽지 않는다. DIBV5가 없을 때만 DIB를 읽는다.
pub fn read_image() -> Option<ClipboardImage> {
    let _open = Clipboard::open().ok()?;
    if !may_read_current().ok()? {
        return None;
    }
    let v5 = u32::from(CF_DIBV5.0);
    let format = if present(v5) { v5 } else { u32::from(CF_DIB.0) };
    let block = Block::read_present(format, MAX_PUBLIC_BYTES).ok()??;
    decode_dib(block.bytes())
}

fn decode_dib(bytes: &[u8]) -> Option<ClipboardImage> {
    const INFO_HEADER: usize = 40;
    const RGB: u32 = 0;
    const BITFIELDS: u32 = 3;

    let u16_at = |offset| {
        Some(u16::from_le_bytes(
            bytes.get(offset..offset + 2)?.try_into().ok()?,
        ))
    };
    let u32_at = |offset| {
        Some(u32::from_le_bytes(
            bytes.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    let header = u32_at(0)? as usize;
    let width = u32::try_from(u32_at(4)? as i32)
        .ok()
        .filter(|&width| width > 0)?;
    let height_signed = u32_at(8)? as i32;
    let height = height_signed.unsigned_abs();
    if header < INFO_HEADER || height == 0 || u16_at(12)? != 1 {
        return None;
    }
    let bits = u16_at(14)?;
    let compression = u32_at(16)?;
    let (channels, mask_bytes) = match (compression, bits) {
        (RGB, 24 | 32) => (None, 0),
        (BITFIELDS, 32) => {
            // BITMAPINFOHEADER 뒤에 RGB 마스크가 붙는다. 확장 헤더에는 마스크가 포함된다.
            if header != INFO_HEADER && header < 52 {
                return None;
            }
            let [r, g, b, a] = [
                u32_at(40)?,
                u32_at(44)?,
                u32_at(48)?,
                if header >= 56 { u32_at(52)? } else { 0 },
            ];
            if (r & (g | b | a)) | (g & (b | a)) | (b & a) != 0 {
                return None;
            }
            let rgb = [
                DibChannel::new(r)?,
                DibChannel::new(g)?,
                DibChannel::new(b)?,
            ];
            let alpha = if a == 0 {
                None
            } else {
                Some(DibChannel::new(a)?)
            };
            (
                Some((rgb, alpha)),
                if header == INFO_HEADER { 12 } else { 0 },
            )
        }
        _ => return None,
    };

    // 참조하지 않는 색상표가 있어도 픽셀 데이터는 그 뒤에 온다.
    let palette_bytes = (u32_at(32)? as usize).checked_mul(4)?;
    let offset = header.checked_add(mask_bytes)?.checked_add(palette_bytes)?;
    let bytes_per_pixel = usize::from(bits / 8);
    let row_bytes = (width as usize).checked_mul(bytes_per_pixel)?;
    let stride = row_bytes.checked_add(3)? & !3;
    let data_bytes = stride.checked_mul(height as usize)?;
    let pixels = bytes.get(offset..offset.checked_add(data_bytes)?)?;
    let rgba_bytes = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if rgba_bytes > MAX_PUBLIC_BYTES {
        return None;
    }

    let mut rgba = Vec::new();
    rgba.try_reserve_exact(rgba_bytes).ok()?;
    let mut has_alpha = false;
    for y in 0..height as usize {
        let row_index = if height_signed < 0 {
            y
        } else {
            height as usize - 1 - y
        };
        let start = row_index * stride;
        for pixel in pixels[start..start + row_bytes].chunks_exact(bytes_per_pixel) {
            let color = if let Some(([r, g, b], a)) = channels {
                let value = u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
                [
                    r.read(value),
                    g.read(value),
                    b.read(value),
                    a.map_or(255, |a| a.read(value)),
                ]
            } else {
                [
                    pixel[2],
                    pixel[1],
                    pixel[0],
                    pixel.get(3).copied().unwrap_or(255),
                ]
            };
            has_alpha |= color[3] != 0;
            rgba.extend_from_slice(&color);
        }
    }
    // BI_RGB 32비트처럼 알파 바이트를 채우지 않는 이미지도 있다.
    if !has_alpha {
        for alpha in rgba.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
    }
    Some(ClipboardImage {
        width,
        height,
        rgba,
    })
}

#[derive(Clone, Copy)]
struct DibChannel {
    mask: u32,
    shift: u32,
    max: u32,
}

impl DibChannel {
    fn new(mask: u32) -> Option<Self> {
        let shift = mask.trailing_zeros();
        let max = mask.checked_shr(shift)?;
        (max.trailing_ones() == max.count_ones()).then_some(Self { mask, shift, max })
    }

    fn read(self, pixel: u32) -> u8 {
        let value = (pixel & self.mask) >> self.shift;
        if self.max == 255 {
            value as u8
        } else {
            ((u64::from(value) * 255 + u64::from(self.max / 2)) / u64::from(self.max)) as u8
        }
    }
}

/// 읽기와 같은 열기 구간에서 읽은 (또는 개인정보로 건너뛴) 내용의 번호를 기록한다.
/// 소유 창이 없고 내용이 비공개이거나 읽기에 실패하면 복원에 쓸 번호를 반환하지 않는다.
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
    let text = copy_read_text(owner, may_read_current().unwrap_or(false), read_open_text)?;
    // 지연 게시 형식은 내용을 가져올 때 번호가 바뀔 수 있다.
    Some((sequence(), text))
}

fn copy_read_text(
    owner: Option<u32>,
    may_read: bool,
    read: impl FnOnce() -> Result<Option<String>, ClipboardError>,
) -> Option<Option<String>> {
    match (may_read, owner) {
        (false, None) => None,
        (false, Some(_)) => Some(None),
        (true, None) => read().ok(),
        (true, Some(_)) => Some(read().unwrap_or(None)),
    }
}

fn read_open_text() -> Result<Option<String>, ClipboardError> {
    let Some(text) = read_current_utf16()? else {
        return Ok(None);
    };
    let units = text.units();
    let units = &units[..units.len() - 1];
    let mut decoded = String::new();
    decoded
        .try_reserve_exact(units.len())
        .map_err(|_| ClipboardError::Read)?;
    for ch in char::decode_utf16(units.iter().copied()) {
        let ch = ch.map_err(|_| ClipboardError::Read)?;
        decoded
            .try_reserve(ch.len_utf8())
            .map_err(|_| ClipboardError::Read)?;
        decoded.push(ch);
    }
    Ok(Some(decoded))
}

/// 원문이 같아도 쓰기 번호와 식별 표시가 우리 것이 아니면 읽거나 복원하지 않는다.
/// 게시 마무리 실패로 쓰기 번호를 모르면 개인정보 제외 표시를 유지한 채 복원을 건너뛴다.
pub fn restore_if_unchanged(
    saved: &Saved,
    ours: &str,
    seq: u32,
) -> Result<Restore, ClipboardError> {
    let open = Clipboard::open()?;
    restore_when_current(sequence(), seq, || restore_our_write(&open, saved, ours))
}

fn restore_our_write(
    open: &Clipboard,
    saved: &Saved,
    ours: &str,
) -> Result<Restore, ClipboardError> {
    if !may_read_current()? || !is_our_current_write()? {
        return Ok(Restore::Skipped);
    }
    let Some(current) = read_current_utf16()? else {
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
    restore_saved(open, saved)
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

    fn finish_write(mut self, expected: HANDLE) -> Result<u32, ClipboardError> {
        // SAFETY: 이 스레드가 연 클립보드다. 닫을 때 합성 형식의 번호 변경이 완료된다.
        unsafe { CloseClipboard() }.map_err(|_| ClipboardError::PublishedWrite)?;
        self.opened = false;
        // 닫기와 번호 조회 사이에 외부 쓰기가 끼어들었는지도 원문 없이 확인한다.
        Self::lock(self.hwnd).map_err(|_| ClipboardError::PublishedWrite)?;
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
    fn read_present(format: u32, remaining: usize) -> Result<Option<Self>, ClipboardError> {
        if !present(format) {
            return Ok(None);
        }
        Self::read(format, remaining).map(Some)
    }

    fn read(format: u32, remaining: usize) -> Result<Self, ClipboardError> {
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

    /// The caller must keep the global memory alive until the returned block is dropped.
    unsafe fn lock(handle: HGLOBAL, remaining: usize) -> Result<Self, ClipboardError> {
        // SAFETY: 호출자가 수명을 보장하는 전역 메모리를 잠그고 Drop에서 잠금을 해제한다.
        unsafe {
            let size = GlobalSize(handle);
            if size == 0 || size > remaining.min(isize::MAX as usize) {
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

    fn bytes(&self) -> &[u8] {
        // SAFETY: 자기 수명 동안 잠근 전역 메모리의 크기 내에서만 읽는다.
        unsafe { std::slice::from_raw_parts(self.pointer, self.size) }
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: Block::read가 성공적으로 잠갔으며 클립보드는 아직 열려 있다.
        let _ = unsafe { GlobalUnlock(self.handle) };
    }
}
fn read_dword(format: u32) -> Option<u32> {
    let block = Block::read(format, isize::MAX as usize).ok()?;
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
fn read_current_utf16() -> Result<Option<Text>, ClipboardError> {
    Block::read_present(CF_UNICODETEXT.0.into(), MAX_PUBLIC_BYTES)?
        .map(read_utf16)
        .transpose()
}

fn read_utf16(block: Block) -> Result<Text, ClipboardError> {
    // SAFETY: GlobalLock은 정렬된 메모리를 제공한다. 전체 UTF-16 단위까지만 읽는다.
    let units = unsafe {
        std::slice::from_raw_parts(block.pointer.cast::<u16>(), block.size / size_of::<u16>())
    };
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .ok_or(ClipboardError::Read)?;
    Ok(Text { block, end })
}
fn read_block(block: Block) -> Result<Vec<u8>, ClipboardError> {
    copy_block(block.bytes())
}
fn copy_block<T: Copy>(data: &[T]) -> Result<Vec<T>, ClipboardError> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(data.len())
        .map_err(|_| ClipboardError::Read)?;
    copy.extend_from_slice(data);
    Ok(copy)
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

    fn dib(header: u32, width: i32, height: i32, bits_per_pixel: u16, compression: u32) -> Vec<u8> {
        let mut bytes = vec![0; header as usize];
        bytes[..4].copy_from_slice(&header.to_le_bytes());
        bytes[4..8].copy_from_slice(&width.to_le_bytes());
        bytes[8..12].copy_from_slice(&height.to_le_bytes());
        bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
        bytes[14..16].copy_from_slice(&bits_per_pixel.to_le_bytes());
        bytes[16..20].copy_from_slice(&compression.to_le_bytes());
        bytes
    }

    #[test]
    fn decodes_padded_bottom_up_bgr24() {
        let mut bytes = dib(40, 1, 2, 24, 0);
        bytes.extend([20, 10, 0, 99, 30, 40, 50, 88]);
        assert_eq!(
            decode_dib(&bytes),
            Some(ClipboardImage {
                width: 1,
                height: 2,
                rgba: vec![50, 40, 30, 255, 0, 10, 20, 255],
            })
        );
    }

    #[test]
    fn decodes_top_down_bgra32_and_only_repairs_wholly_absent_alpha() {
        let mut bytes = dib(40, 1, -2, 32, 0);
        bytes.extend([10, 20, 30, 0, 40, 50, 60, 100]);
        assert_eq!(
            decode_dib(&bytes).unwrap().rgba,
            [30, 20, 10, 0, 60, 50, 40, 100]
        );
        *bytes.last_mut().unwrap() = 0;
        assert_eq!(
            decode_dib(&bytes).unwrap().rgba,
            [30, 20, 10, 255, 60, 50, 40, 255]
        );
    }

    #[test]
    fn decodes_v5_bitfields_with_non_byte_channels() {
        let mut bytes = dib(124, 1, -1, 32, 3);
        let masks = [0x0000_03ffu32, 0x000f_fc00, 0x3ff0_0000, 0xc000_0000];
        for (dest, mask) in bytes[40..56].as_chunks_mut::<4>().0.iter_mut().zip(masks) {
            *dest = mask.to_le_bytes();
        }
        bytes.extend((1023u32 | (512 << 10) | (1 << 30)).to_le_bytes());
        assert_eq!(decode_dib(&bytes).unwrap().rgba, [255, 128, 0, 85]);
    }

    #[test]
    fn decodes_info_header_bitfields_and_rejects_truncated_pixels() {
        let mut bytes = dib(40, 1, 1, 32, 3);
        for mask in [0xffu32, 0xff00, 0xff_0000] {
            bytes.extend(mask.to_le_bytes());
        }
        assert_eq!(decode_dib(&bytes), None);
        bytes.extend([42, 123, 234, 0]);
        assert_eq!(decode_dib(&bytes).unwrap().rgba, [42, 123, 234, 255]);
    }

    #[test]
    fn public_capture_limits_full_text_and_dib_blocks_in_bytes() {
        let text_units = [0x41u16, 0xAC00, 0, 0, 0, 0, 0, 0];
        let dib_bytes = [0x5au8; 16];
        let text = allocate(&text_units).unwrap();
        let dib = allocate(&dib_bytes).unwrap();
        let text_size = size_of_val(&text_units);
        let dib_size = size_of_val(&dib_bytes);
        // SAFETY: both allocations remain owned by this test.
        assert_eq!(unsafe { GlobalSize(*text) }, text_size);
        assert_eq!(unsafe { GlobalSize(*dib) }, dib_size);

        for (has_text, has_dib, bytes) in [
            (true, false, text_size),
            (false, true, dib_size),
            (true, true, text_size + dib_size),
        ] {
            let capture = |limit| {
                Saved::capture_public(limit, |format, remaining| {
                    let handle = if format == u32::from(CF_UNICODETEXT.0) {
                        has_text.then_some(*text)
                    } else {
                        assert_eq!(format, u32::from(CF_DIBV5.0));
                        has_dib.then_some(*dib)
                    };
                    // SAFETY: each test allocation outlives the block that capture reads.
                    handle
                        .map(|handle| unsafe { Block::lock(handle, remaining) })
                        .transpose()
                })
            };
            let saved = capture(bytes).unwrap();
            assert!(!saved.is_private());
            assert_eq!(saved.text.as_deref(), has_text.then_some(&text_units[..3]));
            assert_eq!(
                saved.dib.as_deref(),
                has_dib.then_some(dib_bytes.as_slice())
            );
            assert!(matches!(capture(bytes - 1), Err(ClipboardError::Read)));
        }
    }

    // 게시 마무리 실패로 번호가 0이면 같은 텍스트라도 복원 권한이 없다.
    #[test]
    fn unknown_or_changed_write_sequence_never_authorizes_restore() {
        assert!(!matches_write_sequence(43, 0));
        assert!(!matches_write_sequence(43, 42));
        assert!(!matches_write_sequence(0, 0));
        assert!(matches_write_sequence(42, 42));
    }

    #[test]
    fn changed_capture_sequence_skips_empty_and_publish() {
        let mut board = FakeBoard::failing(&[]);
        let can_replace = matches_write_sequence(43, 42);
        assert!(!replace(&mut board, &public(), OURS, can_replace).unwrap());
        assert!(board.ops.is_empty());
    }

    #[test]
    fn ownerless_public_text_over_budget_yields_no_restore_sequence() {
        let units = [0x41u16, 0];
        let memory = allocate(&units).unwrap();
        let read_over_budget = || {
            // SAFETY: the test owns the allocation for the entire read.
            let _block = unsafe { Block::lock(*memory, size_of_val(&units) - 1)? };
            unreachable!("the public text block exceeds the read budget");
        };
        assert_eq!(copy_read_text(None, true, read_over_budget), None);
        assert_eq!(copy_read_text(None, true, || Ok(None)), Some(None));
        assert_eq!(copy_read_text(Some(42), true, read_over_budget), Some(None));
    }

    #[test]
    fn restore_only_runs_for_the_sequence_observed_by_the_request() {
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
        assert!(replace(&mut board, &public(), OURS, true).is_ok());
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
            replace(&mut board, &public(), OURS, true),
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
                    replace(&mut board, &public(), OURS, true),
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
            replace(&mut board, &public(), OURS, true),
            Err(ClipboardError::MutatedNotRestored)
        ));
        assert_eq!(
            board.ops,
            [Op::Empty, Op::Publish(101), Op::Publish(102), Op::Empty]
        );
        // 텍스트를 되돌리지 못해도 이미지는 되돌린다.
        let mut board = FakeBoard::failing(&[1, 3]);
        assert!(matches!(
            replace(&mut board, &public(), OURS, true),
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
            replace(&mut board, &Saved::private(), OURS, true),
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
