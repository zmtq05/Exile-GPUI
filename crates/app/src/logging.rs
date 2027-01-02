use crate::dirs::AppDirs;
use env_logger::{Env, Target};
use std::{
    backtrace::Backtrace,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    panic,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

pub const BUILD_COMMIT: &str = match option_env!("EXILE_BUILD_COMMIT") {
    Some(commit) => commit,
    None => "local",
};

pub(crate) const CRASH_MARKER: &str = "crash-marker";
pub(crate) const LOG_FILE: &str = "exile-gpui.log";
const ROTATION_RETRY_DELAY: Duration = Duration::from_millis(250);

pub(crate) fn backup_path(path: &Path) -> PathBuf {
    let mut backup = path.as_os_str().to_os_string();
    backup.push(".1");
    backup.into()
}

fn open_append(path: &Path) -> io::Result<(File, u64)> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let len = file.metadata()?.len();
    Ok((file, len))
}

pub struct RotatingWriter {
    path: PathBuf,
    backup: PathBuf,
    file: Option<File>,
    len: u64,
    limit: u64,
    retry_after: Option<Instant>,
}

impl RotatingWriter {
    pub fn open(path: PathBuf, limit: u64) -> io::Result<RotatingWriter> {
        let (file, len) = open_append(&path)?;
        Ok(Self {
            backup: backup_path(&path),
            path,
            file: Some(file),
            len,
            limit,
            retry_after: None,
        })
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.flush()?;
        drop(self.file.take());
        fs::rename(&self.path, &self.backup)?;
        self.len = 0;
        Ok(())
    }
}

impl Write for RotatingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        if self.len.saturating_add(bytes.len() as u64) > self.limit
            && self.retry_after.is_none_or(|until| Instant::now() >= until)
        {
            self.retry_after = self
                .rotate()
                .err()
                .map(|_| Instant::now() + ROTATION_RETRY_DELAY);
        }
        if self.file.is_none() {
            let (file, len) = open_append(&self.path)?;
            self.len = len;
            self.file = Some(file);
        }
        let written = self
            .file
            .as_mut()
            .ok_or_else(|| std::io::Error::other("로그 파일이 열리지 않았습니다"))?
            .write(bytes)?;
        self.len += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

pub(crate) fn builder() -> env_logger::Builder {
    env_logger::Builder::from_env(Env::default().default_filter_or("info"))
}

pub fn init(dirs: &AppDirs) -> anyhow::Result<()> {
    let writer = RotatingWriter::open(dirs.logs.join(LOG_FILE), 1 << 20)?;
    builder()
        .target(Target::Pipe(Box::new(writer)))
        .try_init()?;
    let default_hook = panic::take_hook();
    let logs = dirs.logs.clone();
    panic::set_hook(Box::new(move |info| {
        // GPUI의 Windows 메시지 처리는 주 스레드 패닉을 되살리지 않으므로 앱이 곧 종료된다.
        if thread::current().name() == Some("main") {
            record_crash(&logs);
        }
        log::error!(
            "패닉 (빌드 {} {BUILD_COMMIT}, 스레드 {}): {info}\n{}",
            env!("CARGO_PKG_VERSION"),
            thread::current().name().unwrap_or("<이름 없음>"),
            Backtrace::force_capture()
        );
        default_hook(info);
    }));
    Ok(())
}

fn record_crash(logs: &Path) {
    let _ = fs::write(
        logs.join(CRASH_MARKER),
        format!("{} {BUILD_COMMIT}\n", env!("CARGO_PKG_VERSION")),
    );
}

/// 지난 실행이 주 스레드 패닉으로 끝났는지 본다. 알림을 띄운 뒤 `clear_crash_marker`로 지운다.
pub fn crash_marker_exists(logs: &Path) -> bool {
    logs.join(CRASH_MARKER).is_file()
}

pub fn clear_crash_marker(logs: &Path) {
    if let Err(error) = fs::remove_file(logs.join(CRASH_MARKER))
        && error.kind() != io::ErrorKind::NotFound
    {
        log::warn!("비정상 종료 표식을 지우지 못했습니다: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_marker_exists_preserves_marker_until_explicitly_cleared() {
        let logs = tempfile::tempdir().unwrap();
        assert!(!crash_marker_exists(logs.path()));
        record_crash(logs.path());
        assert!(crash_marker_exists(logs.path()));
        assert!(crash_marker_exists(logs.path()));
        clear_crash_marker(logs.path());
        assert!(!crash_marker_exists(logs.path()));
        clear_crash_marker(logs.path());
    }
}
