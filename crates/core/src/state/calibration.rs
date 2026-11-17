//! 보정 메타데이터와 `state/calibration` 안 PNG 파일 이름.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::detect::CalibrationEntry;

use super::{STATE_FORMAT, Versioned};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub format_version: u32,
    pub entries: BTreeMap<String, StoredCalibration>,
}

impl Default for Calibration {
    fn default() -> Self {
        Self {
            format_version: STATE_FORMAT,
            entries: BTreeMap::new(),
        }
    }
}

impl Versioned for Calibration {
    fn format_version(&self) -> u32 {
        self.format_version
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredCalibration {
    #[serde(flatten)]
    pub entry: CalibrationEntry,
    pub png: String,
}
