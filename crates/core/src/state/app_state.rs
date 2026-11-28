use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{STATE_FORMAT, Versioned};
use crate::geometry::PhysicalRect;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppState {
    #[serde(deserialize_with = "super::deserialize_state_format")]
    pub format_version: u32,
    #[serde(deserialize_with = "deserialize_active_slot")]
    pub active_slot: u8,
    #[serde(deserialize_with = "read_window_rects")]
    pub window_rects: BTreeMap<String, RectJson>,
    pub dismissed_notices: Vec<String>,
}

fn deserialize_active_slot<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u8, D::Error> {
    let slot = u8::deserialize(deserializer)?;
    if (1..=9).contains(&slot) {
        Ok(slot)
    } else {
        Err(serde::de::Error::custom("활성 슬롯은 1~9여야 합니다"))
    }
}

fn read_window_rects<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, RectJson>, D::Error> {
    struct Positions;
    impl<'de> serde::de::Visitor<'de> for Positions {
        type Value = BTreeMap<String, RectJson>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map of window positions")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut rects = BTreeMap::new();
            while let Some(key) = map.next_key::<String>()? {
                if matches!(key.as_str(), "toast" | "slot" | "regex_menu") {
                    map.next_value::<serde::de::IgnoredAny>()?;
                } else {
                    rects.insert(key, map.next_value()?);
                }
            }
            Ok(rects)
        }
    }
    deserializer.deserialize_map(Positions)
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            format_version: STATE_FORMAT,
            active_slot: 1,
            window_rects: BTreeMap::new(),
            dismissed_notices: Vec::new(),
        }
    }
}

impl Versioned for AppState {}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RectJson {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl From<PhysicalRect> for RectJson {
    fn from(rect: PhysicalRect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

impl From<RectJson> for PhysicalRect {
    fn from(rect: RectJson) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_window_positions_are_not_restored_or_resaved() {
        let mut old = AppState::default();
        for key in ["toast", "regex_menu", "slot", "guide", "acquire_popup"] {
            old.window_rects.insert(key.into(), RectJson::default());
        }
        let mut document = serde_json::to_value(&old).unwrap();
        document["window_rects"]["toast"] = serde_json::Value::Null;
        document["active_slot"] = 4.into();
        let read: AppState = serde_json::from_value(document).unwrap();
        assert_eq!(read.active_slot, 4);
        assert_eq!(
            read.window_rects
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["acquire_popup", "guide"]
        );
    }
}
