use std::mem::MaybeUninit;

use windows::Win32::Graphics::Gdi::SetEnhMetaFileBits;
use windows::Win32::System::DataExchange::GetClipboardFormatNameW;
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_DIF, CF_ENHMETAFILE, CF_HDROP, CF_PENDATA, CF_RIFF, CF_SYLK, CF_TIFF,
    CF_UNICODETEXT, CF_WAVE, CLIPBOARD_FORMAT,
};
use windows::core::Owned;

use super::win32::{Block, Clipboard, ClipboardMemory, allocate, next_format, present, read_emf};
use super::{ClipboardError, MAX_PUBLIC_BYTES, Saved, holds_private_content, sequence};

#[derive(Debug, PartialEq, Eq)]
enum CopyMethod {
    Global,
    Emf,
    Skip,
}

fn is_named(registered_name: &[u16], names: &[&str]) -> bool {
    names.iter().any(|name| {
        name.len() == registered_name.len()
            && registered_name
                .iter()
                .zip(name.bytes())
                .all(|(&wide, ascii)| {
                    u8::try_from(wide).is_ok_and(|byte| byte.eq_ignore_ascii_case(&ascii))
                })
    })
}

/// 셸의 가상 파일 형식. `FileContents`는 파일 번호를 지정해 OLE로만 받을 수 있어 탐색기가
/// 알리더라도 `GetClipboardData`는 실패한다. 설명자는 내용 없이는 쓸 수 없어 함께 다룬다.
fn is_virtual_file(registered_name: &[u16]) -> bool {
    is_named(
        registered_name,
        &[
            "FileContents",
            "FileGroupDescriptor",
            "FileGroupDescriptorW",
        ],
    )
}

