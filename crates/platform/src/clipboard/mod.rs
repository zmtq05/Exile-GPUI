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
//! 보존 규칙: 내용을 전부 저장할 수 있을 때만 작업을 시작한다. 하나라도 저장하지 못하면
//! 클립보드를 건드리지 않고 오류를 돌려준다.
//! 예외: 디스크의 파일을 복사한 경우 `FileContents`는 읽지 못해도 된다. 저장한 경로 목록이
//! 설명된 파일과 이름·개수까지 같아야 하며, 내용 없이 쓸 수 없는 파일 설명자도 함께 뺀다.
//! 원본 프로그램 안에서만 의미가 있는 OLE 연결 정보(`DataObject` 등)와 Windows가 다시 만드는
//! 변환 형식은 저장 대상이 아니다.
//!
//! 저장 전 개인정보 표시를 먼저 확인하며 표시가 있으면 원문을 읽지 않는다.
//! 개인정보는 아직 보존 규칙을 따르지 않는다. 개인정보 Saved의 조건부 복원은 비우기만 한다.
//! 외부 개인정보는 읽기와 복원 비교에서도 읽지 않는다. 닫기 후 번호와 쓰기 표시가 모두 같아야 예외다.
//! 우리 텍스트를 쓰다가 비운 뒤 실패하면 같은 열기 구간에서 저장한 공개 형식을 다시 게시한 뒤 닫는다.
//! 개인정보 Saved는 원문이 없어 이때도 비운 채로 둔다.

mod image;
mod snapshot;
mod transaction;
mod win32;

pub use image::try_read_image;
pub use transaction::{
    restore_if_sequence, restore_if_unchanged, set_private_text_if_sequence, write_text,
};

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::System::DataExchange::{
    GetClipboardOwner, GetClipboardSequenceNumber, RegisterClipboardFormatW,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::w;

use snapshot::SavedFormat;
use win32::{Block, Clipboard, present, read_current_utf16, read_dword};

const MAX_PUBLIC_BYTES: usize = 64 * 1024 * 1024;
/// Extra attempts after the initial clipboard lock attempt fails.
pub const RECOVERY_DELAYS_MS: [u32; 3] = [50, 100, 150];

#[derive(Clone, Copy, Debug, thiserror::Error)]
pub enum ClipboardError {
    #[error("클립보드를 열 수 없습니다")]
    Open,
    /// 클립보드에 쓰지 못했다. 우리 텍스트 쓰기에서는 비우기 전에 실패했다는 뜻이며 클립보드는 그대로다.
    #[error("클립보드에 쓸 수 없습니다")]
    Write,
    /// 비운 뒤 게시에 실패해 같은 열기 구간에서 저장한 공개 형식을 다시 게시했다.
    #[error("클립보드에 쓰지 못해 원래 내용을 되돌렸습니다")]
    RolledBack,
    /// 비운 뒤 게시에 실패했고 개인정보 원문은 저장하지 않았으므로 클립보드를 비운 채로 두었다.
    #[error(
        "클립보드에 쓰지 못해 비웠습니다. 개인정보로 표시된 원래 내용은 보존하지 않아 되돌릴 수 없습니다"
    )]
    Cleared,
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
    /// 게시 후 재확인에 실패했다. 게시 번호가 없으므로 송신과 복원을 건너뛴다.
    pub fn text_was_published(&self) -> bool {
        matches!(self, Self::PublishedWrite)
    }
}

/// 공개 형식을 열거 순서대로 보관한다. 개인정보의 원문은 보관하지 않는다.
pub struct Saved {
    /// 저장할 때 개인정보 표시가 있어 원문 없이 비우기만 할 수 있다.
    private: bool,
    formats: Vec<SavedFormat>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restore {
    Restored(Option<u32>),
    Skipped,
}

impl Restore {
    pub fn is_restored(self) -> bool {
        matches!(self, Self::Restored(_))
    }

    pub fn sequence(self) -> Option<u32> {
        match self {
            Self::Restored(seq) => seq,
            Self::Skipped => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ClipboardImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 대기 구간에 한해 1ms 타이머 해상도를 요청한다.
pub struct FineTimer;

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

pub fn sequence() -> u32 {
    // SAFETY: 클립보드를 열지 않아도 되는 조회다.
    unsafe { GetClipboardSequenceNumber() }
}

/// 외부 개인정보는 읽지 않는다. 이전 내용 보존에는 `Saved::capture`를 쓴다.
pub fn read_text() -> Option<String> {
    try_read_text().ok()?.1
}

/// 클립보드를 열지 못하면 오류, 열었으면 검사한 번호와 읽을 수 있는 글자를 반환한다.
pub fn try_read_text() -> Result<(u32, Option<String>), ClipboardError> {
    let _open = Clipboard::open()?;
    let text = if may_read_current().unwrap_or(false) {
        read_open_text().ok().flatten()
    } else {
        None
    };
    Ok((sequence(), text))
}

/// 열기 직후 관측한 번호를 확인하고, 읽은 (또는 개인정보로 건너뛴) 내용의 번호를 기록한다.
/// 소유 창이 없고 내용이 비공개이거나 읽기에 실패하면 복원에 쓸 번호를 반환하지 않는다.
pub fn read_text_with_sequence(
    expected_sequence: u32,
    accept: impl FnOnce(Option<u32>) -> bool,
) -> Option<(u32, Option<String>)> {
    let _open = Clipboard::open().ok()?;
    if !matches_write_sequence(sequence(), expected_sequence) {
        return None;
    }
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

#[cfg(test)]
mod tests {
    use super::win32::allocate;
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
    fn unknown_or_changed_write_sequence_never_authorizes_restore() {
        assert!(!matches_write_sequence(43, 0));
        assert!(!matches_write_sequence(43, 42));
        assert!(!matches_write_sequence(0, 0));
        assert!(matches_write_sequence(42, 42));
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
}
