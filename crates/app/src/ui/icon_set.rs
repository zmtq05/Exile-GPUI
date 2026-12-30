use std::{collections::HashMap, path::Path, sync::Arc};

use exile_core::{
    chat_macros::{FAST_TRAVEL_DESTINATIONS, fast_travel_icon_path, fast_travel_short},
    game::Game,
    guide::Icon,
    item_icons,
    stash_ninja::Unit,
};
use gpui::{Global, Img, ObjectFit, Pixels, Styled, StyledImage as _, img, px};

pub struct IconSet {
    guide: HashMap<&'static str, Arc<Path>>,
    travel: HashMap<&'static str, Arc<Path>>,
    currency: Vec<CurrencyIcon>,
    items: HashMap<&'static str, Arc<Path>>,
}

struct CurrencyIcon {
    unit: Unit,
    path: Arc<Path>,
    offset: f32,
}

// 어두운 가격 배경에서 밝게 보이는 면의 중심을 구한다. 팩을 열 때만 계산한다.
fn currency_offset(path: &Path) -> Option<f32> {
    let mut reader = image::ImageReader::open(path).ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_luma_alpha8();
    let mut weight = 0.;
    let mut moment = 0.;
    for (_, y, pixel) in image.enumerate_pixels() {
        let [light, alpha] = pixel.0;
        let visible = f64::from(light) * f64::from(alpha);
        weight += visible;
        moment += (f64::from(y) + 0.5) * visible;
    }
    if weight == 0. {
        return None;
    }
    // 정사각형 안에 긴 변을 맞춘다. 빛이 한쪽에 몰려도 20px에서 약 1px만 옮긴다.
    let delta = f64::from(image.height()) / 2. - moment / weight;
    let side = f64::from(image.width().max(image.height()));
    Some((delta / side).clamp(-0.06, 0.06) as f32)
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
                    path.is_file().then(|| CurrencyIcon {
                        unit,
                        offset: currency_offset(&path).unwrap_or_default(),
                        path: Arc::from(path),
                    })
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

    /// 스마트키 안내의 대표 아이템 그림. 세로로 긴 그림도 칸 안에 맞춘다. 옛 팩이면 `None`.
    pub fn item(&self, kind: &str, size: Pixels) -> Option<Img> {
        self.items.get(kind).map(|source| {
            img(source.clone())
                .size(size)
                .object_fit(ObjectFit::Contain)
                .flex_shrink_0()
        })
    }

    /// 그림이 없는 옛 팩이나 변동률은 단위 이름을 쓰도록 `None`을 돌려준다.
    fn currency(&self, unit: Unit, size: Pixels) -> Option<(Img, f32)> {
        let icon = self.currency.iter().find(|icon| icon.unit == unit)?;
        let image = img(icon.path.clone())
            .size(size)
            .aspect_square()
            .flex_shrink_0();
        Some((image, icon.offset))
    }

    /// 프로필, 단위 버튼, 안내 그림은 칸의 정중앙에 둔다.
    pub fn currency_in_cell(&self, unit: Unit, size: Pixels) -> Option<Img> {
        self.currency(unit, size).map(|(image, _)| image)
    }

    /// 숫자 옆에서만 그림의 밝은 면을 줄 중앙에 맞춘다. 이웃 줄은 침범하지 않는다.
    pub fn currency_in_price(&self, unit: Unit, size: Pixels, line_height: Pixels) -> Option<Img> {
        let (image, offset) = self.currency(unit, size)?;
        let margin = (line_height - size).max(px(0.)) * 0.5;
        Some(image.relative().top((size * offset).clamp(-margin, margin)))
    }

    fn travel_source(&self, destination: &str) -> Option<&Arc<Path>> {
        let destination = destination.trim();
        let destination = destination.strip_prefix('/').unwrap_or(destination);
        self.travel.get(destination)
    }

    pub fn has_travel(&self, destination: &str) -> bool {
        self.travel_source(destination).is_some()
    }

    /// 빠른 이동 목적지(`kingsmarch`, `/kingsmarch` 모두 받는다)의 지도 핀 그림.
    pub fn travel(&self, destination: &str, size: Pixels) -> Option<Img> {
        self.travel_source(destination).map(|source| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_icons_accept_legacy_command_padding() {
        let pack = tempfile::tempdir().unwrap();
        let path = pack.path().join(fast_travel_icon_path("hideout"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, []).unwrap();
        let icons = IconSet::load(pack.path());
        for name in ["hideout", "/hideout", "\t/hideout\t"] {
            assert!(icons.has_travel(name), "{name:?}");
            assert!(icons.travel(name, px(18.)).is_some());
        }
        assert!(!icons.has_travel("/hide\tout"));
        assert!(icons.travel("/guild", px(18.)).is_none());
    }
}
