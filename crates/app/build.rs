use std::{env, fs, path::PathBuf};

#[path = "src/ui/icons.rs"]
mod icons;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ui/icons.rs");
    println!("cargo:rerun-if-env-changed=EXILE_BUILD_COMMIT");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out_dir.join("exile-gpui.ico"), executable_icon()).expect("ICO 생성 실패");

    let version = env!("CARGO_PKG_VERSION");
    let numeric_version = concat!(
        env!("CARGO_PKG_VERSION_MAJOR"),
        ",",
        env!("CARGO_PKG_VERSION_MINOR"),
        ",",
        env!("CARGO_PKG_VERSION_PATCH"),
        ",0"
    );
    // RC 문자열에서는 `\`가 이스케이프이고 `"`는 `""`로 적는다.
    let commit = env::var("EXILE_BUILD_COMMIT")
        .unwrap_or_else(|_| "local".into())
        .replace('\\', "\\\\")
        .replace('"', "\"\"");
    let rc_path = out_dir.join("exile-gpui.rc");
    fs::write(
        &rc_path,
        format!(
            r#"LANGUAGE 9, 1
101 ICON "exile-gpui.ico"

1 VERSIONINFO
FILEVERSION {numeric_version}
PRODUCTVERSION {numeric_version}
FILEOS 0x00040004
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "ProductName", "Exile-GPUI\0"
            VALUE "FileDescription", "Exile-GPUI\0"
            VALUE "OriginalFilename", "exile-gpui.exe\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "ProductVersion", "{version} ({commit})\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
        ),
    )
    .expect("RC 생성 실패");

    embed_resource::compile_for(
        rc_path,
        ["exile-gpui"],
        embed_resource::ParamsIncludeDirs([out_dir]),
    )
    .manifest_required()
    .expect("실행 파일 리소스 컴파일 실패");
}

fn executable_icon() -> Vec<u8> {
    let (rgba, width, height) = icons::tray_rgba();
    let row_bytes = width as usize * 4;
    let mask_row_bytes = (width as usize).div_ceil(32) * 4;
    let dib_size = 40 + rgba.len() + mask_row_bytes * height as usize;
    let mut ico = Vec::with_capacity(22 + dib_size);

    // ICO 헤더와 디렉터리 항목 하나: 1 plane, 32bpp, DIB 오프셋 22.
    ico.extend([
        0,
        0,
        1,
        0,
        1,
        0,
        width as u8,
        height as u8,
        0,
        0,
        1,
        0,
        32,
        0,
    ]);
    ico.extend((dib_size as u32).to_le_bytes());
    ico.extend(22_u32.to_le_bytes());

    // BITMAPINFOHEADER: 높이는 색상과 AND 마스크를 합한 행 수다.
    ico.extend(40_u32.to_le_bytes());
    ico.extend(width.to_le_bytes());
    ico.extend((height * 2).to_le_bytes());
    ico.extend(1_u16.to_le_bytes());
    ico.extend(32_u16.to_le_bytes());
    ico.extend([0; 24]);

    for row in rgba.chunks_exact(row_bytes).rev() {
        for &[r, g, b, a] in row.as_chunks::<4>().0 {
            ico.extend([b, g, r, a]);
        }
    }
    // 투명 픽셀은 AND 마스크에서 1이며, 행 순서는 색상과 같다.
    for row in rgba.chunks_exact(row_bytes).rev() {
        let start = ico.len();
        ico.resize(start + mask_row_bytes, 0);
        for (x, &[_, _, _, a]) in row.as_chunks::<4>().0.iter().enumerate() {
            if a == 0 {
                ico[start + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    ico
}
