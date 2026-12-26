use std::mem::{MaybeUninit, offset_of};

use windows::Win32::Graphics::Gdi::SetEnhMetaFileBits;
use windows::Win32::System::DataExchange::GetClipboardFormatNameW;
use windows::Win32::System::Ole::{
    CF_DIB, CF_DIBV5, CF_DIF, CF_ENHMETAFILE, CF_HDROP, CF_PENDATA, CF_RIFF, CF_SYLK, CF_TIFF,
    CF_UNICODETEXT, CF_WAVE, CLIPBOARD_FORMAT,
};
use windows::Win32::UI::Shell::{DROPFILES, FILEDESCRIPTORW};
use windows::core::Owned;

use super::win32::{Block, Clipboard, ClipboardMemory, allocate, next_format, read_emf};
use super::{ClipboardError, MAX_PUBLIC_BYTES, Saved, holds_private_content, sequence};

#[derive(Debug, PartialEq, Eq)]
enum CopyMethod {
    Global,
    Emf,
    Skip,
}

fn is_named(registered_name: &[u16], name: &str) -> bool {
    name.len() == registered_name.len()
        && registered_name
            .iter()
            .zip(name.bytes())
            .all(|(&wide, ascii)| {
                u8::try_from(wide).is_ok_and(|byte| byte.eq_ignore_ascii_case(&ascii))
            })
}

fn copy_method(format: u32, registered_name: &[u16]) -> CopyMethod {
    let Ok(format) = u16::try_from(format) else {
        return CopyMethod::Skip;
    };
    match CLIPBOARD_FORMAT(format) {
        CF_UNICODETEXT | CF_DIB | CF_DIBV5 | CF_HDROP | CF_RIFF | CF_WAVE | CF_SYLK | CF_DIF
        | CF_TIFF | CF_PENDATA => CopyMethod::Global,
        CLIPBOARD_FORMAT(0xc000..=0xffff) => {
            if is_named(registered_name, "DataObject")
                || is_named(registered_name, "Ole Private Data")
            {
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
        let (saved, [_, sequence]) = Self::capture_between()?;
        Ok((saved, sequence))
    }

    /// 저장 내용과, 읽기 전과 뒤의 번호. 지연 게시한 내용은 읽는 동안 번호가 바뀐다.
    pub fn capture_between() -> Result<(Self, [u32; 2]), ClipboardError> {
        let open = Clipboard::open()?;
        let before = sequence();
        let saved = Self::capture_open(&open)?;
        Ok((saved, [before, sequence()]))
    }

    fn capture_open(_open: &Clipboard) -> Result<Self, ClipboardError> {
        if holds_private_content()? {
            return Ok(Self::private());
        }
        Self::capture_public(MAX_PUBLIC_BYTES, next_format, Block::read)
    }

    fn capture_public(
        mut remaining: usize,
        mut next: impl FnMut(u32) -> Result<u32, ClipboardError>,
        mut read: impl FnMut(u32, usize) -> Result<Block, ClipboardError>,
    ) -> Result<Self, ClipboardError> {
        let mut formats = Vec::new();
        let mut skipped = false;
        let mut content = false;
        let mut files = CopiedFiles::default();
        let mut format = 0;
        loop {
            let next_format = next(format)?;
            if next_format == 0 {
                if files.contents_unread {
                    formats.remove(
                        files
                            .replaced_descriptor(&mut read)
                            .ok_or(ClipboardError::Read)?,
                    );
                }
                if skipped && !content {
                    return Err(ClipboardError::Read);
                }
                return Ok(Self {
                    private: false,
                    formats,
                });
            }
            format = next_format;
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
                    let block = match read(format, remaining) {
                        Err(ClipboardError::Read) if is_named(name, "FileContents") => {
                            files.contents_unread = true;
                            continue;
                        }
                        block => block?,
                    };
                    if is_named(name, "FileGroupDescriptorW") {
                        files.descriptor = Some((formats.len(), format));
                    } else if is_named(name, "FileGroupDescriptor") {
                        files.ansi_descriptor = true;
                    }
                    let bytes = block.copy_opaque()?;
                    (SavedFormat::Global { format, bytes }, block.size)
                }
                CopyMethod::Emf => {
                    let bytes = read_emf(remaining)?;
                    let size = bytes.len();
                    (SavedFormat::Emf(bytes), size)
                }
                CopyMethod::Skip => {
                    skipped = true;
                    continue;
                }
            };
            content |= !super::FORMATS.contains(&format);
            remaining -= size;
            formats.try_reserve(1).map_err(|_| ClipboardError::Read)?;
            formats.push(saved);
        }
    }
}

