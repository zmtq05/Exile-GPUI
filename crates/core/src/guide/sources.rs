//! 설정 폴더가 없으면 막마다 사용자 사본을 먼저 찾고 데이터 팩으로 대체한다.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

use sha2::{Digest, Sha256};

use super::view::{act_file_entries, act_files_in, act_number, read_guide_file};
use super::{Guide, check};
use crate::datapack::DataPack;
use crate::game::Game;
use crate::state::{
    guide_copies::{GuideCopies, GuideCopy},
    store::{stage_bytes_in, update_atomic, utc_civil},
};
use crate::{Diagnostic, DiagnosticKind, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    GuideDir,
    UserCopy,
    Pack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedFile {
    pub name: String,
    pub path: PathBuf,
    pub origin: Origin,
}

pub struct SourceDirs<'a> {
    pub guide_dir: Option<&'a Path>,
    pub user_dir: &'a Path,
    pub pack_dir: &'a Path,
}

#[derive(Debug, thiserror::Error)]
#[error("가이드 폴더를 읽을 수 없습니다. {source}")]
pub struct ResolveError {
    pub dir: PathBuf,
    #[source]
    pub source: io::Error,
}

/// 설정 폴더 또는 팩과 사용자 사본의 막 파일을 번호 순으로 찾는다. 없는 폴더와 탐색 중 사라진 파일은 건너뛴다.
pub fn resolve_all(dirs: &SourceDirs<'_>) -> Result<Vec<ResolvedFile>, ResolveError> {
    let mut files = BTreeMap::new();
    let mut scan = |dir: &Path, origin| {
        let blocked = |source| ResolveError {
            dir: dir.to_owned(),
            source,
        };
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(blocked(error)),
        };
        collect_act_files(&mut files, origin, act_file_entries(entries)).map_err(blocked)
    };
    if let Some(dir) = dirs.guide_dir {
        scan(dir, Origin::GuideDir)?;
    } else {
        scan(dirs.user_dir, Origin::UserCopy)?;
        scan(&dirs.pack_dir.join("guide"), Origin::Pack)?;
    }
    Ok(files.into_values().collect())
}

