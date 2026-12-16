use std::{collections::HashMap, path::Path};

use exile_core::{
    chat_macros::{FAST_TRAVEL_DESTINATIONS, fast_travel_icon_path, fast_travel_short},
    guide::Icon,
};
use gpui::{Global, ImageSource, Img, Pixels, Styled, img};

pub struct IconSet {
    guide: HashMap<&'static str, ImageSource>,
    /// 빠른 이동 목적지 이름(`hideout`, `kingsmarch` 등)별 그림. 팩에 없는 목적지는 빠진다.
    travel: HashMap<&'static str, ImageSource>,
}

impl Global for IconSet {}

impl IconSet {
    pub fn load(pack_dir: &Path) -> Self {
        use Icon::*;
        let assets = [
            Quest, QuestItem, Waypoint, Portal, Town, AreaMove, Kill, Trial, Buy, Crafting, Dir0,
            Dir1, Dir2, Dir3, Dir4, Dir5, Dir6, Dir7,
        ];
        let short = fast_travel_short().trim_start_matches('/');
        Self {
            guide: assets
                .into_iter()
                .filter_map(|icon| {
                    let asset = icon.pack_path();
                    let path = pack_dir.join(asset);
                    path.is_file().then(|| (asset, ImageSource::from(path)))
                })
                .collect(),
            travel: std::iter::once(short)
                .chain(FAST_TRAVEL_DESTINATIONS)
                .filter_map(|destination| {
                    let path = pack_dir.join(fast_travel_icon_path(destination));
                    path.is_file()
                        .then(|| (destination, ImageSource::from(path)))
                })
                .collect(),
        }
    }

    pub fn has_travel(&self, destination: &str) -> bool {
        let destination = destination.strip_prefix('/').unwrap_or(destination);
        self.travel.contains_key(destination)
    }

    /// 빠른 이동 목적지(`kingsmarch`, `/kingsmarch` 모두 받는다)의 지도 핀 그림.
    pub fn travel(&self, destination: &str, size: Pixels) -> Option<Img> {
        let destination = destination.strip_prefix('/').unwrap_or(destination);
        self.travel.get(destination).map(|source| {
            img(source.clone())
                .size(size)
                .aspect_square()
                .flex_shrink_0()
        })
    }

    pub fn image(&self, icon: Icon, size: Pixels) -> Option<Img> {
        self.guide.get(icon.pack_path()).map(|source| {
            img(source.clone())
                .size(size)
                .aspect_square()
                .flex_shrink_0()
        })
    }

    pub fn inline(&self, icon: Icon, height: Pixels) -> Option<Img> {
        self.guide
            .get(icon.pack_path())
            .map(|source| img(source.clone()).h(height).flex_shrink_0())
    }
}