fn copy_method(format: u32, registered_name: &[u16]) -> CopyMethod {
    let Ok(format) = u16::try_from(format) else {
        return CopyMethod::Skip;
    };
    match CLIPBOARD_FORMAT(format) {
        CF_UNICODETEXT | CF_DIB | CF_DIBV5 | CF_HDROP | CF_RIFF | CF_WAVE | CF_SYLK | CF_DIF
        | CF_TIFF | CF_PENDATA => CopyMethod::Global,
        CLIPBOARD_FORMAT(0xc000..=0xffff) => {
            if is_named(registered_name, &["DataObject", "Ole Private Data"]) {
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

pub(super) enum SavedFormat {
    Global {
        format: u32,
        bytes: Vec<MaybeUninit<u8>>,
    },
    Emf(Vec<u8>),
}

impl Saved {
    pub fn private() -> Self {
        Self {
            private: true,
            formats: Vec::new(),
        }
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
        Self::capture_public(
            MAX_PUBLIC_BYTES,
            present(CF_HDROP.0.into()),
            next_format,
            Block::read,
        )
    }

    /// 실제 파일 목록이 있으면 그것으로 붙여넣을 수 있으므로 가상 파일 형식은 건너뛴다.
    /// 가상 파일만 있으면 되돌릴 수 없으므로 읽기 실패로 거부한다.
    fn capture_public(
        mut remaining: usize,
        has_file_list: bool,
        mut next: impl FnMut(u32) -> Result<u32, ClipboardError>,
        mut read: impl FnMut(u32, usize) -> Result<Block, ClipboardError>,
    ) -> Result<Self, ClipboardError> {
        let mut formats = Vec::new();
        let mut format = 0;
        loop {
            format = next(format)?;
            if format == 0 {
                return Ok(Self {
                    private: false,
                    formats,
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
            if has_file_list && is_virtual_file(name) {
                continue;
            }
            let (saved, size) = match copy_method(format, name) {
                CopyMethod::Global => {
                    let block = read(format, remaining)?;
                    let bytes = block.copy_opaque()?;
                    (SavedFormat::Global { format, bytes }, block.size)
                }
                CopyMethod::Emf => {
                    let bytes = read_emf(remaining)?;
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

impl SavedFormat {
    pub(super) fn prepare(&self) -> Result<(u32, ClipboardMemory), ClipboardError> {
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

#[cfg(test)]
mod tests {
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::GlobalSize;
    use windows::core::w;

    use super::*;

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
    fn public_capture_skips_ignored_formats_and_counts_full_blocks_in_order() {
        const TEXT: u32 = CF_UNICODETEXT.0 as u32;
        const FILES: u32 = CF_HDROP.0 as u32;
        const IGNORED: u32 = windows::Win32::System::Ole::CF_TEXT.0 as u32;
        let text_bytes = [0x41, 0, 0, 0x7f, 0, 0, 0x5a, 0];
        let file_bytes = *b"test file block\0";
        let text = allocate(&text_bytes).unwrap();
        let files = allocate(&file_bytes).unwrap();
        // SAFETY: 시험이 두 전역 메모리 핸들을 소유한다.
        let (file_size, text_size) = unsafe { (GlobalSize(*files), GlobalSize(*text)) };

        let capture = |limit| {
            let mut formats = [FILES, IGNORED, TEXT].into_iter();
            Saved::capture_public(
                limit,
                true,
                |_| Ok(formats.next().unwrap_or_default()),
                |format, remaining| {
                    let handle = match format {
                        FILES => *files,
                        TEXT => *text,
                        _ => unreachable!("시험 형식"),
                    };
                    // SAFETY: 시험이 캡처가 끝날 때까지 두 할당을 소유한다.
                    unsafe { Block::lock(handle, remaining) }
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
    fn public_capture_refuses_a_failed_format_even_after_saving_text() {
        let text_format = u32::from(CF_UNICODETEXT.0);
        let rich_format = u32::from(CF_TIFF.0);
        let text = allocate(&[u16::from(b'A'), 0]).unwrap();
        for listed in [&[rich_format][..], &[text_format, rich_format][..]] {
            let mut formats = listed.iter().copied();
            let mut reads = Vec::new();
            let result = Saved::capture_public(
                MAX_PUBLIC_BYTES,
                false,
                |_| Ok(formats.next().unwrap_or_default()),
                |format, remaining| {
                    reads.push(format);
                    if format == rich_format {
                        return Err(ClipboardError::Read);
                    }
                    // SAFETY: 시험이 캡처가 끝날 때까지 할당을 소유한다.
                    unsafe { Block::lock(*text, remaining) }
                },
            );
            assert!(matches!(result, Err(ClipboardError::Read)));
            assert_eq!(reads, listed);
        }
    }

    #[test]
    fn unreadable_virtual_files_are_skipped_only_beside_a_real_file_list() {
        const FILES: u32 = CF_HDROP.0 as u32;
        // SAFETY: 이름은 수명이 정적인 NUL 종료 문자열이다.
        let [descriptor, contents] = unsafe {
            [
                RegisterClipboardFormatW(w!("FileGroupDescriptorW")),
                RegisterClipboardFormatW(w!("FileContents")),
            ]
        };
        let memory = allocate(b"test file block\0").unwrap();
        let capture = |listed: &[u32]| {
            let mut formats = listed.iter().copied();
            Saved::capture_public(
                MAX_PUBLIC_BYTES,
                listed.contains(&FILES),
                |_| Ok(formats.next().unwrap_or_default()),
                |format, remaining| {
                    if format == contents {
                        return Err(ClipboardError::Read);
                    }
                    // SAFETY: 시험이 캡처가 끝날 때까지 할당을 소유한다.
                    unsafe { Block::lock(*memory, remaining) }
                },
            )
        };
        for listed in [[FILES, descriptor, contents], [contents, descriptor, FILES]] {
            let saved = capture(&listed).unwrap();
            assert!(matches!(
                saved.formats[..],
                [SavedFormat::Global { format: FILES, .. }]
            ));
        }
        assert!(matches!(
            capture(&[descriptor, contents]),
            Err(ClipboardError::Read)
        ));
    }
}
