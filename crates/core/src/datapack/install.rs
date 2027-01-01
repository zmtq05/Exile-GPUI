//! Validate in a private directory on the same volume before replacing the live pack.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU8, Ordering},
};

use sha2::{Digest, Sha256};
use zip::ZipArchive;

use super::{DataPack, LoadError, Meta, manifest::Pack};
use crate::{
    archive::{EntryError, copy_entry},
    game::Game,
    guide::{sources::file_hash, view::act_number},
    patch::PatchVersion,
    paths::{
        datapack_dir_name, is_link_or_reparse, previous_datapack_dir_name, staged_datapack_dir_name,
    },
};

const MAX_ENTRIES: usize = 20_000;
const MAX_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024;

const CANCELLABLE: u8 = 0;
const CANCELLED: u8 = 1;
const COMMITTING: u8 = 2;

/// Cancellation and the start of the disk swap compete for the same state transition.
#[derive(Default)]
pub struct InstallCancellation(AtomicU8);

impl InstallCancellation {
    pub fn request_cancel(&self) -> bool {
        self.transition_from_cancellable(CANCELLED)
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed) == CANCELLED
    }

    pub fn is_committing(&self) -> bool {
        self.0.load(Ordering::Relaxed) == COMMITTING
    }

    fn begin_or_resume_commit(&self) -> Result<(), InstallError> {
        if self.transition_from_cancellable(COMMITTING) || self.is_committing() {
            Ok(())
        } else {
            Err(InstallError::Cancelled)
        }
    }

    fn transition_from_cancellable(&self, next: u8) -> bool {
        self.0
            .compare_exchange(CANCELLABLE, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum InstallError {
    #[error("데이터 팩 ZIP을 풀 수 없습니다")]
    Archive,
    #[error("데이터 팩 ZIP에 허용되지 않는 항목이 있습니다")]
    Entry,
    #[error("데이터 팩 ZIP의 크기 또는 항목 수가 제한을 넘었습니다")]
    Limit,
    #[error("데이터 팩의 파일 목록이나 해시가 일치하지 않습니다")]
    Integrity,
    #[error("데이터 팩 내용을 읽을 수 없습니다")]
    InvalidPack,
    #[error("이 데이터 팩을 읽으려면 최신 앱이 필요합니다")]
    NewerFormat,
    #[error("데이터 팩 폴더를 교체하거나 복구하지 못했습니다")]
    Replace,
    #[error("데이터 팩 ZIP 파일을 열 수 없습니다")]
    Open,
    #[error("데이터 팩 파일을 디스크에 쓰지 못했습니다")]
    Write,
    #[error("데이터 팩 설치가 취소되었습니다")]
    Cancelled,
}

fn directory_exists(path: &Path) -> Result<bool, InstallError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !is_link_or_reparse(&meta) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err(InstallError::Replace),
    }
}

#[derive(PartialEq, Eq)]
enum PackDirectory {
    Missing,
    Empty,
    Damaged,
    Identified(PatchVersion),
}

fn inspect_pack(path: &Path, game: Game) -> Result<PackDirectory, InstallError> {
    inspect_directory(path, game, false)
}

fn inspect_directory(
    path: &Path,
    game: Game,
    allow_unreadable_meta: bool,
) -> Result<PackDirectory, InstallError> {
    if !directory_exists(path)? {
        return Ok(PackDirectory::Missing);
    }
    let file = path.join("meta.json");
    match fs::symlink_metadata(&file) {
        Ok(m) if m.is_file() && !is_link_or_reparse(&m) => match Meta::load(path, game) {
            Ok(meta) => {
                return Ok(PatchVersion::parse(&meta.patch)
                    .map(PackDirectory::Identified)
                    .unwrap_or(PackDirectory::Damaged));
            }
            Err(error) if error.is_damaged() || (allow_unreadable_meta && error.read_blocked()) => {
            }
            Err(error) => return Err(install_error(error)),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none()) {
                return Ok(PackDirectory::Empty);
            }
        }
        _ => return Err(InstallError::Replace),
    }

    // 메타데이터만으로 식별할 수 없는 기존 팩도 표가 남아 있으면 복구할 수 있다.
    let tables = path.join("game");
    let table = |name: &str| {
        fs::symlink_metadata(tables.join(name))
            .is_ok_and(|m| m.is_file() && !is_link_or_reparse(&m))
    };
    if directory_exists(&tables)?
        && table("gems.json")
        && (table("names.json") || table("quest_rewards.json") || table("items.json"))
    {
        return Ok(PackDirectory::Damaged);
    }
    Err(InstallError::Replace)
}

fn pack_directory_exists(path: &Path, game: Game) -> Result<bool, InstallError> {
    Ok(inspect_pack(path, game)? != PackDirectory::Missing)
}

fn pack_paths(home: &Path, game: Game) -> [PathBuf; 2] {
    [
        home.join(datapack_dir_name(game)),
        home.join(previous_datapack_dir_name(game)),
    ]
}

