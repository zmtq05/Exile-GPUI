use std::{env, fs, path::PathBuf};

#[path = "src/ui/icons.rs"]
mod icons;

const ICON_PATH: &str = "assets/mavens-writ.ico";

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ui/icons.rs");
    println!("cargo:rerun-if-changed={ICON_PATH}");
    println!("cargo:rerun-if-env-changed=EXILE_BUILD_COMMIT");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());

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
{icon_id} ICON "{ICON_PATH}"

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
"#,
            icon_id = icons::APP_ICON_ID,
        ),
    )
    .expect("RC 생성 실패");

    embed_resource::compile_for(
        rc_path,
        ["exile-gpui"],
        embed_resource::ParamsIncludeDirs([env!("CARGO_MANIFEST_DIR")]),
    )
    .manifest_required()
    .expect("실행 파일 리소스 컴파일 실패");
}
