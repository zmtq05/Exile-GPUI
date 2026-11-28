use anyhow::Context;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Commands acquire ownership before touching staged assets or published output.
pub(crate) struct Lock(#[expect(dead_code, reason = "the open handle holds the lock")] fs::File);

impl Lock {
    pub(crate) fn acquire(staging: &Path) -> anyhow::Result<Self> {
        fs::create_dir_all(staging)?;
        let path = staging.join(".assets-pack.lock");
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

/// Keep the previous directory until the accompanying publication also succeeds.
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
