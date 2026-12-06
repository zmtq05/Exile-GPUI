use anyhow::Context;
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const TABLES_INCOMPLETE: &str = ".tables-incomplete";

pub(crate) struct Lock(fs::File);

impl Lock {
    pub(crate) fn acquire(staging: &Path) -> anyhow::Result<Self> {
        let path = staging.join(".assets-pack.lock");
        metadata_if_present(&path)?;
        fs::create_dir_all(staging)?;
        let context = || format!("패치 잠금을 얻지 못했습니다: {}", path.display());
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .with_context(context)?;
        file.try_lock().with_context(context)?;
        Ok(Self(file))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // On Unix, closing the descriptor alone does not release an flock if a
        // concurrent thread forked a child before exec; unlock explicitly first.
        let _ = self.0.unlock();
    }
}

pub(crate) fn reject_link(path: &Path, metadata: &fs::Metadata) -> io::Result<()> {
    #[cfg(windows)]
    let reparse_point = {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let reparse_point = false;
    if metadata.file_type().is_symlink() || reparse_point {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("심볼릭 링크 또는 재분석 지점: {}", path.display()),
        ));
    }
    Ok(())
}

pub(crate) fn checked_metadata(path: &Path) -> io::Result<fs::Metadata> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        checked_metadata(parent)?;
    }
    let metadata = fs::symlink_metadata(path)?;
    reject_link(path, &metadata)?;
    Ok(metadata)
}

pub(crate) fn metadata_if_present(path: &Path) -> anyhow::Result<Option<fs::Metadata>> {
    match checked_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("{} 확인 실패", path.display())),
    }
}

pub(crate) fn check_file(path: &Path) -> anyhow::Result<()> {
    let metadata =
        checked_metadata(path).with_context(|| format!("{} 확인 실패", path.display()))?;
    anyhow::ensure!(
        metadata.is_file(),
        "일반 파일이 아닌 항목: {}",
        path.display()
    );
    Ok(())
}

pub(crate) fn mark_incomplete(path: &Path) -> anyhow::Result<()> {
    match fs::File::create_new(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => check_file(path),
        Err(error) => Err(error).with_context(|| format!("{} 생성 실패", path.display())),
    }
}

pub(crate) fn publish_tables(
    staging: &Path,
    write: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let _lock = Lock::acquire(staging)?;
    let incomplete = staging.join(TABLES_INCOMPLETE);
    mark_incomplete(&incomplete)?;
    write()?;
    fs::remove_file(&incomplete).with_context(|| format!("{} 제거 실패", incomplete.display()))
}

pub(crate) fn require_complete_tables(staging: &Path) -> anyhow::Result<()> {
    let incomplete = staging.join(TABLES_INCOMPLETE);
    anyhow::ensure!(
        metadata_if_present(&incomplete)?.is_none(),
        "staging 테이블 생성 미완료: {}. `datapack-build tables`를 다시 실행하세요",
        incomplete.display()
    );
    Ok(())
}

pub(crate) fn generation_id() -> anyhow::Result<String> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    Ok(format!("{}-{nonce}", std::process::id()))
}

pub(crate) fn generation_paths(
    parent: &Path,
    name: &str,
    extension: &str,
    id: &str,
) -> (PathBuf, PathBuf) {
    (
        parent.join(format!(".{name}-{id}{extension}")),
        parent.join(format!(".{name}-previous-{id}{extension}")),
    )
}

pub(crate) fn replace_dir(
    temporary: &Path,
    destination: &Path,
    backup: Option<&Path>,
    finish: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    // Windows cannot rename over an existing non-empty directory.
    if let Some(backup) = backup {
        fs::rename(destination, backup)
            .with_context(|| format!("이전 자료 백업 실패: {}", destination.display()))?;
    }
    let mut installed = false;
    let publish = (|| {
        fs::rename(temporary, destination)
            .with_context(|| format!("자료 설치 실패: {}", destination.display()))?;
        installed = true;
        finish()
    })();
    if let Err(error) = publish {
        let restore = (|| -> std::io::Result<()> {
            if installed {
                fs::remove_dir_all(destination)?;
            }
            if let Some(backup) = backup {
                fs::rename(backup, destination)?;
            }
            Ok(())
        })();
        restore.with_context(|| {
            format!(
                "자료 설치 실패({error:#}) 후 복원 실패: {}",
                destination.display()
            )
        })?;
        return Err(error);
    }
    Ok(())
}
