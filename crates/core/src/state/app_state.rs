use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{STATE_FORMAT, Versioned};
use crate::{cheatsheets::SheetTab, game::Game, geometry::PhysicalRect, map_tracker::MapNote};

pub const TREE_OPACITY_MIN: u8 = 20;
pub const TREE_OPACITY_MAX: u8 = 100;
pub const DEFAULT_TREE_OPACITY: u8 = 100;

pub const TREE_SCALE_MIN: u8 = 40;
pub const TREE_SCALE_MAX: u8 = 200;
pub const DEFAULT_TREE_SCALE: u8 = 100;

fn default_visible() -> bool {
    true
}

fn default_tree_opacity() -> u8 {
    DEFAULT_TREE_OPACITY
}

fn deserialize_tree_opacity<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u8, D::Error> {
    let opacity = u8::deserialize(deserializer)?;
    if (TREE_OPACITY_MIN..=TREE_OPACITY_MAX).contains(&opacity) {
        Ok(opacity)
    } else {
        Err(serde::de::Error::custom(format!(
            "트리 투명도는 {TREE_OPACITY_MIN}~{TREE_OPACITY_MAX}여야 합니다"
        )))
    }
}

fn default_tree_scale() -> u8 {
    DEFAULT_TREE_SCALE
}

fn deserialize_tree_scale<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u8, D::Error> {
    let scale = u8::deserialize(deserializer)?;
    if (TREE_SCALE_MIN..=TREE_SCALE_MAX).contains(&scale) {
        Ok(scale)
    } else {
        Err(serde::de::Error::custom(format!(
            "트리 배율은 {TREE_SCALE_MIN}~{TREE_SCALE_MAX}여야 합니다"
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppState {
    #[serde(deserialize_with = "super::deserialize_state_format")]
    pub format_version: u32,
    #[serde(deserialize_with = "deserialize_active_slot")]
    pub active_slot: u8,
    /// 종료할 때 선택을 보류한 슬롯. 가이드가 꺼져 있었어도 남긴다.
    /// 다음 실행에서 고르기 전까지 진행을 바꾸지 않는다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused_guide_slot: Option<u8>,
    /// 선택 대기 중 확인한 이름과 레벨. 슬롯의 캐릭터가 바뀌면 무효다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed_while_paused: Option<(String, u32)>,
    #[serde(default = "default_visible")]
    pub guide_open: bool,
    #[serde(default = "default_visible")]
    pub notepad_visible: bool,
    #[serde(deserialize_with = "read_window_rects")]
    pub window_rects: BTreeMap<String, RectJson>,
    pub dismissed_notices: Vec<String>,
    #[serde(default)]
    pub cheatsheet_tab: Option<String>,
    #[serde(
        default = "default_tree_opacity",
        deserialize_with = "deserialize_tree_opacity"
    )]
    pub tree_opacity: u8,
    #[serde(
        default = "default_tree_scale",
        deserialize_with = "deserialize_tree_scale"
    )]
    pub tree_scale: u8,
    /// 다음 맵 기록에 붙일 메모.
    #[serde(default)]
    pub map_notes: Vec<MapNote>,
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

impl AppState {
    pub fn restored_cheatsheet_tab(&self, game: Game) -> SheetTab {
        let tabs = SheetTab::for_game(game);
        self.cheatsheet_tab
            .as_deref()
            .and_then(SheetTab::from_token)
            .filter(|tab| tabs.contains(tab))
            .unwrap_or(tabs[0])
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            format_version: STATE_FORMAT,
            active_slot: 1,
            paused_guide_slot: None,
            confirmed_while_paused: None,
            guide_open: default_visible(),
            notepad_visible: default_visible(),
            window_rects: BTreeMap::new(),
            dismissed_notices: Vec::new(),
            cheatsheet_tab: None,
            tree_opacity: DEFAULT_TREE_OPACITY,
            tree_scale: DEFAULT_TREE_SCALE,
            map_notes: Vec::new(),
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
    fn shown_windows_default_to_open_on_first_run_and_when_missing() {
        let old: AppState = serde_json::from_value(serde_json::json!({
            "format_version": 1,
            "active_slot": 3,
            "window_rects": {},
            "dismissed_notices": [],
        }))
        .unwrap();
        assert_eq!(old.active_slot, 3);
        for state in [AppState::default(), old] {
            let saved = serde_json::to_value(state).unwrap();
            assert_eq!(saved["guide_open"], true);
            assert_eq!(saved["notepad_visible"], true);
        }
    }

    #[test]
    fn shown_windows_round_trip_independently() {
        for (guide, notepad) in [(false, true), (true, false), (false, false)] {
            let mut document = serde_json::to_value(AppState::default()).unwrap();
            document["guide_open"] = guide.into();
            document["notepad_visible"] = notepad.into();
            let read: AppState = serde_json::from_value(document).unwrap();
            let saved = serde_json::to_value(read).unwrap();
            assert_eq!(saved["notepad_visible"], notepad);
            assert_eq!(saved["guide_open"], guide);
        }
    }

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
        assert_eq!(read.tree_opacity, DEFAULT_TREE_OPACITY);
        assert_eq!(read.tree_scale, DEFAULT_TREE_SCALE);
    }

    #[test]
    fn tree_opacity_and_scale_default_when_missing_and_validate_range() {
        let legacy = serde_json::json!({
            "format_version": 1,
            "active_slot": 1,
            "window_rects": {},
            "dismissed_notices": [],
        });
        let loaded: AppState = serde_json::from_value(legacy).unwrap();
        assert_eq!(loaded.tree_opacity, DEFAULT_TREE_OPACITY);
        assert_eq!(loaded.tree_scale, DEFAULT_TREE_SCALE);

        for valid in [TREE_OPACITY_MIN, 65, TREE_OPACITY_MAX] {
            let doc = serde_json::json!({
                "format_version": 1,
                "active_slot": 1,
                "window_rects": {},
                "dismissed_notices": [],
                "tree_opacity": valid,
            });
            let loaded: AppState = serde_json::from_value(doc).unwrap();
            assert_eq!(loaded.tree_opacity, valid);
        }
        for invalid in [0u8, TREE_OPACITY_MIN - 1, TREE_OPACITY_MAX + 1] {
            let doc = serde_json::json!({
                "format_version": 1,
                "active_slot": 1,
                "window_rects": {},
                "dismissed_notices": [],
                "tree_opacity": invalid,
            });
            assert!(serde_json::from_value::<AppState>(doc).is_err());
        }
        for valid in [TREE_SCALE_MIN, 100, TREE_SCALE_MAX] {
            let doc = serde_json::json!({
                "format_version": 1,
                "active_slot": 1,
                "window_rects": {},
                "dismissed_notices": [],
                "tree_scale": valid,
            });
            let loaded: AppState = serde_json::from_value(doc).unwrap();
            assert_eq!(loaded.tree_scale, valid);
        }
        for invalid in [0u8, TREE_SCALE_MIN - 1, TREE_SCALE_MAX + 1] {
            let doc = serde_json::json!({
                "format_version": 1,
                "active_slot": 1,
                "window_rects": {},
                "dismissed_notices": [],
                "tree_scale": invalid,
            });
            assert!(serde_json::from_value::<AppState>(doc).is_err());
        }
    }
}