/// 새 팩을 확인한 뒤에만 호출한다. 백업 경로가 다른 용도로 쓰이면 보존한다.
pub fn discard_backup(home: &Path, game: Game) -> Result<(), InstallError> {
    let [live, previous] = pack_paths(home, game);
    if !pack_directory_exists(&previous, game)? {
        return Ok(());
    }
    if !matches!(inspect_pack(&live, game)?, PackDirectory::Identified(_)) {
        return Err(InstallError::Replace);
    }
    discard_pack(home, &previous).map_err(|_| InstallError::Replace)
}

// 삭제가 중단돼도 남은 파일이 다음 업데이트를 막지 않게 한다.
fn discard_pack(home: &Path, path: &Path) -> io::Result<()> {
    let scratch = update_workspace(home)?;
    fs::rename(path, scratch.path().join("backup"))?;
    scratch.close()
}

fn install_error(error: LoadError) -> InstallError {
    if error.is_damaged() {
        InstallError::InvalidPack
    } else if matches!(error, LoadError::NewerFormat { .. }) {
        InstallError::NewerFormat
    } else {
        InstallError::Replace
    }
}

fn load_for_install(dir: &Path, game: Game) -> Result<DataPack, InstallError> {
    DataPack::load(dir, game).map_err(install_error)
}

const UPDATE_TEMP_PREFIX: &str = ".exile-gpui-pack-";

/// 도중에 종료돼도 다른 프로그램의 임시 파일과 구분할 수 있는 다운로드·추출 폴더.
pub fn update_workspace(home: &Path) -> io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix(UPDATE_TEMP_PREFIX)
        .tempdir_in(home)
}

/// The caller has already verified the streamed ZIP size and hash and holds the startup lock.
pub fn extract_and_install(
    home: &Path,
    zip_path: &Path,
    pack: &Pack,
    cancel: &InstallCancellation,
) -> Result<(), InstallError> {
    let staging = update_workspace(home).map_err(|_| InstallError::Replace)?;
    let staged = staging.path().join(datapack_dir_name(pack.game));
    let meta = extract_verified(zip_path, &staged, pack.game, &pack.meta_sha256, cancel)?;
    if meta.format_version != pack.format_version || meta.patch != pack.patch {
        return Err(InstallError::Integrity);
    }
    replace_live(home, pack.game, &staged, cancel)?;
    let _ = discard_backup(home, pack.game);
    Ok(())
}

/// 배포 전 설치와 같은 검사를 거치되, 기존 팩이나 백업은 건드리지 않는다.
pub fn validate_archive(
    zip_path: &Path,
    meta: &Meta,
    meta_sha256: &str,
) -> Result<(), InstallError> {
    let staging = tempfile::tempdir().map_err(|_| InstallError::Write)?;
    let staged = staging.path().join(datapack_dir_name(meta.game));
    let loaded = extract_verified(
        zip_path,
        &staged,
        meta.game,
        meta_sha256,
        &InstallCancellation::default(),
    )?;
    if loaded != *meta {
        return Err(InstallError::Integrity);
    }
    Ok(())
}

fn extract_verified(
    zip_path: &Path,
    staged: &Path,
    game: Game,
    meta_sha256: &str,
    cancel: &InstallCancellation,
) -> Result<Meta, InstallError> {
    let files = extract(zip_path, staged, datapack_dir_name(game), cancel)?;
    if !files
        .get("meta.json")
        .is_some_and(|hash| hash.eq_ignore_ascii_case(meta_sha256))
    {
        return Err(InstallError::Integrity);
    }
    let loaded = load_for_install(staged, game)?;
    verify_files(&loaded.meta, &files, cancel)?;
    Ok(loaded.meta)
}

/// 같은 패치의 재배포는 허용하고, 더 오래된 예약 팩으로 되돌아가는 것만 막는다.
pub fn newer_pack_installed(
    home: &Path,
    game: Game,
    candidate: &str,
) -> Result<bool, InstallError> {
    let next = PatchVersion::parse(candidate).map_err(|_| InstallError::InvalidPack)?;
    let [live, backup] = pack_paths(home, game);
    if let PackDirectory::Identified(installed) = inspect_pack(&live, game)?
        && installed > next
    {
        return Ok(true);
    }
    // 더 새 백업이 있을 때만 실제 표까지 읽어 어느 팩으로 시작할지 판단한다.
    if let PackDirectory::Identified(previous) = inspect_directory(&backup, game, true)?
        && previous > next
        && !pack_is_loadable(&live, game)?
    {
        return pack_is_loadable(&backup, game);
    }
    Ok(false)
}

fn pack_is_loadable(path: &Path, game: Game) -> Result<bool, InstallError> {
    match load_for_install(path, game) {
        Ok(_) => Ok(true),
        Err(InstallError::InvalidPack) => Ok(false),
        Err(error) => Err(error),
    }
}

/// 예약 팩을 쓰고 확인하고 적용할 때 같은 관리 경로만 사용한다.
pub struct StagedPack<'a> {
    home: &'a Path,
    game: Game,
    root: PathBuf,
    handle: File,
}

impl<'a> StagedPack<'a> {
    fn path(home: &Path, game: Game) -> PathBuf {
        home.join(staged_datapack_dir_name(game))
    }

