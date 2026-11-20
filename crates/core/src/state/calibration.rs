//! 보정 메타데이터와 `state/calibration` 안 PNG 파일 이름.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, de};

use crate::detect::CalibrationEntry;

use super::Versioned;

const CALIBRATION_FORMAT: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Calibration {
    pub format_version: u32,
    pub entries: BTreeMap<String, Vec<StoredCalibration>>,
}

impl Default for Calibration {
    fn default() -> Self {
        Self {
            format_version: CALIBRATION_FORMAT,
            entries: BTreeMap::new(),
        }
    }
}

impl<'de> Deserialize<'de> for Calibration {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Entries {
            Current(BTreeMap<String, Vec<StoredCalibration>>),
            Legacy(BTreeMap<String, StoredCalibration>),
        }

        #[derive(Deserialize)]
        struct CalibrationJson {
            format_version: u32,
            entries: Entries,
        }

        let file = CalibrationJson::deserialize(deserializer)?;
        let entries = match (file.format_version, file.entries) {
            (CALIBRATION_FORMAT, Entries::Current(entries)) => entries,
            (1, Entries::Current(entries)) if entries.is_empty() => entries,
            (1, Entries::Legacy(entries)) => entries
                .into_iter()
                .map(|(id, entry)| (id, vec![entry]))
                .collect(),
            _ => {
                return Err(de::Error::custom(
                    "보정 상태 형식과 항목이 일치하지 않습니다",
                ));
            }
        };
        Ok(Self {
            format_version: CALIBRATION_FORMAT,
            entries,
        })
    }
}

impl Versioned for Calibration {
    const SUPPORTED_FORMAT: u32 = CALIBRATION_FORMAT;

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
