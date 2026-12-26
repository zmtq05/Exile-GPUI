use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5};

use super::win32::{Block, Clipboard, present};
use super::{ClipboardError, ClipboardImage, MAX_PUBLIC_BYTES, may_read_current, sequence};

/// 클립보드를 열지 못하면 오류, 열었으면 검사한 번호와 읽을 수 있는 그림을 반환한다.
pub fn try_read_image() -> Result<(u32, Option<ClipboardImage>), ClipboardError> {
    let _open = Clipboard::open()?;
    if !may_read_current().unwrap_or(false) {
        return Ok((sequence(), None));
    }
    let v5 = u32::from(CF_DIBV5.0);
    let format = if present(v5) { v5 } else { u32::from(CF_DIB.0) };
    let image = read_open_image(Block::read_present(format, MAX_PUBLIC_BYTES))?;
    Ok((sequence(), image))
}

fn read_open_image(
    block: Result<Option<Block>, ClipboardError>,
) -> Result<Option<ClipboardImage>, ClipboardError> {
    let Some(block) = block? else {
        return Ok(None);
    };
    // SAFETY: 잠금이 유지되며 DIB 게시자는 읽는 헤더 필드와 픽셀 바이트를 초기화해야 한다.
    unsafe { decode_dib(block.pointer, block.size) }.transpose()
}

/// 포인터는 size 바이트 할당을 가리킨다. 읽는 헤더 필드와 픽셀 바이트는 초기화되어 있어야 한다.
/// 행 패딩과 BI_RGB의 미사용 상위 바이트는 초기화되어 있지 않아도 된다.
unsafe fn decode_dib(
    pointer: *const u8,
    size: usize,
) -> Option<Result<ClipboardImage, ClipboardError>> {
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
        return Some(Err(ClipboardError::TooLarge));
    }

    let mut rgba = Vec::new();
    rgba.try_reserve_exact(rgba_bytes).ok()?;
    for y in 0..height as usize {
        let row_index = if height_signed < 0 {
            y
        } else {
            height as usize - 1 - y
        };
        let start = offset + row_index * stride;
        for x in 0..width as usize {
            // SAFETY: 행과 픽셀의 범위를 위에서 확인했다.
            let pixel = unsafe { pointer.add(start + x * bytes_per_pixel) };
            let color = if let Some(([r, g, b], a)) = channels {
                // SAFETY: BI_BITFIELDS 픽셀은 초기화된 32비트 값이다.
                let value = u32::from_le(unsafe { pixel.cast::<u32>().read_unaligned() });
                [
                    r.read(value),
                    g.read(value),
                    b.read(value),
                    a.map_or(255, |a| a.read(value)),
                ]
            } else {
                // SAFETY: BI_RGB는 BGR 3바이트만 초기화되어 있어도 된다.
                let [b, g, r] = unsafe { pixel.cast::<[u8; 3]>().read() };
                [r, g, b, 255]
            };
            rgba.extend_from_slice(&color);
        }
    }
    // 알파 채널을 0으로 채워 보내는 프로그램이 있다. 모두 투명하면 불투명으로 본다.
    if rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
    Some(Ok(ClipboardImage {
        width,
        height,
        rgba,
    }))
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

#[cfg(test)]
mod tests {
    use std::mem::MaybeUninit;

    use super::*;

    #[test]
    fn oversized_image_is_distinct_from_an_empty_clipboard() {
        assert_eq!(read_open_image(Ok(None)).unwrap(), None);
        assert!(matches!(
            read_open_image(Err(ClipboardError::TooLarge)),
            Err(ClipboardError::TooLarge)
        ));
    }

    #[test]
    fn oversized_image_after_bgr24_expansion() {
        let mut bytes = dib(40, 5000, 3500, 24, 0);
        bytes.resize(40 + 5000 * 3500 * 3, 0);
        let memory = super::super::win32::allocate(&bytes).unwrap();
        // SAFETY: 그림을 읽는 동안 할당을 유지한다.
        let block = unsafe { Block::lock(*memory, MAX_PUBLIC_BYTES) }.unwrap();
        assert!(matches!(
            read_open_image(Ok(Some(block))),
            Err(ClipboardError::TooLarge)
        ));
    }

    fn decode_dib_bytes(bytes: &[u8]) -> Option<ClipboardImage> {
        // SAFETY: 슬라이스의 전체 범위가 초기화되어 있다.
        unsafe { decode_dib(bytes.as_ptr(), bytes.len()) }
            .transpose()
            .unwrap()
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
                decode_dib(pointer, bytes.len()).unwrap().unwrap().rgba,
                [0, 10, 20, 255]
            );
            assert!(decode_dib(pointer, 42).is_none());
        }
    }

    #[test]
    fn decodes_top_down_bgr32_with_uninitialized_and_arbitrary_high_bytes() {
        let mut bytes = [MaybeUninit::<u8>::uninit(); 48];
        let first = dib(40, 1, -2, 32, 0).into_iter().chain([10, 20, 30]);
        for (slot, byte) in bytes.iter_mut().zip(first) {
            slot.write(byte);
        }
        for (slot, byte) in bytes[44..].iter_mut().zip([40, 50, 60, 100]) {
            slot.write(byte);
        }
        // SAFETY: 헤더와 각 픽셀의 BGR을 초기화했다. 첫 픽셀의 상위 바이트는 비워 둔다.
        let image = unsafe { decode_dib(bytes.as_ptr().cast(), bytes.len()) }
            .unwrap()
            .unwrap();
        assert_eq!(image.rgba, [30, 20, 10, 255, 60, 50, 40, 255]);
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
        // 알파가 모두 0이면 채널을 채우지 않은 그림으로 보고 불투명하게 한다.
        *bytes.last_mut().unwrap() = 0;
        assert_eq!(decode_dib_bytes(&bytes).unwrap().rgba, [255, 128, 0, 255]);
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
}