    pub fn prepare(home: &'a Path, game: Game) -> Result<Self, InstallError> {
        fs::create_dir_all(Self::path(home, game)).map_err(|_| InstallError::Replace)?;
        Self::open(home, game)?.ok_or(InstallError::Replace)
    }

    /// Windows에서 예약 작업 동안 폴더를 바꾸지 못하게 한다. 정션 자체를 열어 검사한다.
    pub fn open(home: &'a Path, game: Game) -> Result<Option<Self>, InstallError> {
        let root = Self::path(home, game);
        if !directory_exists(&root)? {
            return Ok(None);
        }
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            options
                .share_mode(3) // FILE_SHARE_READ | FILE_SHARE_WRITE
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let handle = options.open(&root).map_err(|_| InstallError::Replace)?;
        let metadata = handle.metadata().map_err(|_| InstallError::Replace)?;
        if !metadata.is_dir() || is_link_or_reparse(&metadata) {
            return Err(InstallError::Replace);
        }
        Ok(Some(Self {
            home,
            game,
            root,
            handle,
        }))
    }

    /// 예약 폴더를 연 뒤에도 하위 경로는 바뀔 수 있다.
    pub fn checked_root(&self) -> Result<&Path, InstallError> {
        for dir in pack_paths(&self.root, self.game) {
            inspect_pack(&dir, self.game)?;
        }
        Ok(&self.root)
    }

    pub fn load(&self) -> Result<Option<DataPack>, InstallError> {
        let dir = self.checked_root()?.join(datapack_dir_name(self.game));
        if !dir.join("meta.json").is_file() {
            return Ok(None);
        }
        let pack = load_for_install(&dir, self.game)?;
        if newer_pack_installed(self.home, self.game, &pack.meta.patch)? {
            return Ok(None);
        }
        // DataPack::load는 가이드 본문을 읽지 않는다. 설정 검사와 실제 교체가 같은 팩을 고르게 한다.
        let mut listed = HashSet::new();
        for (name, expected) in &pack.meta.files {
            let Some(file) = name.strip_prefix("guide/") else {
                continue;
            };
            let Some(act) = act_number(&file.to_ascii_lowercase()) else {
                continue;
            };
            let path = dir.join(name);
            let meta = fs::symlink_metadata(&path).map_err(guide_read_error)?;
            if !meta.is_file() || is_link_or_reparse(&meta) {
                return Err(InstallError::Integrity);
            }
            let actual = file_hash(&path).map_err(guide_read_error)?;
            verify_hash(expected, &actual)?;
            if !listed.insert(act) {
                return Err(InstallError::Integrity);
            }
        }
        // 옛 팩에는 막 파일 목록이 없을 수 있다. PoE2는 가이드 폴더 자체가 선택이다.
        let guide = dir.join("guide");
        if !listed.is_empty()
            || (pack.meta.format_version >= 3 && guide.try_exists().map_err(guide_read_error)?)
        {
            for act in crate::guide::view::try_guide_acts_in(&guide).map_err(guide_read_error)? {
                if !listed.remove(&act) {
                    return Err(InstallError::Integrity);
                }
            }
            if !listed.is_empty() {
                return Err(InstallError::Integrity);
            }
        }
        Ok(Some(pack))
    }

    /// 시작 단계에서 다시 읽을 때까지 백업을 남긴다.
    pub fn activate(&self, cancel: &InstallCancellation) -> Result<bool, InstallError> {
        check_cancel(cancel)?;
        let Some(pack) = self.load()? else {
            return Ok(false);
        };
        replace_live(self.home, self.game, &pack.dir, cancel)?;
        Ok(true)
    }

    /// 예약 폴더에 섞인 다른 파일이나 원복에 실패해 남긴 사본은 보존한다.
    pub fn cleanup(self) -> io::Result<()> {
        let [pack, backup] = pack_paths(&self.root, self.game);
        for entry in fs::read_dir(self.checked_root().map_err(io::Error::other)?)? {
            let entry = entry?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            if !metadata.is_dir() || is_link_or_reparse(&metadata) {
                continue;
            }
            let interrupted = entry
                .file_name()
                .as_encoded_bytes()
                .starts_with(UPDATE_TEMP_PREFIX.as_bytes())
                && interrupted_staging(&path, self.game)?;
            if path == pack || path == backup {
                discard_pack(self.home, &path)?;
            } else if interrupted {
                fs::remove_dir_all(path)?;
            }
        }
        drop(self.handle);
        match fs::remove_dir(&self.root) {
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
            result => result,
        }
    }
}

fn guide_read_error(error: io::Error) -> InstallError {
    if error.kind() == io::ErrorKind::NotFound {
        InstallError::Integrity
    } else {
        InstallError::Replace
    }
}

fn interrupted_staging(path: &Path, game: Game) -> io::Result<bool> {
    let mut entries = fs::read_dir(path)?;
    let Some(only) = entries.next().transpose()? else {
        return Ok(false);
    };
    if entries.next().is_some() {
        return Ok(false);
    }
    let name = only.file_name();
    if name == "pack.zip" {
        let meta = only.metadata()?;
        return Ok(meta.is_file() && !is_link_or_reparse(&meta));
    }
    Ok(name == datapack_dir_name(game)
        && matches!(
            inspect_pack(&only.path(), game),
            Ok(PackDirectory::Empty | PackDirectory::Identified(_))
        ))
}