fn collect_act_files(
    files: &mut BTreeMap<u8, ResolvedFile>,
    origin: Origin,
    entries: impl IntoIterator<Item = io::Result<(u8, PathBuf)>>,
) -> io::Result<()> {
    for entry in entries {
        let (act, path) = match entry {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let name = format!("act-{act}.toml");
        files
            .entry(act)
            .or_insert(ResolvedFile { name, path, origin });
    }
    Ok(())
}

/// 파일이 있는 막의 번호를 오름차순으로 찾는다.
pub fn guide_acts_in(dir: &Path) -> impl Iterator<Item = u8> {
    act_files_in(dir).into_iter().map(|(act, _)| act)
}

/// 아직 없는 폴더도 감시 대상에 포함한다.
pub fn watch_dirs(dirs: &SourceDirs<'_>) -> Vec<PathBuf> {
    match dirs.guide_dir {
        Some(dir) => vec![dir.to_path_buf()],
        None => vec![dirs.user_dir.to_path_buf(), dirs.pack_dir.join("guide")],
    }
}

/// 읽을 수 있는 파일은 모두 검사한다. 오류가 하나라도 있으면 전체 진단을 반환한다.
pub fn load_guide(
    dirs: &SourceDirs<'_>,
    pack: &DataPack,
) -> Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>> {
    load_guide_impl(dirs, pack, |_, _| {})
}

fn load_guide_impl(
    dirs: &SourceDirs<'_>,
    pack: &DataPack,
    mut on_read: impl FnMut(&ResolvedFile, &[u8]),
) -> Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>> {
    let files = resolve_all(dirs).map_err(|error| {
        vec![Diagnostic {
            message: error.to_string(),
            file: error.dir,
            line: 1,
            column: 1,
            severity: Severity::Error,
            kind: DiagnosticKind::ReadBlocked,
            suggestions: Vec::new(),
        }]
    })?;
    if files.is_empty() && pack.meta.game == Game::Poe1 {
        return Err(vec![Diagnostic {
            file: PathBuf::new(),
            line: 1,
            column: 1,
            severity: Severity::Error,
            kind: DiagnosticKind::Parse,
            message: "가이드 파일이 없습니다".to_owned(),
            suggestions: Vec::new(),
        }]);
    }
    let mut parsed = Vec::new();
    let mut diagnostics = Vec::new();
    for file in &files {
        match read_guide_file(&file.path, |bytes| on_read(file, bytes)) {
            Ok(file) => parsed.push(file),
            Err(errors) => diagnostics.extend(errors),
        }
    }
    let guide = Guide::new(parsed);
    let user_dir = dirs.guide_dir.is_none().then_some(dirs.user_dir);
    diagnostics.extend(check::check_impl(&guide, pack, None, user_dir));
    if diagnostics.iter().any(|d| d.severity == Severity::Error) {
        Err(diagnostics)
    } else {
        Ok((guide, diagnostics))
    }
}

pub fn broken_copy_acts(diagnostics: &[Diagnostic], user_dir: &Path) -> BTreeSet<u8> {
    if diagnostics
        .iter()
        .any(|d| d.kind == DiagnosticKind::ConflictingCopies)
    {
        return BTreeSet::new();
    }
    diagnostics
        .iter()
        .filter(|d| {
            d.severity == Severity::Error
                && d.kind != DiagnosticKind::ReadBlocked
                && d.file.starts_with(user_dir)
        })
        .filter_map(|d| act_number(&d.file.file_name()?.to_str()?.to_ascii_lowercase()))
        .collect()
}

pub struct BrokenGuide {
    pub diagnostics: Vec<Diagnostic>,
    pub copies: BTreeMap<u8, [u8; 32]>,
}

pub fn review_broken_guide(dirs: &SourceDirs<'_>, pack: &DataPack) -> Option<BrokenGuide> {
    let mut copies = BTreeMap::new();
    let diagnostics = load_guide_impl(dirs, pack, |file, bytes| {
        if file.origin == Origin::UserCopy
            && let Some(act) = act_number(&file.name)
        {
            copies.insert(act, Sha256::digest(bytes).into());
        }
    })
    .err()?;
    let broken = broken_copy_acts(&diagnostics, dirs.user_dir);
    copies.retain(|act, _| broken.contains(act));
    Some(BrokenGuide {
        diagnostics,
        copies,
    })
}

/// 파일 바이트의 SHA-256 전체를 소문자 16진수로 반환한다.
pub fn file_hash(path: &Path) -> io::Result<String> {
    file_digest(path).map(crate::sha256_hex)
}

fn file_digest(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash.finalize().into())
}

#[derive(Debug, PartialEq, Eq)]
pub enum CopyOutcome {
    Copied,
    SkippedExists,
}

fn open_copies_lock(copies_file: &Path) -> io::Result<fs::File> {
    let lock_path = copies_file.with_added_extension("lock");
    if let Some(parent) = lock_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
}

pub(super) fn lock_copies(copies_file: &Path) -> io::Result<fs::File> {
    let file = open_copies_lock(copies_file)?;
    file.lock()?;
    Ok(file)
}

/// 가이드를 켤 때는 가져오기가 모든 막을 교체할 때까지 기다린다.
pub fn read_copies(copies_file: &Path) -> io::Result<fs::File> {
    let file = open_copies_lock(copies_file)?;
    file.lock_shared()?;
    Ok(file)
}

/// 여러 막을 교체하는 중이면 감시 작업은 다른 파일을 먼저 처리한다.
pub fn try_read_copies(copies_file: &Path) -> io::Result<fs::File> {
    let file = open_copies_lock(copies_file)?;
    file.try_lock_shared()?;
    Ok(file)
}

