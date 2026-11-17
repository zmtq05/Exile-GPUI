//! 설정 폴더가 없으면 막마다 사용자 사본을 먼저 찾고 데이터 팩으로 대체한다.

use std::{
    fmt::Write as _,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use sha2::{Digest, Sha256};

use super::{Guide, check, read_guide_files};
use crate::datapack::DataPack;
use crate::state::{
    guide_copies::{GuideCopies, GuideCopy},
    store::update_atomic,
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

/// 설정 폴더를 지정했으면 사용자 사본이나 데이터 팩으로 대체하지 않는다.
pub fn resolve_file(name: &str, dirs: &SourceDirs<'_>) -> Option<ResolvedFile> {
    let (path, origin) = if let Some(dir) = dirs.guide_dir {
        (dir.join(name), Origin::GuideDir)
    } else {
        let user = dirs.user_dir.join(name);
        if user.is_file() {
            (user, Origin::UserCopy)
        } else {
            (dirs.pack_dir.join("guide").join(name), Origin::Pack)
        }
    };
    path.is_file().then(|| ResolvedFile {
        name: name.to_owned(),
        path,
        origin,
    })
}

/// 1막부터 10막까지 있는 파일만 막 순서로 찾는다. 결과를 캐시하지 않는다.
pub fn resolve_all(dirs: &SourceDirs<'_>) -> Vec<ResolvedFile> {
    (1..=10)
        .filter_map(|act| resolve_file(&format!("act-{act}.toml"), dirs))
        .collect()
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
    let files = resolve_all(dirs);
    if files.is_empty() {
        let source_dir = dirs
            .guide_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dirs.pack_dir.join("guide"));
        let message = format!("가이드 파일이 없습니다: {}", source_dir.display());
        return Err(vec![Diagnostic {
            file: source_dir,
            line: 1,
            column: 1,
            severity: Severity::Error,
            kind: DiagnosticKind::Parse,
            message,
            suggestions: Vec::new(),
        }]);
    }
    let mut parsed = Vec::new();
    let mut diagnostics = Vec::new();
    for file in &files {
        match read_guide_files(std::slice::from_ref(&file.path)) {
            Ok(guide) => parsed.extend(guide.files),
            Err(errors) => diagnostics.extend(errors),
        }
    }
    let guide = Guide::new(parsed);
    diagnostics.extend(check(&guide, pack));
    if diagnostics.iter().any(|d| d.severity == Severity::Error) {
        Err(diagnostics)
    } else {
        Ok((guide, diagnostics))
    }
}

/// 파일 바이트의 SHA-256 전체를 소문자 16진수로 반환한다.
pub fn file_hash(path: &Path) -> io::Result<String> {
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
    Ok(hash_hex(&hash.finalize()))
}

fn hash_hex(bytes: &[u8]) -> String {
    let mut hash = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(hash, "{byte:02x}").expect("문자열 쓰기는 실패하지 않습니다");
    }
    hash
}

#[derive(Debug, PartialEq, Eq)]
pub enum CopyOutcome {
    Copied,
    SkippedExists,
}

