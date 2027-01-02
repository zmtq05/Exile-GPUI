use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Serialize, de::DeserializeOwned};
use tempfile::{NamedTempFile, TempPath};

use super::{SLOT_COUNT, Versioned};

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub file: PathBuf,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Loaded<T> {
    pub value: T,
    pub writable: bool,
    pub notices: Vec<Notice>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("상태 파일 입출력 실패: {0}")]
    Io(String),
    #[error("슬롯 번호는 1~{SLOT_COUNT}여야 합니다: {0}")]
    SlotOutOfRange(u8),
    #[error("읽기 전용 상태 파일: {0}")]
    NotWritable(PathBuf),
    #[error("상태 JSON 직렬화 실패: {0}")]
    Json(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionalSave {
    Saved,
    Stale,
}

fn default_with_notice<T: Default>(path: &Path, writable: bool, message: String) -> Loaded<T> {
    Loaded {
        value: T::default(),
        writable,
        notices: vec![Notice {
            file: path.to_owned(),
            message,
        }],
    }
}

pub fn load_or_default<T: Versioned + Default + DeserializeOwned>(path: &Path) -> Loaded<T> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Loaded {
                value: T::default(),
                writable: true,
                notices: Vec::new(),
            };
        }
        Err(_) => {
            return default_with_notice(
                path,
                false,
                "상태 파일을 읽지 못했습니다. 저장하지 않습니다.".into(),
            );
        }
    };
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    if let Ok(json) = serde_json::from_slice::<serde_json::Value>(bytes) {
        if json
            .get("format_version")
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|version| version > u64::from(T::SUPPORTED_FORMAT))
        {
            return default_with_notice(
                path,
                false,
                format!(
                    "더 새 상태 형식입니다. 지원 버전은 {}입니다. 저장하지 않습니다.",
                    T::SUPPORTED_FORMAT
                ),
            );
        }
        // Value loses duplicate keys; typed validation must see the original bytes.
        drop(json);
        if let Ok(value) = serde_json::from_slice::<T>(bytes) {
            return Loaded {
                value,
                writable: true,
                notices: Vec::new(),
            };
        }
    }
    let broken = suffixed_path(path, &format!(".broken-{}", utc_stamp(SystemTime::now())));
    if broken.exists() || fs::rename(path, &broken).is_err() {
        return default_with_notice(
            path,
            false,
            "손상된 상태 파일을 보관하지 못했습니다. 저장하지 않습니다.".into(),
        );
    }
    default_with_notice(
        path,
        true,
        match broken.file_name() {
            Some(name) => format!(
                "손상된 상태 파일을 {}에 보관하고 기본값으로 시작합니다.",
                name.to_string_lossy()
            ),
            None => "손상된 상태 파일을 보관하고 기본값으로 시작합니다.".into(),
        },
    )
}

fn suffixed_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// 예쁜 JSON과 마지막 줄바꿈. 직렬화할 수 없는 값이면 panic한다.
/// 오류를 반환해야 하는 저장 경로에서는 `save_atomic`을 사용한다.
#[cfg_attr(
    not(test),
    expect(clippy::expect_used, reason = "내부 직렬화 가능 상태 구조체 전용")
)]
pub fn to_json_bytes<T: Serialize>(value: &T) -> Vec<u8> {
    json_bytes(value).expect("상태 값은 JSON으로 직렬화할 수 있어야 합니다")
}

fn json_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, StoreError> {
    let mut bytes =
        serde_json::to_vec_pretty(value).map_err(|e| StoreError::Json(e.to_string()))?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub fn save_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
    save_atomic_bytes(path, &json_bytes(value)?)
}

/// 저장마다 같은 폴더에 전용 임시 파일을 만들고 완성한 파일만 교체한다.
pub fn save_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let save = || -> io::Result<()> {
        let temp = prepare_save(save_dir(path), bytes)?;
        temp.persist(path).map_err(|error| error.error)?;
        Ok(())
    };
    save().map_err(|e| StoreError::Io(e.to_string()))
}

fn save_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn prepare_save(dir: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    fs::create_dir_all(dir)?;
    stage_bytes_in(dir, bytes)
}

