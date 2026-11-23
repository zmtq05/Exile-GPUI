//! Probe the pack once. A missing asset produces no image element.
use std::{collections::HashMap, path::Path};

use exile_core::guide::Icon;
use gpui::{Global, ImageSource, Img, Pixels, Styled, img};

pub struct IconSet(HashMap<&'static str, ImageSource>);

impl Global for IconSet {}

impl IconSet {
    pub fn load(pack_dir: &Path) -> Self {
        use Icon::*;
        let assets = [
            Quest, QuestItem, Waypoint, Portal, Town, AreaMove, Kill, Trial, Buy, Crafting, Dir0,
            Dir1, Dir2, Dir3, Dir4, Dir5, Dir6, Dir7,
        ];
        Self(
            assets
                .into_iter()
                .filter_map(|icon| {
                    let asset = icon.pack_path();
                    let path = pack_dir.join(asset);
                    path.is_file().then(|| (asset, ImageSource::from(path)))
                })
                .collect(),
        )
    }

    /// A square cell; without an explicit ratio GPUI sizes `img` by the picture's ratio.
    pub fn image(&self, icon: Icon, size: Pixels) -> Option<Img> {
        self.0.get(icon.pack_path()).map(|source| {
            img(source.clone())
                .size(size)
                .aspect_square()
                .flex_shrink_0()
        })
    }

    /// The picture keeps its intrinsic aspect ratio at the given line height.
    pub fn inline(&self, icon: Icon, height: Pixels) -> Option<Img> {
        self.0
            .get(icon.pack_path())
            .map(|source| img(source.clone()).h(height).flex_shrink_0())
    }
}
