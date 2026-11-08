use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{STATE_FORMAT, Versioned};
use crate::geometry::PhysicalRect;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppState {
    pub format_version: u32,
    pub active_slot: u8,
    pub window_rects: BTreeMap<String, RectJson>,
    pub dismissed_notices: Vec<String>,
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

impl Versioned for AppState {
    fn format_version(&self) -> u32 {
        self.format_version
    }
}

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
