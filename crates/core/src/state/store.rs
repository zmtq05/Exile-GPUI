use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Serialize, de::DeserializeOwned};

use super::Versioned;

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
    #[error("슬롯 번호는 1~9여야 합니다: {0}")]
    SlotOutOfRange(u8),
    #[error("읽기 전용 상태 파일: {0}")]
    NotWritable(PathBuf),
    #[error("상태 JSON 직렬화 실패: {0}")]
    Json(String),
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
    if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) {
        // 타입 변환 전에 확인해야 새 형식의 다른 필드를 손상으로 오인하지 않는다.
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
        if let Ok(value) = serde_json::from_slice::<T>(&bytes) {
            return Loaded {
                value,
                writable: true,
                notices: Vec::new(),
            };
        }
    }
    let broken = suffixed_path(path, &format!(".broken-{}", utc_stamp(SystemTime::now())));
    // 초 단위 이름이 겹쳐도 이전에 보관한 손상 파일을 덮어쓰지 않는다.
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
        format!(
            "손상된 상태 파일을 {}에 보관하고 기본값으로 시작합니다.",
            broken.display()
        ),
    )
}

fn suffixed_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// 예쁜 JSON과 마지막 줄바꿈. 직렬화할 수 없는 값이면 panic한다.
/// 오류를 반환해야 하는 저장 경로에서는 `save_atomic`을 사용한다.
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
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        static NEXT_SAVE: AtomicU64 = AtomicU64::new(0);
        let (temporary, mut file) = loop {
            let temporary = suffixed_path(
                path,
                &format!(
                    ".{}.{}.tmp",
                    std::process::id(),
                    NEXT_SAVE.fetch_add(1, Ordering::Relaxed)
                ),
            );
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
            {
                Ok(file) => break (temporary, file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        };
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        let result = written.and_then(|()| fs::rename(&temporary, path));
        if let Err(error) = result {
            fs::remove_file(&temporary).map_err(|cleanup| {
                io::Error::new(
                    error.kind(),
                    format!("{error}; 임시 파일 삭제 실패: {cleanup}"),
                )
            })?;
            return Err(error);
        }
        Ok(())
    };
    save().map_err(|e| StoreError::Io(e.to_string()))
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
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    let hour = seconds / 3600 % 24;
    let minute = seconds / 60 % 60;
    let second = seconds % 60;
    (year, month, day, hour, minute, second)
}

fn utc_stamp(time: SystemTime) -> String {
    let (year, month, day, hour, minute, second) = utc_civil(time);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}
