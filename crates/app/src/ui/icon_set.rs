//! Probe the pack once. A missing asset leaves only its own icon cell empty.
use std::{collections::HashMap, path::Path};

use exile_core::guide::LineIcon;
use gpui::{Global, ImageSource, Img, Pixels, Styled, img};

pub struct IconSet(HashMap<LineIcon, ImageSource>);

impl Global for IconSet {}

impl IconSet {
    pub fn load(pack_dir: &Path) -> Self {
        use LineIcon::*;
        let assets = [
            Quest, Waypoint, Portal, Town, AreaMove, Kill, Trial, Buy, Crafting, Dir0, Dir1, Dir2,
            Dir3, Dir4, Dir5, Dir6, Dir7,
        ];
        Self(
            assets
                .into_iter()
                .filter_map(|icon| {
                    let path = pack_dir.join(icon.pack_path());
                    path.is_file().then(|| (icon, ImageSource::from(path)))
                })
                .collect(),
        )
    }

    pub fn image(&self, icon: LineIcon, size: Pixels) -> Option<Img> {
        self.0
            .get(&icon)
            .map(|source| img(source.clone()).size(size).flex_shrink_0())
    }
}