/// 탐색기는 `FileContents`를 알리지만 이 형식은 파일 번호를 지정해 OLE로만 받을 수 있어
/// `GetClipboardData`가 실패한다. 저장한 경로가 같은 파일을 가리킬 때만 이 실패를 넘긴다.
#[derive(Default)]
struct CopiedFiles {
    contents_unread: bool,
    /// 저장한 `FileGroupDescriptorW`의 위치와 형식 번호.
    descriptor: Option<(usize, u32)>,
    /// 이름을 대조하지 않는 ANSI 설명자도 있다.
    ansi_descriptor: bool,
}

impl CopiedFiles {
    /// 경로 목록이 같은 파일을 대신하면, 내용 없이는 쓸 수 없는 설명자의 위치를 돌려준다.
    fn replaced_descriptor(
        &self,
        mut read: impl FnMut(u32, usize) -> Result<Block, ClipboardError>,
    ) -> Option<usize> {
        if self.ansi_descriptor {
            return None;
        }
        let (index, format) = self.descriptor?;
        let mut bytes = |format| {
            let block = read(format, isize::MAX as usize).ok()?;
            block.copy_initialized().ok()
        };
        let dropped = dropped_names(&bytes(CF_HDROP.0.into())?)?;
        let described = described_names(&bytes(format)?)?;
        (!dropped.is_empty() && dropped == described).then_some(index)
    }
}

/// `CF_HDROP` 경로들의 파일 이름. 유니코드 목록이 아니거나 형식이 어긋나면 `None`이다.
fn dropped_names(bytes: &[u8]) -> Option<Vec<Vec<u16>>> {
    if read_u32(bytes, offset_of!(DROPFILES, fWide))? == 0 {
        return None;
    }
    let mut rest = bytes.get(read_u32(bytes, offset_of!(DROPFILES, pFiles))? as usize..)?;
    let mut names = Vec::new();
    loop {
        let path = utf16_until_nul(rest)?;
        if path.is_empty() {
            return Some(names);
        }
        rest = &rest[(path.len() + 1) * size_of::<u16>()..];
        let name = path.rsplit(|&unit| unit == u16::from(b'\\')).next()?;
        names.push(name.to_vec());
    }
}

/// `FileGroupDescriptorW`에 적힌 이름. 형식이 어긋나면 `None`이다.
fn described_names(bytes: &[u8]) -> Option<Vec<Vec<u16>>> {
    let count = read_u32(bytes, 0)? as usize;
    let (entries, _) = bytes[size_of::<u32>()..].as_chunks::<{ size_of::<FILEDESCRIPTORW>() }>();
    entries
        .get(..count)?
        .iter()
        .map(|entry| utf16_until_nul(&entry[offset_of!(FILEDESCRIPTORW, cFileName)..]))
        .collect()
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(*bytes.get(offset..)?.first_chunk()?))
}

