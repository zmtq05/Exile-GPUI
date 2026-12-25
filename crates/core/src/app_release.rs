//! 앱 릴리스의 `app-manifest.json`과, 실행 중인 실행 파일을 새 버전으로 바꾸는 파일 작업.
//!
//! Windows는 실행 중인 exe를 지우지 못하게 하지만 이름은 바꾸게 한다. 그래서 받은 파일을 exe 옆
//! 폴더에 두었다가, 다음 시작 때 exe를 옆으로 치우고 새 exe를 그 이름으로 옮긴다.

use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read as _},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use tempfile::NamedTempFile;
use zip::ZipArchive;

use crate::{
    datapack::manifest::{valid_file, valid_hash},
    patch::PatchVersion,
};

const MANIFEST_VERSION: u32 = 1;
const MAX_ZIP_BYTES: u64 = 256 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// `tools/release/package.ps1`이 만드는 ZIP의 내용.
const EXE: &str = "exile-gpui.exe";
const NOTICES: [&str; 3] = ["LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_NOTICES.md"];
const STAGED_DIR: &str = "exile-gpui-update";
/// 준비가 끝난 뒤 마지막으로 쓴다. 이 파일이 없는 폴더는 적용하지 않는다.
const VERSION: &str = "version";

/// 옛 앱도 새 릴리스를 읽어야 하므로 모르는 필드는 허용한다.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AppRelease {
    manifest_version: u32,
    pub version: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("앱 릴리스 정보 형식이 올바르지 않습니다")]
pub struct InvalidRelease;

impl AppRelease {
    pub fn parse(bytes: &[u8]) -> Result<Self, InvalidRelease> {
        let release: Self = serde_json::from_slice(bytes).map_err(|_| InvalidRelease)?;
        let valid = release.manifest_version == MANIFEST_VERSION
            && PatchVersion::parse(&release.version).is_ok()
            && valid_file(&release.file)
            && (1..=MAX_ZIP_BYTES).contains(&release.size)
            && valid_hash(&release.sha256);
        valid.then_some(release).ok_or(InvalidRelease)
    }

    pub fn is_newer_than(&self, current: &str) -> bool {
        is_newer(&self.version, current)
    }
}

