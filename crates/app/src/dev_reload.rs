use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

const DEV_BIN_ENV: &str = "EXILE_GPUI_DEV_BIN";

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const PDB_FILE_NAME: &str = "exile_gpui.pdb";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: SystemTime,
}

impl FileStamp {
    fn read(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        let modified = meta.modified().ok()?;
        Some(Self {
            len: meta.len(),
            modified,
        })
    }
}

fn sibling(current: &Path, suffix: &str) -> PathBuf {
    let mut name = current.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

const BACKUP: &str = ".dev-reload.old";
const STAGED: &str = ".dev-reload.new";

fn cleanup_old_exe_at(current: &Path) {
    for suffix in [BACKUP, STAGED] {
        let _ = fs::remove_file(sibling(current, suffix));
    }
}

fn dev_source() -> Option<PathBuf> {
    env::var_os(DEV_BIN_ENV)
        .filter(|raw| !raw.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn cleanup_old_exe() {
    if dev_source().is_some()
        && let Ok(current) = env::current_exe()
    {
        cleanup_old_exe_at(&current);
    }
}

pub(crate) struct DevReload {
    source: PathBuf,
    current: PathBuf,
    baseline: FileStamp,
    pending: Option<FileStamp>,
    ready: Option<FileStamp>,
    last_poll: Instant,
}

impl DevReload {
    pub(crate) fn from_env() -> Option<Self> {
        Self::new(dev_source()?, env::current_exe().ok()?, Instant::now())
    }

    fn new(source: PathBuf, current: PathBuf, now: Instant) -> Option<Self> {
        if same_file::is_same_file(&source, &current).unwrap_or(false) {
            return None;
        }
        Some(Self {
            baseline: FileStamp::read(&current)?,
            source,
            current,
            pending: None,
            ready: None,
            last_poll: now,
        })
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.ready.is_some()
    }

    /// 준비 여부가 바뀐 경우에만 새 상태를 반환한다.
    pub(crate) fn poll(&mut self, now: Instant) -> Option<bool> {
        if now.duration_since(self.last_poll) < POLL_INTERVAL {
            return None;
        }
        self.last_poll = now;
        let stamp = FileStamp::read(&self.source).filter(|s| s.len != 0 && *s != self.baseline);
        if stamp == self.ready {
            self.pending = None;
            return None;
        }
        if stamp.is_some() && self.pending == stamp && fs::File::open(&self.source).is_ok() {
            self.ready = stamp;
            self.pending = None;
            return Some(true);
        }
        self.pending = stamp;
        self.ready.take().map(|_| false)
    }

    pub(crate) fn swap_and_spawn(
        &self,
        spawn: impl FnOnce() -> io::Result<()>,
    ) -> Result<(), String> {
        let expected = self.ready.ok_or("새 빌드가 아직 준비되지 않았습니다")?;
        let current = &self.current;
        let staged = sibling(current, STAGED);
        let backup = sibling(current, BACKUP);
        let changed = "새 빌드가 변경되었습니다. 준비 알림 후 다시 시도하세요";
        if FileStamp::read(&self.source) != Some(expected) {
            return Err(changed.into());
        }
        if let Err(error) = fs::copy(&self.source, &staged) {
            let _ = fs::remove_file(&staged);
            return Err(format!("새 빌드 복사 실패 — {error}"));
        }
        if FileStamp::read(&self.source) != Some(expected) {
            let _ = fs::remove_file(&staged);
            return Err(changed.into());
        }

        let _ = fs::remove_file(&backup);
        if let Err(error) = fs::rename(current, &backup) {
            let _ = fs::remove_file(&staged);
            return Err(format!("기존 실행 파일 백업 실패 — {error}"));
        }
        let rollback = |failure: String| {
            if let Err(error) = fs::rename(&backup, current) {
                log::error!(
                    "dev reload rollback failed for {}: {error}",
                    backup.display()
                );
                return format!(
                    "{failure} — 복원 실패({error}). {}에서 실행 파일을 복원하세요",
                    backup.display()
                );
            }
            format!("{failure} — 기존 실행 파일을 복원했습니다")
        };
        if let Err(error) = fs::rename(&staged, current) {
            let _ = fs::remove_file(&staged);
            return Err(rollback(format!("새 빌드 교체 실패 — {error}")));
        }
        let _ = fs::copy(
            self.source.with_file_name(PDB_FILE_NAME),
            current.with_file_name(PDB_FILE_NAME),
        );
        if let Err(error) = spawn() {
            if let Err(remove_error) = fs::remove_file(current) {
                log::warn!("dev reload failed to remove new executable: {remove_error}");
            }
            return Err(rollback(format!("새 빌드 실행 실패 — {error}")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready_build() -> (tempfile::TempDir, DevReload) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("build/exile-gpui.exe");
        let current = dir.path().join("exile-gpui.exe");
        fs::create_dir(source.parent().unwrap()).unwrap();
        fs::write(&current, b"old").unwrap();
        fs::write(&source, b"new-build").unwrap();
        let start = Instant::now();
        let mut reload = DevReload::new(source, current, start).unwrap();
        assert_eq!(reload.poll(start + POLL_INTERVAL / 2), None);
        assert_eq!(reload.poll(start + POLL_INTERVAL), None);
        assert!(!reload.is_ready());
        assert_eq!(reload.poll(start + POLL_INTERVAL * 2), Some(true));
        assert!(reload.is_ready());
        (dir, reload)
    }

    #[test]
    fn poll_clears_and_requires_two_matching_reads_for_each_build() {
        let (_dir, mut reload) = ready_build();
        let tick = |r: &mut DevReload| r.poll(r.last_poll + POLL_INTERVAL);
        assert_eq!(tick(&mut reload), None);
        fs::remove_file(&reload.source).unwrap();
        assert_eq!(tick(&mut reload), Some(false));
        assert!(!reload.is_ready());
        fs::write(&reload.source, b"third").unwrap();
        assert_eq!(tick(&mut reload), None);
        assert_eq!(tick(&mut reload), Some(true));
        fs::write(&reload.source, b"fourth").unwrap();
        assert_eq!(tick(&mut reload), Some(false));
        assert_eq!(tick(&mut reload), Some(true));
        fs::write(&reload.source, b"").unwrap();
        assert_eq!(tick(&mut reload), Some(false));
        assert_eq!(tick(&mut reload), None);
        fs::write(&reload.source, b"fifth").unwrap();
        assert_eq!(tick(&mut reload), None);
        assert_eq!(tick(&mut reload), Some(true));
        fs::copy(&reload.current, &reload.source).unwrap();
        assert_eq!(tick(&mut reload), Some(false));
        assert_eq!(tick(&mut reload), None);
    }

    #[test]
    fn swap_spawns_once_and_cleanup_only_removes_dev_files() {
        let (_dir, reload) = ready_build();
        let current = &reload.current;
        fs::write(reload.source.with_file_name(PDB_FILE_NAME), b"symbols").unwrap();
        let mut spawned = false;
        reload
            .swap_and_spawn(|| {
                assert_eq!(fs::read(current)?, b"new-build");
                assert_eq!(fs::read(current.with_file_name(PDB_FILE_NAME))?, b"symbols");
                spawned = true;
                Ok(())
            })
            .unwrap();
        assert!(spawned);
        assert_eq!(fs::read(sibling(current, BACKUP)).unwrap(), b"old");
        assert!(!sibling(current, STAGED).exists());
        fs::write(sibling(current, STAGED), b"stale").unwrap();
        fs::write(sibling(current, ".old"), b"keep").unwrap();
        cleanup_old_exe_at(current);
        assert!(!sibling(current, BACKUP).exists());
        assert!(!sibling(current, STAGED).exists());
        assert!(sibling(current, ".old").exists());
    }

    #[test]
    fn spawn_failure_restores_current() {
        let (_dir, reload) = ready_build();
        let result = reload.swap_and_spawn(|| {
            assert_eq!(fs::read(&reload.current)?, b"new-build");
            Err(io::Error::other("spawn failed"))
        });
        assert!(result.unwrap_err().contains("spawn failed"));
        assert_eq!(fs::read(&reload.current).unwrap(), b"old");
        assert!(!sibling(&reload.current, BACKUP).exists());
        assert!(!sibling(&reload.current, STAGED).exists());
    }

    #[test]
    fn changed_or_missing_source_leaves_current_untouched() {
        let (_dir, reload) = ready_build();
        fs::write(&reload.source, b"different-build").unwrap();
        for missing in [false, true] {
            if missing {
                fs::remove_file(&reload.source).unwrap();
            }
            assert!(
                reload
                    .swap_and_spawn(|| panic!("unexpected spawn"))
                    .is_err()
            );
            assert_eq!(fs::read(&reload.current).unwrap(), b"old");
            assert!(!sibling(&reload.current, BACKUP).exists());
            assert!(!sibling(&reload.current, STAGED).exists());
        }
    }

    #[test]
    fn copy_preserves_file_stamp() {
        let (_dir, reload) = ready_build();
        let file = fs::File::options()
            .write(true)
            .open(&reload.source)
            .unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        drop(file);
        let stamp = FileStamp::read(&reload.source).unwrap();
        fs::copy(&reload.source, &reload.current).unwrap();
        assert_eq!(FileStamp::read(&reload.current), Some(stamp));
    }
}
