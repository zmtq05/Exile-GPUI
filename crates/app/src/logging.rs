//! 프로그램 로그는 1 MiB마다 `.1` 하나로 회전한다.
//! 호출자는 캐릭터명, 게임 로그 원문, `LogEvent`의 Debug 출력을 기록하면 안 된다.
use crate::dirs::AppDirs;
use env_logger::{Env, Target};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
};

pub struct RotatingWriter {
    path: PathBuf,
    backup: PathBuf,
    file: Option<File>,
    len: u64,
    limit: u64,
    rotation_failed: bool,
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
            rotation_failed: false,
        })
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.flush()?;
        // Windows에서도 rename 전에 현재 파일 핸들을 닫는다.
        drop(self.file.take());
        // std::fs::rename은 기존 대상 파일을 교체한다. 실패하면 기존 백업을 보존한다.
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
        if !self.rotation_failed
            && self.len.saturating_add(bytes.len() as u64) > self.limit
            && self.rotate().is_err()
        {
            // 이번 open 동안에는 다시 회전하지 않고 현재 파일을 열어 이어 쓴다.
            self.rotation_failed = true;
        }
        // 실패한 회전 뒤에도 닫힌 핸들 대신 실제 파일을 다시 연다.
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
    Ok(())
}
