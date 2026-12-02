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

//! 공개 클립보드의 복사 가능한 형식을 저장하고, 확인한 쓰기가 여전히 남아 있을 때만 복원한다.
//!
//! 저장 전 개인정보 표시를 먼저 확인하며 표시가 있으면 원문을 읽지 않는다.
//! 개인정보 Saved의 조건부 복원은 비우기만 한다.
//! 외부 개인정보는 읽기와 복원 비교에서도 읽지 않는다. 닫기 후 번호와 쓰기 표시가 모두 같아야 예외다.
//! 우리 텍스트를 쓰다가 비운 뒤 실패하면 같은 열기 구간에서 저장 내용을 다시 게시한 뒤 닫는다.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::mem::MaybeUninit;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, HANDLE, HGLOBAL, HWND, SetLastError,
};
use windows::Win32::Graphics::Gdi::{GetEnhMetaFileBits, HENHMETAFILE, SetEnhMetaFileBits};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardFormatNameW, GetClipboardOwner, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_DIF, CF_ENHMETAFILE, CF_HDROP, CF_PENDATA, CF_RIFF, CF_SYLK, CF_TIFF,
    CF_UNICODETEXT, CF_WAVE, CLIPBOARD_FORMAT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowThreadProcessId, HWND_MESSAGE, WINDOW_EX_STYLE,
    WINDOW_STYLE,
};
use windows::core::{Owned, w};

const MAX_PUBLIC_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, thiserror::Error)]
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
    #[error("클립보드 내용이 너무 커서 보존할 수 없어 작업하지 않았습니다")]
    TooLarge,
}

impl ClipboardError {
    /// 텍스트가 게시되었으면 송신하지 않아도 대기한다. 번호를 확보하지 못했으므로 복원은 건너뛴다.
    pub fn text_was_published(&self) -> bool {
        matches!(self, Self::PublishedWrite)
    }
}

static FORMATS: LazyLock<[u32; 5]> = LazyLock::new(|| {
    // SAFETY: 이름은 수명이 정적인 NUL 종료 문자열이다.
    unsafe {
        [
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
            RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")),
            RegisterClipboardFormatW(w!("ExileGpuiClipboardWriteIdentity")),
            RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
        ]
    }
});

static PROCESS_COOKIE: LazyLock<u64> =
    LazyLock::new(|| RandomState::new().hash_one(std::process::id()));
static NEXT_WRITE: AtomicU64 = AtomicU64::new(1);
static OUR_WRITE: AtomicU64 = AtomicU64::new(0);
static OUR_SEQUENCE: AtomicU32 = AtomicU32::new(0);

#[derive(PartialEq, Eq)]
enum Privacy {
    Public,
    OwnWriteOnly,
    Excluded,
}

fn privacy(
    formats: &[u32; 5],
    present: impl Fn(u32) -> bool,
    read_dword: impl Fn(u32) -> Option<u32>,
) -> Result<Privacy, ClipboardError> {
    if formats.contains(&0) {
        return Err(ClipboardError::Read);
    }
    let [exclude, history, cloud, _, viewer_ignore] = *formats;
    if present(exclude) || present(viewer_ignore) {
        return Ok(Privacy::Excluded);
    }
    if [history, cloud]
        .into_iter()
        .any(|format| present(format) && read_dword(format).is_none_or(|value| value == 0))
    {
        return Ok(Privacy::OwnWriteOnly);
    }
    Ok(Privacy::Public)
}

fn holds_private_content() -> Result<bool, ClipboardError> {
    Ok(privacy(&FORMATS, present, read_dword)? != Privacy::Public)
}

fn may_read_current() -> Result<bool, ClipboardError> {
    match privacy(&FORMATS, present, read_dword)? {
        Privacy::Public => Ok(true),
        Privacy::OwnWriteOnly => is_our_current_write(),
        Privacy::Excluded => Ok(false),
    }
}

fn matches_write_sequence(current: u32, ours: u32) -> bool {
    ours != 0 && current == ours
}