/// 백업이 없거나 손상됐을 때만 새 팩을 받는다. 경로 충돌과 읽기 오류는 먼저 해결해야 한다.
pub fn restore_loadable_backup(
    home: &Path,
    game: Game,
    cancel: &InstallCancellation,
) -> Result<bool, InstallError> {
    check_cancel(cancel)?;
    let [live, previous] = pack_paths(home, game);
    pack_directory_exists(&live, game)?;
    if !pack_directory_exists(&previous, game)? || !pack_is_loadable(&previous, game)? {
        return Ok(false);
    }
    replace_live(home, game, &previous, cancel)?;
    Ok(true)
}

fn should_promote_live_to_previous(
    live: &Path,
    previous: &Path,
    staged: &Path,
    game: Game,
) -> Result<bool, InstallError> {
    Ok(staged != previous
        && load_for_install(previous, game).is_err()
        && pack_is_loadable(live, game)?)
}

fn replace_live(
    home: &Path,
    game: Game,
    staged: &Path,
    cancel: &InstallCancellation,
) -> Result<(), InstallError> {
    let [live, previous] = pack_paths(home, game);
    check_cancel(cancel)?;
    let had_live = pack_directory_exists(&live, game)?;
    let had_previous = inspect_directory(&previous, game, true)? != PackDirectory::Missing;
    let both_exist = had_live && had_previous;
    let promote = both_exist && should_promote_live_to_previous(&live, &previous, staged, game)?;
    let scratch = both_exist
        .then(|| tempfile::tempdir_in(home))
        .transpose()
        .map_err(|_| InstallError::Replace)?;
    let temporary = scratch.as_ref().map(|dir| dir.path().join("replaced"));
    let displaced = temporary.as_ref().filter(|_| !promote).unwrap_or(&previous);
    cancel.begin_or_resume_commit()?;
    if promote && let Some(path) = &temporary {
        fs::rename(&previous, path).map_err(|_| InstallError::Replace)?;
    }
    let moved_live = had_live && fs::rename(&live, displaced).is_ok();
    if (had_live && !moved_live) || fs::rename(staged, &live).is_err() {
        let live_restored = !moved_live || fs::rename(displaced, live).is_ok();
        if let Some(scratch) = scratch
            && (!live_restored
                || (promote && fs::rename(scratch.path().join("replaced"), &previous).is_err()))
        {
            let _ = scratch.keep();
        }
        return Err(InstallError::Replace);
    }
    Ok(())
}

fn check_cancel(cancel: &InstallCancellation) -> Result<(), InstallError> {
    if cancel.is_cancelled() {
        return Err(InstallError::Cancelled);
    }
    Ok(())
}

fn extract(
    zip_path: &Path,
    staged: &Path,
    root: &str,
    cancel: &InstallCancellation,
) -> Result<HashMap<String, String>, InstallError> {
    let zip = File::open(zip_path).map_err(|_| InstallError::Open)?;
    if zip.metadata().map_err(|_| InstallError::Open)?.len() > MAX_EXTRACTED_BYTES {
        return Err(InstallError::Limit);
    }
    let mut archive = ZipArchive::new(zip).map_err(|_| InstallError::Archive)?;
    if archive.has_duplicate_names() {
        return Err(InstallError::Entry);
    }
    if archive.len() > MAX_ENTRIES {
        return Err(InstallError::Limit);
    }
    let mut seen = HashSet::new();
    let mut files = HashMap::new();
    let mut remaining = MAX_EXTRACTED_BYTES;
    for index in 0..archive.len() {
        check_cancel(cancel)?;
        let mut entry = archive.by_index(index).map_err(|_| InstallError::Archive)?;
        let enclosed = entry.enclosed_name().ok_or(InstallError::Entry)?;
        let relative = enclosed
            .strip_prefix(root)
            .map_err(|_| InstallError::Entry)?;
        let name = entry.name().map_err(|_| InstallError::Entry)?;
        let name = name.strip_suffix('/').unwrap_or(&name);
        if entry.is_symlink()
            || !name.split('/').all(safe_component)
            || !seen.insert(name.to_lowercase())
        {
            return Err(InstallError::Entry);
        }
        let path = staged.join(relative);
        let size = entry.size();
        remaining = remaining.checked_sub(size).ok_or(InstallError::Limit)?;
        if entry.is_dir() {
            if size != 0 {
                return Err(InstallError::Entry);
            }
            fs::create_dir_all(path).map_err(|_| InstallError::Write)?;
            continue;
        }
        let member = name
            .strip_prefix(root)
            .and_then(|name| name.strip_prefix('/'))
            .ok_or(InstallError::Entry)?
            .to_owned();
        fs::create_dir_all(path.parent().ok_or(InstallError::Entry)?)
            .map_err(|_| InstallError::Write)?;
        let mut output = BufWriter::new(File::create_new(path).map_err(|_| InstallError::Write)?);
        let mut hash = Sha256::new();
        copy_entry(&mut entry, size, |bytes| {
            output.write_all(bytes)?;
            hash.update(bytes);
            Ok(())
        })
        .map_err(|error| match error {
            EntryError::Read => InstallError::Archive,
            EntryError::Size => InstallError::Limit,
            EntryError::Write => InstallError::Write,
        })?;
        output.flush().map_err(|_| InstallError::Write)?;
        files.insert(member, crate::sha256_hex(hash.finalize()));
    }
    Ok(files)
}