/// 사본을 만든 뒤 그 사본의 원본 정보를 다른 막의 항목을 보존하며 저장한다.
pub fn copy_act(
    act: u8,
    user_dir: &Path,
    pack_dir: &Path,
    copies_file: &Path,
    pack_patch: &str,
) -> Result<CopyOutcome, String> {
    let _lock = lock_copies(copies_file).map_err(|error| error.to_string())?;
    let name = format!("act-{act}.toml");
    let source = pack_dir.join("guide").join(&name);
    if !source.is_file() {
        return Err(format!("팩 가이드 파일이 없습니다: {}", source.display()));
    }
    let target = user_dir.join(&name);
    if target.exists() {
        return Ok(CopyOutcome::SkippedExists);
    }
    let bytes = fs::read(&source).map_err(|error| error.to_string())?;
    fs::create_dir_all(user_dir).map_err(|error| error.to_string())?;
    let temp = stage_bytes_in(user_dir, &bytes).map_err(|error| error.to_string())?;
    match temp.persist_noclobber(&target) {
        Ok(_) => {}
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
            return Ok(CopyOutcome::SkippedExists);
        }
        Err(error) => return Err(error.error.to_string()),
    }
    let base_hash = crate::sha256_hex(Sha256::digest(&bytes));
    let result = update_atomic::<GuideCopies>(copies_file, |copies| {
        copies.files.insert(
            name,
            GuideCopy {
                base_hash,
                pack_patch: pack_patch.to_owned(),
            },
        );
    });
    if let Err(error) = result {
        fs::remove_file(&target)
            .map_err(|rollback| format!("{error}; 사본 삭제 실패: {rollback}"))?;
        return Err(error.to_string());
    }
    Ok(CopyOutcome::Copied)
}

pub fn backup_stamp(time: SystemTime) -> String {
    let (y, m, d, h, min, s) = utc_civil(time);
    format!("{y:04}{m:02}{d:02}{h:02}{min:02}{s:02}")
}

pub(super) fn backup_target(dir: &Path, name: &str, stamp: &str) -> Result<PathBuf, String> {
    let backup_dir = dir.join("backup");
    fs::create_dir_all(&backup_dir).map_err(|error| error.to_string())?;
    let target = backup_dir.join(format!("{name}.{stamp}"));
    if target.try_exists().map_err(|error| error.to_string())? {
        return Err(format!("백업 파일이 이미 있습니다: {}", target.display()));
    }
    Ok(target)
}

/// 사본을 먼저 보관한 뒤 원본 정보에서 해당 막만 지운다.
pub fn reset_act(
    act: u8,
    user_dir: &Path,
    copies_file: &Path,
    stamp: &str,
) -> Result<bool, String> {
    reset_act_impl(act, user_dir, copies_file, stamp, None)
}

/// 알림을 만든 뒤 바뀐 사본은 그대로 둔다.
pub fn reset_act_if_matches(
    act: u8,
    user_dir: &Path,
    copies_file: &Path,
    stamp: &str,
    expected_hash: [u8; 32],
) -> Result<bool, String> {
    reset_act_impl(act, user_dir, copies_file, stamp, Some(expected_hash))
}

fn reset_act_impl(
    act: u8,
    user_dir: &Path,
    copies_file: &Path,
    stamp: &str,
    expected_hash: Option<[u8; 32]>,
) -> Result<bool, String> {
    use crate::state::store;

    let _lock = lock_copies(copies_file).map_err(|error| error.to_string())?;
    let name = format!("act-{act}.toml");
    let source = user_dir.join(&name);
    let has_copy = if let Some(expected) = expected_hash {
        let current = file_digest(&source)
            .map_err(|_| format!("{act}막 가이드 사본을 확인할 수 없어 되돌리지 않았습니다"))?;
        if current != expected {
            return Err(format!("{act}막 가이드 사본이 바뀌어 되돌리지 않았습니다"));
        }
        true
    } else {
        source.try_exists().map_err(|error| error.to_string())?
    };
    let backup = if has_copy {
        let backup = backup_target(user_dir, &name, stamp)?;
        fs::rename(&source, &backup).map_err(|error| error.to_string())?;
        Some(backup)
    } else {
        None
    };
    let mut copies = store::load_or_default::<GuideCopies>(copies_file);
    let result = if !copies.writable {
        Err(store::StoreError::NotWritable(copies_file.to_owned()))
    } else if copies.value.files.remove(&name).is_none()
        && backup.is_none()
        && copies.notices.is_empty()
    {
        return Ok(false);
    } else {
        store::save_atomic(copies_file, &copies.value)
    };
    if let Err(error) = result {
        if let Some(backup) = &backup {
            let restored = (|| -> io::Result<()> {
                let mut original = fs::File::open(backup)?;
                let mut temp = tempfile::NamedTempFile::new_in(user_dir)?;
                io::copy(&mut original, &mut temp)?;
                temp.as_file().sync_all()?;
                temp.persist_noclobber(&source)
                    .map_err(|error| error.error)?;
                Ok(())
            })();
            restored.map_err(|rollback| {
                format!(
                    "{error}; 가이드 복원 실패: {rollback} (백업: {})",
                    backup.display()
                )
            })?;
            fs::remove_file(backup).map_err(|cleanup| {
                format!(
                    "{error}; 백업 삭제 실패: {cleanup} (백업: {})",
                    backup.display()
                )
            })?;
        }
        return Err(error.to_string());
    }
    Ok(backup.is_some())
}

