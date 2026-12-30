//! 공유 파일 핸들, Win32 파일 식별자와 덮어쓰지 않는 이동.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::path::Path;

use exile_core::log::tail::FileIdentity;
use windows::Win32::Foundation::{HANDLE, WIN32_ERROR};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetFileInformationByHandle, MOVE_FILE_FLAGS, MoveFileExW,
};
use windows::core::HSTRING;

/// 같은 볼륨에서 대상이 없을 때만 옮긴다. 원본의 속성은 바꾸지 않는다.
pub fn move_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    let from = HSTRING::from(from.as_os_str());
    let to = HSTRING::from(to.as_os_str());
    if from.is_empty() || to.is_empty() || from.contains(&0) || to.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // SAFETY: 두 경로 모두 호출이 끝날 때까지 유효한 널 종료 문자열이다.
    unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }.map_err(file_error)
}

pub fn open_shared(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
        .open(path)
}

pub fn identity(file: &File) -> io::Result<FileIdentity> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: 빌린 File의 핸들은 호출 동안 유효하며 info는 쓸 수 있는 자리다.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
        .map_err(file_error)?;
    Ok(FileIdentity {
        volume: u64::from(info.dwVolumeSerialNumber),
        index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    })
}

fn file_error(error: windows::core::Error) -> io::Error {
    match WIN32_ERROR::from_error(&error) {
        Some(code) => io::Error::from_raw_os_error(code.0 as i32),
        None => io::Error::other(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::ErrorKind;

    #[test]
    fn nul_in_either_path_does_not_move_the_prefix() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let source = dir.path().join("original");
        let destination = dir.path().join("new");
        fs::write(&source, b"original").unwrap();
        for (from, to) in [
            (Path::new("").to_owned(), destination.clone()),
            (source.clone(), Path::new("").to_owned()),
            (dir.path().join("original\0extra"), destination.clone()),
            (source.clone(), dir.path().join("new\0extra")),
        ] {
            let result = move_noreplace(&from, &to);
            assert!(source.exists() && !destination.exists(), "{result:?}");
            assert_eq!(result.unwrap_err().kind(), ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn shared_file_identity_survives_rename_and_destination_conflict() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let source = dir.path().join("original");
        let destination = dir.path().join("moved");
        fs::write(&source, b"first").unwrap();
        let open = open_shared(&source).unwrap();
        let id = identity(&open).unwrap();
        move_noreplace(&source, &destination).unwrap();
        assert_eq!(identity(&open).unwrap(), id);
        assert_eq!(identity(&open_shared(&destination).unwrap()).unwrap(), id);
        fs::write(&source, b"second").unwrap();
        assert_eq!(
            move_noreplace(&source, &destination).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&source).unwrap(), b"second");
        assert_eq!(fs::read(&destination).unwrap(), b"first");
    }

    #[test]
    fn file_errors_report_win32_codes() {
        use windows::Win32::Foundation::ERROR_ACCESS_DENIED;

        let error = file_error(ERROR_ACCESS_DENIED.into());
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        assert_eq!(error.raw_os_error(), Some(ERROR_ACCESS_DENIED.0 as i32));
        assert_eq!(
            file_error(windows::Win32::Foundation::E_FAIL.into()).raw_os_error(),
            None
        );
    }
}
