use anyhow::Context;
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const TABLES_INCOMPLETE: &str = ".tables-incomplete";

pub(crate) struct Lock(fs::File);

pub(crate) struct LockedCache {
    _lock: Lock,
    path: PathBuf,
    label: &'static str,
    exists: fn(&Path) -> anyhow::Result<bool>,
}

impl LockedCache {
    pub(crate) fn open(
        path: PathBuf,
        lock_dir: &Path,
        label: &'static str,
        exists: fn(&Path) -> anyhow::Result<bool>,
    ) -> anyhow::Result<Self> {
        let lock = Lock::acquire(lock_dir)
            .with_context(|| format!("{label} 캐시 잠금을 얻지 못했습니다"))?;
        let backup = path.with_extension("prev");
        if !exists(&path)? && exists(&backup)? {
            fs::rename(&backup, &path)
                .with_context(|| format!("{label} 캐시 복구 실패: {}", backup.display()))?;
        }
        Ok(Self {
            _lock: lock,
            path,
            label,
            exists,
        })
    }

    pub(crate) fn refresh<T>(
        &self,
        fill: impl FnOnce(&Path) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let cache = self.path();
        let backup = cache.with_extension("prev");
        let (temporary, _) =
            generation_paths(cache.parent().unwrap(), "cache", "", &generation_id()?);
        fs::create_dir(&temporary)?;
        let result = (|| {
            let report = fill(&temporary)?;
            if (self.exists)(&backup)? {
                fs::remove_dir_all(&backup).with_context(|| {
                    format!("이전 {} 캐시 제거 실패: {}", self.label, backup.display())
                })?;
            }
            let previous = cache.is_dir().then_some(backup.as_path());
            replace_dir_and_remove_backup(&temporary, cache, previous, self.label)?;
            Ok(report)
        })();
        if result.is_err() {
            remove_temporary(&temporary, self.label);
        }
        result
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Lock {
    pub(crate) fn for_tables(staging: &Path) -> anyhow::Result<Self> {
        let lock = Self::acquire(staging)?;
        let incomplete = staging.join(TABLES_INCOMPLETE);
        anyhow::ensure!(
            metadata_if_present(&incomplete)?.is_none(),
            "staging 테이블 생성 미완료: {}. `datapack-build tables`를 다시 실행하세요",
            incomplete.display()
        );
        Ok(lock)
    }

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
    if exile_core::paths::is_link_or_reparse(metadata) {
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

fn mark_incomplete(path: &Path) -> anyhow::Result<()> {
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
    publish_files(staging, TABLES_INCOMPLETE, write)
}

pub(crate) fn publish_files(
    staging: &Path,
    marker: &str,
    write: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let _lock = Lock::acquire(staging)?;
    let incomplete = staging.join(marker);
    mark_incomplete(&incomplete)?;
    write()?;
    fs::remove_file(&incomplete).with_context(|| format!("{} 제거 실패", incomplete.display()))
}

pub(crate) fn remove_temporary(path: &Path, label: &str) {
    if let Err(error) = fs::remove_dir_all(path) {
        eprintln!("임시 {label} 폴더 제거 실패: {}: {error}", path.display());
    }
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

pub(crate) fn replace_dir_and_remove_backup(
    temporary: &Path,
    destination: &Path,
    backup: Option<&Path>,
    label: &str,
) -> anyhow::Result<()> {
    replace_dir(temporary, destination, backup, || Ok(()))?;
    if let Some(path) = backup {
        remove_temporary(path, label);
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn dir_with(path: &Path, text: &str) {
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("data.txt"), text).unwrap();
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path.join("data.txt")).unwrap()
    }

    #[test]
    fn replace_dir_installs_and_keeps_backup_for_the_caller() {
        let root = tempfile::tempdir().unwrap();
        let (temporary, backup) = generation_paths(root.path(), "pack", "", "1");
        let destination = root.path().join("pack");
        dir_with(&destination, "old");
        dir_with(&temporary, "new");

        replace_dir(&temporary, &destination, Some(&backup), || Ok(())).unwrap();
        assert_eq!(read(&destination), "new");
        assert_eq!(read(&backup), "old");
        assert!(!temporary.exists());
    }

    #[test]
    fn replace_dir_restores_previous_data_when_finish_fails() {
        let root = tempfile::tempdir().unwrap();
        let (temporary, backup) = generation_paths(root.path(), "pack", "", "1");
        let destination = root.path().join("pack");
        dir_with(&destination, "old");
        dir_with(&temporary, "new");

        let error = replace_dir(&temporary, &destination, Some(&backup), || {
            anyhow::bail!("finish failed")
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "finish failed");
        assert_eq!(read(&destination), "old");
        assert!(!backup.exists());
        assert!(!temporary.exists());
    }

    #[test]
    fn replace_dir_without_previous_data_removes_the_failed_install() {
        let root = tempfile::tempdir().unwrap();
        let (temporary, _) = generation_paths(root.path(), "pack", "", "1");
        let destination = root.path().join("pack");
        dir_with(&temporary, "new");

        assert!(replace_dir(&temporary, &destination, None, || anyhow::bail!("no")).is_err());
        assert!(!destination.exists());
    }

    #[test]
    fn replace_dir_restores_backup_when_the_new_data_is_missing() {
        let root = tempfile::tempdir().unwrap();
        let (temporary, backup) = generation_paths(root.path(), "pack", "", "1");
        let destination = root.path().join("pack");
        dir_with(&destination, "old");

        let error = replace_dir(&temporary, &destination, Some(&backup), || Ok(())).unwrap_err();
        assert!(format!("{error:#}").contains("자료 설치 실패"), "{error:#}");
        assert_eq!(read(&destination), "old");
        assert!(!backup.exists());
    }

    #[test]
    fn tables_stay_incomplete_until_the_writer_succeeds() {
        let root = tempfile::tempdir().unwrap();
        let staging = root.path();
        assert!(publish_tables(staging, || anyhow::bail!("write failed")).is_err());
        let error = Lock::for_tables(staging).err().unwrap();
        assert!(error.to_string().contains("tables"), "{error}");

        publish_tables(staging, || Ok(())).unwrap();
        let lock = Lock::for_tables(staging).unwrap();
        assert!(publish_tables(staging, || Ok(())).is_err());
        drop(lock);
        publish_tables(staging, || Ok(())).unwrap();
    }

    #[test]
    fn incomplete_marker_must_be_a_regular_file() {
        let root = tempfile::tempdir().unwrap();
        let marker = root.path().join(TABLES_INCOMPLETE);
        fs::create_dir(&marker).unwrap();
        assert!(mark_incomplete(&marker).is_err());
        assert!(check_file(&marker).is_err());
    }
}