pub struct StaleCopy {
    pub act: u8,
    pub pack_hash: String,
    pub user_hash: [u8; 32],
}

/// 사용자 수정 내용이 아니라 팩 원본의 변경만 막 번호 순서로 찾는다.
pub fn stale_copies(copies: &GuideCopies, user_dir: &Path, pack_dir: &Path) -> Vec<StaleCopy> {
    let mut stale: Vec<_> = copies
        .files
        .iter()
        .filter_map(|(name, copy)| {
            let act = act_number(name)?;
            if !user_dir.join(name).is_file() {
                return None;
            }
            let pack_hash = file_hash(&pack_dir.join("guide").join(name)).ok()?;
            if pack_hash == copy.base_hash {
                return None;
            }
            let user_hash = file_digest(&user_dir.join(name)).ok()?;
            Some(StaleCopy {
                act,
                pack_hash,
                user_hash,
            })
        })
        .collect();
    stale.sort_unstable_by_key(|copy| copy.act);
    stale
}

/// 사용자 사본과 패치 기록을 유지하고 원본 해시만 지금 팩에 맞춘다.
pub fn keep_copy(act: u8, pack_dir: &Path, copies_file: &Path) -> Result<(), String> {
    let _lock = lock_copies(copies_file).map_err(|error| error.to_string())?;
    let name = format!("act-{act}.toml");
    let base_hash =
        file_hash(&pack_dir.join("guide").join(&name)).map_err(|error| error.to_string())?;
    update_atomic::<GuideCopies>(copies_file, |copies| {
        if let Some(copy) = copies.files.get_mut(&name) {
            copy.base_hash = base_hash;
        }
    })
    .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_skips_only_entries_that_disappeared() {
        let mut files = BTreeMap::new();
        let entries = [
            Ok((1, "act-1.toml".into())),
            Err(io::ErrorKind::NotFound.into()),
            Ok((3, "act-3.toml".into())),
        ];
        collect_act_files(&mut files, Origin::UserCopy, entries).unwrap();
        assert_eq!(files.keys().copied().collect::<Vec<_>>(), [1, 3]);

        let denied = io::ErrorKind::PermissionDenied;
        let error =
            collect_act_files(&mut files, Origin::UserCopy, [Err(denied.into())]).unwrap_err();
        assert_eq!(error.kind(), denied);
    }

    #[test]
    fn file_hash_keeps_leading_zeroes_and_lowercase_hex() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("example");
        fs::write(&path, b"abc").unwrap();
        assert_eq!(
            file_hash(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn reset_refuses_a_copy_edited_after_the_notice() {
        let root = tempfile::tempdir().unwrap();
        let pack = root.path().join("pack");
        let user = root.path().join("user");
        let metadata = root.path().join("copies.json");
        fs::create_dir_all(pack.join("guide")).unwrap();
        let original = pack.join("guide/act-1.toml");
        fs::write(&original, "old").unwrap();
        copy_act(1, &user, &pack, &metadata, "1").unwrap();
        let before = fs::read(&metadata).unwrap();
        let copies = serde_json::from_slice(&before).unwrap();
        fs::write(original, "new").unwrap();
        let notice = stale_copies(&copies, &user, &pack).pop().unwrap();

        let path = user.join("act-1.toml");
        fs::write(&path, "fix").unwrap();
        let result = reset_act_if_matches(notice.act, &user, &metadata, "01", notice.user_hash);
        assert!(result.is_err(), "edited copy reset returned {result:?}");
        assert_eq!(fs::read(&path).unwrap(), b"fix");
        assert_eq!(fs::read(&metadata).unwrap(), before);
        assert!(!user.join("backup").exists());

        fs::rename(path, user.join("moved.toml")).unwrap();
        assert!(
            reset_act_if_matches(notice.act, &user, &metadata, "02", notice.user_hash).is_err()
        );
        assert_eq!(fs::read(metadata).unwrap(), before);
        assert!(!user.join("backup").exists());
    }
}