/// 사본을 만든 뒤 그 사본의 원본 정보를 다른 막의 항목을 보존하며 저장한다.
pub fn copy_act(
    act: u8,
    user_dir: &Path,
    pack_dir: &Path,
    copies_file: &Path,
    pack_patch: &str,
) -> Result<CopyOutcome, String> {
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
    static NEXT_COPY: AtomicU64 = AtomicU64::new(0);
    let temporary = user_dir.join(format!(
        ".{name}.{}-{}.tmp",
        std::process::id(),
        NEXT_COPY.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(user_dir).map_err(|error| error.to_string())?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    let written = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written {
        fs::remove_file(&temporary)
            .map_err(|cleanup| format!("{error}; 임시 파일 삭제 실패: {cleanup}"))?;
        return Err(error.to_string());
    }
    if publish_copy(&temporary, &target)? == CopyOutcome::SkippedExists {
        return Ok(CopyOutcome::SkippedExists);
    }
    let base_hash = hash_hex(&Sha256::digest(&bytes));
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

/// 완성한 임시 파일을 기존 사본을 대체하지 않고 놓은 뒤 임시 이름을 지운다.
fn publish_copy(temporary: &Path, target: &Path) -> Result<CopyOutcome, String> {
    let linked = fs::hard_link(temporary, target);
    fs::remove_file(temporary).map_err(|cleanup| match &linked {
        Ok(()) => format!("임시 파일 삭제 실패: {cleanup}"),
        Err(error) => format!("{error}; 임시 파일 삭제 실패: {cleanup}"),
    })?;
    match linked {
        Ok(()) => Ok(CopyOutcome::Copied),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            Ok(CopyOutcome::SkippedExists)
        }
        Err(error) => Err(error.to_string()),
    }
}

/// 사본을 먼저 보관한 뒤 원본 정보에서 해당 막만 지운다.
pub fn reset_act(
    act: u8,
    user_dir: &Path,
    copies_file: &Path,
    stamp: &str,
) -> Result<bool, String> {
    let name = format!("act-{act}.toml");
    let source = user_dir.join(&name);
    let moved = source.exists();
    if moved {
        let backup_dir = user_dir.join("backup");
        fs::create_dir_all(&backup_dir).map_err(|error| error.to_string())?;
        let backup = backup_dir.join(format!("{name}.{stamp}"));
        if backup.try_exists().map_err(|error| error.to_string())? {
            return Err(format!("백업 파일이 이미 있습니다: {}", backup.display()));
        }
        fs::rename(&source, backup).map_err(|error| error.to_string())?;
    }
    update_atomic::<GuideCopies>(copies_file, |copies| {
        copies.files.remove(&name);
    })
    .map_err(|error| error.to_string())?;
    Ok(moved)
}

pub struct StaleCopy {
    pub act: u8,
    pub pack_hash: String,
}

/// 사용자 수정 내용이 아니라 팩 원본의 변경만 막 번호 순서로 찾는다.
pub fn stale_copies(copies: &GuideCopies, user_dir: &Path, pack_dir: &Path) -> Vec<StaleCopy> {
    (1..=10)
        .filter_map(|act| {
            let name = format!("act-{act}.toml");
            let copy = copies.files.get(&name)?;
            if !user_dir.join(&name).is_file() {
                return None;
            }
            let pack_hash = file_hash(&pack_dir.join("guide").join(name)).ok()?;
            (pack_hash != copy.base_hash).then_some(StaleCopy { act, pack_hash })
        })
        .collect()
}

/// 사용자 사본과 패치 기록을 유지하고 원본 해시만 지금 팩에 맞춘다.
pub fn keep_copy(act: u8, pack_dir: &Path, copies_file: &Path) -> Result<(), String> {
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
    fn publishing_copy_preserves_existing_target_and_removes_temporary() {
        let dir = std::env::temp_dir().join(format!(
            "exile-sources-publish-existing-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let temporary = dir.join(".act-3.toml.pending");
        let target = dir.join("act-3.toml");
        fs::write(&temporary, "팩 사본").unwrap();
        fs::write(&target, "경쟁 프로세스 사본").unwrap();
        assert_eq!(
            publish_copy(&temporary, &target).unwrap(),
            CopyOutcome::SkippedExists
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "경쟁 프로세스 사본");
        assert!(!temporary.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn publishing_copy_failure_removes_temporary() {
        let dir = std::env::temp_dir().join(format!(
            "exile-sources-publish-failure-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let temporary = dir.join(".act-3.toml.pending");
        fs::write(&temporary, "팩 사본").unwrap();
        assert!(publish_copy(&temporary, &dir.join("missing/act-3.toml")).is_err());
        assert!(!temporary.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
