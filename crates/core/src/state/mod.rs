//! 상태 JSON 형식과 같은 폴더의 임시 파일을 사용하는 원자 저장.
//!
//! 더 새 형식이거나 안전하게 읽을 수 없는 파일은 `Loaded::writable`이 false다.
//! 호출자는 그 경로에 저장하지 않아야 한다. `update_atomic`은 이 검사를 포함한다.
//! 갱신 직전 다시 읽지만 프로세스 간 잠금은 제공하지 않는다.

pub mod app_state;
pub mod calibration;
pub mod guide_copies;
pub mod presets;
pub mod safety;
pub mod slot;
pub mod store;

pub use app_state::{
    AppState, DEFAULT_TREE_OPACITY, DEFAULT_TREE_SCALE, RectJson, TREE_OPACITY_MAX,
    TREE_OPACITY_MIN, TREE_SCALE_MAX, TREE_SCALE_MIN,
};
pub use guide_copies::{GuideCopies, GuideCopy};
pub use presets::*;
pub use slot::{
    GemChoice, PobRaw, SLOT_COUNT, SLOT_FORMAT, SLOT_NUMBERS, SlotState, initial_skill_selection,
    initial_tree_selection, slot_path, validate_skill_selection, validate_tree_selection,
};
pub use store::{
    Loaded, Notice, StoreError, load_or_default, save_atomic, save_atomic_bytes, to_json_bytes,
    update_atomic,
};

pub const STATE_FORMAT: u32 = 1;

pub trait Versioned {
    const SUPPORTED_FORMAT: u32 = STATE_FORMAT;
}

pub(super) fn deserialize_state_format<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u32, D::Error> {
    let version = serde::Deserialize::deserialize(deserializer)?;
    if version == STATE_FORMAT {
        Ok(version)
    } else {
        Err(serde::de::Error::custom("지원하지 않는 상태 형식입니다"))
    }
}
