use crate::dirs::AppDirs;
use env_logger::{Env, Target};
use std::{
    backtrace::Backtrace,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    panic,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

pub const BUILD_COMMIT: &str = match option_env!("EXILE_BUILD_COMMIT") {
    Some(commit) => commit,
    None => "local",
};

const ROTATION_RETRY_DELAY: Duration = Duration::from_millis(250);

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
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let len = file.metadata()?.len();
        let mut backup = path.as_os_str().to_os_string();
        backup.push(".1");
        Ok(Self {
            path,
            backup: backup.into(),
            file: Some(file),
            len,
            limit,
            retry_after: None,
        })
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.flush()?;
        // Windows에서도 rename 전에 현재 파일 핸들을 닫는다.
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
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)?;
            self.len = file.metadata()?.len();
            self.file = Some(file);
        }
        let written = self.file.as_mut().expect("log file opened").write(bytes)?;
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

pub fn init(dirs: &AppDirs) -> anyhow::Result<()> {
    let writer = RotatingWriter::open(dirs.logs.join("exile-gpui.log"), 1 << 20)?;
    env_logger::Builder::from_env(Env::default().default_filter_or("info"))
        .target(Target::Pipe(Box::new(writer)))
        .try_init()?;
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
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
