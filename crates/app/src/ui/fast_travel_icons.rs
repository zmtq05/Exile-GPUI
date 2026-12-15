//! 빠른 이동 목적지 아이콘. 그림은 Lucide(ISC) 아이콘이며 출처는 `THIRD_PARTY_NOTICES.md`에 있다.

use std::sync::{Arc, LazyLock};

use gpui::{Image, ImageFormat, Img, Pixels, Styled, img};

/// 목적지 이름과 그 SVG. `hideout`은 짧게 누름의 고정 명령이다.
const SOURCES: [(&str, &[u8]); 8] = [
    (
        "hideout",
        include_bytes!("../../assets/fast-travel/hideout.svg"),
    ),
    (
        "kingsmarch",
        include_bytes!("../../assets/fast-travel/kingsmarch.svg"),
    ),
    (
        "monastery",
        include_bytes!("../../assets/fast-travel/monastery.svg"),
    ),
    (
        "menagerie",
        include_bytes!("../../assets/fast-travel/menagerie.svg"),
    ),
    (
        "heist",
        include_bytes!("../../assets/fast-travel/heist.svg"),
    ),
    (
        "sanctum",
        include_bytes!("../../assets/fast-travel/sanctum.svg"),
    ),
    (
        "delve",
        include_bytes!("../../assets/fast-travel/delve.svg"),
    ),
    (
        "guild",
        include_bytes!("../../assets/fast-travel/guild.svg"),
    ),
];

static IMAGES: LazyLock<Vec<(&'static str, Arc<Image>)>> = LazyLock::new(|| {
    SOURCES
        .iter()
        .map(|&(name, bytes)| {
            (
                name,
                Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec())),
            )
        })
        .collect()
});

/// `destination`(`kingsmarch`, `/kingsmarch` 모두 받는다)의 아이콘. 모르는 목적지는 `None`.
pub fn icon(destination: &str, size: Pixels) -> Option<Img> {
    let name = destination.strip_prefix('/').unwrap_or(destination);
    IMAGES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, image)| img(image.clone()).size(size).flex_shrink_0())
}

#[cfg(test)]
mod tests {
    use exile_core::chat_macros::{FAST_TRAVEL_DESTINATIONS, fast_travel_short};

    use super::SOURCES;

    #[test]
    fn every_destination_and_the_short_press_command_has_an_icon() {
        let short = fast_travel_short().trim_start_matches('/');
        for destination in FAST_TRAVEL_DESTINATIONS.into_iter().chain([short]) {
            assert!(
                SOURCES.iter().any(|(name, _)| *name == destination),
                "{destination} 아이콘이 없습니다",
            );
        }
        for (name, bytes) in SOURCES {
            let svg = std::str::from_utf8(bytes).expect("UTF-8 SVG");
            assert!(svg.contains("<svg"), "{name}.svg가 SVG가 아닙니다");
            assert!(
                !svg.contains("currentColor"),
                "{name}.svg는 색을 직접 정해야 합니다"
            );
        }
    }
}