/// Win32 also resolves devices and alternate streams inside otherwise enclosed paths.
fn safe_component(part: &str) -> bool {
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || part.chars().any(|ch| {
            ch.is_control() || matches!(ch, '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
    {
        return false;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn verify_files(
    meta: &Meta,
    files: &HashMap<String, String>,
    cancel: &InstallCancellation,
) -> Result<(), InstallError> {
    if files.len() != meta.files.len() + 1 {
        return Err(InstallError::Integrity);
    }
    for (name, actual) in files {
        if name == "meta.json" {
            continue;
        }
        check_cancel(cancel)?;
        let expected = meta.files.get(name).ok_or(InstallError::Integrity)?;
        verify_hash(expected, actual)?;
    }
    Ok(())
}

fn verify_hash(expected: &str, actual: &str) -> Result<(), InstallError> {
    super::meta::hash_matches(expected, actual)
        .then_some(())
        .ok_or(InstallError::Integrity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Cursor, Read as _},
        path::PathBuf,
    };
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    const GAME: Game = Game::Poe1;
    const ROOT: &str = "datapack";
    const FIXTURE_FILES: &[&str] = &[
        "game/gems.json",
        "game/names.json",
        "game/quest_rewards.json",
        "game/regex_ko.json",
        "guide/.gitkeep",
        "vendor/LICENSE-vendor-data",
        "vendor/vendor_rewards.ko.json",
    ];

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/datapack-mini")
            .join(name)
    }

    fn fixture_zip(home: &Path, extra: Option<&str>, change_vendor_file: bool) -> (PathBuf, Pack) {
        let mut meta: Meta =
            serde_json::from_slice(&fs::read(fixture("meta.json")).unwrap()).unwrap();
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for name in FIXTURE_FILES {
            let source = fixture(name);
            meta.files.insert(
                (*name).into(),
                format!("sha256:{}", file_hash(&source).unwrap()),
            );
            zip.start_file(format!("{ROOT}/{name}"), options).unwrap();
            let bytes = if change_vendor_file && *name == "vendor/LICENSE-vendor-data" {
                b"modified license".to_vec()
            } else {
                fs::read(source).unwrap()
            };
            zip.write_all(&bytes).unwrap();
        }
        zip.start_file(format!("{ROOT}/meta.json"), options)
            .unwrap();
        zip.write_all(&serde_json::to_vec(&meta).unwrap()).unwrap();
        if let Some(name) = extra {
            zip.start_file(name, options).unwrap();
            zip.write_all(b"extra").unwrap();
        }
        let path = home.join("fixture.zip");
        fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
        let mut archive = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut meta_bytes = Vec::new();
        archive
            .by_name("datapack/meta.json")
            .unwrap()
            .read_to_end(&mut meta_bytes)
            .unwrap();
        let meta_path = home.join("expected-meta.json");
        fs::write(&meta_path, meta_bytes).unwrap();
        let pack = Pack {
            game: GAME,
            format_version: meta.format_version,
            patch: meta.patch,
            file: "fixture.zip".into(),
            size: fs::metadata(&path).unwrap().len(),
            sha256: file_hash(&path).unwrap(),
            meta_sha256: file_hash(&meta_path).unwrap(),
        };
        (path, pack)
    }

    #[test]
    fn cancellation_and_commit_are_mutually_exclusive() {
        let cancelled = InstallCancellation::default();
        assert!(cancelled.request_cancel());
        assert_eq!(
            cancelled.begin_or_resume_commit(),
            Err(InstallError::Cancelled)
        );
        assert!(cancelled.is_cancelled());
        assert!(!cancelled.is_committing());

        let committing = InstallCancellation::default();
        committing.begin_or_resume_commit().unwrap();
        assert!(!committing.request_cancel());
        assert!(!committing.is_cancelled());
        assert!(committing.is_committing());
    }

    #[test]
    fn accepted_cancel_takes_priority_over_an_invalid_backup_path() {
        let home = tempfile::tempdir().unwrap();
        let live = home.path().join(ROOT);
        let previous = live.with_extension("prev");
        fs::create_dir(&live).unwrap();
        fs::write(live.join("old-file"), b"live pack").unwrap();
        fs::copy(fixture("meta.json"), live.join("meta.json")).unwrap();
        fs::write(&previous, b"invalid backup").unwrap();

        let cancelled = InstallCancellation::default();
        assert!(cancelled.request_cancel());
        for (cancel, expected) in [
            (InstallCancellation::default(), InstallError::Replace),
            (cancelled, InstallError::Cancelled),
        ] {
            let staging = tempfile::tempdir_in(home.path()).unwrap();
            let staged = staging.path().join(ROOT);
            fs::create_dir(&staged).unwrap();

            assert_eq!(
                replace_live(home.path(), GAME, &staged, &cancel),
                Err(expected)
            );
            assert!(!cancel.is_committing());
            assert_eq!(fs::read(live.join("old-file")).unwrap(), b"live pack");
            assert_eq!(fs::read(&previous).unwrap(), b"invalid backup");
        }
    }

    #[test]
    fn staged_swap_keeps_healthy_live_when_backup_cannot_load() {
        for damage in ["missing", "empty", "metadata", "table", "healthy"] {
            let home = tempfile::tempdir().unwrap();
            let home = home.path();
            let (zip, pack) = fixture_zip(home, None, false);
            let install = |dir| {
                extract_and_install(dir, &zip, &pack, &InstallCancellation::default()).unwrap()
            };
            install(home);
            let live = home.join(ROOT);
            let previous = live.with_extension("prev");
            if damage != "missing" {
                if damage != "empty" {
                    extract(&zip, &previous, ROOT, &InstallCancellation::default()).unwrap();
                }
                match damage {
                    "empty" => fs::create_dir(&previous).unwrap(),
                    "metadata" => fs::write(previous.join("meta.json"), [0xff]).unwrap(),
                    "table" => fs::write(previous.join("game/names.json"), b"{").unwrap(),
                    _ => fs::write(previous.join("marker"), b"backup").unwrap(),
                }
            }
            fs::write(live.join("marker"), b"live").unwrap();
            let staged = StagedPack::prepare(home, GAME).unwrap();
            install(staged.checked_root().unwrap());
            assert!(staged.activate(&InstallCancellation::default()).unwrap());
            assert!(DataPack::load(&previous, GAME).is_ok(), "{damage}");
            assert_eq!(
                fs::read(previous.join("marker")).unwrap(),
                if damage == "healthy" {
                    &b"backup"[..]
                } else {
                    b"live"
                },
                "{damage}"
            );
        }
    }

    #[test]
    fn installs_and_replaces_a_pack() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let (zip, pack) = fixture_zip(home, None, false);
        let live = home.join(ROOT);
        extract_and_install(home, &zip, &pack, &InstallCancellation::default()).unwrap();
        assert_eq!(DataPack::load(&live, GAME).unwrap().meta.patch, pack.patch);
        fs::write(live.join("old-file"), b"old pack").unwrap();
        extract_and_install(home, &zip, &pack, &InstallCancellation::default()).unwrap();
        assert!(!live.join("old-file").exists());
        assert!(!live.with_extension("prev").exists());
    }

    #[test]
    fn install_never_replaces_unrelated_live_or_previous_folders() {
        for backup in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let (zip, pack) = fixture_zip(home.path(), None, false);
            let live = home.path().join(ROOT);
            let previous = live.with_extension("prev");
            let other = if backup { &previous } else { &live };
            fs::create_dir(other).unwrap();
            fs::write(other.join("keep.txt"), b"keep").unwrap();
            let cancel = InstallCancellation::default();
            let result = extract_and_install(home.path(), &zip, &pack, &cancel);
            assert_eq!(fs::read(other.join("keep.txt")).unwrap(), b"keep");
            assert_eq!(result, Err(InstallError::Replace));
            assert!(!cancel.is_committing());
            assert_eq!(live.exists(), !backup);
        }
    }

    #[test]
    fn recovery_does_not_adopt_or_delete_an_unrelated_previous_folder() {
        let home = tempfile::tempdir().unwrap();
        let live = home.path().join(ROOT);
        let previous = live.with_extension("prev");
        fs::create_dir(&previous).unwrap();
        fs::write(previous.join("keep.txt"), b"keep").unwrap();
        assert_eq!(
            restore_loadable_backup(home.path(), GAME, &InstallCancellation::default()),
            Err(InstallError::Replace)
        );
        assert!(!live.exists());
        fs::create_dir(&live).unwrap();
        fs::copy(fixture("meta.json"), live.join("meta.json")).unwrap();
        assert_eq!(
            discard_backup(home.path(), GAME),
            Err(InstallError::Replace)
        );
        assert_eq!(fs::read(previous.join("keep.txt")).unwrap(), b"keep");
    }

    #[test]
    fn keeps_a_backup_until_the_replacement_is_verified() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let live = home.join(ROOT);
        let previous = live.with_extension("prev");
        for dir in [&live, &previous] {
            fs::create_dir(dir).unwrap();
            fs::copy(fixture("meta.json"), dir.join("meta.json")).unwrap();
        }
        let (zip, mut pack) = fixture_zip(home, None, false);
        let good_hash = std::mem::replace(&mut pack.meta_sha256, "0".repeat(64));
        assert_eq!(
            extract_and_install(home, &zip, &pack, &InstallCancellation::default()),
            Err(InstallError::Integrity),
        );
        assert_eq!(
            fs::read(previous.join("meta.json")).unwrap(),
            fs::read(fixture("meta.json")).unwrap()
        );

        pack.meta_sha256 = good_hash;
        extract_and_install(home, &zip, &pack, &InstallCancellation::default()).unwrap();
        assert_eq!(DataPack::load(&live, GAME).unwrap().meta.patch, pack.patch);
        assert!(!previous.exists());
    }

    #[test]
    fn rejects_zip_slip_and_windows_aliases() {
        let home = tempfile::tempdir().unwrap();
        for name in [
            "../escape",
            "/absolute",
            "C:/absolute",
            "other/file",
            "datapack/guide/../escape",
            "datapack/guide/NUL.txt",
            "datapack/guide/extra:stream",
            "datapack/GAME/names.json",
        ] {
            let (zip, pack) = fixture_zip(home.path(), Some(name), false);
            assert_eq!(
                extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
                Err(InstallError::Entry),
                "{name}",
            );
            assert!(!home.path().join(ROOT).exists());
        }
    }

    #[test]
    fn rejects_extra_files_and_hash_mismatches_before_replacing() {
        let home = tempfile::tempdir().unwrap();
        let live = home.path().join(ROOT);
        fs::create_dir(&live).unwrap();
        fs::write(live.join("meta.json"), b"old pack").unwrap();
        for (extra, changed, wrong_meta_hash) in [
            (Some("datapack/extra"), false, false),
            (None, true, false),
            (None, false, true),
        ] {
            let (zip, mut pack) = fixture_zip(home.path(), extra, changed);
            if wrong_meta_hash {
                pack.meta_sha256 = "0".repeat(64);
            }
            assert_eq!(
                extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
                Err(InstallError::Integrity),
            );
            assert_eq!(fs::read(live.join("meta.json")).unwrap(), b"old pack");
            assert!(!live.with_extension("prev").exists());
        }
    }

    #[test]
    fn extraction_distinguishes_short_entries_from_zip_read_errors() {
        for (offset, change, expected) in [
            (24, -1, InstallError::Archive),
            (24, 1, InstallError::Limit),
            (16, 1, InstallError::Archive),
        ] {
            let home = tempfile::tempdir().unwrap();
            let (zip, pack) = fixture_zip(home.path(), None, false);
            let mut bytes = fs::read(&zip).unwrap();
            let directory = bytes.windows(4).position(|s| s == b"PK\x01\x02").unwrap();
            bytes[directory + offset] = bytes[directory + offset].wrapping_add_signed(change);
            fs::write(&zip, bytes).unwrap();
            assert_eq!(
                extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
                Err(expected),
            );
            assert!(!home.path().join(ROOT).exists());
        }
    }

    #[test]
    fn rejects_excessive_uncompressed_size() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        let mut bytes = fs::read(&zip).unwrap();
        let directory = bytes
            .windows(4)
            .position(|signature| signature == b"PK\x01\x02")
            .unwrap();
        // The first central-directory record declares an uncompressed size above the total limit.
        bytes[directory + 24..directory + 28]
            .copy_from_slice(&((MAX_EXTRACTED_BYTES + 1) as u32).to_le_bytes());
        fs::write(&zip, bytes).unwrap();
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
            Err(InstallError::Limit),
        );
    }

    #[test]
    fn extraction_write_failures_are_local_errors() {
        let home = tempfile::tempdir().unwrap();
        let (zip, _) = fixture_zip(home.path(), None, false);
        let blocker = home.path().join("blocker");
        fs::write(&blocker, b"").unwrap();
        assert_eq!(
            extract(
                &zip,
                &blocker.join(ROOT),
                ROOT,
                &InstallCancellation::default()
            ),
            Err(InstallError::Write),
        );
    }

    #[test]
    fn recovery_restores_a_readable_backup_over_damaged_metadata() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()).unwrap();
        let live = home.path().join(ROOT);
        let previous = live.with_extension("prev");
        fs::rename(&live, &previous).unwrap();
        fs::create_dir_all(live.join("game")).unwrap();
        for table in ["game/gems.json", "game/names.json"] {
            fs::copy(fixture(table), live.join(table)).unwrap();
        }
        fs::write(live.join("meta.json"), b"damaged").unwrap();

        assert!(
            restore_loadable_backup(home.path(), GAME, &InstallCancellation::default()).unwrap()
        );
        assert_eq!(DataPack::load(&live, GAME).unwrap().meta.patch, pack.patch);
    }

    #[test]
    fn recovery_verifies_the_only_remaining_copy_before_moving_it() {
        let home = tempfile::tempdir().unwrap();
        let live = home.path().join(ROOT);
        let previous = live.with_extension("prev");
        fs::create_dir(&previous).unwrap();
        fs::copy(fixture("meta.json"), previous.join("meta.json")).unwrap();
        assert!(
            !restore_loadable_backup(home.path(), GAME, &InstallCancellation::default()).unwrap()
        );
        assert!(previous.join("meta.json").is_file());
        assert!(!live.exists());
    }

    #[test]
    fn recovers_the_backup_then_cleans_it_up_if_the_live_pack_loads() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()).unwrap();
        let live = home.path().join(ROOT);
        let previous = live.with_extension("prev");
        fs::rename(&live, &previous).unwrap();
        assert!(
            restore_loadable_backup(home.path(), GAME, &InstallCancellation::default()).unwrap()
        );
        assert_eq!(DataPack::load(&live, GAME).unwrap().meta.patch, pack.patch);
        assert!(!previous.exists());

        fs::create_dir(&previous).unwrap();
        discard_backup(home.path(), GAME).unwrap();
        assert_eq!(DataPack::load(&live, GAME).unwrap().meta.patch, pack.patch);
        assert!(!previous.exists());
    }

    #[cfg(windows)]
    #[test]
    fn keeps_the_backup_if_moving_a_locked_live_pack_fails() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        let live = home.path().join(ROOT);
        let previous = live.with_extension("prev");
        use std::os::windows::fs::OpenOptionsExt as _;

        for path in [&live, &previous] {
            fs::create_dir(path).unwrap();
            fs::copy(fixture("meta.json"), path.join("meta.json")).unwrap();
        }
        fs::write(previous.join("marker"), b"backup").unwrap();
        fs::write(live.join("marker"), b"live").unwrap();

        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ
            .open(live.join("marker"))
            .unwrap();
        let cancel = InstallCancellation::default();
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &cancel),
            Err(InstallError::Replace),
        );
        assert!(cancel.is_committing());
        assert_eq!(fs::read(previous.join("marker")).unwrap(), b"backup");
        assert_eq!(fs::read(live.join("marker")).unwrap(), b"live");
    }

    fn append(zip: &Path, add: impl FnOnce(&mut ZipWriter<File>)) {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(zip)
            .unwrap();
        let mut writer = ZipWriter::new_append(file).unwrap();
        add(&mut writer);
        writer.finish().unwrap();
    }

    #[test]
    fn failed_second_rename_restores_the_displaced_pack() {
        for has_backup in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let live = with_live_pack(home.path());
            fs::copy(fixture("meta.json"), live.join("meta.json")).unwrap();
            let previous = live.with_extension("prev");
            if has_backup {
                fs::create_dir(&previous).unwrap();
                fs::copy(fixture("meta.json"), previous.join("meta.json")).unwrap();
                fs::write(previous.join("old-file"), b"backup").unwrap();
            }
            let missing = home.path().join("missing");
            let cancel = InstallCancellation::default();
            assert_eq!(
                replace_live(home.path(), GAME, &missing, &cancel),
                Err(InstallError::Replace)
            );
            assert!(cancel.is_committing());
            assert_eq!(fs::read(live.join("old-file")).unwrap(), b"live pack");
            if has_backup {
                assert_eq!(fs::read(previous.join("old-file")).unwrap(), b"backup");
            } else {
                assert!(!previous.exists());
            }
        }
    }

    fn with_live_pack(home: &Path) -> PathBuf {
        let live = home.join(ROOT);
        fs::create_dir(&live).unwrap();
        fs::write(live.join("old-file"), b"live pack").unwrap();
        live
    }

    fn assert_live_pack_untouched(live: &Path) {
        assert_eq!(fs::read(live.join("old-file")).unwrap(), b"live pack");
        assert!(!live.with_extension("prev").exists());
    }

    #[test]
    fn missing_or_corrupt_archives_leave_the_live_pack() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        let live = with_live_pack(home.path());
        let cancel = InstallCancellation::default();

        let missing = home.path().join("missing.zip");
        assert_eq!(
            extract_and_install(home.path(), &missing, &pack, &cancel),
            Err(InstallError::Open)
        );
        fs::write(&zip, b"not a zip archive").unwrap();
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &cancel),
            Err(InstallError::Archive)
        );
        assert_live_pack_untouched(&live);
    }

    #[test]
    fn rejects_a_pack_whose_meta_disagrees_with_the_manifest() {
        let home = tempfile::tempdir().unwrap();
        let (zip, mut pack) = fixture_zip(home.path(), None, false);
        let live = with_live_pack(home.path());
        let check = |pack: &Pack| {
            assert_eq!(
                extract_and_install(home.path(), &zip, pack, &InstallCancellation::default()),
                Err(InstallError::Integrity)
            );
            assert_live_pack_untouched(&live);
        };
        let patch = std::mem::replace(&mut pack.patch, "0.0.0.0".into());
        check(&pack);
        pack.patch = patch;
        pack.format_version += 1;
        check(&pack);
    }

    #[test]
    fn cancelled_install_stops_before_touching_the_live_pack() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        let live = with_live_pack(home.path());
        let cancel = InstallCancellation::default();
        assert!(cancel.request_cancel());
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &cancel),
            Err(InstallError::Cancelled)
        );
        assert_live_pack_untouched(&live);
    }

    #[test]
    fn rejects_symlink_entries() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        append(&zip, |writer| {
            writer
                .add_symlink(
                    format!("{ROOT}/guide/link"),
                    "../../outside",
                    SimpleFileOptions::default(),
                )
                .unwrap();
        });
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
            Err(InstallError::Entry)
        );
        assert!(!home.path().join(ROOT).exists());
    }

    #[test]
    fn explicit_directory_entries_are_allowed_but_must_be_empty() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        append(&zip, |writer| {
            writer
                .add_directory(format!("{ROOT}/guide/empty/"), SimpleFileOptions::default())
                .unwrap();
        });
        extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()).unwrap();
        assert!(home.path().join(ROOT).join("guide/empty").is_dir());
    }
}