/// 시험판(`0.2.0-rc.1`)처럼 숫자가 아닌 버전은 비교하지 않고 그대로 둔다.
fn is_newer(candidate: &str, current: &str) -> bool {
    match (PatchVersion::parse(candidate), PatchVersion::parse(current)) {
        (Ok(candidate), Ok(current)) => candidate > current,
        _ => false,
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum UnpackError {
    #[error("앱 ZIP이 올바르지 않습니다")]
    Archive,
    #[error("앱 파일을 저장하지 못했습니다")]
    Write,
}

/// 실행 파일과 그 옆의 업데이트 폴더. 단일 실행 잠금을 쥔 프로세스만 쓴다.
#[derive(Debug, Clone)]
pub struct AppFolder {
    exe: PathBuf,
}

impl AppFolder {
    pub fn new(exe: PathBuf) -> Self {
        Self { exe }
    }

    pub fn exe(&self) -> &Path {
        &self.exe
    }

    fn beside(&self, name: &str) -> PathBuf {
        self.exe.with_file_name(name)
    }

    /// 교체하는 동안 옛 exe가 머무는 `.old` 파일.
    pub fn previous(&self) -> PathBuf {
        let mut name = self.exe.file_name().map_or_else(OsString::new, Into::into);
        name.push(".old");
        self.exe.with_file_name(name)
    }

    /// 새 버전을 받을 빈 폴더를 만든다. 앱 폴더에 쓸 수 있는지도 여기서 드러난다.
    pub fn begin(&self) -> io::Result<PartialUpdate> {
        let dir = self.beside(STAGED_DIR);
        remove_dir_if_present(&dir)?;
        fs::create_dir(&dir)?;
        Ok(PartialUpdate {
            dir,
            finished: false,
        })
    }

    /// 받아 둔 새 버전으로 exe를 바꾼다. 없거나 지금 버전보다 새롭지 않으면 `None`이다.
    /// 실패했는데 옛 exe도 되돌리지 못했으면 `exe`에 파일이 없고, 새 exe는 받아 둔 폴더에 남는다.
    pub fn apply_staged(&self, current: &str) -> io::Result<Option<Swap>> {
        let staged = self.beside(STAGED_DIR);
        let version = match fs::read_to_string(staged.join(VERSION)) {
            Ok(version) => version,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        // 새 앱을 직접 덮어썼거나 지난 교체의 정리가 끊겼으면 남은 폴더만 치운다.
        if !is_newer(&version, current) {
            remove_dir_if_present(&staged)?;
            return Ok(None);
        }
        let previous = self.previous();
        remove_file_if_present(&previous)?;
        fs::rename(&self.exe, &previous)?;
        if let Err(error) = fs::rename(staged.join(EXE), &self.exe) {
            restore_exe(&previous, &self.exe)?;
            return Err(error);
        }
        Ok(Some(Swap {
            version,
            exe: self.exe.clone(),
            previous,
            staged,
        }))
    }

    pub fn discard_staged(&self) -> io::Result<()> {
        remove_dir_if_present(&self.beside(STAGED_DIR))
    }

    /// 방금 교체된 앱이 처음 켜졌는지. 교체에 실패해 `.old`를 복사해 되돌렸으면 두 파일이 같다.
    pub fn was_updated(&self) -> bool {
        let previous = self.previous();
        previous.is_file() && same_content(&previous, &self.exe).is_ok_and(|same| !same)
    }

    pub fn discard_previous(&self) -> io::Result<()> {
        remove_file_if_present(&self.previous())
    }
}

/// 끝내지 않고 버리면 받던 파일을 지운다.
#[derive(Debug)]
pub struct PartialUpdate {
    dir: PathBuf,
    finished: bool,
}

impl PartialUpdate {
    pub fn zip(&self) -> PathBuf {
        self.dir.join("app.zip")
    }

    pub fn exe(&self) -> PathBuf {
        self.dir.join(EXE)
    }

    /// 크기와 해시를 확인한 ZIP에서 아는 파일만 꺼낸다.
    pub fn unpack(&self) -> Result<(), UnpackError> {
        let zip = File::open(self.zip()).map_err(|_| UnpackError::Archive)?;
        let mut archive = ZipArchive::new(zip).map_err(|_| UnpackError::Archive)?;
        for name in [EXE].into_iter().chain(NOTICES) {
            let entry = archive.by_name(name).map_err(|_| UnpackError::Archive)?;
            let size = entry.size();
            if size > MAX_FILE_BYTES {
                return Err(UnpackError::Archive);
            }
            let mut file = File::create_new(self.dir.join(name)).map_err(|_| UnpackError::Write)?;
            let written =
                io::copy(&mut entry.take(size), &mut file).map_err(|_| UnpackError::Write)?;
            if written != size {
                return Err(UnpackError::Archive);
            }
        }
        Ok(())
    }

    /// 다음 시작 때 적용하도록 표시한다.
    pub fn finish(mut self, version: &str) -> io::Result<()> {
        remove_file_if_present(&self.zip())?;
        let marker = self.dir.join("version.part");
        fs::write(&marker, version)?;
        fs::rename(marker, self.dir.join(VERSION))?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for PartialUpdate {
    fn drop(&mut self) {
        if !self.finished {
            // 남더라도 표시가 없어 적용되지 않고, 다음 시작이나 `begin`이 치운다.
            let _ = remove_dir_if_present(&self.dir);
        }
    }
}

/// 새 exe가 제자리에 있고 옛 exe는 `.old`로 남은 상태.
#[must_use = "새 exe를 띄운 결과에 따라 finish나 roll_back을 불러야 한다"]
#[derive(Debug)]
pub struct Swap {
    pub version: String,
    exe: PathBuf,
    previous: PathBuf,
    staged: PathBuf,
}

impl Swap {
    pub fn exe(&self) -> &Path {
        &self.exe
    }

    /// 고지 파일은 앱 실행에 필요 없으므로 옮기지 못해도 교체를 되돌리지 않는다.
    pub fn finish(self) -> io::Result<()> {
        let notices =
            NOTICES.map(|name| fs::rename(self.staged.join(name), self.exe.with_file_name(name)));
        remove_dir_if_present(&self.staged)?;
        notices.into_iter().collect()
    }

    /// 옛 exe를 되돌리지 못하면 새 exe를 받아 둔 폴더에 남긴다.
    pub fn roll_back(self) -> io::Result<()> {
        fs::rename(&self.exe, self.staged.join(EXE))?;
        restore_exe(&self.previous, &self.exe)?;
        remove_dir_if_present(&self.staged)
    }
}

/// 백신 검사 등이 `.old`를 열어 두면 이름은 못 바꿔도 읽을 수는 있어 복사한다.
fn restore_exe(previous: &Path, exe: &Path) -> io::Result<()> {
    if fs::rename(previous, exe).is_ok() {
        return Ok(());
    }
    // 다 쓴 파일만 `exe` 자리에 놓아, 그 자리에 파일이 있으면 온전한 앱이게 한다.
    let mut part = NamedTempFile::new_in(exe.parent().unwrap_or(Path::new(".")))?;
    io::copy(&mut File::open(previous)?, &mut part)?;
    part.persist(exe).map_err(|error| error.error)?;
    Ok(())
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    Ok(fs::metadata(a)?.len() == fs::metadata(b)?.len() && fs::read(a)? == fs::read(b)?)
}

fn remove_dir_if_present(path: &Path) -> io::Result<()> {
    ignore_missing(fs::remove_dir_all(path))
}

fn remove_file_if_present(path: &Path) -> io::Result<()> {
    ignore_missing(fs::remove_file(path))
}

fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn manifest(edit: impl FnOnce(&mut serde_json::Value)) -> Result<AppRelease, InvalidRelease> {
        let mut value = serde_json::json!({
            "manifest_version": 1,
            "version": "0.2.0",
            "file": "exile-gpui-0.2.0-windows-x64.zip",
            "size": 10,
            "sha256": "a".repeat(64),
        });
        edit(&mut value);
        AppRelease::parse(&serde_json::to_vec(&value).unwrap())
    }

    #[test]
    fn manifest_accepts_future_fields_and_rejects_values_the_app_cannot_trust() {
        assert!(manifest(|_| {}).is_ok());
        assert!(manifest(|m| m["notes"] = "새 필드".into()).is_ok());
        for (key, value) in [
            ("manifest_version", serde_json::json!(2)),
            ("version", "0.2.0-rc.1".into()),
            ("version", "../0.2".into()),
            ("file", "../evil.zip".into()),
            ("file", "a/b.zip".into()),
            ("size", 0.into()),
            ("size", (MAX_ZIP_BYTES + 1).into()),
            ("sha256", "abc".into()),
        ] {
            let result = manifest(|m| m[key] = value.clone());
            assert_eq!(result, Err(InvalidRelease), "{key}: {value}");
        }
    }

    #[test]
    fn only_a_higher_numeric_version_is_newer() {
        let release = manifest(|m| m["version"] = "0.10.0".into()).unwrap();
        for (current, newer) in [
            ("0.9.9", true),
            ("0.10.0", false),
            ("0.10.1", false),
            ("1.0.0", false),
            ("0.9.0-rc.1", false),
        ] {
            assert_eq!(release.is_newer_than(current), newer, "{current}");
        }
    }

    struct Install {
        dir: tempfile::TempDir,
        folder: AppFolder,
    }

    impl Install {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            // 사용자가 exe 이름을 바꿔 쓰는 경우.
            let exe = dir.path().join("내 앱.exe");
            fs::write(&exe, "old").unwrap();
            fs::write(dir.path().join("LICENSE-MIT"), "old notice").unwrap();
            fs::write(dir.path().join("mine.txt"), "mine").unwrap();
            Self {
                folder: AppFolder::new(exe),
                dir,
            }
        }

        fn stage(&self, version: &str) {
            let update = self.folder.begin().unwrap();
            write_zip(&update.zip(), &[EXE, NOTICES[0], NOTICES[1], NOTICES[2]]);
            update.unpack().unwrap();
            assert_eq!(fs::read(update.exe()).unwrap(), b"new exile-gpui.exe");
            update.finish(version).unwrap();
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.dir.path().join(name)).unwrap()
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(self.dir.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort_unstable();
            names
        }
    }

    fn write_zip(path: &Path, names: &[&str]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for name in names {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            write!(zip, "new {name}").unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn staged_update_replaces_the_exe_and_notices_then_leaves_no_trace() {
        let app = Install::new();
        app.stage("0.2.0");
        assert_eq!(app.read("내 앱.exe"), "old", "적용 전에는 그대로여야 한다");

        let swap = app.folder.apply_staged("0.1.0").unwrap().unwrap();
        assert_eq!(swap.version, "0.2.0");
        assert_eq!(app.read("내 앱.exe"), "new exile-gpui.exe");
        assert!(app.folder.was_updated());
        swap.finish().unwrap();
        assert_eq!(app.read("LICENSE-MIT"), "new LICENSE-MIT");

        assert!(app.folder.apply_staged("0.2.0").unwrap().is_none());
        app.folder.discard_previous().unwrap();
        assert!(!app.folder.was_updated());
        assert_eq!(
            app.names(),
            [
                "LICENSE-APACHE",
                "LICENSE-MIT",
                "THIRD_PARTY_NOTICES.md",
                "mine.txt",
                "내 앱.exe"
            ]
        );
    }

    #[test]
    fn roll_back_restores_the_old_exe_and_forgets_the_update() {
        let app = Install::new();
        app.stage("0.2.0");
        let swap = app.folder.apply_staged("0.1.0").unwrap().unwrap();
        swap.roll_back().unwrap();
        assert_eq!(app.names(), ["LICENSE-MIT", "mine.txt", "내 앱.exe"]);
        assert_eq!(app.read("내 앱.exe"), "old");
    }

    /// 백신 검사처럼 이름 바꾸기와 삭제를 막은 채 파일을 연다. 공유 값에 읽기(1)를 넣으면 복사는 된다.
    #[cfg(windows)]
    fn hold(path: PathBuf, share_mode: u32) -> File {
        use std::os::windows::fs::OpenOptionsExt as _;
        File::options()
            .read(true)
            .share_mode(share_mode)
            .open(path)
            .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn roll_back_copies_the_old_exe_when_it_cannot_be_renamed() {
        let app = Install::new();
        app.stage("0.2.0");
        let swap = app.folder.apply_staged("0.1.0").unwrap().unwrap();
        let mine = app.dir.path().join("내 앱.exe.part");
        fs::write(&mine, "mine").unwrap();
        let _scan = hold(app.folder.previous(), 1);
        swap.roll_back().unwrap();
        assert_eq!(fs::read_to_string(&mine).unwrap(), "mine");
        fs::remove_file(mine).unwrap();
        assert_eq!(app.read("내 앱.exe"), "old");
        assert!(
            !app.folder.was_updated(),
            "되돌린 앱을 업데이트한 앱으로 보지 않는다"
        );
        assert_eq!(
            app.names(),
            ["LICENSE-MIT", "mine.txt", "내 앱.exe", "내 앱.exe.old"]
        );
    }

    #[cfg(windows)]
    #[test]
    fn failed_roll_back_keeps_the_new_exe_too() {
        let app = Install::new();
        app.stage("0.2.0");
        let swap = app.folder.apply_staged("0.1.0").unwrap().unwrap();
        let scan = hold(app.folder.previous(), 0);
        assert!(swap.roll_back().is_err());
        drop(scan);
        assert_eq!(
            app.names(),
            ["LICENSE-MIT", STAGED_DIR, "mine.txt", "내 앱.exe.old"]
        );
        assert_eq!(app.read("내 앱.exe.old"), "old");
        let staged = app.dir.path().join(STAGED_DIR).join(EXE);
        assert_eq!(fs::read_to_string(staged).unwrap(), "new exile-gpui.exe");
    }

    #[test]
    fn a_folder_named_like_the_old_exe_is_not_an_update() {
        let app = Install::new();
        fs::create_dir(app.folder.previous()).unwrap();
        assert!(!app.folder.was_updated());
    }

    #[test]
    fn missing_new_exe_keeps_the_old_exe_in_place() {
        let app = Install::new();
        app.stage("0.2.0");
        fs::remove_file(app.dir.path().join(STAGED_DIR).join(EXE)).unwrap();
        assert!(app.folder.apply_staged("0.1.0").is_err());
        assert_eq!(app.read("내 앱.exe"), "old");
        assert!(!app.folder.was_updated());
    }

    #[test]
    fn staged_update_never_downgrades_a_manually_replaced_app() {
        let app = Install::new();
        app.stage("0.2.0");
        assert!(app.folder.apply_staged("0.3.0").unwrap().is_none());
        assert_eq!(app.names(), ["LICENSE-MIT", "mine.txt", "내 앱.exe"]);
        assert_eq!(app.read("내 앱.exe"), "old");
    }

    #[test]
    fn abandoned_download_is_removed_and_never_applied() {
        let app = Install::new();
        let update = app.folder.begin().unwrap();
        fs::write(update.zip(), "half").unwrap();
        assert_eq!(update.unpack(), Err(UnpackError::Archive));
        drop(update);
        assert!(app.folder.apply_staged("0.1.0").unwrap().is_none());
        assert_eq!(app.names(), ["LICENSE-MIT", "mine.txt", "내 앱.exe"]);

        // 전원이 끊기면 표시 없는 폴더가 남는다.
        let left = app.dir.path().join(STAGED_DIR);
        fs::create_dir(&left).unwrap();
        fs::write(left.join(EXE), "half").unwrap();
        assert!(app.folder.apply_staged("0.1.0").unwrap().is_none());
        assert!(!left.exists());
        assert_eq!(app.read("내 앱.exe"), "old");
    }

    #[test]
    fn package_without_every_file_is_rejected() {
        let app = Install::new();
        let update = app.folder.begin().unwrap();
        write_zip(&update.zip(), &[EXE]);
        assert_eq!(update.unpack(), Err(UnpackError::Archive));
    }
}