fn is_our_current_write() -> Result<bool, ClipboardError> {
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

#[derive(Debug, PartialEq, Eq)]
enum CopyMethod {
    Global,
    Emf,
    Skip,
}

fn copy_method(format: u32, registered_name: &[u16]) -> CopyMethod {
    let Ok(format) = u16::try_from(format) else {
        return CopyMethod::Skip;
    };
    match CLIPBOARD_FORMAT(format) {
        CF_UNICODETEXT | CF_DIB | CF_DIBV5 | CF_HDROP | CF_RIFF | CF_WAVE | CF_SYLK | CF_DIF
        | CF_TIFF | CF_PENDATA => CopyMethod::Global,
        CLIPBOARD_FORMAT(0xc000..=0xffff) => {
            if ["DataObject", "Ole Private Data"].iter().any(|name| {
                name.len() == registered_name.len()
                    && registered_name
                        .iter()
                        .zip(name.bytes())
                        .all(|(&wide, ascii)| {
                            u8::try_from(wide).is_ok_and(|byte| byte.eq_ignore_ascii_case(&ascii))
                        })
            }) {
                CopyMethod::Skip
            } else {
                CopyMethod::Global
            }
        }
        CF_ENHMETAFILE => CopyMethod::Emf,
        // 텍스트·비트맵·메타파일의 변환 형식은 Windows가 열거에 포함한다.
        // 표시 전용·private·GDI 범위 등 복사 계약이 없는 형식도 건너뛴다.
        _ => CopyMethod::Skip,
    }
}

enum SavedFormat {
    Global {
        format: u32,
        bytes: Vec<MaybeUninit<u8>>,
    },
    Emf(Vec<u8>),
}

/// 공개 형식을 열거 순서대로 보관한다. 개인정보의 원문은 보관하지 않는다.
pub struct Saved {
    formats: Vec<SavedFormat>,
    private: bool,
}

impl Saved {
    pub fn private() -> Self {
        Self {
            formats: Vec::new(),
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
        if holds_private_content()? {
            return Ok(Self::private());
        }
        Self::capture_public(MAX_PUBLIC_BYTES, next_format, Block::capture)
    }

    fn capture_public(
        mut remaining: usize,
        mut next: impl FnMut(u32) -> Result<u32, ClipboardError>,
        mut read: impl FnMut(u32, usize) -> Result<Option<Block>, ClipboardError>,
    ) -> Result<Self, ClipboardError> {
        let mut formats = Vec::new();
        let mut format = 0;
        loop {
            format = next(format)?;
            if format == 0 {
                return Ok(Self {
                    formats,
                    private: false,
                });
            }
            let mut name = [0u16; 256];
            let name = if (0xc000..=0xffff).contains(&format) {
                // SAFETY: Windows에 쓰기 가능한 UTF-16 버퍼를 넘기고 반환된 글자 수만 읽는다.
                let length = unsafe { GetClipboardFormatNameW(format, &mut name) };
                &name[..length as usize]
            } else {
                &[]
            };
            let (saved, size) = match copy_method(format, name) {
                CopyMethod::Global => {
                    let Some(block) = read(format, remaining)? else {
                        continue;
                    };
                    let bytes = block.copy_opaque()?;
                    (SavedFormat::Global { format, bytes }, block.size)
                }
                CopyMethod::Emf => {
                    let Some(bytes) = read_emf(remaining)? else {
                        continue;
                    };
                    let size = bytes.len();
                    (SavedFormat::Emf(bytes), size)
                }
                CopyMethod::Skip => continue,
            };
            remaining -= size;
            formats.try_reserve(1).map_err(|_| ClipboardError::Read)?;
            formats.push(saved);
        }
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

trait Board {
    type Memory;
    fn empty(&mut self) -> bool;
    fn publish(&mut self, format: u32, memory: Self::Memory) -> bool;
    fn republish(&mut self, saved: &SavedFormat) -> bool;
}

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

fn roll_back(board: &mut impl Board, saved: &Saved) -> ClipboardError {
    if !board.empty() {
        return ClipboardError::MutatedNotRestored;
    }
    let mut restored = true;
    for format in &saved.formats {
        restored &= board.republish(format);
    }
    if restored {
        ClipboardError::RolledBack
    } else {
        ClipboardError::MutatedNotRestored
    }
}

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
    // SAFETY: 잠금이 유지되며 DIB 게시자는 사용되는 헤더 필드와 픽셀을 초기화해야 한다.
    unsafe { decode_dib(block.pointer, block.size) }
}

/// 포인터는 size 바이트를 읽을 수 있는 할당을 가리킨다. DIB의 필드와 픽셀은 초기화되어 있어야 한다.
unsafe fn decode_dib(pointer: *const u8, size: usize) -> Option<ClipboardImage> {
    const INFO_HEADER: usize = 40;
    const RGB: u32 = 0;
    const BITFIELDS: u32 = 3;

    let u16_at = |offset| {
        // SAFETY: 초기화된 DIB 헤더 필드 하나만 할당 범위 내에서 읽는다.
        (offset + size_of::<u16>() <= size)
            .then(|| u16::from_le(unsafe { pointer.add(offset).cast::<u16>().read_unaligned() }))
    };
    let u32_at = |offset| {
        // SAFETY: 초기화된 DIB 헤더 필드 하나만 할당 범위 내에서 읽는다.
        (offset + size_of::<u32>() <= size)
            .then(|| u32::from_le(unsafe { pointer.add(offset).cast::<u32>().read_unaligned() }))
    };
    let header = u32_at(0)? as usize;
    if !(INFO_HEADER..=size).contains(&header) {
        return None;
    }
    let width = u32::try_from(u32_at(4)? as i32)
        .ok()
        .filter(|&width| width > 0)?;
    let height_signed = u32_at(8)? as i32;
    let height = height_signed.unsigned_abs();
    if height == 0 || u16_at(12)? != 1 {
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
    if offset.checked_add(data_bytes)? > size {
        return None;
    }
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
        let start = offset + row_index * stride;
        // SAFETY: 전체 픽셀 범위를 확인했다. 행 패딩과 할당의 남은 바이트는 읽지 않는다.
        let row = unsafe { std::slice::from_raw_parts(pointer.add(start), row_bytes) };
        for pixel in row.chunks_exact(bytes_per_pixel) {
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
    let mut formats = Vec::new();
    formats
        .try_reserve_exact(saved.formats.len())
        .map_err(|_| ClipboardError::Write)?;
    for format in &saved.formats {
        formats.push(format.prepare()?);
    }
    // SAFETY: 비교부터 복원까지 클립보드를 계속 열어 다른 프로세스의 쓰기를 막는다.
    unsafe { EmptyClipboard() }.map_err(|_| ClipboardError::Write)?;
    for (format, memory) in formats {
        memory.publish(format)?;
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
        ClipboardMemory::Global(memory).publish(format).is_ok()
    }

    fn republish(&mut self, saved: &SavedFormat) -> bool {
        saved
            .prepare()
            .and_then(|(format, memory)| memory.publish(format))
            .is_ok()
    }
}

fn present(format: u32) -> bool {
    // SAFETY: 등록된 형식이나 표준 형식의 존재 여부만 조회한다.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

fn next_format(previous: u32) -> Result<u32, ClipboardError> {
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

fn capture_handle(format: u32) -> Option<HANDLE> {
    // SAFETY: 호출자는 클립보드를 열고 있으며 핸들은 Windows 소유다.
    match unsafe { GetClipboardData(format) } {
        Ok(handle) => Some(handle),
        Err(error) => {
            log::debug!("클립보드 형식 {format}을 렌더링하지 못해 건너뜁니다: {error}");
            None
        }
    }
}

fn read_emf(remaining: usize) -> Result<Option<Vec<u8>>, ClipboardError> {
    let format = CF_ENHMETAFILE.0.into();
    let Some(handle) = capture_handle(format) else {
        return Ok(None);
    };
    let handle = HENHMETAFILE(handle.0);
    // SAFETY: 클립보드를 열어 둔 동안 핸들이 유효하다. 먼저 필요한 크기를 얻는다.
    let size = unsafe { GetEnhMetaFileBits(handle, None) };
    if size == 0 {
        log::debug!("클립보드 EMF 크기를 읽지 못해 건너뜁니다");
        return Ok(None);
    }
    check_read_size(size as usize, remaining)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size as usize)
        .map_err(|_| ClipboardError::Read)?;
    bytes.resize(size as usize, 0);
    // SAFETY: 조회한 크기만큼 쓰기 가능한 버퍼를 전달한다.
    if unsafe { GetEnhMetaFileBits(handle, Some(&mut bytes)) } != size {
        log::debug!("클립보드 EMF 바이트를 읽지 못해 건너뜁니다");
        return Ok(None);
    }
    Ok(Some(bytes))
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

    fn capture(format: u32, remaining: usize) -> Result<Option<Self>, ClipboardError> {
        let Some(handle) = capture_handle(format) else {
            return Ok(None);
        };
        // SAFETY: 캡처가 끝날 때까지 열린 클립보드가 메모리의 수명을 보장한다.
        unsafe { Self::lock(HGLOBAL(handle.0), remaining) }.map(Some)
    }

    /// 호출자는 반환된 Block이 해제될 때까지 전역 메모리를 유지해야 한다.
    unsafe fn lock(handle: HGLOBAL, remaining: usize) -> Result<Self, ClipboardError> {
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

    fn copy_opaque(&self) -> Result<Vec<MaybeUninit<u8>>, ClipboardError> {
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
    let pointer = block.pointer.cast::<u16>();
    let end = (0..block.size / size_of::<u16>())
        // SAFETY: CF_UNICODETEXT는 NUL까지 초기화된 UTF-16을 제공한다. 잠근 범위 안에서
        // 한 단위씩 읽고 NUL 뒤의 할당 패딩에는 접근하지 않는다.
        .find(|&index| unsafe { pointer.add(index).read() == 0 })
        .ok_or(ClipboardError::Read)?;
    Ok(Text { block, end })
}
fn allocate<T: Copy>(data: &[T]) -> Result<Owned<HGLOBAL>, ClipboardError> {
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
enum ClipboardMemory {
    Global(Owned<HGLOBAL>),
    Emf(Owned<HENHMETAFILE>),
}

impl SavedFormat {
    fn prepare(&self) -> Result<(u32, ClipboardMemory), ClipboardError> {
        match self {
            Self::Global { format, bytes } => {
                Ok((*format, ClipboardMemory::Global(allocate(bytes)?)))
            }
            Self::Emf(bytes) => {
                // SAFETY: 캡처할 때 GetEnhMetaFileBits가 반환한 전체 바이트를 전달한다.
                let handle = unsafe { SetEnhMetaFileBits(bytes) };
                if handle.is_invalid() {
                    return Err(ClipboardError::Write);
                }
                // SAFETY: SetEnhMetaFileBits가 새로 만든 핸들은 게시 전까지 호출자가 소유한다.
                let memory = ClipboardMemory::Emf(unsafe { Owned::new(handle) });
                Ok((CF_ENHMETAFILE.0.into(), memory))
            }
        }
    }
}

impl ClipboardMemory {
    fn publish(self, format: u32) -> Result<(), ClipboardError> {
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
    fn exclusion_markers_override_our_write_exception() {
        let formats = [100, 101, 102, 103, 104];
        let [exclude, history, cloud, identity, viewer_ignore] = formats;
        for marker in [exclude, viewer_ignore] {
            assert!(matches!(
                privacy(
                    &formats,
                    |format| [marker, history, cloud, identity].contains(&format),
                    |_| panic!("제외 표시가 있으면 DWORD를 읽지 않는다"),
                ),
                Ok(Privacy::Excluded)
            ));
        }
        assert!(matches!(
            privacy(&formats, |format| format == history, |_| Some(0)),
            Ok(Privacy::OwnWriteOnly)
        ));
        assert!(matches!(
            privacy(&formats, |format| format == cloud, |_| Some(1)),
            Ok(Privacy::Public)
        ));
    }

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

    fn decode_dib_bytes(bytes: &[u8]) -> Option<ClipboardImage> {
        // SAFETY: 슬라이스의 전체 범위가 초기화되어 있다.
        unsafe { decode_dib(bytes.as_ptr(), bytes.len()) }
    }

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
            decode_dib_bytes(&bytes),
            Some(ClipboardImage {
                width: 1,
                height: 2,
                rgba: vec![50, 40, 30, 255, 0, 10, 20, 255],
            })
        );
    }

    #[test]
    fn dib_reads_pixels_without_exposing_padding_and_rejects_a_truncated_row() {
        let mut bytes = [MaybeUninit::<u8>::uninit(); 48];
        let initialized = dib(40, 1, 1, 24, 0).into_iter().chain([20, 10, 0]);
        for (slot, byte) in bytes.iter_mut().zip(initialized) {
            slot.write(byte);
        }
        let pointer = bytes.as_ptr().cast();
        // SAFETY: 헤더와 픽셀 3바이트는 초기화했다. 패딩과 끝부분은 초기화하지 않았다.
        unsafe {
            assert_eq!(
                decode_dib(pointer, bytes.len()).unwrap().rgba,
                [0, 10, 20, 255]
            );
            assert_eq!(decode_dib(pointer, 42), None);
        }
    }

    #[test]
    fn decodes_top_down_bgra32_and_only_repairs_wholly_absent_alpha() {
        let mut bytes = dib(40, 1, -2, 32, 0);
        bytes.extend([10, 20, 30, 0, 40, 50, 60, 100]);
        assert_eq!(
            decode_dib_bytes(&bytes).unwrap().rgba,
            [30, 20, 10, 0, 60, 50, 40, 100]
        );
        *bytes.last_mut().unwrap() = 0;
        assert_eq!(
            decode_dib_bytes(&bytes).unwrap().rgba,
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
        assert_eq!(decode_dib_bytes(&bytes).unwrap().rgba, [255, 128, 0, 85]);
    }

    #[test]
    fn decodes_info_header_bitfields_and_rejects_truncated_pixels() {
        let mut bytes = dib(40, 1, 1, 32, 3);
        for mask in [0xffu32, 0xff00, 0xff_0000] {
            bytes.extend(mask.to_le_bytes());
        }
        assert_eq!(decode_dib_bytes(&bytes), None);
        bytes.extend([42, 123, 234, 0]);
        assert_eq!(decode_dib_bytes(&bytes).unwrap().rgba, [42, 123, 234, 255]);
    }

    #[test]
    fn classifies_clipboard_formats_by_copy_method() {
        use windows::Win32::System::Ole::{
            CF_BITMAP, CF_DSPBITMAP, CF_DSPENHMETAFILE, CF_DSPMETAFILEPICT, CF_DSPTEXT,
            CF_GDIOBJFIRST, CF_GDIOBJLAST, CF_LOCALE, CF_METAFILEPICT, CF_OEMTEXT, CF_OWNERDISPLAY,
            CF_PALETTE, CF_PRIVATEFIRST, CF_PRIVATELAST, CF_TEXT,
        };

        for format in [
            CF_UNICODETEXT,
            CF_DIB,
            CF_DIBV5,
            CF_HDROP,
            CF_RIFF,
            CF_WAVE,
            CF_SYLK,
            CF_DIF,
            CF_TIFF,
            CF_PENDATA,
        ] {
            assert_eq!(
                copy_method(format.0.into(), &[]),
                CopyMethod::Global,
                "{format:?}"
            );
        }
        for format in [
            CF_TEXT,
            CF_OEMTEXT,
            CF_LOCALE,
            CF_BITMAP,
            CF_METAFILEPICT,
            CF_PALETTE,
            CF_OWNERDISPLAY,
            CF_DSPTEXT,
            CF_DSPBITMAP,
            CF_DSPMETAFILEPICT,
            CF_DSPENHMETAFILE,
            CF_GDIOBJFIRST,
            CF_GDIOBJLAST,
            CF_PRIVATEFIRST,
            CF_PRIVATELAST,
        ] {
            assert_eq!(
                copy_method(format.0.into(), &[]),
                CopyMethod::Skip,
                "{format:?}"
            );
        }
        for format in [0xc000, 0xc001, 0xffff] {
            assert_eq!(copy_method(format, &[]), CopyMethod::Global);
        }
        for format in [0, 0xbfff, 0x1_0000, 0x1_c000] {
            assert_eq!(copy_method(format, &[]), CopyMethod::Skip);
        }
        assert_eq!(copy_method(CF_ENHMETAFILE.0.into(), &[]), CopyMethod::Emf);
        for name in ["DataObject", "Ole Private Data", "ole private data"] {
            assert_eq!(
                copy_method(0xc001, &name.encode_utf16().collect::<Vec<_>>()),
                CopyMethod::Skip
            );
        }
        for name in ["HTML Format", "Ole Private Data Copy"] {
            assert_eq!(
                copy_method(0xc001, &name.encode_utf16().collect::<Vec<_>>()),
                CopyMethod::Global
            );
        }
    }

    #[test]
    fn public_capture_skips_missing_data_and_counts_full_blocks_in_order() {
        const TEXT: u32 = CF_UNICODETEXT.0 as u32;
        const FILES: u32 = CF_HDROP.0 as u32;
        const MISSING: u32 = CF_TIFF.0 as u32;
        let text_bytes = [0x41, 0, 0, 0x7f, 0, 0, 0x5a, 0];
        let file_bytes = *b"test file block\0";
        let text = allocate(&text_bytes).unwrap();
        let files = allocate(&file_bytes).unwrap();
        // SAFETY: 시험이 두 전역 메모리 핸들을 소유한다.
        let (file_size, text_size) = unsafe { (GlobalSize(*files), GlobalSize(*text)) };

        let capture = |limit| {
            let mut formats = [FILES, MISSING, TEXT].into_iter();
            Saved::capture_public(
                limit,
                |_| Ok(formats.next().unwrap_or_default()),
                |format, remaining| {
                    let handle = match format {
                        FILES => *files,
                        TEXT => *text,
                        MISSING => return Ok(None),
                        _ => unreachable!("시험 형식"),
                    };
                    // SAFETY: 시험이 캡처가 끝날 때까지 두 할당을 소유한다.
                    unsafe { Block::lock(handle, remaining) }.map(Some)
                },
            )
        };
        let saved = capture(file_size + text_size).unwrap();
        assert_eq!(saved.formats.len(), 2);
        for (saved, (id, size, expected)) in saved.formats.iter().zip([
            (FILES, file_size, file_bytes.as_slice()),
            (TEXT, text_size, text_bytes.as_slice()),
        ]) {
            let SavedFormat::Global { format, bytes } = saved else {
                panic!("전역 메모리 형식");
            };
            assert_eq!(*format, id);
            assert_eq!(bytes.len(), size);
            for (&byte, &expected) in bytes.iter().zip(expected) {
                // SAFETY: 픽스처에서 초기화한 앞부분만 비교한다.
                assert_eq!(unsafe { byte.assume_init() }, expected);
            }
        }
        for limit in [file_size - 1, file_size + text_size - 1] {
            assert!(matches!(capture(limit), Err(ClipboardError::TooLarge)));
        }
    }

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
        Republish(u32, Vec<u8>),
    }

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

        fn republish(&mut self, saved: &SavedFormat) -> bool {
            let SavedFormat::Global { format, bytes } = saved else {
                panic!("전역 메모리 시험 형식");
            };
            // SAFETY: 이 보드에 넘기는 시험 픽스처는 모든 바이트를 초기화한다.
            let bytes = bytes
                .iter()
                .map(|byte| unsafe { byte.assume_init() })
                .collect();
            self.step(Op::Republish(*format, bytes))
        }
    }

    const OURS: [(u32, ()); 4] = [(101, ()), (102, ()), (103, ()), (13, ())];

    fn public() -> Saved {
        Saved {
            formats: vec![
                SavedFormat::Global {
                    format: 0xc000,
                    bytes: b"test HTML\0".map(MaybeUninit::new).to_vec(),
                },
                SavedFormat::Global {
                    format: CF_UNICODETEXT.0.into(),
                    bytes: [0x41, 0, 0, 0].map(MaybeUninit::new).to_vec(),
                },
            ],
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
            expected.push(Op::Empty);
            expected.extend([
                Op::Republish(0xc000, b"test HTML\0".to_vec()),
                Op::Republish(13, vec![0x41, 0, 0, 0]),
            ]);
            assert_eq!(board.ops, expected, "{fail}");
        }
    }

    #[test]
    fn failed_rollback_reports_mutated_clipboard() {
        let mut board = FakeBoard::failing(&[2, 3]);
        assert!(matches!(
            replace(&mut board, &public(), OURS, true),
            Err(ClipboardError::MutatedNotRestored)
        ));
        assert_eq!(
            board.ops,
            [Op::Empty, Op::Publish(101), Op::Publish(102), Op::Empty]
        );
        let mut board = FakeBoard::failing(&[1, 3]);
        assert!(matches!(
            replace(&mut board, &public(), OURS, true),
            Err(ClipboardError::MutatedNotRestored)
        ));
        let mut expected = vec![Op::Empty, Op::Publish(101), Op::Empty];
        expected.extend([
            Op::Republish(0xc000, b"test HTML\0".to_vec()),
            Op::Republish(13, vec![0x41, 0, 0, 0]),
        ]);
        assert_eq!(board.ops, expected);
    }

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