pub fn stage_bytes_in(dir: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let mut temp = NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

static CONDITIONAL_SAVE_LOCK: Mutex<()> = Mutex::new(());

/// 조건부 저장 중 원본을 옮겨 두는 경로다. 파일을 복원하지 않는다.
pub fn saving_backup_path(path: &Path) -> PathBuf {
    suffixed_path(path, ".saving-backup")
}

/// Restore the previous file after an interrupted conditional save.
pub fn recover_backup_if_missing(path: &Path) -> io::Result<bool> {
    let _guard = CONDITIONAL_SAVE_LOCK
        .lock()
        .map_err(|error| io::Error::other(error.to_string()))?;
    restore_displaced(&saving_backup_path(path), path)
}

/// Publish only if the previous contents match, or create the file if `expected` is `None`.
pub fn save_atomic_if_matches(
    path: &Path,
    expected: Option<&[u8]>,
    bytes: &[u8],
) -> Result<ConditionalSave, StoreError> {
    let save = || -> io::Result<ConditionalSave> {
        let temp = prepare_save(save_dir(path), bytes)?;
        let _guard = CONDITIONAL_SAVE_LOCK
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let backup = saving_backup_path(path);
        restore_displaced(&backup, path)?;
        if let Some(expected) = expected {
            match fs::read(path) {
                Ok(current) if current == expected => {}
                Ok(_) => return Ok(ConditionalSave::Stale),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Ok(ConditionalSave::Stale);
                }
                Err(error) => return Err(error),
            }
            match fs::rename(path, &backup) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Ok(ConditionalSave::Stale);
                }
                Err(error) => return Err(error),
            }
            match fs::read(&backup) {
                Ok(displaced) if displaced == expected => {}
                other => {
                    restore_displaced(&backup, path)?;
                    return other.map(|_| ConditionalSave::Stale);
                }
            }
        }

        match temp.persist_noclobber(path) {
            Ok(_) => {
                let _ = fs::remove_file(&backup);
                Ok(ConditionalSave::Saved)
            }
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                Ok(ConditionalSave::Stale)
            }
            Err(error) => {
                if expected.is_some() {
                    restore_displaced(&backup, path)?;
                }
                Err(error.error)
            }
        }
    };
    save().map_err(|error| StoreError::Io(error.to_string()))
}

fn restore_displaced(backup: &Path, path: &Path) -> io::Result<bool> {
    if path.try_exists()? {
        return Ok(false);
    }
    match fs::symlink_metadata(backup) {
        Ok(meta) if meta.is_file() && !crate::paths::is_link_or_reparse(&meta) => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "저장 백업이 일반 파일이 아닙니다",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    match fs::hard_link(backup, path) {
        Ok(()) => {
            let _ = fs::remove_file(backup);
            return Ok(true);
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
        Err(_) => {}
    }
    // An existence check followed by a regular rename could overwrite a new arrival.
    let mut backup = TempPath::try_from_path(backup)?;
    backup.disable_cleanup(true);
    match backup.persist_noclobber(path) {
        Ok(()) => Ok(true),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(io::Error::other(format!(
            "{} (backup: {})",
            error.error,
            error.path.display()
        ))),
    }
}

pub fn update_atomic<T: Versioned + Default + Serialize + DeserializeOwned>(
    path: &Path,
    f: impl FnOnce(&mut T),
) -> Result<T, StoreError> {
    let mut loaded = load_or_default::<T>(path);
    if !loaded.writable {
        return Err(StoreError::NotWritable(path.to_owned()));
    }
    f(&mut loaded.value);
    save_atomic(path, &loaded.value)?;
    Ok(loaded.value)
}

/// Unix epoch 이후의 UTC (년, 월, 일, 시, 분, 초). epoch 이전은 epoch으로 취급한다.
pub fn utc_civil(time: SystemTime) -> (i64, i64, i64, u64, u64, u64) {
    utc_civil_secs(
        time.duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    )
}

/// Unix epoch부터 흐른 초를 UTC (년, 월, 일, 시, 분, 초)로 바꾼다. 9999년 끝에서 포화한다.
pub fn utc_civil_secs(seconds: u64) -> (i64, i64, i64, u64, u64, u64) {
    let seconds = i64::try_from(seconds).unwrap_or(i64::MAX);
    // Jiff reserves room in Timestamp for non-UTC offsets, so add to the civil epoch.
    let epoch = jiff::tz::Offset::UTC.to_datetime(jiff::Timestamp::UNIX_EPOCH);
    let date = epoch.saturating_add(jiff::SignedDuration::from_secs(seconds));
    (
        i64::from(date.year()),
        i64::from(date.month()),
        i64::from(date.day()),
        date.hour() as u64,
        date.minute() as u64,
        date.second() as u64,
    )
}

fn utc_stamp(time: SystemTime) -> String {
    let (year, month, day, hour, minute, second) = utc_civil(time);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_requires_an_existing_directory_and_defers_publication() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("private");
        assert!(stage_bytes_in(&dir, b"new").is_err());
        assert!(!dir.exists());

        fs::create_dir(&dir).unwrap();
        let path = dir.join("live");
        fs::write(&path, b"old").unwrap();
        let temp = stage_bytes_in(&dir, b"new").unwrap();
        let staged = temp.path().to_owned();
        assert_eq!(staged.parent(), Some(dir.as_path()));
        assert_eq!(fs::read(&staged).unwrap(), b"new");
        drop(temp);
        assert!(!staged.exists());
        assert_eq!(fs::read(path).unwrap(), b"old");
    }

    #[test]
    fn conditional_save_removes_the_backup_after_publish() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("search_strings.toml");
        let backup = dir.path().join("search_strings.toml.saving-backup");
        fs::write(&path, b"previous").unwrap();
        fs::write(&backup, b"stale backup").unwrap();

        assert_eq!(
            save_atomic_if_matches(&path, Some(b"previous"), b"replacement").unwrap(),
            ConditionalSave::Saved
        );
        assert_eq!(fs::read(path).unwrap(), b"replacement");
        assert!(!backup.exists());
    }
}
