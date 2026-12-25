use std::{collections::HashMap, path::Path, sync::Arc};

use exile_core::{
    chat_macros::{FAST_TRAVEL_DESTINATIONS, fast_travel_icon_path, fast_travel_short},
    game::Game,
    guide::Icon,
    item_icons,
    stash_ninja::Unit,
};
use gpui::{Global, Img, ObjectFit, Pixels, Styled, StyledImage as _, img};

pub struct IconSet {
    guide: HashMap<&'static str, Arc<Path>>,
    travel: HashMap<&'static str, Arc<Path>>,
    currency: Vec<(Unit, Arc<Path>)>,
    items: HashMap<&'static str, Arc<Path>>,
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
                    path.is_file().then(|| (asset, Arc::from(path)))
                })
                .collect(),
            travel: std::iter::once(short)
                .chain(FAST_TRAVEL_DESTINATIONS)
                .filter_map(|destination| {
                    let path = pack_dir.join(fast_travel_icon_path(destination));
                    path.is_file().then(|| (destination, Arc::from(path)))
                })
                .collect(),
            currency: Unit::ALL
                .into_iter()
                .filter_map(|unit| {
                    let path = pack_dir.join(unit.icon_path()?);
                    path.is_file().then(|| (unit, Arc::from(path)))
                })
                .collect(),
            items: [Game::Poe1, Game::Poe2]
                .into_iter()
                .flat_map(item_icons::kinds)
                .filter_map(|&kind| {
                    let path = pack_dir.join(item_icons::path(kind));
                    path.is_file().then(|| (kind, Arc::from(path)))
                })
                .collect(),
        }
    }

    /// 만능 키 안내의 대표 아이템 그림. 세로로 긴 그림도 칸 안에 맞춘다. 옛 팩이면 `None`.
    pub fn item(&self, kind: &str, size: Pixels) -> Option<Img> {
        self.items.get(kind).map(|source| {
            img(source.clone())
                .size(size)
                .object_fit(ObjectFit::Contain)
                .flex_shrink_0()
        })
    }

    /// 창고 시세 단위의 화폐 그림. 그림이 없는 옛 팩이나 변동률은 `None`.
    pub fn currency(&self, unit: Unit, size: Pixels) -> Option<Img> {
        self.currency
            .iter()
            .find(|(u, _)| *u == unit)
            .map(|(_, source)| {
                img(source.clone())
                    .size(size)
                    .aspect_square()
                    .flex_shrink_0()
            })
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
