use windows::Win32::Graphics::Gdi::*;
use windows::core::{HSTRING, Owned};

struct Surface {
    dc: HDC,
    bitmap: Option<Owned<HBITMAP>>,
    font: Option<Owned<HFONT>>,
    old_bitmap: HGDIOBJ,
    old_font: HGDIOBJ,
}

impl Drop for Surface {
    fn drop(&mut self) {
        if self.dc.is_invalid() {
            return;
        }
        // SAFETY: 선택에 성공한 객체만 복구한다. DC를 지운 뒤 Owned 필드가 글꼴과 비트맵을 지운다.
        unsafe {
            if !self.old_font.is_invalid() {
                SelectObject(self.dc, self.old_font);
            }
            if !self.old_bitmap.is_invalid() {
                SelectObject(self.dc, self.old_bitmap);
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

fn byte_len(width: i32, height: i32) -> Option<usize> {
    let pixels = u32::try_from(width)
        .ok()?
        .checked_mul(u32::try_from(height).ok()?)?;
    let bytes = pixels.checked_mul(4)? as usize;
    (bytes != 0 && bytes <= isize::MAX as usize).then_some(bytes)
}

pub fn draw(width: i32, height: i32, family: &str, px: i32, paint: impl FnOnce(HDC)) -> Vec<u8> {
    let len = byte_len(width, height).expect("DIB 크기가 잘못되었습니다");
    assert!(px > 0 && !family.contains('\0'));
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: 이 스레드의 메모리 DC와 DIB를 생성 직후부터 소유한다. 32비트 행에는 패딩이 없다.
    unsafe {
        let mut surface = Surface {
            dc: CreateCompatibleDC(None),
            bitmap: None,
            font: None,
            old_bitmap: HGDIOBJ::default(),
            old_font: HGDIOBJ::default(),
        };
        let dc = surface.dc;
        assert!(!dc.is_invalid());
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        surface.bitmap = Some(Owned::new(bitmap));
        assert!(!bits.is_null());
        bits.cast::<u8>().write_bytes(0, len);
        let font = CreateFontW(
            -px,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            &HSTRING::from(family),
        );
        assert!(!font.is_invalid());
        surface.font = Some(Owned::new(font));
        surface.old_bitmap = SelectObject(dc, bitmap.into());
        assert!(!surface.old_bitmap.is_invalid());
        surface.old_font = SelectObject(dc, font.into());
        assert!(!surface.old_font.is_invalid());
        paint(dc);
        GdiFlush().ok().unwrap();
        std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec()
    }
}

#[test]
fn invalid_or_unaddressable_dibs_are_rejected_before_allocation() {
    for (w, h) in [(0, 2), (3, 0), (-1, 1), (1, i32::MIN), (i32::MAX, 3)] {
        assert_eq!(byte_len(w, h), None);
    }
    assert_eq!(byte_len(3, 7), Some(84));
}