fn utf16_until_nul(bytes: &[u8]) -> Option<Vec<u16>> {
    let units = bytes.as_chunks().0.iter().copied().map(u16::from_ne_bytes);
    let text: Vec<_> = units.clone().take_while(|&unit| unit != 0).collect();
    (text.len() < units.len()).then_some(text)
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
    fn history_metadata_cannot_replace_skipped_content() {
        let history = super::super::FORMATS[1];
        let gdi = u32::from(windows::Win32::System::Ole::CF_GDIOBJFIRST.0);
        let data = allocate(&1u32.to_le_bytes()).unwrap();
        let capture = |formats: &[u32]| {
            let mut iter = formats.iter().copied();
            Saved::capture_public(
                1024,
                |_| Ok(iter.next().unwrap_or_default()),
                |_, remaining| {
                    // SAFETY: 캡처가 끝날 때까지 할당을 유지한다.
                    unsafe { Block::lock(*data, remaining) }
                },
            )
        };
        assert_eq!(capture(&[history]).unwrap().formats.len(), 1);
        assert_eq!(
            capture(&[gdi, history, CF_UNICODETEXT.0.into()])
                .unwrap()
                .formats
                .len(),
            2
        );
        assert!(matches!(
            capture(&[gdi, history]),
            Err(ClipboardError::Read)
        ));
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
    fn public_capture_refuses_only_skipped_formats() {
        let capture = |first| {
            Saved::capture_public(
                MAX_PUBLIC_BYTES,
                |previous| Ok(if previous == 0 { first } else { 0 }),
                |_, _| unreachable!(),
            )
        };
        assert!(capture(0).unwrap().formats.is_empty());
        assert!(matches!(
            capture(u32::from(windows::Win32::System::Ole::CF_GDIOBJFIRST.0)),
            Err(ClipboardError::Read)
        ));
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

    fn dropped(paths: &[&str], wide: bool) -> Vec<u8> {
        let header = DROPFILES {
            pFiles: size_of::<DROPFILES>() as u32,
            fWide: wide.into(),
            ..Default::default()
        };
        // SAFETY: 패딩이 없는 packed 구조체의 바이트를 읽는다.
        let header: [u8; size_of::<DROPFILES>()] = unsafe { std::mem::transmute(header) };
        let mut bytes = header.to_vec();
        for path in paths {
            bytes.extend(path.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes));
        }
        bytes.extend([0, 0]);
        bytes
    }

    fn described(names: &[&str]) -> Vec<u8> {
        let mut bytes = (names.len() as u32).to_ne_bytes().to_vec();
        for name in names {
            let mut entry = vec![0; size_of::<FILEDESCRIPTORW>()];
            for (unit, target) in name.encode_utf16().zip(
                entry[offset_of!(FILEDESCRIPTORW, cFileName)..]
                    .as_chunks_mut::<2>()
                    .0,
            ) {
                target.copy_from_slice(&unit.to_ne_bytes());
            }
            bytes.extend(entry);
        }
        bytes
    }

    #[test]
    fn unread_file_contents_need_a_path_for_every_described_file() {
        const FILES: u32 = CF_HDROP.0 as u32;
        // SAFETY: 이름은 수명이 정적인 NUL 종료 문자열이다.
        let [descriptor, ansi_descriptor, contents, other] = unsafe {
            [
                RegisterClipboardFormatW(w!("FileGroupDescriptorW")),
                RegisterClipboardFormatW(w!("FileGroupDescriptor")),
                RegisterClipboardFormatW(w!("FileContents")),
                RegisterClipboardFormatW(w!("ExileGpuiTestFormat")),
            ]
        };
        let capture = |listed: &[(u32, Option<Vec<u8>>)]| {
            let memory: Vec<_> = listed
                .iter()
                .map(|(format, bytes)| (*format, bytes.as_ref().map(|b| allocate(b).unwrap())))
                .collect();
            let mut formats = listed.iter().map(|(format, _)| *format);
            Saved::capture_public(
                MAX_PUBLIC_BYTES,
                |_| Ok(formats.next().unwrap_or_default()),
                |format, remaining| {
                    let memory = memory.iter().find(|(id, _)| *id == format);
                    let memory = memory
                        .and_then(|(_, memory)| memory.as_ref())
                        .ok_or(ClipboardError::Read)?;
                    // SAFETY: 시험이 캡처가 끝날 때까지 할당을 소유한다.
                    unsafe { Block::lock(**memory, remaining) }
                },
            )
            .map(|saved| {
                let ids = saved.formats.iter().map(|format| match format {
                    SavedFormat::Global { format, .. } => *format,
                    SavedFormat::Emf(_) => unreachable!("시험 형식"),
                });
                ids.collect::<Vec<_>>()
            })
        };
        let two = [r"C:\a\one.txt", r"D:\둘.md"];
        let names = ["one.txt", "둘.md"];

        for listed in [
            [
                (contents, None),
                (FILES, Some(dropped(&two, true))),
                (descriptor, Some(described(&names))),
            ],
            [
                (descriptor, Some(described(&names))),
                (FILES, Some(dropped(&two, true))),
                (contents, None),
            ],
        ] {
            assert_eq!(capture(&listed).unwrap(), [FILES]);
        }

        let mut truncated = described(&names);
        truncated.truncate(size_of::<FILEDESCRIPTORW>());
        for (case, paths, descriptor_bytes) in [
            (
                "이름이 다름",
                dropped(&two, true),
                described(&["one.txt", "other"]),
            ),
            (
                "설명이 더 많음",
                dropped(&two[..1], true),
                described(&names),
            ),
            (
                "경로가 더 많음",
                dropped(&two, true),
                described(&names[..1]),
            ),
            ("둘 다 비어 있음", dropped(&[], true), described(&[])),
            ("ANSI 경로", dropped(&two, false), described(&names)),
            ("잘린 설명", dropped(&two, true), truncated),
            (
                "잘린 경로",
                dropped(&two, true)[..10].to_vec(),
                described(&names),
            ),
        ] {
            let listed = [
                (FILES, Some(paths)),
                (descriptor, Some(descriptor_bytes)),
                (contents, None),
            ];
            assert!(
                matches!(capture(&listed), Err(ClipboardError::Read)),
                "{case}"
            );
        }
        for listed in [
            vec![(descriptor, Some(described(&names))), (contents, None)],
            vec![(FILES, Some(dropped(&two, true))), (contents, None)],
            vec![
                (FILES, Some(dropped(&two, true))),
                (descriptor, Some(described(&names))),
                (contents, None),
                (other, None),
            ],
            vec![
                (FILES, Some(dropped(&two, true))),
                (descriptor, Some(described(&names))),
                (ansi_descriptor, Some(vec![1])),
                (contents, None),
            ],
        ] {
            assert!(matches!(capture(&listed), Err(ClipboardError::Read)));
        }

        let readable = [
            (FILES, Some(dropped(&two, true))),
            (descriptor, Some(described(&["other"]))),
            (contents, Some(vec![1])),
        ];
        assert_eq!(capture(&readable).unwrap(), [FILES, descriptor, contents]);
    }
}
