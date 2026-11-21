use anyhow::Context;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Both commands acquire ownership before touching staged assets or published output.
pub(crate) struct Lock(PathBuf);

impl Lock {
    pub(crate) fn acquire(staging: &Path) -> anyhow::Result<Self> {
        fs::create_dir_all(staging)?;
        let path = staging.join(".assets-pack.lock");
        fs::File::create_new(&path)
            .with_context(|| format!("패치 잠금을 얻지 못했습니다: {}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0) {
            eprintln!("패치 잠금 제거 실패: {}: {error}", self.0.display());
        }
    }
}
