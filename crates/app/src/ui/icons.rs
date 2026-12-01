//! 알림 영역과 Windows 실행 파일이 공유하는 RGBA 아이콘. 게임 그림은 데이터 팩에서 읽는다.
/// 32×32의 투명 배경, 강조색 원과 흰 위쪽 화살표. 별도 이미지 파일은 배포하지 않는다.
pub fn tray_rgba() -> (Vec<u8>, u32, u32) {
    let mut rgba = vec![0; 32 * 32 * 4];
    for y in 0_i32..32 {
        for x in 0_i32..32 {
            let dx = x as f32 + 0.5 - 16.0;
            let dy = y as f32 + 0.5 - 16.0;
            if dx * dx + dy * dy <= 14.0 * 14.0 {
                let arrow = ((7..=16).contains(&y) && (x - 16).abs() <= y - 7)
                    || ((13..=19).contains(&x) && (16..=25).contains(&y));
                let color = if arrow {
                    [255, 255, 255, 255]
                } else {
                    [255, 204, 102, 255]
                };
                let offset = (y as usize * 32 + x as usize) * 4;
                rgba[offset..offset + 4].copy_from_slice(&color);
            }
        }
    }
    (rgba, 32, 32)
}
