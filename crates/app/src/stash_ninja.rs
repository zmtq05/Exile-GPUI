//! 창고 시세(Exile-UI `modules/stash-ninja.ahk`) 앱 쪽: 시세 받기, 디스크 캐시, 열린 탭의 그림 자료.

use crate::rune_ninja::economy;
use exile_core::{
    geometry::PhysicalPoint,
    stash_ninja::{view::collect_group, *},
    state::store::save_atomic,
};
use std::{collections::BTreeMap, path::Path, sync::LazyLock};

pub(crate) use exile_core::stash_ninja::view::{Frame, OpenTab};

const PRICES: &str = "stash_ninja_prices.json";

/// 훅이 숫자키를 돌려줄 때 쓰는 고정 번호. 배치 자료·치트시트 번호와 겹치지 않는다.
pub(crate) const DIGITS: u64 = (u64::MAX >> 4) - 2;

/// 내장 PoE2 배치 자료. 한 번만 푼다.
pub(crate) fn layout() -> &'static Layout {
    static LAYOUT: LazyLock<Layout> = LazyLock::new(Layout::poe2);
    &LAYOUT
}

pub(crate) fn load_cache(dir: &Path) -> PriceCache {
    std::fs::read(dir.join(PRICES))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(crate) fn save_cache(dir: &Path, cache: &PriceCache) {
    if let Err(e) = save_atomic(&dir.join(PRICES), cache) {
        log::warn!("창고 시세 저장: {e}");
    }
}

/// 리그 설정이 비었으면 poe.ninja의 첫 경제 리그를 쓴다. 목록을 받지 못하면 Standard.
pub(crate) fn resolve_league(setting: &str, agent: &str) -> String {
    let setting = setting.trim();
    if !setting.is_empty() {
        return setting.into();
    }
    match economy::fetch_leagues(agent) {
        Ok(leagues) => leagues.into_iter().next().map(|l| l.name),
        Err(e) => {
            log::warn!("poe.ninja 리그 목록: {e}");
            None
        }
    }
    .unwrap_or_else(|| "Standard".into())
}

/// 묶음 하나의 시세를 받는다. 돌려준 리그로 캐시에 적는다.
pub(crate) fn fetch_group(
    group: &str,
    league: &str,
    agent: &str,
) -> Result<BTreeMap<String, Price>, String> {
    let urls = fetch_types(group)
        .iter()
        .map(|kind| {
            url::Url::parse_with_params(
                "https://poe.ninja/poe2/api/economy/exchange/current/overview",
                &[("league", league), ("type", *kind)],
            )
            .map(|u| (*kind, u.to_string()))
            .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    if urls.is_empty() {
        return Err(format!("시세 종류가 없는 묶음: {group}"));
    }
    collect_group(economy::get_all(&urls, agent)?)
}

/// 옴니키를 누른 칸이 든 탭(내장 배치 자료).
pub(crate) fn pick_tab(
    name: &str,
    cursor: Option<PhysicalPoint>,
    height: i32,
    controller: bool,
) -> Option<usize> {
    view::pick_tab(layout(), name, cursor, height, controller)
}
